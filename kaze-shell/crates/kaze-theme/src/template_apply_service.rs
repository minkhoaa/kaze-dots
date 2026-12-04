use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use kaze_core::core::{deferred_call::DeferredCall, log::Logger};
use kaze_core::util::file_utils::{config_dir, state_dir};
use toml::{Table, Value};

use crate::gtk_extensions::{
    ensure_gtk_extension_index, gtk_config_dir, prepare_gtk_extensions, sync_gtk_extensions,
    GtkToolkit, GtkToolkits,
};
use crate::hook_runner::{FailureCallback, HookRunner};
use crate::palette::GeneratedPalette;

pub type DeferredTask = Box<dyn FnOnce() + Send>;
pub type Dispatch = Arc<dyn Fn(DeferredTask) + Send + Sync>;

fn community_templates_cache_dir() -> PathBuf {
    let dir = state_dir();
    if dir.as_os_str().is_empty() {
        PathBuf::from("/tmp/kaze-shell/community-templates")
    } else {
        dir.join("community-templates")
    }
}

fn is_safe_community_template_id(id: &str) -> bool {
    !matches!(id, "" | "." | "..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

const LOG: Logger<'static> = Logger::new("theme_templates");
const STATE_OWNER: &str = "theme_templates";
const QUIET_WINDOW: Duration = Duration::from_millis(100);
const MAX_DEFERRAL: Duration = Duration::from_millis(500);
pub const DEFAULT_HOOK_SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
pub const IPC_COMMAND: &str = "templates-apply";

pub type AfterApplyCallback = Arc<dyn Fn(&str, bool) + Send + Sync>;
pub type WarningCallback = Arc<dyn Fn(&str) + Send + Sync>;
pub type IpcHandler = Box<dyn Fn(&str) -> &'static str + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplatesConfig {
    pub enable_builtin_templates: bool,
    pub builtin_ids: Vec<String>,
    pub enable_community_templates: bool,
    pub community_ids: Vec<String>,
    pub custom_colors: Vec<TemplateColorConfig>,
    pub user_templates: Vec<UserTemplateConfig>,
}

impl Default for TemplatesConfig {
    fn default() -> Self {
        Self {
            enable_builtin_templates: true,
            enable_community_templates: true,
            builtin_ids: Vec::new(),
            community_ids: Vec::new(),
            custom_colors: Vec::new(),
            user_templates: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateColorConfig {
    pub name: String,
    pub color: String,
    pub color_dark: String,
    pub color_light: String,
    pub blend: bool,
}

impl Default for TemplateColorConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            color: String::new(),
            color_dark: String::new(),
            color_light: String::new(),
            blend: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemplateInputPathModesConfig {
    pub dark: String,
    pub light: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemplateCompareColorConfig {
    pub name: String,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserTemplateConfig {
    pub id: String,
    pub enabled: bool,
    pub input_path: String,
    pub input_path_modes: Option<TemplateInputPathModesConfig>,
    pub output_paths: Vec<String>,
    pub output_path_dynamic: String,
    pub requires_path: String,
    pub compare_to: String,
    pub colors_to_compare: Vec<TemplateCompareColorConfig>,
    pub pre_hook: String,
    pub post_hook: String,
    pub post_action: String,
    pub index: i32,
    pub hook_async: bool,
}

impl Default for UserTemplateConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: true,
            input_path: String::new(),
            input_path_modes: None,
            output_paths: Vec::new(),
            output_path_dynamic: String::new(),
            requires_path: String::new(),
            compare_to: String::new(),
            colors_to_compare: Vec::new(),
            pre_hook: String::new(),
            post_hook: String::new(),
            post_action: String::new(),
            index: 0,
            hook_async: true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ApplyConfig {
    pub templates: TemplatesConfig,
    pub config_table: Arc<Table>,
    pub image_path: String,
    pub wallpaper_scheme: String,
}

pub trait TemplateApplyHost: Send + Sync + 'static {
    fn snapshot(&self) -> ApplyConfig;
    fn state_string(&self, owner: &str, key: &str) -> Option<String>;
    fn set_state_string(&self, owner: &str, key: &str, value: &str);
}

#[derive(Clone, Debug)]
pub struct TemplateApplyPaths {
    pub builtin_config: PathBuf,
    pub user_config: PathBuf,
    pub community_dir: PathBuf,
    pub gtk3_dir: PathBuf,
    pub gtk4_dir: PathBuf,
}

impl TemplateApplyPaths {
    pub fn new(builtin_config: PathBuf) -> Self {
        let user_dir = config_dir();
        Self {
            builtin_config,
            user_config: if user_dir.as_os_str().is_empty() {
                PathBuf::from("kaze-shell.toml")
            } else {
                user_dir.join("config.toml")
            },
            community_dir: community_templates_cache_dir(),
            gtk3_dir: gtk_config_dir(GtkToolkit::Gtk3),
            gtk4_dir: gtk_config_dir(GtkToolkit::Gtk4),
        }
    }
}

pub struct Application<'a> {
    pub palette: &'a GeneratedPalette,
    pub default_mode: &'a str,
    pub image_path: &'a str,
    pub scheme_type: &'a str,
    pub config_table: &'a Arc<Table>,
    pub enabled_templates: Option<&'a [String]>,
    pub cancel_requested: &'a (dyn Fn() -> bool + Send + Sync),
    pub hook_runner: &'a HookRunner,
    pub generation: u64,
    pub hook_cancel: &'a Arc<AtomicBool>,
    pub hook_warning: &'a FailureCallback,
}

pub trait TemplateApplyBackend: Send + Sync + 'static {
    fn process_table(&self, root: &Table, path: &Path, application: &Application<'_>) -> bool;
    fn run_undo(&self, command: &str, cancel: &Arc<AtomicBool>) -> Result<(), String>;
}

pub struct TemplateApplyService {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
    hooks: Option<Arc<HookRunner>>,
    hook_cancel: Arc<AtomicBool>,
    shutdown_grace: Duration,
}

struct Shared {
    host: Arc<dyn TemplateApplyHost>,
    paths: TemplateApplyPaths,
    state: Mutex<State>,
    ready: Condvar,
    generation: AtomicU64,
    dispatch: Dispatch,
}

#[derive(Default)]
struct State {
    pending: Option<Request>,
    last: Option<Arc<Inputs>>,
    builtin: AppliedIds,
    community: AppliedIds,
    next_generation: u64,
    in_flight: bool,
    held: bool,
    shutdown: bool,
    after_apply: Option<AfterApplyCallback>,
    warning: Option<WarningCallback>,
    warnings: BTreeSet<String>,
    palette_changed_owed: bool,
}

#[derive(Default)]
struct AppliedIds {
    applied: BTreeSet<String>,
    owed: BTreeSet<String>,
    loaded: bool,
}

#[derive(Clone, Copy)]
enum Source {
    Builtin,
    Community,
}

impl Source {
    fn key(self) -> &'static str {
        match self {
            Self::Builtin => "applied_builtin_ids",
            Self::Community => "applied_community_ids",
        }
    }

    fn state(self, state: &mut State) -> &mut AppliedIds {
        match self {
            Self::Builtin => &mut state.builtin,
            Self::Community => &mut state.community,
        }
    }
}

struct Inputs {
    palette: Arc<GeneratedPalette>,
    config: ApplyConfig,
    default_mode: String,
}

impl Inputs {
    fn scheme_type(&self) -> &str {
        let scheme = &self.config.wallpaper_scheme;
        scheme
            .strip_prefix("m3-")
            .map_or(scheme.as_str(), |stripped| stripped)
    }

    fn same_inputs(&self, other: &Self) -> bool {
        self.palette == other.palette
            && self.config.templates == other.config.templates
            && self.default_mode == other.default_mode
            && self.config.image_path == other.config.image_path
            && self.scheme_type() == other.scheme_type()
    }
}

struct Request {
    inputs: Arc<Inputs>,
    undo_builtin: Vec<String>,
    undo_community: Vec<String>,
    generation: u64,
}

impl TemplateApplyService {
    pub fn new(
        host: Arc<dyn TemplateApplyHost>,
        paths: TemplateApplyPaths,
        backend: Arc<dyn TemplateApplyBackend>,
    ) -> io::Result<Self> {
        Self::with_dispatch(
            host,
            paths,
            backend,
            Arc::new(DeferredCall::call_later),
            DEFAULT_HOOK_SHUTDOWN_GRACE,
        )
    }

    pub fn with_dispatch(
        host: Arc<dyn TemplateApplyHost>,
        paths: TemplateApplyPaths,
        backend: Arc<dyn TemplateApplyBackend>,
        dispatch: Dispatch,
        shutdown_grace: Duration,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            host,
            paths,
            state: Mutex::default(),
            ready: Condvar::new(),
            generation: AtomicU64::new(0),
            dispatch,
        });
        let hook_cancel = Arc::new(AtomicBool::new(false));
        let hooks = Arc::new(HookRunner::new(
            HookRunner::DEFAULT_MAX_CONCURRENT,
            Some(Arc::clone(&hook_cancel)),
        ));
        let worker = thread::Builder::new()
            .name("template-apply".into())
            .spawn({
                let shared = Arc::clone(&shared);
                let hooks = Arc::clone(&hooks);
                let hook_cancel = Arc::clone(&hook_cancel);
                move || shared.worker_loop(backend.as_ref(), &hooks, &hook_cancel)
            })?;
        Ok(Self {
            shared,
            worker: Some(worker),
            hooks: Some(hooks),
            hook_cancel,
            shutdown_grace,
        })
    }

    pub fn apply(
        &self,
        palette: &GeneratedPalette,
        default_mode: &str,
        force: bool,
        palette_changed: bool,
    ) {
        self.shared.apply(
            Arc::new(palette.clone()),
            default_mode,
            force,
            palette_changed,
        );
    }

    pub fn reapply_last(&self) -> bool {
        self.shared.reapply_last()
    }

    pub fn set_after_apply_callback(&self, callback: AfterApplyCallback) {
        self.shared
            .state
            .lock()
            .expect("template state")
            .after_apply = Some(callback);
    }

    pub fn set_warning_callback(&self, callback: WarningCallback) {
        self.shared.state.lock().expect("template state").warning = Some(callback);
    }

    pub fn set_held(&self, held: bool) {
        let mut state = self.shared.state.lock().expect("template state");
        if state.held != held {
            state.held = held;
            if !held {
                self.shared.ready.notify_one();
            }
        }
    }

    pub fn register_ipc(&self, bind: impl FnOnce(&'static str, IpcHandler)) {
        let shared = Arc::downgrade(&self.shared);
        bind(
            IPC_COMMAND,
            Box::new(move |args| {
                if !args.trim().is_empty() {
                    return "error: usage: templates-apply\n";
                }
                if !shared.upgrade().is_some_and(|shared| shared.reapply_last()) {
                    return "error: theme palette has not been resolved yet\n";
                }
                "ok\n"
            }),
        );
    }
}

impl Drop for TemplateApplyService {
    fn drop(&mut self) {
        {
            let mut state = self.shared.state.lock().expect("template state");
            state.shutdown = true;
            state.pending = None;
            self.shared.generation.store(0, Ordering::Release);
        }
        self.shared.ready.notify_one();
        if let Some(hooks) = self.hooks.as_ref() {
            hooks.request_shutdown();
        }
        let grace = Arc::new((Mutex::new(false), Condvar::new()));
        let deadline = thread::Builder::new()
            .name("template-hook-shutdown".into())
            .spawn({
                let grace = Arc::clone(&grace);
                let cancel = Arc::clone(&self.hook_cancel);
                let duration = self.shutdown_grace;
                move || {
                    let done = grace.0.lock().expect("hook shutdown state");
                    let (done, _) = grace
                        .1
                        .wait_timeout_while(done, duration, |done| !*done)
                        .expect("hook shutdown state");
                    if !*done {
                        LOG.warn(format_args!(
                            "a template hook is still running after {}s; terminating it",
                            duration.as_secs_f64()
                        ));
                        cancel.store(true, Ordering::Release);
                    }
                }
            });
        if deadline.is_err() {
            self.hook_cancel.store(true, Ordering::Release);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        drop(self.hooks.take());
        *grace.0.lock().expect("hook shutdown state") = true;
        grace.1.notify_one();
        if let Ok(deadline) = deadline {
            let _ = deadline.join();
        }
    }
}

impl Shared {
    fn apply(
        &self,
        palette: Arc<GeneratedPalette>,
        default_mode: &str,
        force: bool,
        palette_changed: bool,
    ) {
        let mut state = self.state.lock().expect("template state");
        if state.shutdown {
            return;
        }
        let inputs = Inputs {
            palette,
            config: self.host.snapshot(),
            default_mode: default_mode.to_owned(),
        };
        state.palette_changed_owed |= palette_changed;
        if !force
            && state
                .last
                .as_ref()
                .is_some_and(|last| inputs.same_inputs(last))
        {
            if state.palette_changed_owed && !state.in_flight && state.pending.is_none() {
                state.palette_changed_owed = false;
                let callback = state.after_apply.clone();
                drop(state);
                if let Some(callback) = callback {
                    (self.dispatch)(Box::new(move || callback(&inputs.default_mode, true)));
                }
            }
            return;
        }
        let templates = &inputs.config.templates;
        let undo_builtin = self.sync_ids(
            &mut state.builtin,
            Source::Builtin,
            templates.enable_builtin_templates,
            &templates.builtin_ids,
        );
        let undo_community = self.sync_ids(
            &mut state.community,
            Source::Community,
            templates.enable_community_templates,
            &templates.community_ids,
        );
        state.next_generation += 1;
        let generation = state.next_generation;
        self.generation.store(generation, Ordering::Release);
        let inputs = Arc::new(inputs);
        state.last = Some(Arc::clone(&inputs));
        state.pending = Some(Request {
            inputs,
            undo_builtin,
            undo_community,
            generation,
        });
        self.ready.notify_one();
    }

    fn reapply_last(&self) -> bool {
        let last = self.state.lock().expect("template state").last.clone();
        if let Some(last) = last {
            self.apply(Arc::clone(&last.palette), &last.default_mode, true, true);
            true
        } else {
            false
        }
    }

    fn sync_ids(
        &self,
        state: &mut AppliedIds,
        source: Source,
        enabled: bool,
        ids: &[String],
    ) -> Vec<String> {
        if !state.loaded {
            if let Some(ids) = self.host.state_string(STATE_OWNER, source.key()) {
                state
                    .applied
                    .extend(ids.split_ascii_whitespace().map(str::to_owned));
            }
            state.loaded = true;
        }
        let enabled = if enabled {
            ids.iter().cloned().collect()
        } else {
            BTreeSet::new()
        };
        state.owed = state.applied.difference(&enabled).cloned().collect();
        state.applied = enabled;
        state.applied.extend(state.owed.iter().cloned());
        self.persist(state, source);
        state.owed.iter().cloned().collect()
    }

    fn persist(&self, state: &AppliedIds, source: Source) {
        let ids = state
            .applied
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        self.host.set_state_string(STATE_OWNER, source.key(), &ids);
    }

    fn resolve(self: &Arc<Self>, builtin: Vec<String>, community: Vec<String>) {
        let mut changed = Vec::new();
        {
            let mut state = self.state.lock().expect("template state");
            for (source, ids) in [(Source::Builtin, builtin), (Source::Community, community)] {
                let applied = source.state(&mut state);
                let mut removed = false;
                for id in ids {
                    if applied.owed.remove(&id) {
                        applied.applied.remove(&id);
                        removed = true;
                    }
                }
                if removed {
                    changed.push(source);
                }
            }
        }
        if !changed.is_empty() {
            let shared = Arc::clone(self);
            (self.dispatch)(Box::new(move || {
                let mut state = shared.state.lock().expect("template state");
                for source in changed {
                    shared.persist(source.state(&mut state), source);
                }
            }));
        }
    }

    fn is_owed(&self, source: Source, id: &str) -> bool {
        let mut state = self.state.lock().expect("template state");
        source.state(&mut state).owed.contains(id)
    }

    fn is_current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::Acquire) == generation
    }

    fn next_request(&self) -> Option<Request> {
        let mut state = self.state.lock().expect("template state");
        state = self
            .ready
            .wait_while(state, |state| !state.shutdown && state.pending.is_none())
            .expect("template state");
        if state.shutdown {
            return None;
        }
        let start = Instant::now();
        let hard_deadline = start + MAX_DEFERRAL;
        let mut quiet_until = start + QUIET_WINDOW;
        let mut last_generation = state.next_generation;
        while !state.shutdown {
            let remaining = hard_deadline
                .min(quiet_until)
                .saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            (state, _) = self
                .ready
                .wait_timeout(state, remaining)
                .expect("template state");
            if last_generation != state.next_generation {
                last_generation = state.next_generation;
                quiet_until = Instant::now() + QUIET_WINDOW;
            }
        }
        state = self
            .ready
            .wait_while(state, |state| !state.shutdown && state.held)
            .expect("template state");
        if state.shutdown {
            return None;
        }
        state.in_flight = true;
        state.warnings.clear();
        state.pending.take()
    }

    fn worker_loop(
        self: &Arc<Self>,
        backend: &dyn TemplateApplyBackend,
        hooks: &HookRunner,
        hook_cancel: &Arc<AtomicBool>,
    ) {
        while let Some(request) = self.next_request() {
            hooks.invalidate_before(request.generation);
            hooks.wait_idle();
            self.process_request(&request, backend, hooks, hook_cancel);
            if self.is_current(request.generation) {
                hooks.wait_idle();
            }
            self.complete(request);
        }
    }

    fn complete(self: &Arc<Self>, request: Request) {
        let mut state = self.state.lock().expect("template state");
        state.in_flight = false;
        if !self.is_current(request.generation) {
            return;
        }
        let warning = state
            .warning
            .clone()
            .filter(|_| !state.warnings.is_empty())
            .map(|callback| (callback, std::mem::take(&mut state.warnings)));
        let applied = state
            .after_apply
            .clone()
            .map(|callback| (callback, std::mem::take(&mut state.palette_changed_owed)));
        drop(state);
        if let Some((callback, warnings)) = warning {
            let shared = Arc::downgrade(self);
            let generation = request.generation;
            (self.dispatch)(Box::new(move || {
                if shared
                    .upgrade()
                    .is_some_and(|shared| shared.is_current(generation))
                {
                    callback(&warnings.into_iter().collect::<Vec<_>>().join("\n\n"));
                }
            }));
        }
        if let Some((callback, palette_changed)) = applied {
            (self.dispatch)(Box::new(move || {
                callback(&request.inputs.default_mode, palette_changed)
            }));
        }
    }

    fn process_request(
        self: &Arc<Self>,
        request: &Request,
        backend: &dyn TemplateApplyBackend,
        hooks: &HookRunner,
        hook_cancel: &Arc<AtomicBool>,
    ) {
        let inputs = &request.inputs;
        let templates = &inputs.config.templates;
        let generation = request.generation;
        let cancellation = || !self.is_current(generation);
        let warning = Arc::downgrade(self);
        let hook_warning: FailureCallback = Arc::new(move |message| {
            if let Some(shared) = warning.upgrade() {
                let mut state = shared.state.lock().expect("template state");
                if shared.is_current(generation) {
                    state.warnings.insert(message);
                }
            }
        });
        let mut application = Application {
            palette: &inputs.palette,
            default_mode: &inputs.default_mode,
            image_path: &inputs.config.image_path,
            scheme_type: inputs.scheme_type(),
            config_table: &inputs.config.config_table,
            enabled_templates: None,
            cancel_requested: &cancellation,
            hook_runner: hooks,
            generation,
            hook_cancel,
            hook_warning: &hook_warning,
        };
        let builtin = self.undo_builtin(request, backend, &application);
        let community = self.undo_community(request, backend, &application);
        self.resolve(builtin, community);
        if cancellation() {
            return;
        }

        let toolkits = GtkToolkits {
            gtk3: templates.enable_builtin_templates
                && templates.builtin_ids.iter().any(|id| id == "gtk3"),
            gtk4: templates.enable_builtin_templates
                && templates.builtin_ids.iter().any(|id| id == "gtk4"),
        };
        let gtk3 = &self.paths.gtk3_dir;
        let gtk4 = &self.paths.gtk4_dir;
        if toolkits.gtk3 {
            ensure_gtk_extension_index(gtk3);
        }
        if toolkits.gtk4 {
            ensure_gtk_extension_index(gtk4);
        }
        if templates.enable_builtin_templates
            && !templates.builtin_ids.is_empty()
            && !cancellation()
        {
            let path = &self.paths.builtin_config;
            application.enabled_templates = Some(&templates.builtin_ids);
            if !load_table(path).is_ok_and(|root| backend.process_table(&root, path, &application))
            {
                LOG.warn(format_args!(
                    "failed to apply built-in templates from {}",
                    path.display()
                ));
            }
            application.enabled_templates = None;
        }

        let mut gtk3_files = Vec::new();
        let mut gtk4_files = Vec::new();
        if templates.enable_community_templates {
            for id in &templates.community_ids {
                if cancellation() {
                    return;
                }
                let Some(path) = self.community_config(id) else {
                    LOG.warn(format_args!("skipping unsafe community template id '{id}'"));
                    continue;
                };
                let Ok(mut root) = load_table(&path) else {
                    LOG.warn(format_args!(
                        "cannot read cached community template '{id}' from {}",
                        path.display()
                    ));
                    continue;
                };
                for file in prepare_gtk_extensions(&mut root, id, &toolkits, gtk3, gtk4) {
                    match file.toolkit {
                        GtkToolkit::Gtk3 => gtk3_files.push(file.file_name),
                        GtkToolkit::Gtk4 => gtk4_files.push(file.file_name),
                    }
                }
                if !backend.process_table(&root, &path, &application) {
                    LOG.warn(format_args!(
                        "failed to apply community template '{id}' from {}",
                        path.display()
                    ));
                }
            }
        }
        if cancellation() {
            return;
        }
        if toolkits.gtk3 {
            sync_gtk_extensions(gtk3, gtk3_files);
        }
        if toolkits.gtk4 {
            sync_gtk_extensions(gtk4, gtk4_files);
        }
        if !(cancellation()
            || templates.user_templates.is_empty() && templates.custom_colors.is_empty())
            && !backend.process_table(
                &build_user_template_root(templates),
                &self.paths.user_config,
                &application,
            )
        {
            LOG.warn(format_args!(
                "failed to apply user templates from main config"
            ));
        }
    }

    fn community_config(&self, id: &str) -> Option<PathBuf> {
        if !is_safe_community_template_id(id) {
            return None;
        }
        let dir = self.paths.community_dir.join(id);
        if fs::symlink_metadata(&dir).is_ok_and(|meta| !meta.is_dir()) {
            return None;
        }
        let path = dir.join("template.toml");
        if fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
            return None;
        }
        Some(path)
    }

    fn undo_builtin(
        &self,
        request: &Request,
        backend: &dyn TemplateApplyBackend,
        application: &Application<'_>,
    ) -> Vec<String> {
        if request.undo_builtin.is_empty() || (application.cancel_requested)() {
            return Vec::new();
        }
        let path = &self.paths.builtin_config;
        let root = match load_table(path) {
            Ok(root) => root,
            Err(error) => {
                LOG.warn(format_args!(
                    "failed to load {} for undo hooks: {error}",
                    path.display()
                ));
                return Vec::new();
            }
        };
        let Some(templates) = root.get("templates").and_then(Value::as_table) else {
            return Vec::new();
        };
        let mut resolved = Vec::new();
        for id in &request.undo_builtin {
            if (application.cancel_requested)() {
                break;
            }
            if !self.is_owed(Source::Builtin, id) {
                continue;
            }
            let Some(entry) = templates.get(id).and_then(Value::as_table) else {
                LOG.warn(format_args!("cannot undo unknown built-in template '{id}'"));
                resolved.push(id.clone());
                continue;
            };
            if entry
                .get("undo_hook")
                .and_then(Value::as_str)
                .is_none_or(|hook| {
                    run_undo(
                        backend,
                        application,
                        path,
                        hook,
                        &format!("built-in template '{id}'"),
                    )
                })
            {
                resolved.push(id.clone());
            }
        }
        resolved
    }

    fn undo_community(
        &self,
        request: &Request,
        backend: &dyn TemplateApplyBackend,
        application: &Application<'_>,
    ) -> Vec<String> {
        let mut resolved = Vec::new();
        for id in &request.undo_community {
            if (application.cancel_requested)() {
                break;
            }
            if !self.is_owed(Source::Community, id) {
                continue;
            }
            let Some(path) = self.community_config(id) else {
                resolved.push(id.clone());
                continue;
            };
            let root = match load_table(&path) {
                Ok(root) => root,
                Err(error) => {
                    LOG.warn(format_args!(
                        "cannot load community template '{id}' for undo hooks: {error}"
                    ));
                    resolved.push(id.clone());
                    continue;
                }
            };
            let mut done = true;
            if let Some(templates) = root.get("templates").and_then(Value::as_table) {
                for (name, entry) in templates {
                    if let Some(hook) = entry
                        .as_table()
                        .and_then(|table| table.get("undo_hook"))
                        .and_then(Value::as_str)
                    {
                        done &= run_undo(
                            backend,
                            application,
                            &path,
                            hook,
                            &format!("community template '{id}.{name}'"),
                        );
                    }
                }
            }
            if done {
                resolved.push(id.clone());
            }
        }
        resolved
    }
}

