use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use toml::{Table, Value};

use crate::atomic_file::{write_text_file_atomic, AtomicWriteFallback};
use crate::config_credentials::{
    apply_credential_export_mode, CredentialBackend, CredentialExportMode,
};
use crate::config_export::serialize;
use crate::config_merge::{
    deep_merge, merge_config_with_includes, system_config_dirs, MergeResult,
};
use crate::config_migrations::{
    apply_pending_config_migrations, legacy_config_fingerprint_has_new_issues,
    legacy_config_issue_fingerprint, legacy_config_reminder_interval_elapsed,
    normalize_legacy_config, stored_config_version, LegacyConfigIssues, CONFIG_VERSION_KEY,
    LEGACY_CONFIG_REMINDER_INTERVAL_SECONDS,
};
use crate::config_overrides::{compute_config_change_set, OverrideContext, WallpaperState};
use crate::config_poll_source::{Inotify, WatchFilter, WatchKind, WatchPlan};
use crate::config_types::{
    default_keybind_set, key_chord_matches, output_matches_selector, resolve_bar_monitor_override,
    resolve_dock_monitor_override, BarConfig, Config, ConfigChangeSet, DockConfig, KeybindAction,
    LengthSpec, OutputIdentity,
};
use crate::config_types::{PaletteSource, ThemeMode, WallpaperFavorite};
use crate::config_validate::validate_merged_config;
use crate::schema::{Diagnostics, RecoveryScope, Severity, SourceOrigin};
use crate::state_store::StateStore;

const WATCH_RELOAD_DEBOUNCE: Duration = Duration::from_millis(150);
const REMINDER_OWNER: &str = "config_migration_reminders";
const REMINDER_KEY: &str = "last_notification";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigPaths {
    pub config_dir: PathBuf,
    pub system_dirs: Vec<PathBuf>,
    pub settings_path: PathBuf,
    pub state_path: PathBuf,
    pub setup_marker: PathBuf,
}

impl ConfigPaths {
    pub fn new(config_dir: impl Into<PathBuf>, state_dir: impl AsRef<Path>) -> Self {
        let state = state_dir.as_ref();
        let state_file = |name: &str| {
            if state.as_os_str().is_empty() {
                PathBuf::new()
            } else {
                state.join(name)
            }
        };
        Self {
            config_dir: config_dir.into(),
            system_dirs: Vec::new(),
            settings_path: state_file("settings.toml"),
            state_path: state_file("state.toml"),
            setup_marker: state_file(".setup-complete"),
        }
    }

    pub fn from_environment() -> Self {
        fn directory(override_var: &str, xdg_var: &str, fallback: &str) -> PathBuf {
            let env_path = |name| std::env::var_os(name).filter(|value| !value.is_empty());
            env_path(override_var)
                .or_else(|| env_path(xdg_var))
                .map(PathBuf::from)
                .or_else(|| env_path("HOME").map(|home| PathBuf::from(home).join(fallback)))
                .map(|base| base.join("kaze-shell"))
                .unwrap_or_default()
        }
        let mut paths = Self::new(
            directory("KAZE_SHELL_CONFIG_HOME", "XDG_CONFIG_HOME", ".config"),
            directory("KAZE_SHELL_STATE_HOME", "XDG_STATE_HOME", ".local/state"),
        );
        paths.system_dirs = system_config_dirs();
        paths
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigProblem {
    pub origin: SourceOrigin,
    pub message: String,
}

impl std::fmt::Display for ConfigProblem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.origin.prefixed(&self.message))
    }
}

impl std::error::Error for ConfigProblem {}

impl ConfigProblem {
    fn new(message: impl Into<String>) -> Self {
        Self {
            origin: SourceOrigin::default(),
            message: message.into(),
        }
    }

    pub fn short(&self, base: &Path) -> String {
        self.origin
            .prefixed_short(&base.to_string_lossy(), &self.message)
    }
}

pub trait ConfigNotifications {
    fn config_problem(&mut self, problem: Option<&ConfigProblem>);
    fn legacy_config_reminder(&mut self, problem: &ConfigProblem);
}

#[derive(Clone, Debug, Default)]
pub struct SupportInfo {
    pub version: String,
    pub revision: String,
    pub generated_at_utc: String,
    pub distro: Table,
    pub compositor: Table,
}

type ReloadCallback = Box<dyn FnMut(&ConfigChangeSet)>;
type WallpaperCallback = Box<dyn FnMut(&WallpaperState)>;

#[derive(Clone, Copy)]
enum MutationEffects {
    Reload,
    WallpaperOnly,
    WallpaperSelection,
    FavoritesOnly,
}

pub struct WallpaperBatch<'a> {
    service: &'a mut ConfigService,
}

impl std::ops::Deref for WallpaperBatch<'_> {
    type Target = ConfigService;

    fn deref(&self) -> &Self::Target {
        self.service
    }
}

impl std::ops::DerefMut for WallpaperBatch<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.service
    }
}

impl Drop for WallpaperBatch<'_> {
    fn drop(&mut self) {
        let service = &mut self.service;
        service.wallpaper_batch_depth -= 1;
        if service.wallpaper_batch_depth == 0 && std::mem::take(&mut service.wallpaper_dirty) {
            service.notify_wallpaper_changed();
        }
    }
}

pub struct ConfigService {
    paths: ConfigPaths,
    config: Config,
    effective: Arc<Table>,
    file_config: Table,
    overrides: Table,
    overrides_problem: Option<ConfigProblem>,
    state: StateStore,
    legacy_issues: LegacyConfigIssues,
    problem: Option<ConfigProblem>,
    last_change: ConfigChangeSet,
    last_mutation_error: String,
    wallpaper: WallpaperState,
    wallpaper_callback: Option<WallpaperCallback>,
    wallpaper_batch_depth: usize,
    wallpaper_dirty: bool,
    reload_callbacks: Vec<(String, ReloadCallback)>,
    notifications: Option<Box<dyn ConfigNotifications>>,
    reminder_deadline: Option<Instant>,
    reload_deadline: Option<Instant>,
    pending_overrides_reload: bool,
    last_written_overrides: Option<String>,
    watcher: Option<Inotify>,
    readonly: bool,
}

impl ConfigService {
    pub fn new(paths: ConfigPaths) -> Result<Self, toml::ser::Error> {
        Self::with_watch(paths, true)
    }

    pub fn with_watch(paths: ConfigPaths, watch: bool) -> Result<Self, toml::ser::Error> {
        Self::load(paths, watch, false)
    }

    pub fn new_readonly(paths: ConfigPaths) -> Result<Self, toml::ser::Error> {
        Self::load(paths, false, true)
    }

