#![deny(clippy::unwrap_used)]

pub mod calc;
pub mod desktop;
pub mod frecency;

use calc::{evaluate_calculator, looks_like_math_expression};
use desktop::{scan_applications, AppCategory, DesktopApp};
use frecency::FrecencyStore;
use kaze_core::config::LauncherProvider;
use kaze_core::design::{
    AccentPart, AccentRole, BackgroundRole, BorderRole, ColorRole, ComponentId, ControlState,
    DesignTokens, ElevationLevel, ForegroundRole, IconSize, LogicalPx, MotionTokens, TypeRole,
    HAIRLINE, MARK_CONTRAST, TEXT_CONTRAST,
};
use kaze_core::text_input::matches_binding;
use kaze_core::{
    t, Anchor, AppState, DirtyFlags, EdgeInsets, I18nKey, IconKind, ImeEvent, IpcResult,
    KazeExtension, KeyEvent, KeyboardMode, Layer, PaintCmd, PointerButton, Rect, ShellAction,
    ShellContext, SurfaceSpec, SystemEvent, TextAlign, TextInputOutcome, TextInputState,
};
use kaze_core::{Color, CornerRadii, Spring};
use kaze_ui::primitives::{self as paint, Button, Content, Control, Input};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

const SURFACE_ID: &str = "launcher:main";
const NAMESPACE: &str = "kaze-launcher";

const KEY_ESCAPE: u32 = 0xff1b;
const KEY_HOME: u32 = 0xff50;
const KEY_UP: u32 = 0xff52;
const KEY_DOWN: u32 = 0xff54;
const KEY_PAGE_UP: u32 = 0xff55;
const KEY_PAGE_DOWN: u32 = 0xff56;
const KEY_END: u32 = 0xff57;
const KEY_TAB: u32 = 0xff09;

#[derive(Debug, Clone, PartialEq, Eq)]
enum LauncherMode {
    Closed,
    Apps,
    Dmenu { prompt: String, items: Vec<String> },
}

#[derive(Debug, Clone)]
enum ItemKind {
    App(usize),
    Dmenu(usize),
    Calc { copy_value: String, is_error: bool },
    Panel(&'static str),
    Wallpaper(PathBuf),
    Plugin { id: String, action: String },
}

#[derive(Debug, Clone)]
struct FilteredItem {
    kind: ItemKind,
    title: String,
    subtitle: String,
    icon: String,
    fallback_icon: Option<IconKind>,
    score: i32,
}

#[derive(Debug, Clone, Copy)]
struct PanelItem {
    id: &'static str,
    title: I18nKey,
    subtitle: &'static str,
}

const PANELS: &[PanelItem] = &[
    PanelItem {
        id: "cc",
        title: I18nKey::LauncherPanelControlCenter,
        subtitle: "Open quick toggles, sliders & notifications",
    },
    PanelItem {
        id: "clip",
        title: I18nKey::LauncherPanelClipboard,
        subtitle: "Browse pinned & encrypted clipboard entries",
    },
    PanelItem {
        id: "session",
        title: I18nKey::LauncherPanelSession,
        subtitle: "Lock, Suspend, Hibernate, Logout, Reboot, Shutdown",
    },
    PanelItem {
        id: "theme",
        title: I18nKey::LauncherPanelTheme,
        subtitle: "Switch active kaze-shell color mode & apply templates",
    },
    PanelItem {
        id: "layout",
        title: I18nKey::LauncherPanelLayout,
        subtitle: "Cycle Omarchy -> Island -> Swiss -> Ghost",
    },
    PanelItem {
        id: "offline",
        title: I18nKey::LauncherPanelOffline,
        subtitle: "Block all outbound network queries globally",
    },
    PanelItem {
        id: "settings",
        title: I18nKey::LauncherPanelSettings,
        subtitle: "Edit settings.toml without changing config.toml",
    },
];

///
/// Zero T0 overhead: `.desktop` scanning, wallpaper discovery, and Wayland surface creation
/// remain completely dormant until opened; closing drops the surface down to 0 KiB SHM.
pub struct LauncherExtension {
    mode: LauncherMode,
    apps: Vec<DesktopApp>,
    apps_loaded: bool,
    apps_dirty: bool,
    wallpapers: Vec<PathBuf>,
    wallpapers_loaded: bool,
    wall_dir: Option<PathBuf>,
    wall_mode_active: bool,
    wall_thumb_dir_requested: Option<PathBuf>,
    wall_thumbnails: HashMap<PathBuf, (u32, u32, Arc<[u8]>)>,
    frecency: FrecencyStore,
    frecency_path: Option<PathBuf>,
    category: AppCategory,
    grid_mode: bool,
    input: TextInputState,
    paste_keys: Option<Vec<KeyEvent>>,
    filtered: Vec<FilteredItem>,
    plugin_query: Option<(String, String)>,
    plugin_matches: Vec<kaze_core::plugin::PluginCard>,
    selected: usize,
    selection: [Spring; 2],
    hover: Option<String>,
    scroll_offset: usize,
    cached_spec: Option<SurfaceSpec>,
}

impl Default for LauncherExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl LauncherExtension {
    pub fn new() -> Self {
        let frecency_path = FrecencyStore::default_path();
        let frecency = frecency_path
            .as_deref()
            .map(FrecencyStore::load)
            .unwrap_or_default();
        Self {
            mode: LauncherMode::Closed,
            apps: Vec::new(),
            apps_loaded: false,
            apps_dirty: false,
            wallpapers: Vec::new(),
            wallpapers_loaded: false,
            wall_dir: None,
            wall_mode_active: false,
            wall_thumb_dir_requested: None,
            wall_thumbnails: HashMap::new(),
            frecency,
            frecency_path,
            category: AppCategory::All,
            grid_mode: false,
            input: TextInputState::new(false),
            paste_keys: None,
            filtered: Vec::new(),
            plugin_query: None,
            plugin_matches: Vec::new(),
            selected: 0,
            selection: [MotionTokens::DEFAULT.snappy.spring(0.0, false); 2],
            hover: None,
            scroll_offset: 0,
            cached_spec: None,
        }
    }

    pub fn is_open(&self) -> bool {
        !matches!(self.mode, LauncherMode::Closed)
    }

    pub fn is_grid_mode(&self) -> bool {
        self.grid_mode
    }

    pub fn active_category(&self) -> AppCategory {
        self.category
    }

    pub fn set_apps_for_test(&mut self, apps: Vec<DesktopApp>) {
        self.apps = apps;
        self.apps_loaded = true;
        self.apps_dirty = false;
    }

    pub fn set_wallpapers_for_test(&mut self, walls: Vec<PathBuf>) {
        self.wallpapers = walls;
        self.wallpapers_loaded = true;
    }

    fn ensure_apps_loaded(&mut self) {
        if !self.apps_loaded || self.apps_dirty {
            self.apps = scan_applications();
            self.apps_loaded = true;
            self.apps_dirty = false;
        }
    }