fn run_undo(
    backend: &dyn TemplateApplyBackend,
    app: &Application<'_>,
    path: &Path,
    hook: &str,
    label: &str,
) -> bool {
    use crate::template_engine::{render_palette, RenderOptions};
    let mut options = RenderOptions {
        default_mode: app.default_mode.to_owned(),
        image_path: app.image_path.to_owned(),
        scheme_type: app.scheme_type.to_owned(),
        config_table: Some((**app.config_table).clone()),
        ..RenderOptions::default()
    };
    options.set_config_path(path);
    let hook = render_palette(hook, app.palette, options);
    if hook.error_count != 0 || hook.text.is_empty() {
        LOG.warn(format_args!("failed to render undo hook for {label}"));
        return true;
    }
    if let Err(error) = backend.run_undo(&hook.text, app.hook_cancel) {
        LOG.warn(format_args!("undo hook for {label} failed: {error}"));
        return false;
    }
    true
}

fn load_table(path: &Path) -> io::Result<Table> {
    fs::read_to_string(path)?.parse().map_err(io::Error::other)
}

fn optional_strings(table: &mut Table, fields: &[(&str, &str)]) {
    for &(key, value) in fields {
        if !value.is_empty() {
            table.insert(key.into(), Value::String(value.to_owned()));
        }
    }
}