    fn load(paths: ConfigPaths, watch: bool, readonly: bool) -> Result<Self, toml::ser::Error> {
        if !readonly {
            if let Some(parent) = parent_dir(&paths.settings_path) {
                let _ = fs::create_dir_all(parent);
            }
        }
        let watcher = if watch && !paths.config_dir.as_os_str().is_empty() {
            fs::create_dir_all(&paths.config_dir)
                .ok()
                .and_then(|()| Inotify::new().ok())
        } else {
            None
        };
        let mut state = StateStore::new(&paths.state_path);
        let _ = state.load();
        let config = Config::default();
        let effective = Arc::new(serialize(&config)?);
        let wallpaper = WallpaperState::from_table(&effective);
        let mut service = Self {
            paths,
            config,
            effective,
            file_config: Table::new(),
            overrides: Table::new(),
            overrides_problem: None,
            state,
            legacy_issues: LegacyConfigIssues::default(),
            problem: None,
            last_change: ConfigChangeSet::default(),
            last_mutation_error: String::new(),
            wallpaper,
            wallpaper_callback: None,
            wallpaper_batch_depth: 0,
            wallpaper_dirty: false,
            reload_callbacks: Vec::new(),
            notifications: None,
            reminder_deadline: None,
            reload_deadline: None,
            pending_overrides_reload: false,
            last_written_overrides: None,
            watcher,
            readonly,
        };
        service.read_overrides();
        service.load_all(false);
        Ok(service)
    }