    fn ensure_wallpapers_loaded(&mut self, state: &AppState) {
        if self.wallpapers_loaded {
            return;
        }
        self.wallpapers_loaded = true;
        self.wallpapers.clear();
        self.wall_dir = None;
        let mut dirs = Vec::new();
        if let Some(ref cfg_dir) = state.config.wallpaper.directory {
            dirs.push(expand_tilde_path(&cfg_dir.to_string_lossy()));
        }
        dirs.push(expand_tilde_path("~/Pictures/Wallpapers"));
        dirs.push(expand_tilde_path("~/.local/share/wallpapers"));

        for dir in dirs {
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            let before = self.wallpapers.len();
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_file() {
                    let is_img = p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        matches!(
                            e.to_ascii_lowercase().as_str(),
                            "png" | "jpg" | "jpeg" | "webp"
                        )
                    });
                    if is_img && !self.wallpapers.contains(&p) {
                        self.wallpapers.push(p);
                    }
                }
            }
            if self.wallpapers.len() > before {
                if self.wall_dir.is_none() {
                    self.wall_dir = Some(dir);
                }
                if state.config.wallpaper.directory.is_some() {
                    break;
                }
            }
        }
        self.wallpapers.sort();
    }

    fn effective_query(&self) -> String {
        if self.input.preedit.is_empty() {
            self.input.text.clone()
        } else {
            let safe_cur = self.input.cursor.min(self.input.text.len());
            format!(
                "{}{}{}",
                &self.input.text[..safe_cur],
                self.input.preedit,
                &self.input.text[safe_cur..]
            )
        }
    }

    fn refresh_plugin_query(&mut self, ctx: &mut ShellContext) {
        let input = self.effective_query();
        let query = if self.mode == LauncherMode::Apps {
            let (prefix, query) = input
                .trim()
                .split_once(char::is_whitespace)
                .unwrap_or((input.trim(), ""));
            ctx.state.plugin_ui.iter().find_map(|(id, view)| {
                (view.prefix.as_deref() == Some(prefix)).then(|| {
                    (
                        id.clone(),
                        query.trim().chars().take(256).collect::<String>(),
                    )
                })
            })
        } else {
            None
        };
        if self.plugin_query == query {
            return;
        }
        self.plugin_matches.clear();
        self.plugin_query = query;
        if let Some((id, query)) = &self.plugin_query {
            ctx.push_action(ShellAction::PluginSearch {
                id: id.clone(),
                query: query.clone(),
            });
        }
    }

    fn maybe_request_wall_thumbnails(&mut self, ctx: &mut ShellContext) {
        if !self.wall_mode_active {
            return;
        }
        let dir = self
            .wall_dir
            .clone()
            .or_else(|| {
                ctx.state
                    .config
                    .wallpaper
                    .directory
                    .as_ref()
                    .map(|d| expand_tilde_path(&d.to_string_lossy()))
            })
            .or_else(|| {
                self.wallpapers
                    .first()
                    .and_then(|p| p.parent().map(PathBuf::from))
            });
        let Some(dir) = dir.filter(|d| d.is_dir()) else {
            return;
        };
        if self.wall_thumb_dir_requested.as_ref() != Some(&dir) {
            self.wall_thumb_dir_requested = Some(dir.clone());
            ctx.push_action(ShellAction::SettingsLoadThumbnails(dir));
        }
    }

    fn refilter(&mut self, state: &AppState) {
        let max_rows = state.config.launcher.max_rows;
        let q = self.effective_query();
        let trimmed = q.trim();
        self.filtered.clear();
        self.wall_mode_active = false;

        match &self.mode {
            LauncherMode::Closed => {}
            LauncherMode::Dmenu { items, .. } => {
                for (index, line) in items.iter().enumerate() {
                    if let Some(score) = fuzzy_score(&q, line) {
                        self.filtered.push(FilteredItem {
                            kind: ItemKind::Dmenu(index),
                            title: line.clone(),
                            subtitle: String::new(),
                            icon: String::new(),
                            fallback_icon: None,
                            score,
                        });
                    }
                }
                if !trimmed.is_empty() {
                    self.filtered.sort_by_key(|a| std::cmp::Reverse(a.score));
                }
            }
            LauncherMode::Apps => {
                let enabled = |provider| state.config.launcher.providers.contains(&provider);
                let (prefix, tail) = trimmed
                    .split_once(char::is_whitespace)
                    .unwrap_or((trimmed, ""));
                if let Some((id, _)) = &self.plugin_query {
                    self.filtered
                        .extend(self.plugin_matches.iter().map(|card| FilteredItem {
                            kind: ItemKind::Plugin {
                                id: id.clone(),
                                action: card.action.clone(),
                            },
                            title: card.text.clone(),
                            subtitle: card.tooltip.clone(),
                            icon: String::new(),
                            fallback_icon: Some(IconKind::Plus),
                            score: 0,
                        }));
                } else if prefix == "/pan" && enabled(LauncherProvider::Panels) {
                    let sub_q = tail.trim();
                    for p in PANELS {
                        let title = t(p.title);
                        if let Some(score) = fuzzy_score(sub_q, &format!("{title} {}", p.id)) {
                            let panel_icon = match p.id {
                                "cc" => IconKind::Sliders,
                                "clip" => IconKind::Clipboard,
                                "session" => IconKind::PowerOff,
                                "theme" => IconKind::ThemeMode,
                                "layout" => IconKind::Layout,
                                "offline" => IconKind::Shield,
                                "settings" => IconKind::Settings,
                                _ => IconKind::Windows,
                            };
                            self.filtered.push(FilteredItem {
                                kind: ItemKind::Panel(p.id),
                                title: title.to_string(),
                                subtitle: p.subtitle.to_string(),
                                icon: String::new(),
                                fallback_icon: Some(panel_icon),
                                score,
                            });
                        }
                    }
                    self.filtered.sort_by_key(|a| std::cmp::Reverse(a.score));
                } else if prefix == "/wall" && enabled(LauncherProvider::Wallpaper) {
                    self.wall_mode_active = true;
                    self.ensure_wallpapers_loaded(state);
                    let sub_q = tail.trim();
                    for wp in &self.wallpapers {
                        let name = wp
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("wallpaper");
                        if let Some(score) = fuzzy_score(sub_q, name) {
                            self.filtered.push(FilteredItem {
                                kind: ItemKind::Wallpaper(wp.clone()),
                                title: name.to_string(),
                                subtitle: wp.display().to_string(),
                                icon: String::new(),
                                fallback_icon: Some(IconKind::Photo),
                                score,
                            });
                        }
                    }
                    self.filtered.sort_by_key(|a| std::cmp::Reverse(a.score));
                } else {
                    if enabled(LauncherProvider::Calculator) && looks_like_math_expression(trimmed)
                    {
                        let calc = evaluate_calculator(trimmed, state.offline_mode);
                        self.filtered.push(FilteredItem {
                            kind: ItemKind::Calc {
                                copy_value: calc.copy_value,
                                is_error: calc.is_error,
                            },
                            title: calc.display,
                            subtitle: if calc.is_error {
                                "Calculator error".into()
                            } else {
                                "Calculator - Enter copies result".into()
                            },
                            icon: String::new(),
                            fallback_icon: Some(IconKind::Sliders),
                            score: 10_000,
                        });
                    }
                    if enabled(LauncherProvider::Apps)
                        && !trimmed.starts_with('=')
                        && prefix != "/calc"
                    {
                        for (index, app) in self.apps.iter().enumerate() {
                            if !self.category.matches_app(app) {
                                continue;
                            }
                            if let Some(score) = score_desktop_app(&q, app) {
                                let frec = self.frecency.score(&app.id);
                                self.filtered.push(FilteredItem {
                                    kind: ItemKind::App(index),
                                    title: app.name.clone(),
                                    subtitle: app.subtitle().to_string(),
                                    icon: app.icon.clone(),
                                    fallback_icon: Some(IconKind::Windows),
                                    score: score + frec,
                                });
                            }
                        }
                        self.filtered.sort_by_key(|a| std::cmp::Reverse(a.score));
                    }
                }
            }
        }

        if self.filtered.is_empty() {
            self.selected = 0;
            self.scroll_offset = 0;
        } else {
            self.selected = self.selected.min(self.filtered.len() - 1);
            self.clamp_scroll(max_rows);
        }
    }

    fn visible_capacity(&self, max_rows: usize) -> usize {
        let rows = max_rows.max(1);
        if self.wall_mode_active && matches!(self.mode, LauncherMode::Apps) {
            rows.min(WALLPAPER_ROWS) * GRID_COLUMNS
        } else if self.grid_mode && matches!(self.mode, LauncherMode::Apps) {
            rows * GRID_COLUMNS
        } else {
            rows
        }
    }

    fn clamp_scroll(&mut self, max_rows: usize) {
        let cap = self.visible_capacity(max_rows);
        if self.selected < self.scroll_offset {
            self.scroll_offset = self.selected;
        } else if self.selected >= self.scroll_offset + cap {
            self.scroll_offset = self.selected + 1 - cap;
        }
        let max_offset = self.filtered.len().saturating_sub(cap);
        self.scroll_offset = self.scroll_offset.min(max_offset);
    }

    fn move_selection(&mut self, delta: isize, max_rows: usize) {
        if self.filtered.is_empty() {
            return;
        }
        let len = self.filtered.len() as isize;
        let next = (self.selected as isize + delta).rem_euclid(len) as usize;
        self.selected = next;
        self.clamp_scroll(max_rows);
    }

    fn open_apps(&mut self, query: &str, ctx: &mut ShellContext) -> DirtyFlags {
        if matches!(self.mode, LauncherMode::Dmenu { .. }) {
            ctx.push_action(ShellAction::DmenuReply { selected: None });
        }
        self.ensure_apps_loaded();
        self.mode = LauncherMode::Apps;
        self.grid_mode = ctx.state.config.launcher.grid_mode;
        let query = query.trim();
        self.input.set_text(query);
        if query.starts_with('/') && !query.contains(char::is_whitespace) {
            self.input.paste_text(" ");
        }
        self.paste_keys = None;
        self.wallpapers_loaded = false;
        self.selected = 0;
        self.scroll_offset = 0;
        self.refresh_plugin_query(ctx);
        self.refilter(ctx.state);
        self.maybe_request_wall_thumbnails(ctx);
        self.rebuild(ctx.state);
        DirtyFlags::LAUNCHER | DirtyFlags::LAYOUT
    }

    fn open_dmenu(&mut self, prompt: String, payload: &str, ctx: &mut ShellContext) -> DirtyFlags {
        let items: Vec<String> = payload
            .lines()
            .map(|l| l.trim_end_matches('\r').to_string())
            .filter(|l| !l.is_empty())
            .collect();
        self.mode = LauncherMode::Dmenu { prompt, items };
        self.grid_mode = false;
        self.wall_mode_active = false;
        self.input.clear();
        self.paste_keys = None;
        self.refresh_plugin_query(ctx);
        self.selected = 0;
        self.scroll_offset = 0;
        self.refilter(ctx.state);
        self.rebuild(ctx.state);
        DirtyFlags::LAUNCHER | DirtyFlags::LAYOUT
    }

    fn clear_session_caches(&mut self) {
        self.input.clear();
        self.paste_keys = None;
        self.filtered.clear();
        self.selected = 0;
        self.scroll_offset = 0;
        self.cached_spec = None;
        self.hover = None;
        self.plugin_query = None;
        self.plugin_matches.clear();
        self.wall_mode_active = false;
        self.wall_thumb_dir_requested = None;
        self.wall_thumbnails = HashMap::new();
    }

    fn close_cancel(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        if !self.is_open() {
            return DirtyFlags::NONE;
        }
        let was_dmenu = matches!(self.mode, LauncherMode::Dmenu { .. });
        self.mode = LauncherMode::Closed;
        self.clear_session_caches();
        if was_dmenu {
            ctx.push_action(ShellAction::DmenuReply { selected: None });
        }
        DirtyFlags::LAUNCHER | DirtyFlags::LAYOUT
    }

    fn activate_selected(&mut self, ctx: &mut ShellContext) -> DirtyFlags {
        let Some(chosen) = self.filtered.get(self.selected).cloned() else {
            return DirtyFlags::NONE;
        };

        match chosen.kind {
            ItemKind::Dmenu(idx) => {
                let selected_line = match &self.mode {
                    LauncherMode::Dmenu { items, .. } => items.get(idx).cloned(),
                    _ => None,
                };
                self.mode = LauncherMode::Closed;
                self.clear_session_caches();
                ctx.push_action(ShellAction::DmenuReply {
                    selected: selected_line,
                });
                DirtyFlags::LAUNCHER | DirtyFlags::LAYOUT
            }
            ItemKind::App(idx) => {
                let (cmd, app_id) = match self.apps.get(idx) {
                    Some(app) => (app.build_command(), Some(app.id.clone())),
                    None => (None, None),
                };
                if let Some(id) = app_id {
                    self.frecency.record_launch(&id);
                    if let Some(ref p) = self.frecency_path {
                        self.frecency.save(p);
                    }
                }
                self.mode = LauncherMode::Closed;
                self.clear_session_caches();
                if let Some((program, args)) = cmd {
                    ctx.push_action(ShellAction::SpawnDetachedApp { program, args });
                }
                DirtyFlags::LAUNCHER | DirtyFlags::LAYOUT
            }
            ItemKind::Calc {
                copy_value,
                is_error,
            } => {
                if is_error || copy_value.is_empty() {
                    return DirtyFlags::NONE;
                }
                ctx.push_action(ShellAction::SetClipboardText(copy_value));
                self.close_cancel(ctx)
            }
            ItemKind::Plugin { id, action } => {
                ctx.push_action(ShellAction::PluginAction {
                    id,
                    action: if action.is_empty() {
                        "launcher_activate".into()
                    } else {
                        action
                    },
                    args: vec![chosen.title],
                });
                self.close_cancel(ctx)
            }
            ItemKind::Panel(id) => {
                let invoke = |cmd: &str| ShellAction::InvokeCommand {
                    cmd: cmd.into(),
                    args: Vec::new(),
                };
                let action = match id {
                    "cc" => invoke("cc-open"),
                    "clip" => invoke("clipboard-toggle"),
                    "session" => invoke("session-menu-toggle"),
                    "theme" => ShellAction::ThemeModeToggle,
                    "layout" => ShellAction::LayoutCycle,
                    "offline" => invoke("offline-mode-toggle"),
                    "settings" => ShellAction::SettingsOpen(String::new()),
                    _ => return DirtyFlags::NONE,
                };
                ctx.push_action(action);
                self.close_cancel(ctx)
            }
            ItemKind::Wallpaper(path) => {
                let outputs: Vec<(String, u32, u32)> = ctx
                    .state
                    .outputs
                    .values()
                    .filter(|o| o.name != "kaze-share" && o.width > 0 && o.height > 0)
                    .map(|o| (o.name.clone(), o.width as u32, o.height as u32))
                    .collect();
                ctx.push_action(ShellAction::RequestWallpaperLoad {
                    path,
                    outputs,
                    extract_palette: ctx.state.config.wallpaper.dynamic_palette,
                });
                self.close_cancel(ctx)
            }
        }
    }

    fn handle_key(&mut self, key: &KeyEvent, ctx: &mut ShellContext) -> DirtyFlags {
        if !self.is_open() || !key.pressed {
            return DirtyFlags::NONE;
        }
        if let Some(keys) = self
            .paste_keys
            .as_mut()
            .filter(|_| key.keysym != KEY_ESCAPE)
        {
            if keys.len() < 64 {
                keys.push(key.clone());
            }
            return DirtyFlags::NONE;
        }
        let max_rows = ctx.state.config.launcher.max_rows;

        if matches!(self.mode, LauncherMode::Apps)
            && (key.keysym == KEY_TAB
                || matches_binding(key, &ctx.state.config.input.keybinds.toggle_layout))
        {
            if key.modifiers.shift {
                let idx = AppCategory::ALL
                    .iter()
                    .position(|c| *c == self.category)
                    .unwrap_or(0);
                self.category = AppCategory::ALL[(idx + 1) % AppCategory::ALL.len()];
                self.selected = 0;
                self.refilter(ctx.state);
            } else {
                self.grid_mode = !self.grid_mode;
                self.clamp_scroll(max_rows);
            }
            self.rebuild(ctx.state);
            return DirtyFlags::LAUNCHER | DirtyFlags::LAYOUT;
        }

        if key.modifiers.ctrl {
            match key.keysym {
                0x006e | 0x004e => {
                    self.move_selection(1, max_rows);
                    self.rebuild(ctx.state);
                    return DirtyFlags::LAUNCHER;
                }
                0x0070 | 0x0050 => {
                    self.move_selection(-1, max_rows);
                    self.rebuild(ctx.state);
                    return DirtyFlags::LAUNCHER;
                }
                0x0067 | 0x0047 => {
                    return self.close_cancel(ctx);
                }
                _ => {}
            }
        }

        match key.keysym {
            KEY_DOWN => {
                let step = if (self.grid_mode || self.wall_mode_active)
                    && matches!(self.mode, LauncherMode::Apps)
                {
                    3
                } else {
                    1
                };
                self.move_selection(step, max_rows);
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            KEY_UP => {
                let step = if (self.grid_mode || self.wall_mode_active)
                    && matches!(self.mode, LauncherMode::Apps)
                {
                    -3
                } else {
                    -1
                };
                self.move_selection(step, max_rows);
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            KEY_PAGE_DOWN => {
                self.move_selection(self.visible_capacity(max_rows) as isize, max_rows);
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            KEY_PAGE_UP => {
                self.move_selection(-(self.visible_capacity(max_rows) as isize), max_rows);
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            KEY_HOME if self.input.text.is_empty() && !self.filtered.is_empty() => {
                self.selected = 0;
                self.clamp_scroll(max_rows);
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            KEY_END if self.input.text.is_empty() && !self.filtered.is_empty() => {
                self.selected = self.filtered.len() - 1;
                self.clamp_scroll(max_rows);
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            _ => match self.input.handle_key(key, &ctx.state.config.input.keybinds) {
                TextInputOutcome::Cancel => self.close_cancel(ctx),
                TextInputOutcome::Submit => self.activate_selected(ctx),
                TextInputOutcome::Copy(s) => {
                    ctx.push_action(ShellAction::SetClipboardText(s));
                    DirtyFlags::NONE
                }
                TextInputOutcome::Cut(s) => {
                    ctx.push_action(ShellAction::SetClipboardText(s));
                    self.selected = 0;
                    self.refresh_plugin_query(ctx);
                    self.refilter(ctx.state);
                    self.maybe_request_wall_thumbnails(ctx);
                    self.rebuild(ctx.state);
                    DirtyFlags::LAUNCHER
                }
                TextInputOutcome::RequestPaste => {
                    self.paste_keys = Some(Vec::new());
                    ctx.push_action(ShellAction::RequestClipboardPaste {
                        surface_id: SURFACE_ID.to_string(),
                    });
                    DirtyFlags::NONE
                }
                TextInputOutcome::Changed => {
                    self.selected = 0;
                    self.refresh_plugin_query(ctx);
                    self.refilter(ctx.state);
                    self.maybe_request_wall_thumbnails(ctx);
                    self.rebuild(ctx.state);
                    DirtyFlags::LAUNCHER
                }
                TextInputOutcome::None => DirtyFlags::NONE,
            },
        }
    }

    fn handle_ime(&mut self, ime: &ImeEvent, ctx: &mut ShellContext) -> DirtyFlags {
        if !self.is_open() {
            return DirtyFlags::NONE;
        }
        if !self.input.handle_ime(ime) {
            return DirtyFlags::NONE;
        }
        if matches!(
            ime,
            ImeEvent::Commit(_) | ImeEvent::DeleteSurrounding { .. }
        ) {
            self.selected = 0;
        }
        self.refresh_plugin_query(ctx);
        self.refilter(ctx.state);
        self.maybe_request_wall_thumbnails(ctx);
        self.rebuild(ctx.state);
        DirtyFlags::LAUNCHER
    }

    fn rebuild(&mut self, state: &AppState) {
        if !self.is_open() || !state.config.launcher.enabled {
            self.cached_spec = None;
            return;
        }
        let (mut spec, selection_layer) = build_launcher_surface(
            state,
            &self.mode,
            self.category,
            self.grid_mode,
            self.wall_mode_active,
            &self.wall_thumbnails,
            &self.input,
            &self.filtered,
            self.selected,
            self.scroll_offset,
            self.hover.as_deref(),
        );
        let tokens = &state.design;
        let target_id = format!("launcher:row:{}", self.selected);
        if let Some(hit) = spec.hit_targets.iter().find(|hit| hit.id == target_id) {
            let mut r = hit.rect;
            let snap = self.cached_spec.as_ref().is_none_or(|old| {
                old.height != spec.height
                    || old.width != spec.width
                    || !old.hit_targets.iter().any(|hit| hit.id == target_id)
            });
            for (spring, pos) in self.selection.iter_mut().zip([r.x, r.y]) {
                if snap {
                    spring.snap(pos);
                } else {
                    spring.set_target(pos);
                }
            }
            r.x = self.selection[0].value;
            r.y = self.selection[1].value;
            let mut selection_commands = Vec::with_capacity(2);
            let selection = ControlState {
                selected: true,
                hovered: self.hover.as_deref() == Some(target_id.as_str()),
                ..Default::default()
            };
            if matches!(self.mode, LauncherMode::Apps) && (self.grid_mode || self.wall_mode_active)
            {
                draw_grid_selection(&mut selection_commands, tokens, r, selection);
            } else {
                paint::draw_list_row(
                    &mut selection_commands,
                    tokens,
                    Control::new(r, BackgroundRole::Popover).with_state(selection),
                    Content::default(),
                );
            }
            spec.commands
                .splice(selection_layer..selection_layer, selection_commands);
            spec.animating = self.selection.iter().any(|s| !s.is_settled());
        }
        paint::draw_surface_frame(&mut spec, tokens, ElevationLevel::Level2);
        self.cached_spec = Some(spec);
    }
}

impl KazeExtension for LauncherExtension {
    fn id(&self) -> &'static str {
        "launcher"
    }

    fn on_init(&mut self, _ctx: &mut ShellContext) {}

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        match event {
            SystemEvent::FrameTick {
                surface_id,
                dt_secs,
            } if surface_id == SURFACE_ID && self.is_open() => {
                for s in &mut self.selection {
                    s.step(*dt_secs);
                }
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            SystemEvent::PointerEnter { surface_id, x, y }
            | SystemEvent::PointerMotion { surface_id, x, y }
                if surface_id == SURFACE_ID && self.is_open() =>
            {
                let next = self
                    .cached_spec
                    .as_ref()
                    .and_then(|spec| {
                        spec.hit_targets
                            .iter()
                            .find(|hit| hit.rect.contains(*x, *y))
                    })
                    .map(|hit| hit.id.as_str());
                if next == self.hover.as_deref() {
                    return DirtyFlags::NONE;
                }
                self.hover = next.map(str::to_owned);
                if let Some(index) = next
                    .and_then(|id| id.strip_prefix("launcher:row:"))
                    .and_then(|id| id.parse::<usize>().ok())
                {
                    self.selected = index;
                }
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            SystemEvent::PointerLeave { surface_id }
                if surface_id == SURFACE_ID && self.hover.take().is_some() =>
            {
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            SystemEvent::KeyInput { surface_id, key } if surface_id == SURFACE_ID => {
                self.handle_key(key, ctx)
            }
            SystemEvent::ImeInput { surface_id, ime } if surface_id == SURFACE_ID => {
                self.handle_ime(ime, ctx)
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button,
            } if surface_id == SURFACE_ID => {
                if *button == PointerButton::Right {
                    return self.close_cancel(ctx);
                }
                if *button == PointerButton::Left {
                    if target_id == "launcher:view-toggle" {
                        self.grid_mode = !self.grid_mode;
                        self.clamp_scroll(ctx.state.config.launcher.max_rows);
                        self.rebuild(ctx.state);
                        return DirtyFlags::LAUNCHER | DirtyFlags::LAYOUT;
                    }
                    if target_id == "launcher:wall:dark" {
                        if ctx.state.theme_mode != kaze_core::ThemeMode::Dark {
                            ctx.push_action(ShellAction::ThemeModeToggle);
                        }
                        return DirtyFlags::LAUNCHER | DirtyFlags::THEME;
                    }
                    if target_id == "launcher:wall:light" {
                        if ctx.state.theme_mode != kaze_core::ThemeMode::Light {
                            ctx.push_action(ShellAction::ThemeModeToggle);
                        }
                        return DirtyFlags::LAUNCHER | DirtyFlags::THEME;
                    }
                    if target_id == "launcher:wall:dynamic" {
                        if let Some(wp) = ctx
                            .state
                            .wallpaper_path
                            .clone()
                            .or_else(|| self.wallpapers.first().cloned())
                        {
                            let outputs: Vec<(String, u32, u32)> = ctx
                                .state
                                .outputs
                                .values()
                                .filter(|o| o.name != "kaze-share" && o.width > 0 && o.height > 0)
                                .map(|o| (o.name.clone(), o.width as u32, o.height as u32))
                                .collect();
                            ctx.push_action(ShellAction::RequestWallpaperLoad {
                                path: wp,
                                outputs,
                                extract_palette: true,
                            });
                        }
                        return DirtyFlags::LAUNCHER | DirtyFlags::THEME;
                    }
                    if let Some(cat_idx) = target_id
                        .strip_prefix("launcher:cat:")
                        .and_then(|s| s.parse::<usize>().ok())
                    {
                        if let Some(&cat) = AppCategory::ALL.get(cat_idx) {
                            self.category = cat;
                            self.selected = 0;
                            self.refilter(ctx.state);
                            self.rebuild(ctx.state);
                            return DirtyFlags::LAUNCHER | DirtyFlags::LAYOUT;
                        }
                    }
                    if let Some(idx_str) = target_id.strip_prefix("launcher:row:") {
                        if let Ok(idx) = idx_str.parse::<usize>() {
                            if idx < self.filtered.len() {
                                self.selected = idx;
                                return self.activate_selected(ctx);
                            }
                        }
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::PointerScroll {
                surface_id,
                delta_y,
                ..
            } if surface_id == SURFACE_ID => {
                let delta = if *delta_y > 0.0 { 1 } else { -1 };
                self.move_selection(delta, ctx.state.config.launcher.max_rows);
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            SystemEvent::SurfaceClosed { surface_id }
            | SystemEvent::KeyboardFocusLost { surface_id }
                if surface_id == SURFACE_ID =>
            {
                self.close_cancel(ctx)
            }
            SystemEvent::PluginsChanged if self.is_open() => {
                self.plugin_query = None;
                self.refresh_plugin_query(ctx);
                self.refilter(ctx.state);
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            SystemEvent::PluginMatches { id, query, items }
                if self.is_open()
                    && self
                        .plugin_query
                        .as_ref()
                        .is_some_and(|(i, q)| id == i && query == q) =>
            {
                self.plugin_matches.clone_from(items);
                self.refilter(ctx.state);
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            SystemEvent::SettingsThumbnails { images, .. }
                if self.is_open() && self.wall_mode_active =>
            {
                for (path, w, h, pixels) in images {
                    self.wall_thumbnails
                        .insert(path.clone(), (*w, *h, Arc::clone(pixels)));
                }
                self.rebuild(ctx.state);
                DirtyFlags::LAUNCHER
            }
            SystemEvent::ApplicationsChanged => {
                self.apps_dirty = true;
                if matches!(self.mode, LauncherMode::Apps) {
                    self.ensure_apps_loaded();
                    self.refilter(ctx.state);
                    self.rebuild(ctx.state);
                    return DirtyFlags::LAUNCHER;
                }
                DirtyFlags::NONE
            }
            SystemEvent::ClipboardTextPasted { surface_id, text }
                if surface_id == SURFACE_ID && self.is_open() =>
            {
                let Some(keys) = self.paste_keys.take() else {
                    return DirtyFlags::NONE;
                };
                let mut dirty = DirtyFlags::NONE;
                if self.input.paste_text(text) {
                    self.selected = 0;
                    self.refresh_plugin_query(ctx);
                    self.refilter(ctx.state);
                    self.rebuild(ctx.state);
                    dirty |= DirtyFlags::LAUNCHER;
                }
                for key in keys {
                    dirty |= self.handle_key(&key, ctx);
                }
                dirty
            }
            SystemEvent::ConfigReloaded
            | SystemEvent::OfflineModeChanged(_)
            | SystemEvent::ThemeChanged(_)
            | SystemEvent::LayoutPresetChanged(_) => {
                if !ctx.state.config.launcher.enabled {
                    return self.close_cancel(ctx);
                }
                if self.is_open() {
                    if matches!(event, SystemEvent::ConfigReloaded)
                        && matches!(self.mode, LauncherMode::Apps)
                    {
                        self.grid_mode = ctx.state.config.launcher.grid_mode;
                        self.wallpapers_loaded = false;
                    }
                    self.refilter(ctx.state);
                    self.rebuild(ctx.state);
                    return DirtyFlags::LAUNCHER | DirtyFlags::THEME;
                }
                DirtyFlags::NONE
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "launcher-toggle" => {
                if !ctx.state.config.launcher.enabled {
                    return IpcResult::Handled {
                        ok: false,
                        message: "launcher disabled in config".into(),
                        dirty: DirtyFlags::NONE,
                    };
                }
                if self.is_open() {
                    let dirty = self.close_cancel(ctx);
                    IpcResult::Handled {
                        ok: true,
                        message: "closed".into(),
                        dirty,
                    }
                } else {
                    let dirty = self.open_apps(&args.join(" "), ctx);
                    IpcResult::Handled {
                        ok: true,
                        message: "opened".into(),
                        dirty,
                    }
                }
            }
            "launcher-open" | "launcher" => {
                if !ctx.state.config.launcher.enabled {
                    return IpcResult::Handled {
                        ok: false,
                        message: "launcher disabled in config".into(),
                        dirty: DirtyFlags::NONE,
                    };
                }
                let dirty = self.open_apps(&args.join(" "), ctx);
                IpcResult::Handled {
                    ok: true,
                    message: "opened".into(),
                    dirty,
                }
            }
            "launcher-close" => {
                let dirty = self.close_cancel(ctx);
                IpcResult::Handled {
                    ok: true,
                    message: "closed".into(),
                    dirty,
                }
            }
            "launcher-accept" => {
                if !self.is_open() {
                    return IpcResult::Handled {
                        ok: false,
                        message: "launcher not open".into(),
                        dirty: DirtyFlags::NONE,
                    };
                }
                if !args.is_empty() {
                    self.input.set_text(&args.join(" "));
                    self.selected = 0;
                    self.refresh_plugin_query(ctx);
                    self.refilter(ctx.state);
                }
                let dirty = self.activate_selected(ctx);
                IpcResult::Handled {
                    ok: !dirty.is_empty(),
                    message: if dirty.is_empty() {
                        "no match".into()
                    } else {
                        "accepted".into()
                    },
                    dirty,
                }
            }
            "dmenu-open" => {
                let prompt = args
                    .first()
                    .cloned()
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| "Select > ".to_string());
                let payload = args.get(1).map(String::as_str).unwrap_or("");
                let dirty = self.open_dmenu(prompt, payload, ctx);
                IpcResult::Handled {
                    ok: true,
                    message: "opened".into(),
                    dirty,
                }
            }
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_spec.clone().into_iter().collect()
    }
}

fn expand_tilde_path(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}

fn score_desktop_app(query: &str, app: &DesktopApp) -> Option<i32> {
    if query.trim().is_empty() {
        return Some(0);
    }
    let mut best: Option<i32> = None;
    if let Some(s) = fuzzy_score(query, &app.name) {
        best = Some(s + 200);
    }
    if !app.generic_name.is_empty() {
        if let Some(s) = fuzzy_score(query, &app.generic_name) {
            best = Some(best.map_or(s + 80, |cur| cur.max(s + 80)));
        }
    }
    if !app.keywords.is_empty() {
        if let Some(s) = fuzzy_score(query, &app.keywords) {
            best = Some(best.map_or(s + 40, |cur| cur.max(s + 40)));
        }
    }
    let combined = format!("{} {} {}", app.name, app.comment, app.exec);
    if let Some(s) = fuzzy_score(query, &combined) {
        best = Some(best.map_or(s, |cur| cur.max(s)));
    }
    best
}

pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let q_trimmed = query.trim();
    if q_trimmed.is_empty() {
        return Some(0);
    }
    let cand_lower = candidate.to_lowercase();
    let cand_chars: Vec<char> = cand_lower.chars().collect();
    let mut total = 0i32;

    for token in q_trimmed.split_whitespace() {
        let tok_lower = token.to_lowercase();
        let tok_chars: Vec<char> = tok_lower.chars().collect();
        if tok_chars.is_empty() {
            continue;
        }
        total += fuzzy_token_score(&tok_chars, &cand_chars)?;
    }

    Some(total)
}

fn fuzzy_token_score(needle: &[char], haystack: &[char]) -> Option<i32> {
    if needle.len() > haystack.len() {
        return None;
    }

    if haystack.len() >= needle.len() {
        for start in 0..=haystack.len() - needle.len() {
            if haystack[start..start + needle.len()] == *needle {
                let mut score = 420 - (start as i32 * 4).min(120);
                if start == 0 {
                    score += 180;
                } else if !haystack[start - 1].is_alphanumeric() {
                    score += 110;
                }
                if haystack.len() == needle.len() {
                    score += 120;
                }
                return Some(score);
            }
        }
    }

    let mut score = 120i32;
    let mut h_idx = 0usize;
    let mut prev_match: Option<usize> = None;

    for &nc in needle {
        let mut found = None;
        while h_idx < haystack.len() {
            if haystack[h_idx] == nc {
                found = Some(h_idx);
                h_idx += 1;
                break;
            }
            h_idx += 1;
        }
        let pos = found?;
        if let Some(prev) = prev_match {
            if pos == prev + 1 {
                score += 24;
            } else {
                score -= ((pos - prev - 1) as i32).min(12);
            }
        } else {
            score -= (pos as i32).min(30);
        }
        if pos == 0 || !haystack[pos - 1].is_alphanumeric() {
            score += 22;
        }
        prev_match = Some(pos);
    }

    Some(score)
}

const GRID_COLUMNS: usize = 3;
const WALLPAPER_ROWS: usize = 2;
const BRAND_SATURATION: f32 = 0.88;

#[allow(clippy::too_many_arguments)]
fn build_launcher_surface(
    state: &AppState,
    mode: &LauncherMode,
    category: AppCategory,
    grid_mode: bool,
    wall_mode: bool,
    wall_thumbs: &HashMap<PathBuf, (u32, u32, Arc<[u8]>)>,
    input: &TextInputState,
    filtered: &[FilteredItem],
    selected: usize,
    scroll_offset: usize,
    hover: Option<&str>,
) -> (SurfaceSpec, usize) {
    let cfg = &state.config.launcher;
    let tokens = &state.design;
    let parent = BackgroundRole::Popover;
    let foreground = tokens.color(ColorRole::Foreground(ForegroundRole::Primary));
    let muted = tokens.color(ColorRole::Foreground(ForegroundRole::Muted));
    let divider = tokens.color(ColorRole::Border(BorderRole::Divider));
    let inset = tokens.geometry.panel_inset.0;
    let gap = tokens.geometry.item_gap.0;
    let label = tokens.typography.style(TypeRole::LabelMd);
    let badge = tokens.components.metrics(ComponentId::LabelBadge);
    let search = tokens.components.metrics(ComponentId::SearchInput);
    let row = tokens.components.metrics(ComponentId::ListRow);
    let detail = tokens.components.metrics(ComponentId::DetailRow);
    let category_metrics = tokens.components.metrics(ComponentId::PillButton);
    let is_apps = matches!(mode, LauncherMode::Apps);
    let prompt = match mode {
        LauncherMode::Apps => t(I18nKey::LauncherPromptApps),
        LauncherMode::Dmenu { prompt, .. } => prompt,
        LauncherMode::Closed => "",
    };
    let count = match mode {
        LauncherMode::Dmenu { items, .. } => format!("{}/{}", filtered.len(), items.len()),
        _ => filtered.len().to_string(),
    };
    let preferred = cfg.width.clamp(420, 960);
    let width = state
        .focused_monitor
        .as_ref()
        .and_then(|name| state.outputs.get(name))
        .filter(|output| output.width > 0)
        .map_or(preferred, |output| {
            preferred.min((output.width as f32 - 2.0 * inset).max(1.0) as u32)
        });
    let w = width as f32;
    let inner = (w - inset * 2.0).max(1.0);
    let max_rows = cfg.max_rows.max(1);
    let grid = is_apps && (grid_mode || wall_mode) && !filtered.is_empty();
    let max_grid_rows = if wall_mode {
        max_rows.min(WALLPAPER_ROWS)
    } else {
        max_rows
    };
    let cap = if grid {
        max_grid_rows * GRID_COLUMNS
    } else {
        max_rows
    };
    let visible = filtered.len().saturating_sub(scroll_offset).min(cap);
    let rows = if grid {
        visible.div_ceil(GRID_COLUMNS)
    } else {
        visible
    }
    .max(1);
    let search_box = Rect::new(inset, inset, inner, search.height.0);
    let category_y = search_box.y + search_box.h + gap;
    let divider_y = category_y
        + if is_apps {
            category_metrics.height.0 + gap
        } else {
            0.0
        };
    let list_y = divider_y + gap;
    let wall_preview_h = tokens.space.scale[11].0 + tokens.space.scale[9].0;
    let grid_icon = tokens.icons.style(IconSize::Px24).slot.0 + gap;
    let row_h = if grid {
        if wall_mode {
            wall_preview_h + label.line_height.0 + 2.0 * gap
        } else {
            (grid_icon
                + label.line_height.0
                + tokens.typography.style(TypeRole::Caption).line_height.0
                + 2.0 * gap)
                .max(tokens.components.metrics(ComponentId::QuickTile).height.0)
        }
    } else if is_apps {
        detail.height.0
    } else {
        row.height.0
    };
    let total_h =
        (list_y + rows as f32 * row_h + rows.saturating_sub(1) as f32 * gap + inset).ceil() as u32;
    let mut commands = Vec::with_capacity(visible * 5 + 24);
    let mut hit_targets = Vec::with_capacity(visible + AppCategory::ALL.len() + 1);

    let count_w = (badge.min_width.0 + 2.0 * badge.pad_x.0 + label.size_px.0).min(inner * 0.2);
    let prompt_w = (prompt.chars().count() as f32 * label.size_px.0 * 0.62 + label.size_px.0)
        .clamp(category_metrics.min_width.0, 180.0)
        .min((inner - count_w - search.min_width.0 - 2.0 * gap).max(0.0));
    paint::draw_text(
        &mut commands,
        tokens,
        Rect::new(inset, inset, prompt_w, search_box.h),
        prompt,
        foreground,
        TypeRole::LabelMd,
        TextAlign::Left,
        1,
    );
    let search_x = inset + prompt_w + gap;
    let search_layout = paint::draw_search(
        &mut commands,
        tokens,
        Control::new(
            Rect::new(
                search_x,
                inset,
                (inner - count_w - prompt_w - 2.0 * gap).max(1.0),
                search_box.h,
            ),
            parent,
        )
        .with_state(ControlState {
            keyboard_focus: true,
            ..Default::default()
        }),
        Input {
            text: &input.text,
            preedit: &input.preedit,
            cursor_byte: input.cursor,
            selection: input.selection_range(),
            placeholder: if is_apps {
                t(I18nKey::LauncherPlaceholderApps)
            } else {
                t(I18nKey::LauncherPlaceholderFilter)
            },
            password: false,
            error: false,
        },
    );
    paint::draw_badge(
        &mut commands,
        tokens,
        Rect::new(
            w - inset - count_w,
            inset + (search_box.h - badge.height.0) * 0.5,
            count_w,
            badge.height.0,
        ),
        &count,
        AccentRole::Accent,
    );
    let caret = search_layout.content;

    if is_apps {
        let mut chip = |id: String, text: &str, active: bool, rect: Rect| {
            let layout = paint::draw_button(
                &mut commands,
                tokens,
                Control::new(rect, parent).with_state(ControlState {
                    selected: active,
                    hovered: hover == Some(id.as_str()),
                    ..Default::default()
                }),
                Button::Pill,
                Content { text, icon: None },
            );
            hit_targets.extend(layout.hit_target(id));
        };
        if wall_mode {
            let is_dynamic = state.palette.name.starts_with("Dynamic:");
            let pills = [
                (
                    "launcher:wall:dark",
                    t(I18nKey::StateDark),
                    state.theme_mode == kaze_core::ThemeMode::Dark,
                ),
                (
                    "launcher:wall:light",
                    t(I18nKey::StateLight),
                    state.theme_mode == kaze_core::ThemeMode::Light,
                ),
                ("launcher:wall:dynamic", "Dynamic", is_dynamic),
            ];
            let chip_widths = pills.map(|(_, text, _)| {
                (text.len() as f32 * label.size_px.0 * 0.62 + category_metrics.pad_x.0 * 2.0)
                    .max(category_metrics.min_width.0)
            });
            let mut x = w - inset - chip_widths.iter().sum::<f32>() - gap * 2.0;
            let hint_w = (x - inset - gap).max(0.0);
            for ((id, text, active), width) in pills.into_iter().zip(chip_widths) {
                chip(
                    id.into(),
                    text,
                    active,
                    Rect::new(x, category_y, width, category_metrics.height.0),
                );
                x += width + gap;
            }
            paint::draw_text(
                &mut commands,
                tokens,
                Rect::new(inset, category_y, hint_w, category_metrics.height.0),
                format!("Wallpaper ({} in 3x2)", filtered.len()),
                muted,
                TypeRole::Caption,
                TextAlign::Left,
                1,
            );
        } else {
            let chip_gap = tokens.space.scale[1].0;
            let cols = AppCategory::ALL.len() + 1;
            let tab_w = ((inner - chip_gap * (cols - 1) as f32) / cols as f32)
                .min(category_metrics.min_width.0 + 2.0 * gap)
                .max(1.0);
            for (idx, cat) in AppCategory::ALL.iter().enumerate() {
                chip(
                    format!("launcher:cat:{idx}"),
                    cat.label(),
                    *cat == category,
                    Rect::new(
                        inset + idx as f32 * (tab_w + chip_gap),
                        category_y,
                        tab_w,
                        category_metrics.height.0,
                    ),
                );
            }
            chip(
                "launcher:view-toggle".into(),
                if grid_mode { "Grid" } else { "List" },
                grid_mode,
                Rect::new(
                    w - inset - tab_w,
                    category_y,
                    tab_w,
                    category_metrics.height.0,
                ),
            );
        }
    }
    paint::draw_hairline(
        &mut commands,
        Rect::new(inset, divider_y, inner, 0.0),
        false,
        divider,
    );

    let mut selection_layer = commands.len();
    let mut tile_backgrounds = Vec::new();
    if filtered.is_empty() {
        paint::draw_text(
            &mut commands,
            tokens,
            Rect::new(inset, list_y, inner, row_h),
            t(I18nKey::LauncherNoMatches),
            muted,
            TypeRole::BodyMd,
            TextAlign::Center,
            1,
        );
    }
    let end = scroll_offset.saturating_add(cap).min(filtered.len());
    let start = scroll_offset.min(end);
    let tile_w = ((inner - (GRID_COLUMNS - 1) as f32 * gap) / GRID_COLUMNS as f32).max(1.0);
    for (vis_idx, item) in filtered[start..end].iter().enumerate() {
        let item_idx = start + vis_idx;
        let id = format!("launcher:row:{item_idx}");
        let selected = item_idx == selected;
        let rect = if grid {
            let col = vis_idx % GRID_COLUMNS;
            let line = vis_idx / GRID_COLUMNS;
            Rect::new(
                inset + col as f32 * (tile_w + gap),
                list_y + line as f32 * (row_h + gap),
                tile_w,
                row_h,
            )
        } else {
            Rect::new(inset, list_y + vis_idx as f32 * (row_h + gap), inner, row_h)
        };
        let style = ControlState {
            selected,
            ..Default::default()
        };
        if grid {
            if !selected {
                paint::draw_card(
                    &mut tile_backgrounds,
                    tokens,
                    rect,
                    tokens.geometry.card_radius.0,
                );
            }
            let thumbnail = Rect::new(
                rect.x + gap,
                rect.y + gap,
                (rect.w - 2.0 * gap).max(1.0),
                wall_preview_h,
            );
            if let ItemKind::Wallpaper(path) = &item.kind {
                paint_wallpaper(&mut commands, tokens, thumbnail, gap, wall_thumbs.get(path));
                paint::draw_text(
                    &mut commands,
                    tokens,
                    Rect::new(
                        thumbnail.x,
                        thumbnail.y + thumbnail.h + gap,
                        thumbnail.w,
                        label.line_height.0,
                    ),
                    item.title.as_str(),
                    foreground,
                    TypeRole::LabelSm,
                    TextAlign::Center,
                    1,
                );
            } else {
                let icon = Rect::new(
                    rect.x + (rect.w - grid_icon) * 0.5,
                    rect.y + gap,
                    grid_icon,
                    grid_icon,
                );
                paint_item_icon(&mut commands, tokens, item, icon, foreground);
                paint_item_label(
                    &mut commands,
                    tokens,
                    item,
                    Rect::new(
                        rect.x + gap,
                        icon.y + icon.h,
                        (rect.w - 2.0 * gap).max(1.0),
                        rect.h - grid_icon - gap,
                    ),
                    style,
                    TextAlign::Center,
                );
            }
        } else {
            let mut x = rect.x + row.pad_x.0;
            if !item.icon.is_empty() || item.fallback_icon.is_some() {
                let icon = tokens.icons.style(IconSize::Px20).slot.0 + tokens.space.scale[4].0;
                paint_item_icon(
                    &mut commands,
                    tokens,
                    item,
                    Rect::new(x, rect.y + (rect.h - icon) * 0.5, icon, icon),
                    foreground,
                );
                x += icon + row.icon_gap.0;
            }
            paint_item_label(
                &mut commands,
                tokens,
                item,
                Rect::new(
                    x,
                    rect.y,
                    (rect.x + rect.w - x - row.pad_x.0).max(1.0),
                    rect.h,
                ),
                style,
                TextAlign::Left,
            );
        }
        hit_targets.extend(
            paint::layout_control(tokens, Control::new(rect, parent), ComponentId::ListRow)
                .hit_target(id),
        );
    }

    let background_count = tile_backgrounds.len();
    commands.splice(selection_layer..selection_layer, tile_backgrounds);
    selection_layer += background_count;
    (
        SurfaceSpec {
            id: SURFACE_ID.into(),
            namespace: NAMESPACE.into(),
            output: None,
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardMode::Exclusive,
            anchor: Anchor::TOP,
            exclusive_zone: 0,
            width,
            height: total_h,
            margin: EdgeInsets {
                top: cfg.offset_y,
                ..Default::default()
            },
            corner_radius: tokens.geometry.panel_radius.0,
            background: Color::TRANSPARENT,
            border_color: Color::TRANSPARENT,
            border_width: 0.0,
            commands,
            hit_targets,
            animating: false,
            input_regions: None,
            ime_cursor_rect: Some(Rect::new(caret.x, caret.y, HAIRLINE.0 as f32, caret.h)),
            track_pointer_motion: true,
        },
        selection_layer,
    )
}

fn draw_grid_selection(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    selection: ControlState,
) {
    let radius = tokens.geometry.card_radius.0.min(rect.w.min(rect.h) * 0.5);
    let fill = tokens.tonal_background(BackgroundRole::Card, selection, AccentRole::Accent);
    let mark = tokens.foreground_for(
        ColorRole::Accent(AccentRole::Accent, AccentPart::Mark),
        fill,
        MARK_CONTRAST,
    );
    paint::draw_frame(
        commands,
        rect,
        CornerRadii::uniform(radius),
        fill,
        Color::TRANSPARENT,
        0,
        Color::TRANSPARENT,
    );
    paint::draw_hairline(
        commands,
        Rect::new(rect.x, rect.y + radius, 0.0, rect.h - 2.0 * radius),
        true,
        mark,
    );
}

fn paint_wallpaper(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    rect: Rect,
    inset: f32,
    image: Option<&(u32, u32, Arc<[u8]>)>,
) {
    let radius = tokens
        .radius
        .concentric(tokens.geometry.card_radius, LogicalPx(inset))
        .0;
    if let Some((width, height, rgba)) = image {
        commands.extend([
            PaintCmd::ClipPush {
                rect,
                radii: CornerRadii::uniform(radius),
            },
            PaintCmd::Image {
                rect,
                width: *width,
                height: *height,
                rgba_premul: Arc::clone(rgba),
            },
            PaintCmd::ClipPop,
        ]);
    } else {
        let image_well = tokens.color(ColorRole::Background(BackgroundRole::ImageWell));
        paint::draw_frame(
            commands,
            rect,
            CornerRadii::uniform(radius),
            image_well,
            Color::TRANSPARENT,
            0,
            Color::TRANSPARENT,
        );
        let side = tokens.icons.style(IconSize::Px24).slot.0;
        let icon = Rect::new(
            rect.x + (rect.w - side) * 0.5,
            rect.y + (rect.h - side) * 0.5,
            side,
            side,
        );
        let ink = tokens.foreground_for(
            ColorRole::Foreground(ForegroundRole::Muted),
            image_well,
            MARK_CONTRAST,
        );
        paint::draw_icon(commands, icon, IconKind::Photo, ink, false, None);
    }
}

fn paint_item_icon(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    item: &FilteredItem,
    rect: Rect,
    ink: Color,
) {
    if !item.icon.is_empty() {
        commands.push(PaintCmd::ThemeIcon {
            rect,
            name: item.icon.clone(),
            fallback_color: ink,
            fallback_kind: item.fallback_icon,
            saturation: BRAND_SATURATION,
            colorize: None,
            shadow: false,
        });
    } else if let Some(kind) = item.fallback_icon {
        let side = tokens.icons.style(IconSize::Px20).slot.0.min(rect.h);
        let rect = Rect::new(
            rect.x + (rect.w - side) * 0.5,
            rect.y + (rect.h - side) * 0.5,
            side,
            side,
        );
        paint::draw_icon(commands, rect, kind, ink, false, None);
    }
}

fn paint_item_label(
    commands: &mut Vec<PaintCmd>,
    tokens: &DesignTokens,
    item: &FilteredItem,
    rect: Rect,
    style: ControlState,
    align: TextAlign,
) {
    let parent = if align == TextAlign::Center {
        BackgroundRole::Card
    } else {
        BackgroundRole::Popover
    };
    let fill = tokens.tonal_background(parent, style, AccentRole::Accent);
    let title_role = if align == TextAlign::Center {
        TypeRole::LabelSm
    } else {
        TypeRole::LabelMd
    };
    let title_h = tokens.typography.style(title_role).line_height.0;
    let detail_h = tokens.typography.style(TypeRole::Caption).line_height.0;
    let has_detail = !item.subtitle.is_empty();
    let total = title_h + if has_detail { detail_h } else { 0.0 };
    let y = rect.y + (rect.h - total).max(0.0) * 0.5;
    let title = tokens.foreground_for(
        ColorRole::Foreground(ForegroundRole::Primary),
        fill,
        TEXT_CONTRAST,
    );
    paint::draw_text(
        commands,
        tokens,
        Rect::new(rect.x, y, rect.w, title_h),
        item.title.as_str(),
        title,
        title_role,
        align,
        1,
    );
    if has_detail {
        let (role, type_role) = match item.kind {
            ItemKind::Calc { is_error: true, .. } => (
                ColorRole::Accent(AccentRole::Danger, AccentPart::Ink),
                TypeRole::Caption,
            ),
            ItemKind::Calc { .. } => (
                ColorRole::Foreground(ForegroundRole::Muted),
                TypeRole::MonoTabular,
            ),
            _ => (
                ColorRole::Foreground(ForegroundRole::Muted),
                TypeRole::Caption,
            ),
        };
        let color = tokens.foreground_for(role, fill, TEXT_CONTRAST);
        paint::draw_text(
            commands,
            tokens,
            Rect::new(rect.x, y + title_h, rect.w, detail_h),
            item.subtitle.as_str(),
            color,
            type_role,
            align,
            1,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::{Config, KeyModifiers};

    #[test]
    fn plugin_refresh_reissues_the_current_query() {
        let mut state = AppState::new(Config::default());
        state.plugin_ui.insert(
            "sample".into(),
            kaze_core::plugin::PluginUi {
                prefix: Some("/sample".into()),
                ..Default::default()
            },
        );
        let mut ext = LauncherExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.open_apps("/sample query", &mut ctx);
        ctx.actions.clear();
        ext.on_event(&SystemEvent::PluginsChanged, &mut ctx);
        assert!(ctx.actions.contains(&ShellAction::PluginSearch {
            id: "sample".into(),
            query: "query".into()
        }));
    }

    const KEY_RETURN: u32 = 0xff0d;
    const KEY_BACKSPACE: u32 = 0xff08;
    const KEY_DELETE: u32 = 0xffff;

    fn key(keysym: u32, utf8: Option<&str>, ctrl: bool) -> SystemEvent {
        SystemEvent::KeyInput {
            surface_id: SURFACE_ID.into(),
            key: KeyEvent {
                keysym,
                utf8: utf8.map(str::to_string),
                modifiers: KeyModifiers {
                    ctrl,
                    ..KeyModifiers::default()
                },
                pressed: true,
            },
        }
    }

    fn sample_apps() -> Vec<DesktopApp> {
        vec![
            DesktopApp {
                id: "firefox.desktop".into(),
                name: "Firefox".into(),
                generic_name: "Web Browser".into(),
                comment: "Browse the Web".into(),
                keywords: "internet".into(),
                exec: "firefox %u".into(),
                icon: String::new(),
                startup_wm_class: String::new(),
                terminal: false,
                categories: vec!["Network".into(), "WebBrowser".into()],
                actions: vec![],
            },
            DesktopApp {
                id: "yazi.desktop".into(),
                name: "Yazi".into(),
                generic_name: "File Manager".into(),
                comment: "Terminal files".into(),
                keywords: "files".into(),
                exec: "yazi %u".into(),
                icon: String::new(),
                startup_wm_class: String::new(),
                terminal: true,
                categories: vec!["System".into(), "Utility".into()],
                actions: vec![],
            },
        ]
    }

    #[test]
    fn dmenu_filters_navigates_selects_and_frees_surface() {
        let mut state = AppState::new(Config::default());
        let mut ext = LauncherExtension::new();
        assert!(ext.surfaces().is_empty());

        {
            let mut ctx = ShellContext::new(&mut state);
            let res = ext.on_ipc(
                "dmenu-open",
                &[
                    "Display > ".into(),
                    "Extend Right\nNew clean workspace (WS 2)\nTi\u{1ebf}ng Vi\u{1ec7}t c\u{f3} d\u{1ea5}u\n".into(),
                ],
                &mut ctx,
            );
            assert!(matches!(res, IpcResult::Handled { ok: true, .. }));
        }
        assert_eq!(ext.surfaces().len(), 1);
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::ImeInput {
                    surface_id: SURFACE_ID.into(),
                    ime: ImeEvent::Commit("vi\u{1ec7}t".into()),
                },
                &mut ctx,
            );
            ext.on_event(&key(KEY_RETURN, None, false), &mut ctx);
            assert_eq!(
                ctx.actions,
                vec![ShellAction::DmenuReply {
                    selected: Some("Ti\u{1ebf}ng Vi\u{1ec7}t c\u{f3} d\u{1ea5}u".into()),
                }]
            );
        }
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn dmenu_cancels_on_escape_and_focus_loss() {
        let mut state = AppState::new(Config::default());
        let mut ext = LauncherExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc(
                "dmenu-open",
                &["Test > ".into(), "Alpha\nBeta\n".into()],
                &mut ctx,
            );
            ext.on_event(&key(KEY_ESCAPE, None, false), &mut ctx);
            assert_eq!(
                ctx.actions,
                vec![ShellAction::DmenuReply { selected: None }]
            );
        }
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn dmenu_paste_and_rapid_edit_shortcuts_preserve_graphemes_and_key_order() {
        let mut state = AppState::new(Config::default());
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = LauncherExtension::new();
        ext.on_ipc(
            "dmenu-open",
            &["Choose".into(), "pear\ncherry".into()],
            &mut ctx,
        );
        ext.on_event(&key(b'v'.into(), None, true), &mut ctx);
        assert_eq!(
            ctx.actions,
            vec![ShellAction::RequestClipboardPaste {
                surface_id: SURFACE_ID.into()
            }]
        );
        ctx.actions.clear();
        for event in [
            key(KEY_BACKSPACE, None, false),
            key(KEY_HOME, None, false),
            key(KEY_DELETE, None, false),
            key(b'a'.into(), None, true),
            key(b'c'.into(), None, true),
        ] {
            ext.on_event(&event, &mut ctx);
        }
        assert!(
            ctx.actions.is_empty(),
            "edit keys wait for the pending paste"
        );
        ext.on_event(
            &SystemEvent::ClipboardTextPasted {
                surface_id: SURFACE_ID.into(),
                text: "xpear \u{1f469}\u{200d}\u{1f4bb}".into(),
            },
            &mut ctx,
        );
        assert_eq!(
            ctx.actions,
            vec![ShellAction::SetClipboardText("pear ".into())]
        );
        assert!(ext.is_open());
    }

    #[test]
    fn launcher_queries_activate_panels_and_wallpapers_without_external_ipc() {
        let mut state = AppState::new(Config::default());
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = LauncherExtension::new();
        ext.set_apps_for_test(Vec::new());
        let open = |ext: &mut LauncherExtension, ctx: &mut ShellContext, args: &[&str]| {
            ext.on_ipc(
                "launcher-open",
                &args.iter().map(|q| q.to_string()).collect::<Vec<_>>(),
                ctx,
            );
        };
        open(&mut ext, &mut ctx, &["/pan", "control", "center"]);
        assert!(ext
            .filtered
            .iter()
            .any(|row| matches!(row.kind, ItemKind::Panel("cc"))));
        ext.on_event(&key(KEY_RETURN, None, false), &mut ctx);
        assert_eq!(
            ctx.actions.pop(),
            Some(ShellAction::InvokeCommand {
                cmd: "cc-open".into(),
                args: vec![]
            })
        );
        open(&mut ext, &mut ctx, &["/emoji", "fire"]);
        assert!(ext.filtered.is_empty());
        let path = PathBuf::from("/photos/Sunrise.jpg");
        open(&mut ext, &mut ctx, &[]);
        ext.set_wallpapers_for_test(vec![path.clone()]);
        ext.on_event(
            &SystemEvent::ImeInput {
                surface_id: SURFACE_ID.into(),
                ime: ImeEvent::Commit("/wall sunrise".into()),
            },
            &mut ctx,
        );
        ext.on_event(&key(KEY_RETURN, None, false), &mut ctx);
        assert!(
            matches!(ctx.actions.pop(), Some(ShellAction::RequestWallpaperLoad { path: selected, .. }) if selected == path)
        );
        assert!(!ext.is_open());
    }

    #[test]
    fn app_launcher_supports_categories_grid_toggle_and_calculator() {
        let mut config = Config::default();
        config.layout.preset = kaze_core::LayoutPreset::Island;
        let mut state = AppState::new(config);
        state.offline_mode = true;
        let mut ext = LauncherExtension::new();
        let mut apps = sample_apps();
        if let Some(first) = apps.first_mut() {
            first.icon = "firefox".into();
        }
        ext.set_apps_for_test(apps);

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc("launcher-toggle", &[], &mut ctx);
            assert_eq!(ext.filtered.len(), 2);

            let list_height = ext.surfaces()[0].height;
            assert!(!ext.is_grid_mode());
            ext.on_event(&key(b'g'.into(), None, true), &mut ctx);
            assert!(ext.is_grid_mode());
            let grid = &ext.surfaces()[0];
            assert_ne!(grid.height, list_height);
            for id in ["launcher:row:0", "launcher:row:1"] {
                let tile = grid
                    .hit_targets
                    .iter()
                    .find(|hit| hit.id == id)
                    .expect("grid tile");
                assert!(grid.commands.iter().any(|command| matches!(
                    command,
                    PaintCmd::Design(kaze_core::surface::DesignPaint::Frame { rect, radii, .. })
                        if *rect == tile.rect && *radii == CornerRadii::uniform(12.0)
                )));
            }
            ext.on_event(&key(b'g'.into(), None, true), &mut ctx);
            assert!(!ext.is_grid_mode());
            assert_eq!(ext.surfaces()[0].height, list_height);

            // Category filter narrows to System.
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: SURFACE_ID.into(),
                    target_id: "launcher:cat:4".into(),
                    button: PointerButton::Left,
                },
                &mut ctx,
            );
            assert_eq!(ext.active_category(), AppCategory::System);
            assert_eq!(ext.filtered.len(), 1);
            assert_eq!(ext.filtered[0].title, "Yazi");

            for (query, expected) in [("=7+4*2", "15"), ("= 500 cm to m", "5")] {
                if !ext.is_open() {
                    ext.on_ipc("launcher-open", &[], &mut ctx);
                }
                for ch in query.bytes() {
                    ext.on_event(
                        &key(ch.into(), Some(&char::from(ch).to_string()), false),
                        &mut ctx,
                    );
                }
                ext.on_event(&key(KEY_RETURN, None, false), &mut ctx);
                assert_eq!(
                    ctx.actions.pop(),
                    Some(ShellAction::SetClipboardText(expected.into()))
                );
                assert!(!ext.is_open());
            }
        }
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn wall_provider_renders_3x2_thumbnails_toggles_and_frees_cache_on_close() {
        let dir = std::env::temp_dir().join(format!("kaze-launcher-wall-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let wps: Vec<PathBuf> = (1..=8)
            .map(|i| {
                let p = dir.join(format!("0{i}-wall.png"));
                fs::write(&p, b"png").expect("write");
                p
            })
            .collect();

        let mut cfg = Config::default();
        cfg.wallpaper.directory = Some(dir.clone());
        let mut state = AppState::new(cfg);
        let mut ext = LauncherExtension::new();
        let mut apps = sample_apps();
        if let Some(first) = apps.first_mut() {
            first.icon = "firefox".into();
        }
        ext.set_apps_for_test(apps);

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc("launcher-toggle", &[], &mut ctx);
            let spec = ext.surfaces().pop().expect("apps list");
            assert!(spec
                .commands
                .iter()
                .any(|c| matches!(c, PaintCmd::ThemeIcon { rect, .. } if rect.w == 28.0)));
            ext.on_ipc("launcher-open", &["/wall".into()], &mut ctx);
            assert!(ctx
                .actions
                .contains(&ShellAction::SettingsLoadThumbnails(dir.clone())));
            let thumb: Arc<[u8]> = Arc::from(vec![255u8; 4 * 4 * 4]);
            let batch = wps
                .iter()
                .map(|p| (p.clone(), 4u32, 4u32, Arc::clone(&thumb)))
                .collect();
            ext.on_event(
                &SystemEvent::SettingsThumbnails {
                    directory: dir.clone(),
                    images: batch,
                },
                &mut ctx,
            );
            let wall_spec = ext.surfaces().pop().expect("wall grid");
            assert_eq!(
                wall_spec
                    .commands
                    .iter()
                    .filter(|c| matches!(c, PaintCmd::Image { .. }))
                    .count(),
                6
            );
            assert!(wall_spec
                .hit_targets
                .iter()
                .any(|h| h.id == "launcher:wall:dynamic"));
            ext.on_ipc("launcher-toggle", &[], &mut ctx);
            assert!(!ext.is_open());
            assert_eq!(ext.wall_thumbnails.capacity(), 0);
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