pub fn build_user_template_root(config: &TemplatesConfig) -> Table {
    let mut root = Table::new();
    if !config.custom_colors.is_empty() {
        let custom_colors = config
            .custom_colors
            .iter()
            .map(|color| {
                let mut table = Table::new();
                table.insert("color".into(), Value::String(color.color.clone()));
                table.insert("blend".into(), Value::Boolean(color.blend));
                optional_strings(
                    &mut table,
                    &[
                        ("color_dark", &color.color_dark),
                        ("color_light", &color.color_light),
                    ],
                );
                (color.name.clone(), Value::Table(table))
            })
            .collect();
        root.insert(
            "config".into(),
            Value::Table(Table::from_iter([(
                "custom_colors".into(),
                Value::Table(custom_colors),
            )])),
        );
    }
    let templates: Table = config
        .user_templates
        .iter()
        .filter(|entry| entry.enabled)
        .map(|entry| {
            let mut table = Table::new();
            if let Some(input) = &entry.input_path_modes {
                table.insert(
                    "input_path_modes".into(),
                    Value::Table(Table::from_iter([
                        ("dark".into(), Value::String(input.dark.clone())),
                        ("light".into(), Value::String(input.light.clone())),
                    ])),
                );
            } else {
                optional_strings(&mut table, &[("input_path", &entry.input_path)]);
            }
            match entry.output_paths.as_slice() {
                [] => (),
                [path] => {
                    table.insert("output_path".into(), Value::String(path.clone()));
                }
                paths => {
                    table.insert(
                        "output_path".into(),
                        Value::Array(paths.iter().cloned().map(Value::String).collect()),
                    );
                }
            }
            optional_strings(
                &mut table,
                &[
                    ("output_path_dynamic", &entry.output_path_dynamic),
                    ("requires_path", &entry.requires_path),
                    ("compare_to", &entry.compare_to),
                    ("pre_hook", &entry.pre_hook),
                    ("post_hook", &entry.post_hook),
                    ("post_action", &entry.post_action),
                ],
            );
            if !entry.colors_to_compare.is_empty() {
                table.insert(
                    "colors_to_compare".into(),
                    Value::Array(
                        entry
                            .colors_to_compare
                            .iter()
                            .map(|color| {
                                Value::Table(Table::from_iter([
                                    ("name".into(), Value::String(color.name.clone())),
                                    ("color".into(), Value::String(color.color.clone())),
                                ]))
                            })
                            .collect(),
                    ),
                );
            }
            if entry.index != 0 {
                table.insert("index".into(), Value::Integer(i64::from(entry.index)));
            }
            if !entry.hook_async {
                table.insert("hook_async".into(), Value::Boolean(false));
            }
            (entry.id.clone(), Value::Table(table))
        })
        .collect();
    if !templates.is_empty() {
        root.insert("templates".into(), Value::Table(templates));
    }
    root
}