    pub fn paths(&self) -> &ConfigPaths {
        &self.paths
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn override_only_bars(&self) -> HashSet<String> {
        let ctx = self.override_context();
        self.config
            .bars
            .iter()
            .filter(|bar| ctx.is_override_only_bar(&bar.name))
            .map(|bar| bar.name.clone())
            .collect()
    }

    pub fn config_table(&self) -> Arc<Table> {
        Arc::clone(&self.effective)
    }

    pub fn last_change(&self) -> &ConfigChangeSet {
        &self.last_change
    }

    pub fn last_mutation_error(&self) -> &str {
        &self.last_mutation_error
    }

    pub fn problem(&self) -> Option<&ConfigProblem> {
        self.problem.as_ref()
    }

    pub fn legacy_config_issues(&self) -> &LegacyConfigIssues {
        &self.legacy_issues
    }

    pub fn state(&self) -> &StateStore {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut StateStore {
        &mut self.state
    }

    pub fn matches_keybind(&self, action: KeybindAction, key: &str, modifiers: u32) -> bool {
        let configured = self.config.keybinds.configured(action);
        if configured.is_empty() {
            default_keybind_set(action)
                .iter()
                .any(|chord| key_chord_matches(chord, key, modifiers))
        } else {
            configured
                .iter()
                .any(|chord| key_chord_matches(chord, key, modifiers))
        }
    }

    pub fn resolve_bar_for_output(
        base: &BarConfig,
        output: &OutputIdentity<'_>,
        logical_width: i32,
        logical_height: i32,
    ) -> BarConfig {
        let mut resolved = base
            .monitor_overrides
            .iter()
            .find(|over| output_matches_selector(&over.r#match, output))
            .map_or_else(
                || base.clone(),
                |over| resolve_bar_monitor_override(base, over),
            );
        let extent = if matches!(resolved.position.as_str(), "left" | "right") {
            logical_height
        } else {
            logical_width
        };
        resolved.margin_ends = LengthSpec::from_pixels(resolved.margin_ends.resolve(extent));
        resolved
    }

    pub fn resolve_dock_for_output(base: &DockConfig, output: &OutputIdentity<'_>) -> DockConfig {
        if let Some(over) = base
            .monitor_overrides
            .iter()
            .find(|over| output_matches_selector(&over.r#match, output))
        {
            return resolve_dock_monitor_override(base, over);
        }
        let mut resolved = base.clone();
        resolved.monitor_overrides.clear();
        resolved
    }

    pub fn wallpaper(&self) -> &WallpaperState {
        &self.wallpaper
    }

    pub fn wallpaper_batch(&mut self) -> WallpaperBatch<'_> {
        self.wallpaper_batch_depth += 1;
        WallpaperBatch { service: self }
    }

    pub fn set_wallpaper_path(
        &mut self,
        connector: Option<&str>,
        path: &str,
    ) -> Result<bool, ConfigProblem> {
        let candidate = self
            .wallpaper
            .set_wallpaper_path(&self.overrides, connector, path);
        self.commit_override_candidate_with(
            Ok(candidate),
            Severity::Error,
            MutationEffects::WallpaperOnly,
        )
    }

    pub fn apply_wallpaper_selection(
        &mut self,
        connector: Option<&str>,
        path: &str,
        preset: Option<&WallpaperFavorite>,
        all_connectors: &[String],
    ) -> Result<bool, ConfigProblem> {
        let candidate = self.wallpaper.apply_wallpaper_selection(
            &self.overrides,
            &self.config.theme,
            connector,
            path,
            preset,
            all_connectors,
        );
        self.commit_override_candidate_with(
            Ok(candidate),
            Severity::Error,
            MutationEffects::WallpaperSelection,
        )
    }

    pub fn add_wallpaper_favorite(
        &mut self,
        path: &str,
        preset: Option<&WallpaperFavorite>,
    ) -> Result<bool, ConfigProblem> {
        let candidate = self
            .wallpaper
            .add_wallpaper_favorite(&self.overrides, path, preset);
        self.commit_favorites(candidate)
    }

    pub fn remove_wallpaper_favorite(&mut self, path: &str) -> Result<bool, ConfigProblem> {
        let candidate = self
            .wallpaper
            .remove_wallpaper_favorite(&self.overrides, path);
        self.commit_favorites(candidate)
    }

    pub fn set_wallpaper_favorite_theme_mode(
        &mut self,
        path: &str,
        mode: ThemeMode,
    ) -> Result<bool, ConfigProblem> {
        let candidate =
            self.wallpaper
                .set_wallpaper_favorite_theme_mode(&self.overrides, path, mode);
        self.commit_favorites(candidate)
    }

    pub fn set_wallpaper_favorite_palette_source(
        &mut self,
        path: &str,
        source: Option<PaletteSource>,
    ) -> Result<bool, ConfigProblem> {
        let candidate = self.wallpaper.set_wallpaper_favorite_palette_source(
            &self.overrides,
            path,
            source,
            &self.config.theme,
        );
        self.commit_favorites(candidate)
    }

    pub fn set_wallpaper_favorite_palette_selection(
        &mut self,
        path: &str,
        selection: &str,
    ) -> Result<bool, ConfigProblem> {
        let candidate = self.wallpaper.set_wallpaper_favorite_palette_selection(
            &self.overrides,
            path,
            selection,
        );
        self.commit_favorites(candidate)
    }

    fn commit_favorites(&mut self, candidate: Option<Table>) -> Result<bool, ConfigProblem> {
        self.commit_override_candidate_with(
            Ok(candidate),
            Severity::Error,
            MutationEffects::FavoritesOnly,
        )
    }

    pub fn should_run_setup_wizard(&self) -> bool {
        self.config.shell.setup_wizard_enabled
            && !self.paths.setup_marker.as_os_str().is_empty()
            && !self.paths.setup_marker.exists()
    }

    pub fn mark_setup_wizard_completed(&self) -> io::Result<()> {
        if self.paths.setup_marker.as_os_str().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "setup marker path unavailable",
            ));
        }
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.paths.setup_marker)
        {
            Ok(file) => file.sync_all(),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub fn add_reload_callback(
        &mut self,
        label: impl Into<String>,
        callback: impl FnMut(&ConfigChangeSet) + 'static,
    ) {
        self.reload_callbacks
            .push((label.into(), Box::new(callback)));
    }

    pub fn set_wallpaper_change_callback(
        &mut self,
        callback: impl FnMut(&WallpaperState) + 'static,
    ) {
        self.wallpaper_callback = Some(Box::new(callback));
    }

    pub fn set_notifications(&mut self, notifications: Option<Box<dyn ConfigNotifications>>) {
        self.notifications = notifications;
        if let Some(sink) = self.notifications.as_mut() {
            sink.config_problem(self.problem.as_ref());
        }
        self.update_reminder(Instant::now());
    }

    pub fn force_reload(&mut self) {
        self.reload_deadline = None;
        self.pending_overrides_reload = false;
        self.reload_with_callbacks(true);
    }

    pub fn watch_fd(&self) -> Option<RawFd> {
        self.watcher.as_ref().map(Inotify::fd)
    }

    pub fn check_reload(&mut self, now: Instant) -> io::Result<()> {
        let Some(watcher) = &self.watcher else {
            return Ok(());
        };
        let (config_changed, mut overrides_changed) = watcher.drain()?;
        if overrides_changed {
            if let Some(written) = &self.last_written_overrides {
                overrides_changed =
                    !crate::config_origins::read_config_source(&self.paths.settings_path)
                        .is_ok_and(|on_disk| &on_disk == written);
            }
        }
        if config_changed || overrides_changed {
            self.pending_overrides_reload |= overrides_changed;
            self.reload_deadline = Some(now + WATCH_RELOAD_DEBOUNCE);
        }
        Ok(())
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.reload_deadline
            .into_iter()
            .chain(self.reminder_deadline)
            .min()
    }

    pub fn dispatch_deadline(&mut self, now: Instant) {
        if self.reload_deadline.is_some_and(|deadline| now >= deadline) {
            self.reload_deadline = None;
            let reload_overrides = std::mem::take(&mut self.pending_overrides_reload);
            self.reload_with_callbacks(reload_overrides);
        }
        if self
            .reminder_deadline
            .is_some_and(|deadline| now >= deadline)
        {
            self.update_reminder(now);
        }
    }

    fn reload_with_callbacks(&mut self, read_overrides: bool) {
        if read_overrides {
            self.read_overrides();
        }
        let wallpaper_changed = self.load_all(true);
        if wallpaper_changed {
            self.notify_wallpaper_changed();
        }
        self.notify_reload();
    }

    fn notify_wallpaper_changed(&mut self) {
        if self.wallpaper_batch_depth > 0 {
            self.wallpaper_dirty = true;
        } else if let Some(callback) = &mut self.wallpaper_callback {
            callback(&self.wallpaper);
        }
    }

    fn notify_reload(&mut self) {
        for (_, callback) in &mut self.reload_callbacks {
            callback(&self.last_change);
        }
    }

    fn read_overrides(&mut self) {
        match read_optional_table(&self.paths.settings_path) {
            Ok((overrides, _)) => {
                self.overrides = overrides;
                self.overrides_problem = None;
            }
            Err(problem) => self.overrides_problem = Some(problem),
        }
        self.last_written_overrides = None;
    }

    fn load_all(&mut self, is_reload: bool) -> bool {
        let mut source =
            merge_config_with_includes(&self.paths.config_dir, &self.paths.system_dirs);
        self.refresh_watches(&source);
        let result = (|| {
            if let Some((origin, message)) = source.first_error.take() {
                return Err(ConfigProblem { origin, message });
            }
            if let Some(problem) = self.overrides_problem.clone() {
                return Err(problem);
            }
            if let Ok(Some(text)) = read_optional_text(&self.paths.settings_path) {
                let _ = source.origins.record(&self.paths.settings_path, &text);
            }
            let (merged, migrated, mut issues) = build_layers(&source, &self.overrides)?;
            let diagnostics = validate_merged_config(&merged, &source.origins);
            let scope = (!is_reload).then_some(RecoveryScope::Document);
            if let Some(problem) = first_problem(&diagnostics, scope) {
                return Err(problem);
            }
            let wallpaper = WallpaperState::from_table(&merged);
            let mut loadable = merged;
            omit_invalid_components(&mut loadable, &diagnostics);
            let mut candidate = parse_config(loadable)?;
            restore_invalid_components(&mut candidate, &self.config, &diagnostics);
            let effective =
                serialize(&candidate).map_err(|error| ConfigProblem::new(error.to_string()))?;
            for issue in &mut issues {
                if let Some(origin) = source.origins.find(&issue.path) {
                    issue.origin = origin.clone();
                }
            }
            issues.sort_by(|lhs, rhs| {
                (lhs.migration_version, &lhs.path).cmp(&(rhs.migration_version, &rhs.path))
            });
            issues.dedup_by(|lhs, rhs| {
                lhs.migration_version == rhs.migration_version && lhs.path == rhs.path
            });
            self.last_change = compute_config_change_set(&self.config, &candidate);
            self.config = candidate;
            self.effective = Arc::new(effective);
            self.file_config = source.merged;
            self.legacy_issues = issues;
            if let Some(migrated) = migrated.filter(|_| !self.readonly) {
                if let Err(error) = self.write_overrides(migrated) {
                    self.last_mutation_error = error.to_string();
                }
            }
            self.update_reminder(Instant::now());
            self.set_problem(first_problem(&diagnostics, None));
            let changed = wallpaper != self.wallpaper;
            self.wallpaper = wallpaper;
            Ok(changed)
        })();
        match result {
            Ok(changed) => changed,
            Err(problem) => {
                self.last_change = ConfigChangeSet::default();
                self.set_problem(Some(problem));
                false
            }
        }
    }

    fn set_problem(&mut self, problem: Option<ConfigProblem>) {
        if self.problem != problem {
            self.problem = problem;
            if let Some(sink) = self.notifications.as_mut() {
                sink.config_problem(self.problem.as_ref());
            }
        }
    }

    fn update_reminder(&mut self, now: Instant) {
        self.reminder_deadline = None;
        if self.readonly {
            return;
        }
        if self.legacy_issues.is_empty() {
            if self.state.contains(REMINDER_OWNER, REMINDER_KEY) {
                self.state.clear_owner(REMINDER_OWNER);
            }
            return;
        }
        let Some(sink) = &mut self.notifications else {
            return;
        };
        let epoch = epoch_seconds();
        let fingerprint = legacy_config_issue_fingerprint(&self.legacy_issues);
        let stored = self.state.string_value(REMINDER_OWNER, REMINDER_KEY);
        let previous = stored.and_then(|value| {
            let (seconds, issues) = value.split_once('\n')?;
            let seconds: i64 = seconds.parse().ok()?;
            (seconds >= 0).then_some((seconds, issues))
        });
        let elapsed = if let Some((seconds, _)) = previous.filter(|(seconds, old)| {
            !legacy_config_fingerprint_has_new_issues(&fingerprint, old)
                && !legacy_config_reminder_interval_elapsed(epoch, *seconds)
        }) {
            epoch.saturating_sub(seconds).max(0)
        } else {
            let issue = &self.legacy_issues[0];
            sink.legacy_config_reminder(&ConfigProblem {
                origin: issue.origin.clone(),
                message: format!("{}: {}", issue.path, issue.message),
            });
            self.state.set_string(
                REMINDER_OWNER,
                REMINDER_KEY,
                &format!("{epoch}\n{fingerprint}"),
            );
            0
        };
        let remaining = LEGACY_CONFIG_REMINDER_INTERVAL_SECONDS
            .saturating_sub(elapsed)
            .max(1);
        self.reminder_deadline = Some(now + Duration::from_secs(remaining as u64));
    }

    fn refresh_watches(&mut self, sources: &MergeResult) {
        let Some(watcher) = &mut self.watcher else {
            return;
        };
        let mut plan = WatchPlan::new();
        let mut add = |directory: &Path, kind, filter| {
            let directory = directory
                .canonicalize()
                .unwrap_or_else(|_| directory.to_path_buf());
            plan.entry(directory).or_default().insert((kind, filter));
        };
        add(&self.paths.config_dir, WatchKind::Config, WatchFilter::Toml);
        for path in &sources.watched_dirs {
            add(path, WatchKind::Config, WatchFilter::Toml);
        }
        for file in &sources.loaded_files {
            if let Some(dir) = parent_dir(file) {
                add(dir, WatchKind::Config, WatchFilter::Toml);
            }
            if let Ok(target) = file.canonicalize() {
                if target != *file {
                    if let (Some(dir), Some(name)) = (parent_dir(&target), target.file_name()) {
                        add(
                            dir,
                            WatchKind::Config,
                            WatchFilter::Name(name.to_os_string()),
                        );
                    }
                }
            }
        }
        let settings_path = &self.paths.settings_path;
        if let (Some(dir), Some(name)) = (parent_dir(settings_path), settings_path.file_name()) {
            add(
                dir,
                WatchKind::Overrides,
                WatchFilter::Name(name.to_os_string()),
            );
        }
        if let Ok(target) = crate::atomic_file::resolve_atomic_write_target(settings_path) {
            if target.through_symlink {
                if let (Some(dir), Some(name)) = (parent_dir(&target.path), target.path.file_name())
                {
                    add(
                        dir,
                        WatchKind::Overrides,
                        WatchFilter::Name(name.to_os_string()),
                    );
                }
            }
        }
        watcher.update(plan);
    }

    pub fn override_context(&self) -> OverrideContext<'_, impl Fn(&Table) -> Option<Config> + '_> {
        let source = merge_config_with_includes(&self.paths.config_dir, &self.paths.system_dirs);
        OverrideContext::new(
            &self.overrides,
            &self.file_config,
            &self.config,
            move |overrides| {
                let (merged, _, _) = build_layers(&source, overrides).ok()?;
                let diagnostics = validate_merged_config(&merged, &source.origins);
                let mut loadable = merged;
                omit_invalid_components(&mut loadable, &diagnostics);
                parse_config(loadable).ok()
            },
        )
    }

    pub fn overridden_paths(&self) -> Vec<String> {
        fn collect(prefix: &str, table: &Table, out: &mut Vec<String>) {
            for (key, value) in table {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                if let Some(sub) = value.as_table() {
                    collect(&path, sub, out);
                } else {
                    out.push(path);
                }
            }
        }
        let mut out = Vec::new();
        collect("", &self.overrides, &mut out);
        out.retain(|path| path != CONFIG_VERSION_KEY);
        out.sort();
        out
    }

    pub fn set_override(&mut self, path: &[&str], value: Value) -> Result<bool, ConfigProblem> {
        let candidate = self.override_context().set_override(path, value);
        self.commit_override_candidate(candidate)
    }

    pub fn clear_override(&mut self, path: &[&str]) -> Result<bool, ConfigProblem> {
        self.clear_overrides(&[path])
    }

    pub fn clear_overrides(&mut self, paths: &[&[&str]]) -> Result<bool, ConfigProblem> {
        let candidate = self.override_context().clear_overrides(paths);
        self.commit_override_candidate(candidate)
    }

    pub fn mutate_overrides(
        &mut self,
        sets: &[(&[&str], Value)],
        clears: &[&[&str]],
    ) -> Result<bool, ConfigProblem> {
        let candidate = self.override_context().mutate_overrides(sets, clears);
        self.commit_override_candidate(candidate)
    }

    pub fn commit_override_candidate(
        &mut self,
        candidate: Result<Option<Table>, String>,
    ) -> Result<bool, ConfigProblem> {
        self.commit_override_candidate_with(candidate, Severity::Error, MutationEffects::Reload)
    }

    fn commit_override_candidate_with(
        &mut self,
        candidate: Result<Option<Table>, String>,
        min_severity: Severity,
        effects: MutationEffects,
    ) -> Result<bool, ConfigProblem> {
        self.last_mutation_error.clear();
        let result = (|| {
            let Some(candidate) = candidate.map_err(ConfigProblem::new)? else {
                return Ok(false);
            };
            if candidate == self.overrides {
                return Ok(false);
            }
            if let Some(problem) = &self.overrides_problem {
                return Err(problem.clone());
            }
            let source =
                merge_config_with_includes(&self.paths.config_dir, &self.paths.system_dirs);
            if let Some((origin, message)) = source.first_error.clone() {
                return Err(ConfigProblem { origin, message });
            }
            let diagnostics = override_diagnostics(&source, &candidate);
            if let Some(problem) = first_problem(&diagnostics, Some(RecoveryScope::Document)) {
                return Err(problem);
            }
            let introduced = diagnostics.introduced_diagnostics_compared_to(
                &override_diagnostics(&source, &self.overrides),
                min_severity,
            );
            if !introduced.entries.is_empty() {
                if min_severity == Severity::Error {
                    if let Some(problem) = first_problem(&introduced, None) {
                        return Err(problem);
                    }
                } else {
                    let messages: Vec<_> = introduced
                        .entries
                        .iter()
                        .map(|entry| entry.describe())
                        .collect();
                    return Err(ConfigProblem::new(messages.join("; ")));
                }
            }
            self.write_overrides(candidate)?;
            match effects {
                MutationEffects::Reload => self.reload_with_callbacks(false),
                MutationEffects::WallpaperOnly | MutationEffects::FavoritesOnly => {
                    let (merged, _, _) = build_layers(&source, &self.overrides)?;
                    self.wallpaper = WallpaperState::from_table(&merged);
                    if matches!(effects, MutationEffects::WallpaperOnly) {
                        self.notify_wallpaper_changed();
                    }
                }
                MutationEffects::WallpaperSelection => {
                    self.load_all(true);
                    self.notify_reload();
                    self.notify_wallpaper_changed();
                }
            }
            Ok(true)
        })();
        if let Err(problem) = &result {
            self.last_mutation_error = problem.short(&self.paths.config_dir);
        }
        result
    }

    fn write_overrides(&mut self, overrides: Table) -> Result<(), ConfigProblem> {
        if self.readonly {
            return Err(ConfigProblem::new("read-only config service"));
        }
        if self.paths.settings_path.as_os_str().is_empty() {
            return Err(ConfigProblem::new("settings path unavailable"));
        }
        let text = encode(&overrides)?;
        write_text_file_atomic(
            &self.paths.settings_path,
            &text,
            Some(0o600),
            AtomicWriteFallback::None,
        )
        .map_err(|error| file_problem(&self.paths.settings_path, error.to_string()))?;
        self.last_written_overrides = Some(text);
        self.overrides = overrides;
        Ok(())
    }

    pub fn build_effective_config(
        &self,
        mode: CredentialExportMode,
        backend: &dyn CredentialBackend,
    ) -> Result<String, ConfigProblem> {
        if mode == CredentialExportMode::Keep {
            return encode(&self.effective);
        }
        let mut table = self.effective.as_ref().clone();
        apply_credential_export_mode(&mut table, mode, backend);
        encode(&table)
    }

    pub fn build_merged_user_config(
        &self,
        mode: CredentialExportMode,
        backend: &dyn CredentialBackend,
    ) -> Result<String, ConfigProblem> {
        build_config_from_sources(&self.paths, false, mode, backend)
    }

    pub fn build_support_report(&self, info: SupportInfo) -> Result<String, ConfigProblem> {
        let mut merged = Table::new();
        let canonical_user = self.paths.config_dir.canonicalize().ok();
        let mut files = Vec::new();
        for directory in self.paths.system_dirs.iter().rev() {
            let canonical_system = directory.canonicalize().ok();
            if canonical_user.is_some() && canonical_system == canonical_user {
                continue;
            }
            files.extend(
                sorted_toml_files(directory)
                    .into_iter()
                    .map(|file| ("system", directory, file)),
            );
        }
        files.extend(
            sorted_toml_files(&self.paths.config_dir)
                .into_iter()
                .map(|file| ("declarative", &self.paths.config_dir, file)),
        );
        let sources: Vec<Value> = files
            .into_iter()
            .enumerate()
            .map(|(index, (kind, directory, file))| {
                let relative_path = file
                    .strip_prefix(directory)
                    .map_or(file.as_path(), |path| path);
                let mut source = Table::from_iter([
                    ("kind".into(), Value::from(kind)),
                    ("load_order".into(), Value::from(index as i64)),
                    ("relative_path".into(), path_value(relative_path)),
                    ("path".into(), path_value(&file)),
                ]);
                report_content(&file, &mut source, &mut merged);
                Value::Table(source)
            })
            .collect();
        let settings_exists = self.paths.settings_path.exists();
        let mut settings = Table::from_iter([
            ("kind".into(), Value::from("state")),
            ("relative_path".into(), Value::from("settings.toml")),
            ("path".into(), path_value(&self.paths.settings_path)),
            ("exists".into(), Value::from(settings_exists)),
            ("content".into(), Value::from("")),
        ]);
        if settings_exists {
            report_content(&self.paths.settings_path, &mut settings, &mut merged);
        }
        encode(&Table::from_iter([
            (
                "report".into(),
                Value::Table(Table::from_iter([
                    ("format_version".into(), Value::Integer(1)),
                    ("generated_by".into(), Value::from("kaze-shell")),
                    (
                        "generated_at_utc".into(),
                        Value::from(info.generated_at_utc),
                    ),
                    ("kaze_version".into(), Value::from(info.version)),
                    ("git_revision".into(), Value::from(info.revision)),
                ])),
            ),
            (
                "system".into(),
                Value::Table(Table::from_iter([
                    ("distro".into(), Value::Table(info.distro)),
                    ("compositor".into(), Value::Table(info.compositor)),
                ])),
            ),
            (
                "paths".into(),
                Value::Table(Table::from_iter([
                    ("config_dir".into(), path_value(&self.paths.config_dir)),
                    (
                        "system_config_dirs".into(),
                        Value::Array(
                            self.paths
                                .system_dirs
                                .iter()
                                .map(|p| path_value(p))
                                .collect(),
                        ),
                    ),
                    (
                        "settings_path".into(),
                        path_value(&self.paths.settings_path),
                    ),
                    ("state_path".into(), path_value(&self.paths.state_path)),
                ])),
            ),
            ("config_sources".into(), Value::Array(sources)),
            ("state_settings".into(), Value::Table(settings)),
            (
                "merged_config".into(),
                Value::Table(Table::from_iter([(
                    "content".into(),
                    Value::from(encode(&merged)?),
                )])),
            ),
        ]))
    }

    pub fn handle_ipc(&mut self, command: &str, args: &str) -> Option<String> {
        match command {
            "config-reload" => {
                self.force_reload();
                if let Some(problem) = &self.problem {
                    Some(format!("error: {}\n", problem.message))
                } else {
                    Some("ok\n".to_owned())
                }
            }
            "config-get" => {
                let Some(path) = single_shell_word(args) else {
                    return Some("error: expected exactly one argument: <path>\n".to_owned());
                };
                Some(match value_at_path(&self.effective, &path) {
                    Some(value) => format!("{value}\n"),
                    None => format!("error: path not found: {path}\n"),
                })
            }
            "config-set" => Some(self.ipc_set(args)),
            _ => None,
        }
    }

    fn ipc_set(&mut self, args: &str) -> String {
        let Some((path, value)) = split_config_set_args(args) else {
            return "error: expected arguments: <path> <value>\n".to_owned();
        };
        let text = format!("{path}={value}");
        let delta = match text.parse::<toml_edit::DocumentMut>() {
            Ok(delta) => delta,
            Err(error) => return format!("error: invalid TOML value: {text}: {error}\n"),
        };
        if !single_assignment(delta.as_table()) {
            return format!("error: invalid TOML value: {text}\n");
        }
        let delta = match text.parse::<Table>() {
            Ok(delta) => delta,
            Err(error) => return format!("error: invalid TOML value: {text}: {error}\n"),
        };
        let mut candidate = self.overrides.clone();
        deep_merge(&mut candidate, delta);
        match self.commit_override_candidate_with(
            Ok(Some(candidate)),
            Severity::Warning,
            MutationEffects::Reload,
        ) {
            Ok(_) => "ok\n".to_owned(),
            Err(error) => format!("error: {error}\n"),
        }
    }
}

fn override_diagnostics(source: &MergeResult, overrides: &Table) -> Diagnostics {
    match build_layers(source, overrides) {
        Ok((merged, _, issues)) => {
            let mut diagnostics = validate_merged_config(&merged, &source.origins);
            for issue in issues {
                diagnostics.warn_with_code(issue.path, issue.message, "config.legacy");
            }
            source.origins.annotate(&mut diagnostics);
            diagnostics
        }
        Err(problem) => {
            let mut diagnostics = Diagnostics::default();
            diagnostics.fatal_at(
                problem.origin,
                "config_version",
                problem.message,
                "config.migration",
            );
            diagnostics
        }
    }
}

pub fn build_config_from_sources(
    paths: &ConfigPaths,
    effective: bool,
    mode: CredentialExportMode,
    backend: &dyn CredentialBackend,
) -> Result<String, ConfigProblem> {
    let mut table = load_config_table_from_sources(paths, effective)?;
    apply_credential_export_mode(&mut table, mode, backend);
    encode(&table)
}

pub fn load_config_table_from_sources(
    paths: &ConfigPaths,
    effective: bool,
) -> Result<Table, ConfigProblem> {
    let system_dirs = if effective {
        paths.system_dirs.as_slice()
    } else {
        &[]
    };
    let mut source = merge_config_with_includes(&paths.config_dir, system_dirs);
    if let Some((origin, message)) = source.first_error.take() {
        return Err(ConfigProblem { origin, message });
    }
    let (overrides, source_text) = read_optional_table(&paths.settings_path)?;
    if let Some(text) = source_text {
        let _ = source.origins.record(&paths.settings_path, &text);
    }
    let (mut table, _, _) = build_layers(&source, &overrides)?;
    if effective {
        table = serialize(&parse_config(table)?)
            .map_err(|error| ConfigProblem::new(error.to_string()))?;
    }
    Ok(table)
}

fn build_layers(
    source: &MergeResult,
    overrides: &Table,
) -> Result<(Table, Option<Table>, LegacyConfigIssues), ConfigProblem> {
    let mut merged = source.merged.clone();
    let mut effective_overrides = overrides.clone();
    let mut diagnostics = Diagnostics::default();
    let migrated = if effective_overrides.is_empty() {
        None
    } else {
        if merged
            .get("dock")
            .and_then(Value::as_table)
            .and_then(|dock| dock.get("enabled"))
            == Some(&Value::Boolean(true))
        {
            if let Some(dock) = effective_overrides
                .get_mut("dock")
                .and_then(Value::as_table_mut)
            {
                if dock.get("monitors").is_some_and(Value::is_array)
                    && !dock.contains_key("enabled")
                {
                    dock.insert("enabled".to_owned(), Value::Boolean(true));
                }
            }
        }
        stored_config_version(&effective_overrides, &mut diagnostics).and_then(|stored| {
            let applied = apply_pending_config_migrations(
                &mut effective_overrides,
                &merged,
                stored,
                &mut diagnostics,
            );
            effective_overrides.insert(
                CONFIG_VERSION_KEY.to_owned(),
                Value::Integer(i64::from(applied)),
            );
            (applied != stored).then(|| effective_overrides.clone())
        })
    };
    source.origins.annotate(&mut diagnostics);
    if let Some(problem) = first_problem(&diagnostics, None) {
        return Err(problem);
    }
    deep_merge(&mut merged, effective_overrides.clone());
    propagate_radius_override(&mut merged, &effective_overrides);
    merged.remove(CONFIG_VERSION_KEY);
    let mut issues = LegacyConfigIssues::default();
    normalize_legacy_config(&mut merged, &mut issues, Some(&effective_overrides));
    Ok((merged, migrated, issues))
}

fn propagate_radius_override(merged: &mut Table, overrides: &Table) {
    const CORNERS: [&str; 4] = [
        "radius_top_left",
        "radius_top_right",
        "radius_bottom_left",
        "radius_bottom_right",
    ];
    let sync_table = |target: &mut Table, ovr: &Table| {
        let Some(radius) = ovr.get("radius") else {
            return;
        };
        for corner in CORNERS {
            if !ovr.contains_key(corner) {
                target.insert(corner.to_owned(), radius.clone());
            }
        }
    };
    if let (Some(Value::Table(merged_dock)), Some(Value::Table(ovr_dock))) =
        (merged.get_mut("dock"), overrides.get("dock"))
    {
        sync_table(merged_dock, ovr_dock);
    }
    if let (Some(Value::Table(merged_bar)), Some(Value::Table(ovr_bar))) =
        (merged.get_mut("bar"), overrides.get("bar"))
    {
        for (name, ovr_val) in ovr_bar {
            if let (Some(Value::Table(target_bar)), Some(ovr_tbl)) =
                (merged_bar.get_mut(name), ovr_val.as_table())
            {
                sync_table(target_bar, ovr_tbl);
            }
        }
    }
}

fn parse_config(merged: Table) -> Result<Config, ConfigProblem> {
    let enabled_plugins: HashSet<String> = merged
        .get("plugins")
        .and_then(Value::as_table)
        .and_then(|plugins| plugins.get("enabled"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_ascii_lowercase)
        .collect();
    let mut config =
        Config::from_table(merged).map_err(|error| ConfigProblem::new(error.to_string()))?;
    let launcher = &mut config.shell.launcher;
    if launcher.provider_prefix.is_empty() {
        launcher.provider_prefix.push('/');
    }
    launcher.providers.retain(|provider| {
        let name = provider.name.as_str();
        if [
            "calculator",
            "emoji",
            "panels",
            "session",
            "wallpaper",
            "windows",
        ]
        .contains(&name)
        {
            return true;
        }
        name.split_once(':').is_some_and(|(plugin, entry)| {
            plugin
                .split_once('/')
                .is_some_and(|(author, name)| valid_id(author) && valid_id(name))
                && valid_id(entry)
                && enabled_plugins.contains(plugin)
        })
    });
    Ok(config)
}

fn valid_id(value: &str) -> bool {
    value
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-.".contains(&byte))
}

fn restore_invalid_components(candidate: &mut Config, active: &Config, diagnostics: &Diagnostics) {
    for entry in &diagnostics.entries {
        if entry.severity != Severity::Error || entry.recovery_scope != RecoveryScope::Component {
            continue;
        }
        if let Some(id) = entry.owner_path.strip_prefix("widget.") {
            if let Some(previous) = active.widgets.get(id) {
                candidate.widgets.insert(id.to_owned(), previous.clone());
            } else {
                candidate.widgets.remove(id);
            }
        }
        for (prefix, target, previous) in [
            (
                "desktop_widgets.widget.",
                &mut candidate.desktop_widgets.widgets,
                &active.desktop_widgets.widgets,
            ),
            (
                "lockscreen_widgets.widget.",
                &mut candidate.lockscreen_widgets.widgets,
                &active.lockscreen_widgets.widgets,
            ),
        ] {
            if let Some(id) = entry.owner_path.strip_prefix(prefix) {
                let index = target.iter().position(|widget| widget.id == id);
                match (index, previous.iter().find(|widget| widget.id == id)) {
                    (Some(index), Some(widget)) => target[index] = widget.clone(),
                    (None, Some(widget)) => target.push(widget.clone()),
                    (Some(index), None) => {
                        target.remove(index);
                    }
                    (None, None) => {}
                }
                break;
            }
        }
    }
}

fn omit_invalid_components(table: &mut Table, diagnostics: &Diagnostics) {
    for entry in &diagnostics.entries {
        if entry.severity != Severity::Error || entry.recovery_scope != RecoveryScope::Component {
            continue;
        }
        if let Some(id) = entry.owner_path.strip_prefix("widget.") {
            if let Some(widgets) = table.get_mut("widget").and_then(Value::as_table_mut) {
                widgets.remove(id);
            }
        }
        for section in ["desktop_widgets", "lockscreen_widgets"] {
            let prefix = if section == "desktop_widgets" {
                "desktop_widgets.widget."
            } else {
                "lockscreen_widgets.widget."
            };
            if let Some(id) = entry.owner_path.strip_prefix(prefix) {
                if let Some(widgets) = table
                    .get_mut(section)
                    .and_then(Value::as_table_mut)
                    .and_then(|section| section.get_mut("widget"))
                    .and_then(Value::as_table_mut)
                {
                    widgets.remove(id);
                }
                break;
            }
        }
    }
}
fn first_problem(diagnostics: &Diagnostics, scope: Option<RecoveryScope>) -> Option<ConfigProblem> {
    let mut errors = diagnostics.entries.iter().filter(|entry| {
        entry.severity == Severity::Error
            && scope
                .as_ref()
                .is_none_or(|scope| *scope == entry.recovery_scope)
    });
    let first = errors.next()?;
    let mut message = format!("{}: {}", first.path, first.message);
    let more = errors.count();
    if more > 0 && scope.is_none() {
        message.push_str(&format!(" (and {more} more config errors)"));
    }
    Some(ConfigProblem {
        origin: first.origin.clone(),
        message,
    })
}

fn file_problem(path: &Path, message: String) -> ConfigProblem {
    ConfigProblem {
        origin: SourceOrigin {
            file: path.to_string_lossy().into_owned(),
            ..Default::default()
        },
        message,
    }
}

fn read_optional_text(path: &Path) -> Result<Option<String>, ConfigProblem> {
    if path.as_os_str().is_empty() {
        return Ok(None);
    }
    match crate::config_origins::read_config_source(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(file_problem(path, error.to_string())),
    }
}

fn read_optional_table(path: &Path) -> Result<(Table, Option<String>), ConfigProblem> {
    match read_optional_text(path)? {
        Some(text) => {
            let table = text
                .parse::<Table>()
                .map_err(|error| file_problem(path, error.to_string()))?;
            Ok((table, Some(text)))
        }
        None => Ok((Table::new(), None)),
    }
}

fn encode(table: &Table) -> Result<String, ConfigProblem> {
    toml::to_string_pretty(table).map_err(|error| ConfigProblem::new(error.to_string()))
}

fn path_value(path: &Path) -> Value {
    Value::from(path.to_string_lossy().into_owned())
}

fn sorted_toml_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension() == Some(OsStr::new("toml")) && path.is_file())
        .collect();
    files.sort();
    files
}

fn report_content(path: &Path, report: &mut Table, merged: &mut Table) {
    match crate::config_origins::read_config_source(path) {
        Ok(text) => {
            match text.parse::<Table>() {
                Ok(table) => deep_merge(merged, table),
                Err(error) => {
                    report.insert("parse_error".into(), Value::from(error.to_string()));
                }
            }
            report.insert("content".into(), Value::String(text));
        }
        Err(error) => {
            report.insert("content".into(), Value::from(""));
            report.insert("read_error".into(), Value::from(error.to_string()));
        }
    }
}

fn parent_dir(path: &Path) -> Option<&Path> {
    path.parent().map(|parent| {
        if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        }
    })
}

fn epoch_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

fn split_config_set_args(args: &str) -> Option<(&str, &str)> {
    let input = args.trim_start();
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in input.char_indices() {
        if escaped {
            escaped = false;
        } else if let Some(open) = quote {
            if ch == open {
                quote = None;
            } else if open == '"' && ch == '\\' {
                escaped = true;
            }
        } else if matches!(ch, '"' | '\'') {
            quote = Some(ch);
        } else if ch.is_ascii_whitespace() {
            let value = input[index..].trim();
            return (!value.is_empty()).then_some((&input[..index], value));
        }
    }
    None
}

fn single_shell_word(args: &str) -> Option<String> {
    let mut token = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut done = false;
    let mut started = false;
    for ch in args.trim().chars() {
        if done && !ch.is_ascii_whitespace() {
            return None;
        }
        if escaped {
            token.push(ch);
            escaped = false;
        } else if ch == '\\' && quote != Some('\'') {
            escaped = true;
        } else if let Some(open) = quote {
            if ch == open {
                quote = None;
            } else {
                token.push(ch);
            }
        } else if matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else if ch.is_ascii_whitespace() {
            done = true;
        } else {
            token.push(ch);
        }
        started = true;
    }
    (started && quote.is_none() && !escaped).then_some(token)
}

fn value_at_path<'a>(table: &'a Table, path: &str) -> Option<&'a Value> {
    let mut rest = path.trim();
    let mut value: Option<&Value> = None;
    while !rest.is_empty() {
        if let Some(array) = rest.strip_prefix('[') {
            let (index, tail) = array.split_once(']')?;
            value = value?.as_array()?.get(index.trim().parse::<usize>().ok()?);
            rest = tail;
        } else {
            let end = path_key_end(rest)?;
            let key = rest[..end].trim();
            let current = match value {
                Some(value) => value.as_table()?,
                None => table,
            };
            value = if key.starts_with(['\'', '"']) {
                let parsed = toml_edit::Key::parse(key).ok()?;
                current.get(parsed.first()?.get())
            } else {
                current.get(key)
            };
            rest = &rest[end..];
        }
        rest = rest.trim_start();
        if let Some(next) = rest.strip_prefix('.') {
            rest = next.trim_start();
            if rest.is_empty() || rest.starts_with('[') {
                return None;
            }
        } else if !rest.is_empty() && !rest.starts_with('[') {
            return None;
        }
        value?;
    }
    value
}

fn path_key_end(path: &str) -> Option<usize> {
    let quote = match path.as_bytes()[0] {
        b'"' => '"',
        b'\'' => '\'',
        _ => return Some(path.find(['.', '[']).unwrap_or(path.len())),
    };
    let mut escaped = false;
    for (index, ch) in path.char_indices().skip(1) {
        if escaped {
            escaped = false;
        } else if ch == quote {
            return Some(index + 1);
        } else if quote == '"' && ch == '\\' {
            escaped = true;
        }
    }
    None
}

fn single_assignment(table: &toml_edit::Table) -> bool {
    if table.len() != 1 {
        return false;
    }
    table.iter().next().is_some_and(|(_, item)| match item {
        toml_edit::Item::Value(_) => true,
        toml_edit::Item::Table(table) if table.is_dotted() => single_assignment(table),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_poll_source::ConfigPollSource;

    fn fixture(watch: bool) -> (tempfile::TempDir, ConfigService, PathBuf) {
        let temp = tempfile::tempdir().expect("temporary config tree");
        let paths = ConfigPaths::new(temp.path().join("config"), temp.path().join("state"));
        fs::create_dir(&paths.config_dir).expect("config directory");
        let source = paths.config_dir.join("20-user.toml");
        fs::write(&source, "[dock]\nenabled = true\n").expect("valid user config");
        let service =
            ConfigService::with_watch(paths, watch).expect("serializable config defaults");
        assert!(service.problem().is_none(), "{:?}", service.problem());
        (temp, service, source)
    }

    #[test]
    fn batch_clear_commits_once_and_failed_write_keeps_snapshot() {
        let (_temp, mut service, _) = fixture(false);
        let paths: &[&[&str]] = &[&["dock", "enabled"], &["shell", "launcher", "track_usage"]];
        service
            .mutate_overrides(
                &[
                    (paths[0], Value::Boolean(false)),
                    (paths[1], Value::Boolean(false)),
                ],
                &[],
            )
            .expect("set overrides");
        assert_eq!(service.overridden_paths().len(), 2);
        let before = service.config_table();
        let settings = service.paths.settings_path.clone();
        let saved = fs::read(&settings).expect("saved settings");
        let reloads = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = reloads.clone();
        service.add_reload_callback("batch", move |_| count.set(count.get() + 1));
        service.paths.settings_path = settings.join("unwritable");
        assert!(service.clear_overrides(paths).is_err());
        assert!(Arc::ptr_eq(&before, &service.config_table()));
        assert_eq!(service.overridden_paths().len(), 2);
        assert_eq!(fs::read(&settings).expect("unchanged settings"), saved);
        assert_eq!(reloads.get(), 0);
        service.paths.settings_path = settings;
        assert!(service.clear_overrides(paths).expect("batch reset"));
        assert_eq!(reloads.get(), 1);
        assert!(service.overridden_paths().is_empty());
        assert!(service.config().dock.enabled);
        assert!(service.config().shell.launcher.track_usage);
    }

    #[test]
    fn invalid_reload_keeps_previous_snapshot_and_can_recover() {
        let (_temp, mut service, source) = fixture(false);
        let before = service.config_table();
        assert!(service.config().dock.enabled);
        fs::write(&source, "[dock\nenabled = false\n").expect("malformed config");
        service.force_reload();
        assert!(service.problem().is_some());
        assert!(Arc::ptr_eq(&before, &service.config_table()));
        fs::write(source, "[dock]\nenabled = false\n").expect("repaired config");
        service.force_reload();
        assert!(!service.config().dock.enabled);
        assert!(service.problem().is_none());
        assert_eq!(
            value_at_path(&before, "dock.enabled"),
            Some(&Value::Boolean(true))
        );
    }

    #[test]
    fn ipc_set_is_persistent_and_rejects_new_diagnostics() {
        let (_temp, mut service, source) = fixture(false);
        let set = service.handle_ipc("config-set", "dock.enabled false");
        assert_eq!(set.as_deref(), Some("ok\n"));
        assert_eq!(
            service.handle_ipc("config-get", "dock.enabled").as_deref(),
            Some("false\n"),
        );
        let saved = fs::read_to_string(&service.paths().settings_path).expect("settings persisted");
        let reopened =
            ConfigService::with_watch(service.paths().clone(), false).expect("reload settings");
        assert!(!reopened.config().dock.enabled);
        let invalid = service.handle_ipc("config-set", "dock.enabled \"not a boolean\"");
        assert!(invalid.is_some_and(|reply| reply.starts_with("error:")));
        assert_eq!(
            fs::read_to_string(&service.paths().settings_path).expect("same settings"),
            saved
        );
        assert_eq!(
            fs::read_to_string(source).expect("original source"),
            "[dock]\nenabled = true\n"
        );
    }

    #[test]
    fn watch_dispatch_debounces_atomic_external_settings_edits() {
        let (_temp, mut service, _) = fixture(true);
        let settings = service.paths().settings_path.clone();
        write_text_file_atomic(
            &settings,
            "[dock]\nenabled = false\n",
            None,
            AtomicWriteFallback::None,
        )
        .expect("external save");
        let now = Instant::now();
        let mut fds = Vec::new();
        {
            let mut watcher = ConfigPollSource::new(&mut service);
            watcher.add_poll_fds(&mut fds);
            assert_eq!(fds.len(), 1);
            assert_eq!(unsafe { libc::poll(fds.as_mut_ptr(), 1, 1_000) }, 1);
            watcher.dispatch(&fds, 0, now).expect("read inotify events");
            assert_eq!(watcher.deadline(), Some(now + WATCH_RELOAD_DEBOUNCE));
        }
        assert!(service.config().dock.enabled);
        service.dispatch_deadline(now + WATCH_RELOAD_DEBOUNCE);
        assert!(!service.config().dock.enabled);
        assert!(service.next_deadline().is_none());
    }

    #[test]
    fn ipc_paths_preserve_quoted_keys_and_index_arrays() {
        let table: Table = "[plugin_settings.\"author/plugin\"]\n\"a.b\" = [1, 2]\n"
            .parse()
            .expect("plugin fixture");
        let path = single_shell_word("'plugin_settings.\"author/plugin\".\"a.b\"[1]'")
            .expect("quoted shell token");
        assert_eq!(value_at_path(&table, &path), Some(&Value::Integer(2)));
        assert_eq!(
            value_at_path(&table, "plugin_settings.'author/plugin'.'a.b'[2]"),
            None
        );
        assert_eq!(
            split_config_set_args("plugin_settings.'has space'.value [1, 2]"),
            Some(("plugin_settings.'has space'.value", "[1, 2]")),
        );
        assert!(split_config_set_args("plugin_settings.'open value").is_none());
    }

    #[test]
    fn value_error_reload_preserves_active_config_and_recovers() {
        let (_temp, mut service, source) = fixture(false);
        let before = service.config_table();
        assert!(service.config().dock.enabled);
        fs::write(
            &source,
            "[dock]\nenabled = false\n[location]\ncustom_schedule = true\nsunrise = \"bad\"\n",
        )
        .expect("value error config");
        service.force_reload();
        assert!(service.problem().is_some());
        assert!(Arc::ptr_eq(&before, &service.config_table()));
        assert!(service.config().dock.enabled);
        fs::write(&source, "[dock]\nenabled = false\n").expect("repaired config");
        service.force_reload();
        assert!(service.problem().is_none());
        assert!(!service.config().dock.enabled);
    }

    #[test]
    fn force_reload_recovers_after_external_settings_repair() {
        let (_temp, mut service, _) = fixture(false);
        let settings = service.paths().settings_path.clone();
        fs::write(&settings, "[dock\nenabled = false\n").expect("malformed settings");
        let failed = service.handle_ipc("config-reload", "");
        assert!(failed.is_some_and(|reply| reply.starts_with("error: ")));
        assert!(service.problem().is_some());
        assert!(service.config().dock.enabled);
        fs::write(&settings, "[dock]\nenabled = false\n").expect("repaired settings");
        assert_eq!(
            service.handle_ipc("config-reload", "").as_deref(),
            Some("ok\n")
        );
        assert!(service.problem().is_none());
        assert!(!service.config().dock.enabled);
    }

    #[test]
    fn force_reload_clears_pending_reload_deadline() {
        let (_temp, mut service, source) = fixture(true);
        let now = Instant::now();
        fs::write(&source, "[dock]\nenabled = false\n").expect("update config");
        service.check_reload(now).expect("check_reload");
        assert!(service.next_deadline().is_some());
        service.force_reload();
        assert!(service.reload_deadline.is_none());
        assert!(!service.pending_overrides_reload);
        assert!(!service.config().dock.enabled);
    }

    #[test]
    fn overrides_are_saved_private_and_fifo_settings_do_not_block() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::PermissionsExt;

        let (_temp, mut service, _) = fixture(false);
        assert_eq!(
            service
                .handle_ipc("config-set", "dock.enabled false")
                .as_deref(),
            Some("ok\n")
        );
        let settings = service.paths().settings_path.clone();
        assert_eq!(
            fs::symlink_metadata(&settings)
                .expect("settings meta")
                .permissions()
                .mode()
                & 0o777,
            0o600
        );

        fs::remove_file(&settings).expect("remove settings");
        let c_settings = CString::new(settings.as_os_str().as_bytes()).expect("cstr");
        assert_eq!(unsafe { libc::mkfifo(c_settings.as_ptr(), 0o600) }, 0);
        let reply = service.handle_ipc("config-reload", "");
        assert!(reply.is_some_and(|text| text.starts_with("error: ")));
        assert!(!service.config().dock.enabled);
    }
}
