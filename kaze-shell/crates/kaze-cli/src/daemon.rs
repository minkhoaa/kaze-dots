mod compositor;
mod plugins;
mod settings;
mod theming;
mod wallpaper;

use calloop::channel;
use calloop::generic::Generic;
use calloop::signals::{Signal, Signals};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction, RegistrationToken};
use calloop_wayland_source::WaylandSource;
use compositor::WmRuntime;
use kaze_core::desktop::scan_applications;
use kaze_core::layout::{layout_state_path, load_persisted_preset, save_persisted_preset};
use kaze_core::solar::evaluate_solar_now;
use kaze_core::{
    resolve_keyboard_alias, AppState, ClockTime, Config, DirtyFlags, IpcResult, KazeExtension,
    LayoutPreset, NotificationItem, NotificationUrgency, OsdKind, ResolvedPalette, SettingsStore,
    ShellAction, ShellContext, SystemEvent,
};
use kaze_ext_bar::BarExtension;
use kaze_ext_canvas::CanvasExtension;
use kaze_ext_capture::CaptureExtension;
use kaze_ext_cc::ControlCenterExtension;
use kaze_ext_clipboard::{default_clipboard_store_path, ClipboardExtension};
use kaze_ext_corners::CornersExtension;
use kaze_ext_dock::DockExtension;
use kaze_ext_idle::IdleExtension;
use kaze_ext_island::IslandExtension;
use kaze_ext_launcher::{desktop as launcher_desktop, LauncherExtension};
use kaze_ext_notify::NotifyExtension;
use kaze_ext_osd::OsdExtension;
use kaze_ext_polkit::PolkitExtension;
use kaze_ext_session::SessionMenuExtension;
use kaze_ext_settings::SettingsExtension;
use kaze_ext_switcher::SwitcherExtension;
use kaze_ext_tray::TrayExtension;
use kaze_ext_wallpaper::{expand_tilde, validate_wallpaper_file, WallpaperExtension};
use kaze_ipc::{default_socket_path, IpcRequest, IpcResponder, IpcResponse, IpcServer};
use kaze_plugin_rt::{Command as PluginCommand, PluginStore};
use kaze_sys::calendar::{next_reminder_fire, ReminderKey};
use kaze_sys::hooks::HookRequest;
use kaze_sys::screentime::ScreenTimeTracker;
use kaze_sys::{backlight, SysCommand, SysHandle};
use kaze_ui::UiState;
use kaze_wm::{Kind as WmKind, WmAction};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use plugins::Plugins;
use settings::SettingsJobs;
use smithay_client_toolkit::reexports::client::Connection;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::io::{FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use theming::{ThemeJobs, ThemeResult};
use wallpaper::{WallpaperJobs, WallpaperResult};

enum WatchNotice {
    Config,
    Backlight,
    AudioSocket,
    PipewireSocket,
    Applications,
    Plugins,
    Calendar,
}

#[derive(Default)]
struct WatchTargets {
    config_symlink: Mutex<Option<PathBuf>>,
    calendars: Mutex<HashSet<PathBuf>>,
}

struct SharedWatcher {
    watcher: RecommendedWatcher,
    fixed: HashSet<PathBuf>,
}

impl SharedWatcher {
    fn watch_fixed(&mut self, dir: &Path, mode: RecursiveMode) -> notify::Result<()> {
        self.watcher.watch(dir, mode)?;
        self.fixed.insert(dir.to_path_buf());
        Ok(())
    }
}

fn can_map_while_locking(id: &str, mode: kaze_core::KeyboardMode) -> bool {
    mode == kaze_core::KeyboardMode::None || id == kaze_core::surface::SETTINGS_SURFACE
}

struct Daemon {
    loop_handle: LoopHandle<'static, Self>,
    loop_signal: LoopSignal,
    wayland_conn: Connection,
    ui: UiState,
    state: AppState,
    config_path: PathBuf,
    settings_path: Option<PathBuf>,
    settings_jobs: SettingsJobs,
    plugins: Plugins,
    event_tx: channel::Sender<SystemEvent>,
    layout_state_file: Option<PathBuf>,
    last_persisted_layout: Option<LayoutPreset>,
    backlight_dir: Option<PathBuf>,
    theme_jobs: ThemeJobs,
    theme_tx: channel::Sender<ThemeResult>,
    theme_responder: Option<IpcResponder>,
    extensions: Vec<Box<dyn KazeExtension>>,
    wm: WmRuntime,
    config_reload_armed: bool,
    timers: HashMap<String, RegistrationToken>,
    pending_dmenu: Option<IpcResponder>,
    pending_wallpaper_set: Option<IpcResponder>,
    wallpaper_jobs: WallpaperJobs,
    wallpaper_tx: channel::Sender<WallpaperResult>,
    pending_capture_reply: Option<IpcResponder>,
    sys: Option<SysHandle>,
    fs_watcher: Option<SharedWatcher>,
    watched_symlink_dir: Option<PathBuf>,
    watch_targets: Arc<WatchTargets>,
    calendar_watch_dirs: HashSet<PathBuf>,
    children: Vec<Child>,
    active_lock_pid: Option<u32>,
    lock_spawn_pending: bool,
    lock_committed: bool,
    pre_lock_dnd: Option<bool>,
    lock_pipe_token: Option<RegistrationToken>,
    lock_hook_depth: u32,
    resume_waiting_for_unlock: bool,
    pending_resume_canvas: Option<(IpcRequest, IpcResponder)>,
    hook_depth: u32,
    screentime: ScreenTimeTracker,
    screentime_idle: bool,
    fired_cal_reminders: HashSet<ReminderKey>,
    next_internal_notification_id: u32,
    open_overlays: BTreeSet<String>,
}

const OVERLAY_MENU_GROUP: &[&str] = &[
    "tray:menu",
    "bar:winmenu",
    "dock:menu",
    "session:main",
    "cc:main",
    "launcher:main",
    "clipboard:main",
];

fn open_overlay_menus(extensions: &[Box<dyn KazeExtension>]) -> BTreeSet<String> {
    let mut open = BTreeSet::new();
    for ext in extensions {
        for spec in ext.surfaces() {
            if OVERLAY_MENU_GROUP.contains(&spec.id.as_str()) {
                open.insert(spec.id);
            }
        }
    }
    open
}

fn enforce_overlay_mutual_exclusion(
    extensions: &mut [Box<dyn KazeExtension>],
    state: &mut AppState,
    prev_open: &mut BTreeSet<String>,
) -> (DirtyFlags, Vec<ShellAction>) {
    let current = open_overlay_menus(extensions);
    let newly_opened: Vec<String> = current.difference(prev_open).cloned().collect();
    let keep = newly_opened.last().cloned();
    let to_close: Vec<String> = if let Some(keep_id) = keep {
        current
            .iter()
            .filter(|id| *id != &keep_id)
            .cloned()
            .collect()
    } else if current.len() > 1 {
        let keep_id = current.iter().next_back().cloned();
        current
            .iter()
            .filter(|id| Some((*id).clone()) != keep_id)
            .cloned()
            .collect()
    } else {
        Vec::new()
    };

    let mut dirty = DirtyFlags::NONE;
    let mut actions = Vec::new();
    if !to_close.is_empty() {
        let mut ctx = ShellContext::new(state);
        for surface_id in to_close {
            let ev = SystemEvent::SurfaceClosed { surface_id };
            for ext in extensions.iter_mut() {
                dirty |= ext.on_event(&ev, &mut ctx);
            }
        }
        dirty |= ctx.dirty;
        actions.extend(ctx.actions);
    }
    *prev_open = open_overlay_menus(extensions);
    (dirty, actions)
}

const CAPTURE_TIMEOUT: &str = "capture:screencopy-timeout";
const RESUME_CANVAS_TIMEOUT: &str = "canvas:resume-timeout";
const OVERLAY_CLOSE_TIMER: &str = "ui:overlay-close";
const CALENDAR_REMINDER: &str = "cal:reminder";

fn opens_canvas(cmd: &str) -> bool {
    matches!(
        cmd,
        "canvas-edit" | "canvas-edit-toggle" | "canvas-edit-open"
    )
}

fn resolve_reloaded_layout(
    current_cfg: LayoutPreset,
    new_cfg: LayoutPreset,
    current_active: LayoutPreset,
    last_persisted: Option<LayoutPreset>,
    disk_persisted: Option<LayoutPreset>,
) -> Option<LayoutPreset> {
    let target = if current_cfg != new_cfg {
        Some(new_cfg)
    } else if disk_persisted != last_persisted {
        Some(disk_persisted.unwrap_or(new_cfg))
    } else {
        None
    };
    target.filter(|preset| *preset != current_active)
}

fn calendar_reminder_delay(fire: u64, now: SystemTime) -> Duration {
    (std::time::UNIX_EPOCH + Duration::from_secs(fire))
        .duration_since(now)
        .unwrap_or_default()
}

fn due_calendar_notifications(
    state: &AppState,
    now: u64,
    fired: &mut HashSet<ReminderKey>,
) -> Vec<ShellAction> {
    let mut actions = Vec::new();
    if !state.config.calendar.enabled {
        return actions;
    }
    let lead = state.config.calendar.reminder_lead_mins;
    while let Some(rem) = next_reminder_fire(&state.calendar, now, lead, fired)
        .filter(|rem| rem.fire_epoch_secs <= now)
    {
        fired.insert(rem.key);
        let remaining = rem.start_epoch_secs.saturating_sub(now as i64);
        actions.push(ShellAction::SendNotification {
            app_name: "kaze-calendar".into(),
            summary: rem.title,
            transient: false,
            body: match remaining {
                ..=0 => "Calendar reminder".into(),
                1..=59 => format!("Starts in {remaining}s"),
                _ => format!("Starts in {}m", remaining / 60),
            },
        });
    }
    actions
}

fn internal_notification(
    next_id: &mut u32,
    app_name: String,
    summary: String,
    body: String,
    transient: bool,
) -> NotificationItem {
    let id = 0x8000_0000 | *next_id;
    *next_id = (id.wrapping_add(1)) & 0x7fff_ffff;
    NotificationItem {
        id,
        app_name,
        summary,
        body,
        app_icon: String::new(),
        urgency: NotificationUrgency::Normal,
        actions: Vec::new(),
        expire_timeout_ms: 3000,
        resident: false,
        transient,
        sync_tag: None,
        timestamp_epoch_secs: epoch_secs_now(),
        progress_value: None,
    }
}

fn epoch_secs_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Daemon {
    fn sync_wave2_services(&mut self) {
        let now = Instant::now();
        self.screentime
            .configure(&self.state.config.screentime, now);
        self.state.screentime = self.screentime.snapshot(now);
        self.sync_calendar_watches();
        if let Some(ref sys) = self.sys {
            sys.send(SysCommand::ConfigureWeather {
                cfg: self.state.config.weather.clone(),
                offline_mode: self.state.offline_mode,
            });
        }
        self.configure_calendar();
    }

    fn configure_calendar(&self) {
        if let Some(sys) = &self.sys {
            sys.send(SysCommand::ConfigureCalendar {
                cfg: self.state.config.calendar.clone(),
                offline_mode: self.state.offline_mode,
            });
        }
    }

    fn sync_calendar_watches(&mut self) {
        let Some(watcher) = &mut self.fs_watcher else {
            return;
        };
        let cfg = &self.state.config.calendar;
        let mut dirs = HashSet::new();
        let mut targets = HashSet::new();
        if cfg.enabled {
            for path in cfg
                .vdir_paths
                .iter()
                .map(|raw| kaze_sys::calendar::vdir_path(raw))
            {
                let Ok(path) = std::path::absolute(path) else {
                    continue;
                };
                if path.is_dir() {
                    dirs.insert(path.clone());
                }
                // Watch replacement of a vdir or creation of a missing path component too.
                if let Some(parent) = path.ancestors().skip(1).find(|p| p.is_dir()) {
                    dirs.insert(parent.to_path_buf());
                }
                targets.insert(path);
            }
        }
        if let Ok(mut paths) = self.watch_targets.calendars.lock() {
            *paths = targets;
        }
        for dir in self.calendar_watch_dirs.difference(&dirs) {
            if !watcher.fixed.contains(dir) && self.watched_symlink_dir.as_ref() != Some(dir) {
                let _ = watcher.watcher.unwatch(dir);
            }
        }
        dirs.retain(|dir| {
            watcher.fixed.contains(dir)
                || self.watched_symlink_dir.as_ref() == Some(dir)
                || watcher
                    .watcher
                    .watch(dir, RecursiveMode::NonRecursive)
                    .is_ok()
        });
        self.calendar_watch_dirs = dirs;
    }

    fn calendar_sync_now(&self) {
        if let Some(sys) = &self.sys {
            sys.send(if self.state.offline_mode {
                SysCommand::CalendarLocalChanged
            } else {
                SysCommand::CalendarSyncNow
            });
        }
    }

    fn arm_next_calendar_reminder(&mut self) {
        let now = epoch_secs_now();
        let lead = self.state.config.calendar.reminder_lead_mins;
        self.fired_cal_reminders
            .retain(|(_, _, fire)| fire.saturating_add(86400) >= now);
        if self.state.config.calendar.enabled {
            if let Some(rem) =
                next_reminder_fire(&self.state.calendar, now, lead, &self.fired_cal_reminders)
            {
                let wait = calendar_reminder_delay(rem.fire_epoch_secs, SystemTime::now());
                self.schedule_named_timer(CALENDAR_REMINDER.into(), wait);
                return;
            }
        }
        self.cancel_named_timer(CALENDAR_REMINDER);
    }

    fn fire_hook(
        &self,
        event: &str,
        old: Option<String>,
        new: Option<String>,
        value: Option<String>,
    ) {
        if let Some(sys) = &self.sys {
            for cmd in self.state.config.hooks.commands_for(event).take(32) {
                sys.send(SysCommand::RunHook(HookRequest {
                    command: cmd.to_string(),
                    timeout_secs: self.state.config.hooks.timeout_secs,
                    event: event.to_string(),
                    old: old.clone(),
                    new: new.clone(),
                    value: value.clone(),
                    depth: self.hook_depth,
                }));
            }
        }
    }

    fn with_hook_depth(&mut self, depth: u32, f: impl FnOnce(&mut Self)) {
        let previous = self.hook_depth;
        self.hook_depth = previous.max(depth);
        f(self);
        self.hook_depth = previous;
    }

    fn init_extensions(&mut self) {
        let mut ctx = ShellContext::new(&mut self.state);
        for ext in &mut self.extensions {
            ext.on_init(&mut ctx);
        }
        let actions = std::mem::take(&mut ctx.actions);
        let dirty = ctx.dirty | DirtyFlags::ALL;
        self.execute_actions(actions);
        self.sync_ui_surfaces(dirty);
    }

    fn dispatch_system_event(&mut self, event: SystemEvent) {
        if matches!(&event, SystemEvent::TimerFired { id } if id == OVERLAY_CLOSE_TIMER) {
            self.ui.expire_closing_overlays();
            self.sync_overlay_close_timer();
            let _ = self.wayland_conn.flush();
            return;
        }
        if matches!(
            event,
            SystemEvent::ScreencopyReady { .. } | SystemEvent::ScreencopyFailed { .. }
        ) {
            self.cancel_named_timer(CAPTURE_TIMEOUT);
        }
        let mut wallpaper_updated_palette = false;
        let event = match event {
            SystemEvent::WallpaperReady {
                path,
                palette,
                buffers,
            } => {
                let prev_wall = self
                    .state
                    .wallpaper_path
                    .as_ref()
                    .map(|p| p.display().to_string());
                let next_wall = path.display().to_string();
                self.state.wallpaper_path = Some(path.clone());
                if prev_wall.as_deref() != Some(next_wall.as_str()) {
                    self.fire_hook(
                        "wallpaper_changed",
                        prev_wall,
                        Some(next_wall.clone()),
                        Some(next_wall),
                    );
                }
                if let Some(pal) = palette {
                    self.state.palette = *pal;
                    self.state.refresh_design();
                    if let Err(err) = self.apply_templates() {
                        eprintln!("kaze-shell: dynamic wallpaper template apply failed: {err}");
                    }
                    wallpaper_updated_palette = true;
                }
                if let Some(resp) = self.pending_wallpaper_set.take() {
                    resp.send(&IpcResponse::ok(path.display().to_string()));
                }
                SystemEvent::WallpaperReady {
                    path,
                    palette: None,
                    buffers,
                }
            }
            SystemEvent::WallpaperFailed { error } => {
                if let Some(resp) = self.pending_wallpaper_set.take() {
                    resp.send(&IpcResponse::err(error.clone()));
                }
                SystemEvent::WallpaperFailed { error }
            }
            SystemEvent::ScreencopyReady {
                request_id,
                frames,
                mut windows,
            } => {
                if windows.is_empty() {
                    windows = self
                        .wm
                        .backend
                        .windows(&self.state.monitors)
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| self.state.windows.clone());
                }
                SystemEvent::ScreencopyReady {
                    request_id,
                    frames,
                    windows,
                }
            }
            other => other,
        };

        match &event {
            SystemEvent::OutputAdded(info) | SystemEvent::OutputUpdated(info) => {
                self.state.outputs.insert(info.name.clone(), info.clone());
            }
            SystemEvent::OutputRemoved { name } => {
                self.state.outputs.remove(name);
            }
            SystemEvent::CompositorSynced {
                monitors,
                workspaces,
                active_workspace_id,
                focused_monitor,
            } => {
                self.state.monitors = monitors.clone();
                self.state.workspaces = workspaces.clone();
                self.state.active_workspace_id = *active_workspace_id;
                self.state.focused_monitor = focused_monitor.clone();
            }
            SystemEvent::WorkspaceChanged { id, .. } => {
                if *id > 0 {
                    self.state.active_workspace_id = *id;
                    if let Some(ref focused) = self.state.focused_monitor {
                        if let Some(mon) =
                            self.state.monitors.iter_mut().find(|m| &m.name == focused)
                        {
                            mon.active_workspace_id = *id;
                        }
                    }
                }
            }
            SystemEvent::FocusedMonitorChanged {
                monitor,
                workspace_id,
            } => {
                self.state.focused_monitor = Some(monitor.clone());
                for mon in &mut self.state.monitors {
                    mon.focused = mon.name == *monitor;
                    if mon.focused {
                        if let Some(ws_id) = workspace_id {
                            if *ws_id > 0 {
                                mon.active_workspace_id = *ws_id;
                                self.state.active_workspace_id = *ws_id;
                            }
                        }
                    }
                }
            }
            SystemEvent::CompositorConnectionChanged { connected } => {
                self.state.compositor_connected = *connected;
                self.state.hypr_connected = *connected && self.state.compositor == WmKind::Hyprland;
            }
            SystemEvent::WaylandCompositorChanged => {
                if self.state.compositor != WmKind::Hyprland
                    || !self.wm.connected
                    || self.state.capabilities.window_preview != self.ui.has_toplevel_capture()
                {
                    self.sync_compositor();
                }
            }
            SystemEvent::ClockTick(clock) => {
                self.state.clock = *clock;
            }
            SystemEvent::ThemeChanged(mode) => {
                let prev_mode = self.state.theme_mode;
                self.state.theme_mode = *mode;
                if prev_mode != *mode {
                    self.state.refresh_design();
                }
                if prev_mode != *mode {
                    self.fire_hook(
                        "theme_mode_changed",
                        Some(prev_mode.as_str().to_string()),
                        Some(mode.as_str().to_string()),
                        Some(mode.as_str().to_string()),
                    );
                }
            }
            SystemEvent::LayoutPresetChanged(preset) => {
                let prev_preset = self.state.layout_preset;
                self.state.layout_preset = *preset;
                if prev_preset != *preset {
                    self.state.refresh_design();
                }
                if prev_preset != *preset {
                    self.fire_hook(
                        "layout_changed",
                        Some(prev_preset.as_str().to_string()),
                        Some(preset.as_str().to_string()),
                        Some(preset.as_str().to_string()),
                    );
                }
            }
            SystemEvent::NetworkChanged(net) => {
                self.state.network = net.clone();
            }
            SystemEvent::BluetoothChanged(bt) => {
                self.state.bluetooth = bt.clone();
            }
            SystemEvent::BatteryChanged(bat) => {
                let prev_pct = self.state.battery.percentage;
                let prev_present = self.state.battery.present;
                let prev_charging = self.state.battery.charging;
                self.state.battery = bat.clone();
                if bat.present && (!prev_present || prev_pct != bat.percentage) {
                    self.fire_hook(
                        "battery_percentage_changed",
                        prev_present.then(|| prev_pct.to_string()),
                        Some(bat.percentage.to_string()),
                        Some(bat.percentage.to_string()),
                    );
                }
                if bat.present && (!prev_present || prev_charging != bat.charging) {
                    self.fire_hook(
                        "ac_state_changed",
                        prev_present
                            .then(|| if prev_charging { "ac" } else { "battery" }.to_string()),
                        Some(if bat.charging { "ac" } else { "battery" }.to_string()),
                        Some(if bat.charging { "ac" } else { "battery" }.to_string()),
                    );
                }
            }
            SystemEvent::NativePlaybackActive(active) => {
                if let Some(sys) = &self.sys {
                    sys.send(SysCommand::SpectrumNativePlayback(*active));
                }
            }
            SystemEvent::AudioChanged { state, .. } => {
                self.state.audio = state.clone();
            }
            SystemEvent::BacklightChanged { state, .. } => {
                self.state.backlight = state.clone();
            }
            SystemEvent::MediaChanged(media) => {
                self.state.media = media.clone();
            }
            SystemEvent::NotificationsBusStatus { owned } => {
                self.state.notifications_bus_owned = *owned;
            }
            SystemEvent::DndChanged(dnd) => {
                let prev_dnd = self.state.dnd;
                self.state.dnd = *dnd;
                if prev_dnd != *dnd {
                    self.fire_hook(
                        "dnd_changed",
                        Some(if prev_dnd { "on" } else { "off" }.to_string()),
                        Some(if *dnd { "on" } else { "off" }.to_string()),
                        Some(if *dnd { "on" } else { "off" }.to_string()),
                    );
                }
            }
            SystemEvent::NightLightChanged { enabled, temp_k } => {
                self.state.nightlight_enabled = *enabled;
                self.state.nightlight_temp_k = *temp_k;
            }
            SystemEvent::CaffeineChanged(enabled) => {
                self.state.caffeine_enabled = *enabled;
            }
            SystemEvent::ControlCenterChanged(open) => {
                self.state.cc_open = *open;
            }
            SystemEvent::PopoverChanged(open) => {
                self.state.popover_open = *open;
            }
            SystemEvent::TrayBusStatus { owned } => {
                self.state.tray_bus_owned = *owned;
            }
            SystemEvent::TrayMenuVisibility(open) => self.state.tray_menu_open = *open,
            SystemEvent::TrayItemsChanged(items) => {
                self.state.tray_items = items.clone();
            }
            SystemEvent::ConfigReloaded
            | SystemEvent::FrameTick { .. }
            | SystemEvent::PointerClick { .. }
            | SystemEvent::PointerClickAt { .. }
            | SystemEvent::PointerDrag { .. }
            | SystemEvent::PointerScroll { .. }
            | SystemEvent::KeyInput { .. }
            | SystemEvent::ImeInput { .. }
            | SystemEvent::TimerFired { .. }
            | SystemEvent::NotificationReceived(_)
            | SystemEvent::NotificationCloseRequested { .. }
            | SystemEvent::NotificationDismissHistory { .. }
            | SystemEvent::NotificationClearAll
            | SystemEvent::NotificationsCountChanged(_)
            | SystemEvent::TrayMenuLoaded(_)
            | SystemEvent::WallpaperReady { .. }
            | SystemEvent::WallpaperFailed { .. }
            | SystemEvent::SurfaceClosed { .. }
            | SystemEvent::KeyboardFocusLost { .. } => {}
            SystemEvent::ApplicationsChanged => {
                self.state.desktop_apps = scan_applications();
            }
            SystemEvent::UserAccountChanged(acct) => {
                self.state.user_account = acct.clone();
            }
            SystemEvent::OfflineModeChanged(offline) => {
                self.state.offline_mode = *offline;
                if *offline {
                    self.cancel_plugin_jobs(None);
                }
                let _ = self.plugin_command(PluginCommand::Offline(*offline));
                self.sync_wave2_services();
            }
            SystemEvent::ClipboardTextPasted { .. } => {}
            SystemEvent::ClipboardOfferCaptured {
                mime,
                bytes,
                source_is_self,
            } => {
                if !*source_is_self {
                    self.ui.note_clipboard_captured(mime, bytes);
                }
            }
            SystemEvent::PowerProfileChanged(pp) => {
                let prev = self.state.power_profile.active.clone();
                self.state.power_profile = pp.clone();
                if !prev.is_empty() && !pp.active.is_empty() && prev != pp.active {
                    self.fire_hook(
                        "power_profile_changed",
                        Some(prev),
                        Some(pp.active.clone()),
                        Some(pp.active.clone()),
                    );
                }
            }
            SystemEvent::PrivacyChanged(priv_st) => {
                let was_sharing = !self.state.privacy.screenshare_apps.is_empty();
                let is_sharing = !priv_st.screenshare_apps.is_empty();
                let mut next = priv_st.clone();
                if was_sharing != is_sharing {
                    self.wm
                        .backend
                        .hide_on_share(&self.state.config.privacy.hide_on_share, is_sharing);
                    next.noscreenshare_active =
                        is_sharing && self.state.capabilities.dynamic_layout_rules;
                } else {
                    next.noscreenshare_active = self.state.privacy.noscreenshare_active;
                }
                self.state.privacy = next;
            }
            SystemEvent::AudioSpectrum(bars) => {
                self.state.audio_spectrum = bars.clone();
                self.state.audio_spectrum_phase = if bars.is_empty() {
                    0.0
                } else {
                    (self.state.audio_spectrum_phase + 0.52) % std::f32::consts::TAU
                };
            }
            SystemEvent::PowerCapabilitiesChanged(caps) => {
                self.state.power_capabilities = caps.clone();
            }
            // An unauthenticated logind signal must not terminate the lock worker.
            SystemEvent::SessionUnlockRequested => {}
            SystemEvent::IdleTimeout { .. } => {
                self.screentime_idle = true;
                self.state.screentime = self.screentime.set_paused(true, Instant::now());
            }
            SystemEvent::IdleResumed { .. } => {
                self.screentime_idle = false;
                self.state.screentime = self
                    .screentime
                    .set_paused(self.state.session_locked, Instant::now());
            }
            SystemEvent::LockInputReleased => {
                self.finish_lock_request();
                return;
            }
            SystemEvent::SwitcherInputReleased(address) => {
                if !self.lock_spawn_pending && self.active_lock_pid.is_none() {
                    if let Err(err) = self.perform_wm_action(WmAction::Focus(address.clone())) {
                        eprintln!("kaze-shell: switcher focus: {err}");
                    }
                }
                return;
            }
            SystemEvent::PolkitBegin(request)
                if self.lock_spawn_pending || self.active_lock_pid.is_some() =>
            {
                if let Some(sys) = &self.sys {
                    sys.send(SysCommand::PolkitCancel {
                        cookie: request.cookie.clone(),
                    });
                }
                return;
            }
            SystemEvent::PrepareForSleep(true) => {
                self.state.preparing_for_sleep = true;
                self.resume_waiting_for_unlock = false;
                self.cancel_resume_canvas("session preparing for sleep");
                self.ui.cancel_screencopy();
                self.cancel_named_timer(CAPTURE_TIMEOUT);
            }
            SystemEvent::PrepareForSleep(false) => {
                self.state.preparing_for_sleep = false;
                self.resume_waiting_for_unlock =
                    self.lock_spawn_pending || self.active_lock_pid.is_some();
            }
            SystemEvent::SessionLockRequested
            | SystemEvent::PolkitBegin(_)
            | SystemEvent::PolkitCancel { .. }
            | SystemEvent::PolkitPrompt { .. }
            | SystemEvent::PolkitError { .. }
            | SystemEvent::PolkitComplete { .. } => {}
            SystemEvent::LockWorkerCommitted => {
                self.state.session_locked = true;
                self.state.screentime = self.screentime.set_paused(true, Instant::now());
            }
            SystemEvent::LockWorkerExited => {
                self.state.session_locked = false;
                self.state.screentime = self
                    .screentime
                    .set_paused(self.screentime_idle, Instant::now());
            }
            SystemEvent::PolkitBusOwned(owned) => {
                self.state.polkit_bus_owned = *owned;
            }
            SystemEvent::WindowsUpdated {
                windows,
                active_address,
                fullscreen_outputs,
            } => {
                self.state.windows = windows.clone();
                self.state.active_window_address = active_address.clone();
                self.state.fullscreen_outputs = fullscreen_outputs.iter().cloned().collect();
                let live_addrs: std::collections::HashSet<&str> =
                    windows.iter().map(|w| w.address.as_str()).collect();
                self.state
                    .window_mru
                    .retain(|a| live_addrs.contains(a.as_str()));
                if let Some(ref active) = active_address {
                    if live_addrs.contains(active.as_str()) {
                        self.state.window_mru.retain(|a| a != active);
                        self.state.window_mru.insert(0, active.clone());
                    }
                }
                let mut rest: Vec<_> = windows
                    .iter()
                    .filter(|w| !self.state.window_mru.contains(&w.address))
                    .collect();
                rest.sort_by_key(|w| w.focus_history_id);
                for w in rest {
                    self.state.window_mru.push(w.address.clone());
                }
                let active_cls = self.state.active_window().map(|w| {
                    if w.class.is_empty() {
                        w.initial_class.clone()
                    } else {
                        w.class.clone()
                    }
                });
                self.state.screentime = self
                    .screentime
                    .on_focus_change(active_cls.as_deref(), Instant::now());
            }
            SystemEvent::KeyboardLayoutChanged { raw_name, .. } => {
                self.state.keyboard.layout_raw = raw_name.clone();
                self.state.keyboard.layout_label =
                    resolve_keyboard_alias(raw_name, &self.state.config.bar.keyboard_aliases);
            }
            SystemEvent::LockKeysChanged {
                caps_lock,
                num_lock,
                scroll_lock,
            } => {
                self.state.keyboard.caps_lock = *caps_lock;
                self.state.keyboard.num_lock = *num_lock;
                self.state.keyboard.scroll_lock = *scroll_lock;
            }
            SystemEvent::ModifiersChanged {
                caps_lock,
                num_lock,
                scroll_lock,
                ..
            } => {
                if self.state.keyboard.caps_lock != *caps_lock
                    || self.state.keyboard.num_lock != *num_lock
                    || self.state.keyboard.scroll_lock != *scroll_lock
                {
                    self.state.keyboard.caps_lock = *caps_lock;
                    self.state.keyboard.num_lock = *num_lock;
                    self.state.keyboard.scroll_lock = *scroll_lock;
                }
            }
            SystemEvent::WidgetExecOutput {
                instance_id,
                output,
            } => {
                self.state
                    .widget_exec_outputs
                    .insert(instance_id.clone(), output.clone());
            }
            SystemEvent::SettingsThumbnails { .. } => self.finish_settings_thumbnails(),
            SystemEvent::SettingsDiagnostics(_) => self.finish_settings_doctor(),
            SystemEvent::SettingsToolDone {
                refresh_plugins,
                error,
            } => self.finish_settings_tool(*refresh_plugins, error.clone()),
            SystemEvent::PluginJobDone {
                id,
                ticket,
                action,
                response,
            } => self.plugin_job_done(id, *ticket, action, response),
            SystemEvent::PluginsChanged | SystemEvent::PluginMatches { .. } => {}
            SystemEvent::SettingsOpenRequested { .. }
            | SystemEvent::SurfaceResized { .. }
            | SystemEvent::SettingsStatus { .. } => {}
            SystemEvent::SysmonUpdated(s) => {
                self.state.sysmon = s.clone();
            }
            SystemEvent::WeatherUpdated(w) => {
                self.state.weather = w.clone();
            }
            SystemEvent::ScreenTimeUpdated(st) => {
                self.state.screentime = st.clone();
            }
            SystemEvent::CalendarUpdated(c) => {
                self.state.calendar = c.clone();
                self.arm_next_calendar_reminder();
            }
            SystemEvent::PointerEnter { .. }
            | SystemEvent::PointerLeave { .. }
            | SystemEvent::PointerMotion { .. }
            | SystemEvent::PointerRelease { .. }
            | SystemEvent::WindowPreviewReady { .. }
            | SystemEvent::OsdRequested(_)
            | SystemEvent::IslandStyleChanged
            | SystemEvent::OutputsPowerChanged
            | SystemEvent::ScreencopyReady { .. }
            | SystemEvent::ScreencopyFailed { .. } => {}
        }
        match &event {
            SystemEvent::TimerFired { id } => {
                if id == RESUME_CANVAS_TIMEOUT {
                    self.cancel_resume_canvas("session lock or sleep active");
                }
                if id == CAPTURE_TIMEOUT {
                    if let Some(request_id) = self.ui.cancel_screencopy() {
                        let _ = self.wayland_conn.flush();
                        self.dispatch_system_event(SystemEvent::ScreencopyFailed {
                            request_id,
                            error: "compositor did not deliver the screencopy".into(),
                        });
                    }
                }
                self.wallpaper_timer(id);
                self.plugin_timer(id);
            }
            SystemEvent::OutputAdded(_)
            | SystemEvent::OutputRemoved { .. }
            | SystemEvent::OutputUpdated(_) => {
                if self.state.compositor != WmKind::Hyprland || !self.wm.connected {
                    self.sync_compositor();
                }
                self.sync_wallpaper_slideshow();
            }
            SystemEvent::WindowsUpdated { .. } => self.sync_wallpaper_slideshow(),
            _ => {}
        }
        if matches!(&event, SystemEvent::TimerFired { id } if compositor::DOCK_SETTLE_TIMERS.iter().any(|(timer, _)| id == timer))
        {
            if self.wm.connected && self.dock_tracks_overlap() {
                self.refresh_window_geometry();
            }
        } else if matches!(&event, SystemEvent::TimerFired { id } if id == "kaze:solar") {
            self.state.nightlight_manual_override = false;
            self.sync_solar_schedule(true);
        } else if matches!(&event, SystemEvent::TimerFired { id } if id == CALENDAR_REMINDER) {
            let actions = due_calendar_notifications(
                &self.state,
                epoch_secs_now(),
                &mut self.fired_cal_reminders,
            );
            self.execute_actions(actions);
            self.arm_next_calendar_reminder();
        }
        if self.state.cc_open && matches!(&event, SystemEvent::ClockTick(_)) {
            self.state.screentime = self.screentime.snapshot(Instant::now());
        }

        let prev_unread = self.state.unread_notifications;
        let prev_cc_open = self.state.cc_open;
        let mut dirty = DirtyFlags::NONE;
        let mut actions = Vec::new();
        {
            let mut ctx = ShellContext::new(&mut self.state);
            for ext in &mut self.extensions {
                dirty |= ext.on_event(&event, &mut ctx);
            }
            dirty |= ctx.dirty;
            actions.extend(ctx.actions);
        }

        if matches!(
            event,
            SystemEvent::OutputAdded(_)
                | SystemEvent::OutputUpdated(_)
                | SystemEvent::OutputRemoved { .. }
        ) && self.pending_wallpaper_set.is_some()
        {
            if let Some(path) = self.wallpaper_jobs.latest_path().cloned() {
                actions
                    .retain(|action| !matches!(action, ShellAction::RequestWallpaperLoad { .. }));
                self.request_wallpaper(
                    path,
                    self.wallpaper_outputs(false),
                    self.state.config.wallpaper.dynamic_palette,
                );
            }
        }
        self.execute_actions(actions);
        self.settle_overlay_exclusion(&mut dirty);
        if !matches!(event, SystemEvent::ControlCenterChanged(_))
            && self.state.cc_open != prev_cc_open
        {
            self.dispatch_system_event(SystemEvent::ControlCenterChanged(self.state.cc_open));
        }
        if !matches!(event, SystemEvent::PopoverChanged(_)) {
            self.sync_popover_state();
        }
        if !dirty.is_empty() {
            self.sync_ui_surfaces(dirty);
        }
        if wallpaper_updated_palette {
            self.dispatch_system_event(SystemEvent::ThemeChanged(self.state.theme_mode));
        }

        if !matches!(event, SystemEvent::NotificationsCountChanged(_))
            && self.state.unread_notifications != prev_unread
        {
            self.dispatch_system_event(SystemEvent::NotificationsCountChanged(
                self.state.unread_notifications,
            ));
        }
        if matches!(event, SystemEvent::NotificationClearAll) {
            self.ui.trim_render_memory();
        }
        if matches!(
            event,
            SystemEvent::PrepareForSleep(false) | SystemEvent::LockWorkerExited
        ) {
            self.finish_resume_canvas();
        }
    }

    fn finish_resume_canvas(&mut self) {
        if self.state.preparing_for_sleep
            || self.lock_spawn_pending
            || self.active_lock_pid.is_some()
        {
            return;
        }
        self.resume_waiting_for_unlock = false;
        if let Some((req, responder)) = self.pending_resume_canvas.take() {
            self.cancel_named_timer(RESUME_CANVAS_TIMEOUT);
            self.handle_ipc(req, responder);
        }
    }

    fn cancel_resume_canvas(&mut self, reason: &str) {
        if let Some((_, responder)) = self.pending_resume_canvas.take() {
            self.cancel_named_timer(RESUME_CANVAS_TIMEOUT);
            responder.send(&IpcResponse::err(reason));
        }
    }

    fn sync_overlay_close_timer(&mut self) {
        if let Some(deadline) = self.ui.overlay_deadline() {
            if !self.timers.contains_key(OVERLAY_CLOSE_TIMER) {
                self.schedule_named_timer(
                    OVERLAY_CLOSE_TIMER.into(),
                    deadline.saturating_duration_since(Instant::now()),
                );
            }
        } else {
            self.cancel_named_timer(OVERLAY_CLOSE_TIMER);
        }
    }

    fn active_popover_open(&self) -> bool {
        self.state.cc_open
            || self.state.tray_menu_open
            || self.extensions.iter().any(|ext| {
                ext.surfaces().iter().any(|spec| {
                    matches!(
                        spec.id.as_str(),
                        "launcher:main"
                            | "clipboard:main"
                            | "session:main"
                            | "dock:menu"
                            | "bar:winmenu"
                            | "switcher"
                            | "polkit:modal"
                            | "tray:menu"
                            | "cc:main"
                    )
                })
            })
    }

    fn settle_overlay_exclusion(&mut self, dirty: &mut DirtyFlags) {
        let (ex_dirty, ex_actions) = enforce_overlay_mutual_exclusion(
            &mut self.extensions,
            &mut self.state,
            &mut self.open_overlays,
        );
        *dirty |= ex_dirty;
        if !ex_actions.is_empty() {
            self.execute_actions(ex_actions);
        }
    }

    fn sync_popover_state(&mut self) {
        let next = self.active_popover_open();
        if next != self.state.popover_open {
            self.dispatch_system_event(SystemEvent::PopoverChanged(next));
        }
    }

    fn sync_ui_surfaces(&mut self, dirty: DirtyFlags) {
        let mut specs = Vec::new();
        for ext in &self.extensions {
            specs.extend(ext.surfaces());
        }
        if self.lock_spawn_pending || self.active_lock_pid.is_some() {
            specs.retain(|s| can_map_while_locking(&s.id, s.keyboard_interactivity));
        }
        let has_capture_surface = specs
            .iter()
            .any(|s| s.id.starts_with("capture:") || s.id.starts_with("picker:"));
        self.ui.sync_surfaces(
            specs,
            dirty,
            !self.lock_spawn_pending
                && self.active_lock_pid.is_none()
                && !self.state.session_locked
                && !self.state.preparing_for_sleep,
        );
        self.sync_overlay_close_timer();
        let _ = self.wayland_conn.flush();
        if dirty.contains(DirtyFlags::CAPTURE) && !has_capture_surface {
            kaze_core::trim_glibc_heap();
        }
    }

    fn execute_actions(&mut self, actions: Vec<ShellAction>) {
        for action in actions {
            match action {
                ShellAction::Wm(action) => {
                    if let Err(err) = self.perform_wm_action(action) {
                        eprintln!("kaze-shell: compositor action: {err}");
                    }
                }
                ShellAction::FocusAfterSwitcher(address) => {
                    // Hyprland acknowledges focus requests but ignores them while the
                    // exclusive layer still owns the seat. Wait for layer teardown.
                    self.sync_ui_surfaces(DirtyFlags::SWITCHER | DirtyFlags::LAYOUT);
                    self.ui
                        .wait_for_switcher_release(&self.wayland_conn, address);
                    let _ = self.wayland_conn.flush();
                }
                ShellAction::SpawnCommand { program, args } => {
                    self.spawn_child(&program, &args);
                }
                ShellAction::SpawnDetachedApp { program, args } => {
                    self.spawn_detached_scope(&program, &args);
                }
                ShellAction::ApplyTemplates => {
                    if let Err(err) = self.apply_templates() {
                        eprintln!("kaze-shell: template apply failed: {err}");
                    }
                }
                ShellAction::ReloadConfig => {
                    let _ = self.reload_config();
                }
                ShellAction::SyncSurfaces => {
                    self.sync_ui_surfaces(DirtyFlags::ALL);
                }
                ShellAction::ScheduleTimer { id, after_ms } => {
                    self.schedule_named_timer(id, Duration::from_millis(after_ms));
                }
                ShellAction::CancelTimer { id } => {
                    self.cancel_named_timer(&id);
                }
                ShellAction::AudioStepVolume(delta) => {
                    self.send_osd_command(SysCommand::AudioStepVolume(delta), OsdKind::Volume);
                }
                ShellAction::AudioSetVolume(pct) => {
                    self.send_osd_command(SysCommand::AudioSetVolume(pct), OsdKind::Volume);
                }
                ShellAction::AudioToggleMute => {
                    self.send_osd_command(SysCommand::AudioToggleMute, OsdKind::Volume);
                }
                ShellAction::AudioToggleMicMute => {
                    self.send_osd_command(SysCommand::AudioToggleMicMute, OsdKind::Mic);
                }
                ShellAction::BacklightStep(delta) => {
                    self.send_osd_command(SysCommand::BacklightStep(delta), OsdKind::Brightness);
                }
                ShellAction::BacklightSet(pct) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::BacklightSet(pct));
                    }
                }
                ShellAction::MediaCommand(cmd) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::MediaCommand(cmd));
                    }
                }
                ShellAction::MediaSeek(seek) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::MediaSeek(seek));
                    }
                }
                ShellAction::IslandStyleChanged => {
                    self.dispatch_system_event(SystemEvent::IslandStyleChanged)
                }
                ShellAction::WifiToggle => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::WifiToggle);
                    }
                }
                ShellAction::BluetoothToggle => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::BluetoothToggle);
                    }
                }
                ShellAction::SetNightLight { enabled, temp_k } => {
                    self.apply_nightlight(enabled, temp_k);
                }
                ShellAction::SetCaffeine(enabled) => {
                    self.apply_caffeine(enabled);
                }
                ShellAction::ThemeModeToggle => {
                    if let Err(err) = self.toggle_theme_mode() {
                        eprintln!("kaze-shell: theme toggle template apply failed: {err}");
                    }
                }
                ShellAction::LayoutCycle => {
                    let next = self.state.layout_preset.next();
                    let _ = self.apply_layout_preset(next, true);
                }
                ShellAction::ToggleControlCenter => {
                    self.invoke_extension_ipc("cc-toggle", &[]);
                }
                ShellAction::SystemPower(action) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::SystemPower(action));
                    }
                }
                ShellAction::RefreshPowerCapabilities => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::RefreshPowerCapabilities);
                    }
                }
                ShellAction::NotifyClosed { id, reason } => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::NotifyClosed { id, reason });
                    }
                }
                ShellAction::NotifyActionInvoked { id, action_key } => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::NotifyActionInvoked { id, action_key });
                    }
                }
                ShellAction::DismissHistoryNotification(id) => {
                    self.dispatch_system_event(SystemEvent::NotificationDismissHistory { id });
                }
                ShellAction::SetDnd(dnd) => {
                    self.dispatch_system_event(SystemEvent::DndChanged(dnd));
                }
                ShellAction::ClearNotifications => {
                    self.dispatch_system_event(SystemEvent::NotificationClearAll);
                }
                ShellAction::TrayActivate {
                    service,
                    object_path,
                    x,
                    y,
                    secondary,
                } => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::TrayActivate {
                            service,
                            object_path,
                            x,
                            y,
                            secondary,
                        });
                    }
                }
                ShellAction::TrayOpenMenu { service, menu_path } => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::TrayOpenMenu { service, menu_path });
                    }
                }
                ShellAction::TrayMenuVisibility(open) => {
                    self.dispatch_system_event(SystemEvent::TrayMenuVisibility(open));
                }
                ShellAction::TrayMenuClick {
                    service,
                    menu_path,
                    item_id,
                } => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::TrayMenuClick {
                            service,
                            menu_path,
                            item_id,
                        });
                    }
                }
                ShellAction::RequestWallpaperLoad {
                    path,
                    outputs,
                    extract_palette,
                } => {
                    let full_layout = self.state.config.wallpaper.fill_mode
                        == kaze_core::config::WallpaperFillMode::Span
                        || self.wallpaper_jobs.latest_path().is_some();
                    let outputs = if full_layout {
                        self.wallpaper_outputs(false)
                    } else {
                        outputs
                    };
                    self.request_wallpaper(path, outputs, extract_palette);
                }
                ShellAction::ClearWallpaper => self.clear_wallpapers(),
                ShellAction::DmenuReply { selected } => {
                    if let Some(responder) = self.pending_dmenu.take() {
                        match selected {
                            Some(line) => responder.send(&IpcResponse::ok(line)),
                            None => responder.send(&IpcResponse::err("cancelled")),
                        }
                    }
                }
                ShellAction::RunHook {
                    event,
                    old,
                    new,
                    value,
                } => {
                    self.fire_hook(&event, old, new, value);
                }
                ShellAction::SetClipboardText(text) => {
                    self.ui.set_clipboard_selection(
                        "text/plain;charset=utf-8".into(),
                        text.into_bytes(),
                    );
                    self.pump_clipboard_pipes();
                    let _ = self.wayland_conn.flush();
                }
                ShellAction::SetClipboardSelection { mime, bytes } => {
                    self.ui.set_clipboard_selection(mime, bytes);
                    self.pump_clipboard_pipes();
                    let _ = self.wayland_conn.flush();
                }
                ShellAction::RequestClipboardPaste { surface_id } => {
                    let text = if self.sys.is_some() {
                        self.ui.request_clipboard_paste_text(&surface_id)
                    } else {
                        Some(String::new())
                    };
                    if let Some(text) = text {
                        self.dispatch_system_event(SystemEvent::ClipboardTextPasted {
                            surface_id,
                            text,
                        });
                    } else {
                        self.pump_clipboard_pipes();
                        let _ = self.wayland_conn.flush();
                    }
                }
                ShellAction::SetPowerProfile(prof) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::SetPowerProfile(prof));
                    }
                }
                ShellAction::SetBrightnessMonitor { monitor, pct } => {
                    self.apply_monitor_brightness(&monitor, pct);
                }
                ShellAction::AudioSetDefaultSink(name) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::AudioSetDefaultSink(name));
                    }
                }
                ShellAction::AudioSetDefaultSource(name) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::AudioSetDefaultSource(name));
                    }
                }
                ShellAction::AudioSetStreamVolume { index, pct } => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::AudioSetStreamVolume { index, pct });
                    }
                }
                ShellAction::AudioSetStreamMute { index, muted } => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::AudioSetStreamMute { index, muted });
                    }
                }
                ShellAction::AudioSetSpectrumSubscribed(count) => {
                    if count > 0 {
                        self.state.spectrum_subscribers.insert("ipc".to_string());
                    } else {
                        self.state.spectrum_subscribers.remove("ipc");
                    }
                    let effective = count.max(self.state.spectrum_subscribers.len());
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::AudioSetSpectrumSubscribers {
                            count: effective,
                            fps: self.state.config.audio.spectrum_frame_rate,
                        });
                    }
                }
                ShellAction::SetSpectrumSubscriber { owner, active } => {
                    if active {
                        self.state.spectrum_subscribers.insert(owner);
                    } else {
                        self.state.spectrum_subscribers.remove(&owner);
                    }
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::AudioSetSpectrumSubscribers {
                            count: self.state.spectrum_subscribers.len(),
                            fps: self.state.config.audio.spectrum_frame_rate,
                        });
                    }
                }
                ShellAction::SetSysmonSubscriber { owner, active } => {
                    if active {
                        self.state.sysmon_subscribers.insert(owner);
                    } else {
                        self.state.sysmon_subscribers.remove(&owner);
                    }
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::SetSysmonSubscribers(
                            self.state.sysmon_subscribers.len(),
                        ));
                    }
                }
                ShellAction::RunWidgetExec {
                    instance_id,
                    command,
                } => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::RunWidgetExec {
                            instance_id,
                            command,
                        });
                    }
                }
                ShellAction::SettingsOpen(target) => {
                    if self.ui.has_xdg_shell() {
                        self.dispatch_system_event(SystemEvent::SettingsOpenRequested { target });
                    }
                }
                ShellAction::SettingsEdit(edit) => self.edit_settings(edit),
                ShellAction::SettingsPreview(edit) => self.preview_setting(edit),
                ShellAction::SettingsUndo => self.undo_settings(),
                ShellAction::SettingsRefreshStatus => self.sync_settings_status(None),
                ShellAction::SettingsDoctor => self.run_settings_doctor(),
                ShellAction::SettingsRunTool { args } => self.run_settings_tool(args),
                ShellAction::SettingsLoadThumbnails(path) => self.load_settings_thumbnails(path),
                ShellAction::PluginAction { id, action, args } => {
                    let _ = self.plugin_command(PluginCommand::Action { id, action, args });
                }
                ShellAction::PluginSearch { id, query } => {
                    let _ = self.plugin_command(PluginCommand::Search { id, query });
                }
                ShellAction::InvokeCommand { cmd, args } => match cmd.as_str() {
                    "overview-backdrop" => {
                        self.set_overview_backdrop(!self.ui.overview_backdrop_enabled());
                    }
                    "offline-mode-toggle" => {
                        self.dispatch_system_event(SystemEvent::OfflineModeChanged(
                            !self.state.offline_mode,
                        ));
                    }
                    _ => self.invoke_extension_ipc(&cmd, &args),
                },
                ShellAction::PersistSetting { key, value_toml } => {
                    if let Some(ref sp) = self.settings_path {
                        if let Err(err) =
                            SettingsStore::set_override(&self.config_path, sp, &key, &value_toml)
                        {
                            eprintln!("kaze-shell: persist setting '{key}' failed: {err}");
                        } else {
                            let _ = self.reload_config();
                        }
                    }
                }
                ShellAction::PersistCanvasWidgets(widgets) => {
                    if let Some(ref sp) = self.settings_path {
                        if let Err(err) =
                            SettingsStore::set_canvas_widgets(&self.config_path, sp, &widgets)
                        {
                            eprintln!("kaze-shell: persist canvas widgets failed: {err}");
                        } else {
                            self.state.config.canvas.widgets = widgets;
                        }
                    }
                }
                ShellAction::ConfigureIdleTimeouts(stages) => {
                    self.ui.configure_idle_timeouts(&stages);
                    let _ = self.wayland_conn.flush();
                }
                ShellAction::SetOutputsDpms(on) => {
                    let changed = std::mem::replace(&mut self.state.outputs_dpms_off, !on) == on;
                    if !self.ui.set_outputs_dpms(on) && self.wm.connected {
                        let _ = self.wm.backend.output_power(on);
                    }
                    let _ = self.wayland_conn.flush();
                    if changed {
                        self.dispatch_system_event(SystemEvent::OutputsPowerChanged);
                    }
                }
                ShellAction::ReleaseSleepInhibitor => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::ReleaseSleepInhibitor);
                    }
                }
                ShellAction::LockSession => {
                    self.request_lock_worker();
                }
                ShellAction::PolkitSubmitPassword {
                    cookie,
                    user,
                    password,
                } => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::PolkitSubmitPassword {
                            cookie,
                            user,
                            password: zeroize::Zeroizing::new(password),
                        });
                    }
                }
                ShellAction::PolkitCancel { cookie } => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::PolkitCancel { cookie });
                    }
                }
                ShellAction::RequestScreencopy { request_id, output } => {
                    // Commit capture-layer teardown before asking for new pixels.
                    self.sync_ui_surfaces(DirtyFlags::CAPTURE);
                    // Compare the actual frame against the current physical mode, not the
                    // potentially stale logical layer size from wl_output/xdg-output.
                    let monitors = self.wm.backend.capture_monitors().unwrap_or_default();
                    if let Err(err) =
                        self.ui
                            .request_screencopy(request_id, output.as_deref(), &monitors)
                    {
                        if let Some(resp) = self.pending_capture_reply.take() {
                            resp.send(&IpcResponse::err(err.clone()));
                        }
                        self.dispatch_system_event(SystemEvent::ScreencopyFailed {
                            request_id,
                            error: err,
                        });
                    } else {
                        self.schedule_named_timer(CAPTURE_TIMEOUT.into(), Duration::from_secs(5));
                        let _ = self.wayland_conn.flush();
                    }
                }
                ShellAction::CaptureReply { text } => {
                    if let Some(resp) = self.pending_capture_reply.take() {
                        match text {
                            Some(t) => resp.send(&IpcResponse::ok(t)),
                            None => resp.send(&IpcResponse::err("cancelled")),
                        }
                    }
                }
                ShellAction::SendNotification {
                    app_name,
                    summary,
                    body,
                    transient,
                } => {
                    let item = internal_notification(
                        &mut self.next_internal_notification_id,
                        app_name,
                        summary,
                        body,
                        transient,
                    );
                    self.dispatch_system_event(SystemEvent::NotificationReceived(item));
                }
                ShellAction::RequestWindowPreviews {
                    request_id,
                    windows,
                } => {
                    self.ui.request_window_previews(
                        request_id,
                        &windows,
                        self.state.config.switcher.max_preview_width,
                    );
                    let _ = self.wayland_conn.flush();
                }
                ShellAction::NetworkRequestScan => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::NetworkRequestScan);
                    }
                }
                ShellAction::WifiConnect { ssid, password } => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::WifiConnect { ssid, password });
                    }
                }
                ShellAction::WifiDisconnect => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::WifiDisconnect);
                    }
                }
                ShellAction::WifiForget(ssid) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::WifiForget(ssid));
                    }
                }
                ShellAction::VpnToggle(uuid) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::VpnToggle(uuid));
                    }
                }
                ShellAction::BluetoothSetDiscovery(active) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::BluetoothSetDiscovery(active));
                    }
                }
                ShellAction::BluetoothPair(path) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::BluetoothPair(path));
                    }
                }
                ShellAction::BluetoothTrust { path, trusted } => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::BluetoothTrust { path, trusted });
                    }
                }
                ShellAction::BluetoothConnect(path) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::BluetoothConnect(path));
                    }
                }
                ShellAction::BluetoothDisconnect(path) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::BluetoothDisconnect(path));
                    }
                }
                ShellAction::BluetoothRemove(path) => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::BluetoothRemove(path));
                    }
                }
                ShellAction::WeatherRefresh => {
                    if let Some(ref sys) = self.sys {
                        sys.send(SysCommand::WeatherRefresh);
                    }
                }
                ShellAction::ScreenTimeReset => {
                    let st = self.screentime.reset(Instant::now());
                    self.dispatch_system_event(SystemEvent::ScreenTimeUpdated(st));
                }
                ShellAction::CalendarSyncNow => self.calendar_sync_now(),
            }
        }
    }

    fn send_osd_command(&mut self, command: SysCommand, kind: OsdKind) {
        if let Some(sys) = &self.sys {
            sys.send(command);
        }
        let available = match kind {
            OsdKind::Volume => self.state.audio.available,
            OsdKind::Mic => !self.state.audio.source_name.is_empty(),
            OsdKind::Brightness => self.state.backlight.present,
            _ => true,
        };
        if !available || self.sys.is_none() {
            self.dispatch_system_event(SystemEvent::OsdRequested(kind));
        }
    }

    fn schedule_named_timer(&mut self, id: String, duration: Duration) {
        self.cancel_named_timer(&id);
        let timer = Timer::from_duration(duration);
        let fired_id = id.clone();
        if let Ok(token) = self.loop_handle.insert_source(timer, move |_, _, daemon| {
            daemon.timers.remove(&fired_id);
            daemon.dispatch_system_event(SystemEvent::TimerFired {
                id: fired_id.clone(),
            });
            TimeoutAction::Drop
        }) {
            self.timers.insert(id, token);
        }
    }

    fn cancel_named_timer(&mut self, id: &str) {
        if let Some(token) = self.timers.remove(id) {
            self.loop_handle.remove(token);
        }
    }

    fn spawn_child(&mut self, program: &str, args: &[String]) {
        self.reap_children();
        let executable = if program == "kaze-shell" {
            std::env::current_exe().unwrap_or_else(|_| PathBuf::from(program))
        } else {
            PathBuf::from(program)
        };
        match Command::new(executable)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => self.children.push(child),
            Err(err) => eprintln!("kaze-shell: failed spawning '{program}': {err}"),
        }
    }

    /// Launches user apps in a separate systemd user scope so restarting `kaze-shell.service`
    /// never terminates windows opened from the bar or launcher.
    fn spawn_detached_scope(&mut self, program: &str, args: &[String]) {
        self.reap_children();
        let mut scope_args = vec![
            "--user".to_string(),
            "--scope".to_string(),
            "--quiet".to_string(),
            "--".to_string(),
            program.to_string(),
        ];
        scope_args.extend(args.iter().cloned());
        match Command::new("systemd-run")
            .args(&scope_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => self.children.push(child),
            Err(_) => self.spawn_setsid(program, args),
        }
    }

    fn spawn_setsid(&mut self, program: &str, args: &[String]) {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // SAFETY: `setsid` is async-signal-safe and detaches the launched app into its own session.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        match cmd.spawn() {
            Ok(child) => self.children.push(child),
            Err(err) => eprintln!("kaze-shell: failed spawning detached '{program}': {err}"),
        }
    }

    fn reap_children(&mut self) {
        let mut lock_exited = false;
        self.children.retain_mut(|child| {
            let pid = child.id();
            match child.try_wait() {
                Ok(None) => true,
                Ok(Some(_)) => {
                    if self.active_lock_pid == Some(pid) {
                        lock_exited = true;
                    }
                    false
                }
                Err(err) => {
                    if self.active_lock_pid == Some(pid) && err.raw_os_error() != Some(libc::ECHILD)
                    {
                        true
                    } else {
                        lock_exited |= self.active_lock_pid == Some(pid);
                        false
                    }
                }
            }
        });
        if lock_exited {
            self.handle_lock_worker_exit();
        }
    }

    fn handle_lock_worker_exit(&mut self) {
        if let Some(token) = self.lock_pipe_token.take() {
            self.loop_handle.remove(token);
        }
        if self.active_lock_pid.take().is_some() {
            let depth = std::mem::take(&mut self.lock_hook_depth);
            self.with_hook_depth(depth, |daemon| {
                let committed = std::mem::take(&mut daemon.lock_committed);
                daemon.dispatch_system_event(SystemEvent::LockWorkerExited);
                if committed {
                    if let Some(prev_dnd) = daemon.pre_lock_dnd.take() {
                        daemon.dispatch_system_event(SystemEvent::DndChanged(prev_dnd));
                    }
                    daemon.fire_hook("session_unlocked", None, None, None);
                }
            });
            self.sync_ui_surfaces(DirtyFlags::LAYOUT);
            self.ui.trim_render_memory();
        }
    }

    fn request_lock_worker(&mut self) {
        self.reap_children();
        if self.active_lock_pid.is_some() {
            if self.lock_committed {
                self.dispatch_system_event(SystemEvent::LockWorkerCommitted);
            }
            return;
        }
        if self.lock_spawn_pending {
            return;
        }
        self.lock_spawn_pending = true;
        self.lock_hook_depth = self.hook_depth;
        self.ui.release_keyboard_layers_for_lock(&self.wayland_conn);
        self.cancel_named_timer(CAPTURE_TIMEOUT);
        if let Some(request_id) = self.ui.cancel_screencopy() {
            self.dispatch_system_event(SystemEvent::ScreencopyFailed {
                request_id,
                error: "session locking".into(),
            });
        }
        let _ = self.wayland_conn.flush();
    }

    fn finish_lock_request(&mut self) {
        if std::mem::take(&mut self.lock_spawn_pending) {
            if let Err(err) = self.spawn_lock_worker() {
                eprintln!("kaze-shell: failed spawning lock-worker: {err}");
                self.lock_hook_depth = 0;
                self.sync_ui_surfaces(DirtyFlags::LAYOUT);
                self.finish_resume_canvas();
            }
        }
    }

    fn spawn_lock_worker(&mut self) -> std::io::Result<()> {
        let exe = std::env::current_exe()?;
        let (parent_sock, child_sock) = UnixStream::pair()?;
        parent_sock.set_nonblocking(true)?;
        let presentation = kaze_core::greeter::AuthPresentation::from_state(&self.state);
        kaze_lock::send_auth_presentation(&parent_sock, &presentation);
        let child_raw = child_sock.into_raw_fd();

        let cfg = &self.state.config.lockscreen;
        let mut args = vec![
            "lock-worker".to_string(),
            "--ipc-fd".to_string(),
            child_raw.to_string(),
            "--pam-service".to_string(),
            cfg.pam_service.clone(),
            "--grace-secs".to_string(),
            cfg.grace_secs.to_string(),
            "--bg".to_string(),
            cfg.background_color.clone(),
            "--font".to_string(),
            self.state.config.bar.font.clone(),
            "--sans-font".to_string(),
            self.state.config.theme.font.clone(),
            "--clock-font".to_string(),
            self.state.config.theme.clock_font.clone(),
            "--font-scale".to_string(),
            format!("{:.2}", self.state.effective_font_scale),
        ];
        args.extend(["--config".into(), self.config_path.display().to_string()]);
        if self.state.config.canvas.enabled && self.state.config.canvas.show_lockscreen_widgets {
            args.extend([
                "--canvas-theme-mode".into(),
                self.state.theme_mode.as_str().into(),
            ]);
            if let Some(primary) = self
                .state
                .focused_monitor
                .as_ref()
                .filter(|name| !self.state.is_output_excluded(name))
            {
                args.extend(["--canvas-primary".into(), primary.clone()]);
            }
            for name in self
                .state
                .outputs
                .keys()
                .filter(|name| !self.state.is_output_excluded(name))
            {
                let id = self.state.monitor_id(name);
                if &id != name {
                    args.extend(["--canvas-monitor-id".into(), name.clone(), id]);
                }
            }
        }
        if !self.state.user_account.username.is_empty() {
            args.push("--username".into());
            args.push(self.state.user_account.username.clone());
        }
        if !self.state.user_account.real_name.is_empty() {
            args.push("--real-name".into());
            args.push(self.state.user_account.real_name.clone());
        }
        if let Some(ref avatar) = self.state.user_account.icon_path {
            args.push("--avatar".into());
            args.push(avatar.display().to_string());
        }
        if let Some(ref wall) = self.state.wallpaper_path {
            args.push("--wallpaper".into());
            args.push(wall.display().to_string());
        }
        if !cfg.fprintd {
            args.push("--no-fprintd".into());
        }
        if !cfg.media_keys {
            args.push("--no-media-keys".into());
        }
        if !cfg.blur {
            args.push("--no-blur".into());
        }
        if self.state.config.accessibility.high_contrast {
            args.push("--high-contrast".into());
        }

        let mut cmd = if std::env::var_os("INVOCATION_ID").is_some() {
            // A new process session alone does not escape the daemon unit's stop timeout.
            let mut cmd = Command::new("systemd-run");
            cmd.args([
                "--user",
                "--scope",
                "--quiet",
                "--slice=session.slice",
                "--",
            ])
            .arg(exe);
            cmd
        } else {
            Command::new(exe)
        };
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        // SAFETY: `setsid` and `fcntl(F_SETFD)` are async-signal-safe; clears FD_CLOEXEC only in child.
        unsafe {
            cmd.pre_exec(move || {
                let flags = libc::fcntl(child_raw, libc::F_GETFD);
                if libc::setsid() < 0
                    || flags < 0
                    || libc::fcntl(child_raw, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }

        let spawned = cmd.spawn();
        // SAFETY: parent always closes its copy of `child_raw` after fork/exec.
        unsafe {
            drop(OwnedFd::from_raw_fd(child_raw));
        }

        let child = spawned?;
        self.active_lock_pid = Some(child.id());
        self.lock_committed = false;
        self.children.push(child);

        if let Some(old_token) = self.lock_pipe_token.take() {
            self.loop_handle.remove(old_token);
        }
        let pid = self.active_lock_pid;
        let mut message = [0; kaze_lock::LOCK_COMMITTED.len()];
        let mut read = 0;
        let source = Generic::new(parent_sock, Interest::READ, Mode::Level);
        match self
            .loop_handle
            .insert_source(source, move |_, sock, daemon| {
                if daemon.active_lock_pid != pid {
                    return Ok(PostAction::Remove);
                }
                let mut extra = [0];
                let buffer = if read < message.len() {
                    &mut message[read..]
                } else {
                    &mut extra
                };
                match (&**sock).read(buffer) {
                    Ok(0) => {}
                    Ok(n) if read < message.len() => {
                        read += n;
                        if read == message.len() && message == kaze_lock::LOCK_COMMITTED {
                            daemon.lock_committed = true;
                            daemon.with_hook_depth(daemon.lock_hook_depth, |daemon| {
                                if daemon.state.config.lockscreen.dnd {
                                    daemon.pre_lock_dnd = Some(daemon.state.dnd);
                                    if !daemon.state.dnd {
                                        daemon.dispatch_system_event(SystemEvent::DndChanged(true));
                                    }
                                }
                                daemon.fire_hook("session_locked", None, None, None);
                                daemon.dispatch_system_event(SystemEvent::LockWorkerCommitted);
                            });
                        }
                        return Ok(PostAction::Continue);
                    }
                    Ok(_) => return Ok(PostAction::Continue),
                    Err(err)
                        if matches!(
                            err.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                        ) =>
                    {
                        return Ok(PostAction::Continue);
                    }
                    Err(err) => eprintln!("kaze-shell: lock-worker acknowledgement: {err}"),
                }
                // The worker holds the peer through the compositor's unlock roundtrip.
                // Watch EOF even after the initial lock acknowledgement.
                daemon.lock_pipe_token = None;
                daemon.handle_lock_worker_exit();
                Ok(PostAction::Remove)
            }) {
            Ok(token) => self.lock_pipe_token = Some(token),
            Err(err) => eprintln!("kaze-shell: failed watching lock-worker acknowledgement: {err}"),
        }
        Ok(())
    }

    fn apply_layout_preset(&mut self, preset: LayoutPreset, persist: bool) -> Result<(), String> {
        if persist {
            if let Some(ref path) = self.layout_state_file {
                if let Err(err) = save_persisted_preset(path, preset) {
                    eprintln!("kaze-shell: failed persisting layout preset: {err}");
                } else {
                    self.last_persisted_layout = Some(preset);
                }
            }
        }
        self.push_compositor_layout(preset);
        self.dispatch_system_event(SystemEvent::LayoutPresetChanged(preset));
        self.refresh_compositor_blur();
        Ok(())
    }

    fn push_compositor_layout(&self, preset: LayoutPreset) {
        if let Err(err) = self.wm.backend.apply_layout(preset) {
            eprintln!("kaze-shell: applying compositor layout geometry failed: {err}");
        }
    }

    fn apply_nightlight(&mut self, enabled: bool, temp_k: u32) {
        let clamped = temp_k.clamp(2500, 6500);
        let _applied_native = self.ui.set_nightlight(enabled, clamped);
        let _ = self.wayland_conn.flush();
        self.dispatch_system_event(SystemEvent::NightLightChanged {
            enabled,
            temp_k: clamped,
        });
    }

    fn apply_monitor_brightness(&mut self, monitor: &str, pct: u8) {
        let clamped = pct.clamp(1, 100);
        if monitor == "all" || monitor == "internal" {
            if let Some(ref sys) = self.sys {
                sys.send(SysCommand::BacklightSet(clamped));
            }
        }
        if monitor != "internal" {
            if let Some(ref sys) = self.sys {
                sys.send(SysCommand::DdcSetBrightness {
                    monitor: monitor.to_string(),
                    pct: clamped,
                    cfg: self.state.config.brightness.clone(),
                });
            }
        }
    }

    fn sync_solar_schedule(&mut self, apply_now: bool) {
        let loc = self.state.config.location.clone();
        if !loc.auto_nightlight && !loc.auto_brightness && !self.state.nightlight_auto {
            self.cancel_named_timer("kaze:solar");
            return;
        }
        let tr = evaluate_solar_now(
            loc.lat,
            loc.lon,
            &loc.fallback_sunrise,
            &loc.fallback_sunset,
        );
        if (apply_now || !self.state.nightlight_manual_override)
            && (loc.auto_nightlight || self.state.nightlight_auto)
        {
            if tr.is_daytime {
                self.apply_nightlight(loc.day_temp_k < 6500, loc.day_temp_k);
            } else {
                self.apply_nightlight(true, loc.night_temp_k);
            }
        }
        if loc.auto_brightness && !self.state.nightlight_manual_override {
            let target_pct = if tr.is_daytime {
                loc.day_brightness
            } else {
                loc.night_brightness
            };
            self.apply_monitor_brightness("all", target_pct);
        }
        self.schedule_named_timer("kaze:solar".to_string(), tr.next_transition_in);
    }

    fn apply_caffeine(&mut self, enabled: bool) {
        let _ = self.ui.set_caffeine(enabled);
        let _ = self.wayland_conn.flush();
        if let Some(ref sys) = self.sys {
            sys.send(SysCommand::SetCaffeineInhibit(enabled));
        }
        self.dispatch_system_event(SystemEvent::CaffeineChanged(enabled));
    }

    fn invoke_extension_ipc(&mut self, cmd: &str, args: &[String]) {
        if opens_canvas(cmd)
            && (self.state.preparing_for_sleep
                || self.lock_spawn_pending
                || self.active_lock_pid.is_some())
        {
            return;
        }
        let prev_cc_open = self.state.cc_open;
        let mut dirty = DirtyFlags::NONE;
        let mut actions = Vec::new();
        {
            let mut ctx = ShellContext::new(&mut self.state);
            for ext in &mut self.extensions {
                if let IpcResult::Handled {
                    dirty: ext_dirty, ..
                } = ext.on_ipc(cmd, args, &mut ctx)
                {
                    dirty |= ext_dirty | ctx.dirty;
                    break;
                }
            }
            actions.extend(ctx.actions);
        }
        self.execute_actions(actions);
        self.settle_overlay_exclusion(&mut dirty);
        if self.state.cc_open != prev_cc_open {
            self.dispatch_system_event(SystemEvent::ControlCenterChanged(self.state.cc_open));
        }
        self.sync_popover_state();
        if !dirty.is_empty() {
            self.sync_ui_surfaces(dirty);
        }
    }

    fn pump_clipboard_pipes(&mut self) {
        let Some(ref sys) = self.sys else {
            return;
        };
        for read_job in self.ui.drain_clipboard_pipe_reads() {
            sys.send(SysCommand::ReadClipboardPipe {
                mime: read_job.mime,
                fd: read_job.fd,
                max_bytes: read_job.max_bytes,
                source_is_self: read_job.source_is_self,
                paste_surface_id: read_job.paste_surface_id,
            });
        }
        for write_job in self.ui.drain_clipboard_pipe_writes() {
            sys.send(SysCommand::WriteClipboardFd {
                fd: write_job.fd,
                bytes: write_job.bytes,
            });
        }
    }

    fn reload_config(&mut self) -> Result<(), String> {
        match Config::load_layered(&self.config_path, self.settings_path.as_deref()) {
            Ok(new_cfg) => {
                if let Some(sys) = &self.sys {
                    sys.send(SysCommand::RefreshUserAccount);
                }
                let persisted_layout = self
                    .layout_state_file
                    .as_deref()
                    .and_then(load_persisted_preset);
                let reloaded_layout = resolve_reloaded_layout(
                    self.state.config.layout.preset,
                    new_cfg.layout.preset,
                    self.state.layout_preset,
                    self.last_persisted_layout,
                    persisted_layout,
                );
                self.last_persisted_layout = persisted_layout;
                if self.state.config == new_cfg
                    && self.state.offline_mode == new_cfg.network.offline_mode
                {
                    if let Some(preset) = reloaded_layout {
                        self.apply_layout_preset(preset, false)?;
                    }
                    return Ok(());
                }
                let mode = if self.state.config.theme.mode == new_cfg.theme.mode {
                    self.state.theme_mode
                } else {
                    new_cfg.theme.mode
                };
                let mode_changed = self.state.theme_mode != mode;
                let offline = new_cfg.network.offline_mode;
                let plugin_mode_changed = self.state.config.plugins != new_cfg.plugins;
                let offline_changed = self.state.offline_mode != offline;
                let new_font_scale = AppState::compute_effective_font_scale(&new_cfg);
                let high_contrast = new_cfg.accessibility.high_contrast;
                let theme_changed = self.state.config.theme.palette != new_cfg.theme.palette
                    || self.state.config.theme.palettes_dir != new_cfg.theme.palettes_dir;
                let new_wallpaper = self.state.config.wallpaper != new_cfg.wallpaper;
                let wallpaper_source_changed =
                    self.state.config.wallpaper.path != new_cfg.wallpaper.path;
                let needs_wallpaper = self.state.config.wallpaper.fill_mode
                    != new_cfg.wallpaper.fill_mode
                    || self.state.config.wallpaper.fill_background
                        != new_cfg.wallpaper.fill_background
                    || self.state.config.wallpaper.enabled != new_cfg.wallpaper.enabled
                    || wallpaper_source_changed
                    || (theme_changed && new_cfg.theme.palette.eq_ignore_ascii_case("dynamic"));
                if theme_changed {
                    self.state.wallpaper_design_seed = None;
                    self.state.palette = ResolvedPalette::load(
                        &new_cfg.theme.palette,
                        new_cfg.theme.palettes_dir.as_deref(),
                    );
                }
                self.ui.set_fonts(
                    &new_cfg.bar.font,
                    &new_cfg.theme.font,
                    &new_cfg.theme.clock_font,
                );
                self.ui.set_accessibility(new_font_scale, high_contrast);
                self.ui
                    .set_reduced_motion(new_cfg.accessibility.reduced_motion);
                self.ui.configure_clipboard(
                    new_cfg.clipboard.ignore_mimes.clone(),
                    new_cfg.clipboard.max_item_bytes,
                    new_cfg.clipboard.persist,
                );
                self.state.config = new_cfg;
                if !mode_changed {
                    self.state.refresh_design();
                }
                self.state.offline_mode = offline;
                self.configure_calendar();
                self.state.effective_font_scale = new_font_scale;
                if mode_changed {
                    self.dispatch_system_event(SystemEvent::ThemeChanged(mode));
                }
                if offline_changed {
                    if offline {
                        self.cancel_plugin_jobs(None);
                    }
                    let _ = self.plugin_command(PluginCommand::Offline(offline));
                }
                if plugin_mode_changed {
                    self.schedule_plugin_refresh();
                }
                if let Some(preset) = reloaded_layout {
                    self.apply_layout_preset(preset, false)?;
                }
                if new_wallpaper {
                    self.reset_wallpaper_slideshow();
                }
                if !self.state.config.wallpaper.enabled {
                    self.clear_wallpapers();
                } else if needs_wallpaper {
                    let path = if wallpaper_source_changed {
                        kaze_ext_wallpaper::resolve_initial_wallpaper_path(
                            &self.state.config.wallpaper,
                        )
                    } else {
                        self.state.wallpaper_path.clone().or_else(|| {
                            kaze_ext_wallpaper::resolve_initial_wallpaper_path(
                                &self.state.config.wallpaper,
                            )
                        })
                    };
                    if let Some(path) = path {
                        self.request_wallpaper(
                            path,
                            self.wallpaper_outputs(false),
                            (wallpaper_source_changed
                                && self.state.config.wallpaper.dynamic_palette)
                                || self
                                    .state
                                    .config
                                    .theme
                                    .palette
                                    .eq_ignore_ascii_case("dynamic"),
                        );
                    } else if wallpaper_source_changed {
                        self.state.wallpaper_path = None;
                        self.clear_wallpapers();
                    }
                }
                if let Err(err) = self.apply_templates() {
                    eprintln!("kaze-shell: template regeneration after reload failed: {err}");
                }
                self.dispatch_system_event(SystemEvent::ConfigReloaded);
                self.sync_ui_surfaces(DirtyFlags::ALL);
                self.sync_solar_schedule(false);
                self.sync_wave2_services();
                kaze_core::trim_glibc_heap();
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    fn handle_ipc(&mut self, req: IpcRequest, responder: IpcResponder) {
        self.with_hook_depth(responder.hook_depth(), |daemon| {
            daemon.dispatch_ipc(req, responder)
        });
    }

    fn dispatch_ipc(&mut self, mut req: IpcRequest, responder: IpcResponder) {
        if req.cmd == "capture"
            && req
                .args
                .first()
                .is_some_and(|arg| matches!(arg.as_str(), "annotate" | "--annotate"))
        {
            req.args.remove(0);
            req.cmd = "annotate".into();
        }
        let canvas = opens_canvas(&req.cmd);
        if req.cmd == "canvas-edit-close" || canvas {
            self.cancel_resume_canvas("canvas edit superseded");
        }
        if canvas || matches!(req.cmd.as_str(), "annotate" | "capture" | "color-picker") {
            if self.active_lock_pid.is_some() {
                self.reap_children();
            }
            if self.state.preparing_for_sleep
                || self.lock_spawn_pending
                || self.active_lock_pid.is_some()
            {
                if canvas && (self.state.preparing_for_sleep || self.resume_waiting_for_unlock) {
                    // IPC, logind and the worker's unlock fence can become ready in any order.
                    self.pending_resume_canvas = Some((req, responder));
                    self.schedule_named_timer(RESUME_CANVAS_TIMEOUT.into(), Duration::from_secs(1));
                } else {
                    responder.send(&IpcResponse::err("session lock or sleep active"));
                }
                return;
            }
        }
        if req.cmd == "dmenu-open" {
            if let Some(prev) = self.pending_dmenu.take() {
                prev.send(&IpcResponse::err("cancelled"));
            }
            self.pending_dmenu = Some(responder);

            let prev_cc_open = self.state.cc_open;
            let mut handled = false;
            let mut dirty = DirtyFlags::NONE;
            let mut actions = Vec::new();
            {
                let mut ctx = ShellContext::new(&mut self.state);
                for ext in &mut self.extensions {
                    if let IpcResult::Handled {
                        ok,
                        dirty: ext_dirty,
                        ..
                    } = ext.on_ipc(&req.cmd, &req.args, &mut ctx)
                    {
                        handled = ok;
                        dirty |= ext_dirty | ctx.dirty;
                        break;
                    }
                }
                actions.extend(ctx.actions);
            }
            self.execute_actions(actions);
            self.settle_overlay_exclusion(&mut dirty);
            if self.state.cc_open != prev_cc_open {
                self.dispatch_system_event(SystemEvent::ControlCenterChanged(self.state.cc_open));
            }
            self.sync_popover_state();
            if !dirty.is_empty() {
                self.sync_ui_surfaces(dirty);
            }
            if !handled {
                if let Some(resp) = self.pending_dmenu.take() {
                    resp.send(&IpcResponse::err("launcher unavailable"));
                }
            }
            return;
        }

        if req.cmd == "color-picker" && !self.ui.has_data_control() {
            responder.send(&IpcResponse::err(
                "Wayland clipboard data control unavailable",
            ));
            return;
        }
        if req.cmd == "capture"
            && req
                .args
                .iter()
                .any(|a| a == "--geom-only" || a == "--save-only")
        {
            if let Some(prev) = self.pending_capture_reply.take() {
                prev.send(&IpcResponse::err("cancelled"));
            }
            self.pending_capture_reply = Some(responder);

            let mut handled = false;
            let mut msg = String::new();
            let mut dirty = DirtyFlags::NONE;
            let mut actions = Vec::new();
            {
                let mut ctx = ShellContext::new(&mut self.state);
                for ext in &mut self.extensions {
                    if let IpcResult::Handled {
                        ok,
                        message,
                        dirty: ext_dirty,
                    } = ext.on_ipc(&req.cmd, &req.args, &mut ctx)
                    {
                        handled = ok;
                        msg = message;
                        dirty |= ext_dirty | ctx.dirty;
                        break;
                    }
                }
                actions.extend(ctx.actions);
            }
            self.execute_actions(actions);
            self.sync_popover_state();
            if !dirty.is_empty() {
                self.sync_ui_surfaces(dirty);
            }
            if !handled {
                if let Some(resp) = self.pending_capture_reply.take() {
                    resp.send(&IpcResponse::err(if msg.is_empty() {
                        "capture failed".into()
                    } else {
                        msg
                    }));
                }
            }
            return;
        }

        match req.cmd.as_str() {
            "theme-apply" | "templates-apply" => {
                let _ = self.queue_template_apply(Some(responder));
                return;
            }
            "theme-undo" => {
                if req.args.len() == 1 {
                    self.queue_template_undo(req.args[0].clone(), responder);
                } else {
                    responder.send(&IpcResponse::err("usage: theme-undo <template_id>"));
                }
                return;
            }
            _ => {}
        }

        if req.cmd == "wallpaper-set" {
            let Some(raw) = req.args.first() else {
                responder.send(&IpcResponse::err(
                    "usage: wallpaper-set <path|color:#RRGGBB>",
                ));
                return;
            };
            let path = expand_tilde(raw);
            if let Err(err) = validate_wallpaper_file(&path) {
                responder.send(&IpcResponse::err(err));
                return;
            }
            let outputs = self.wallpaper_outputs(false);
            if outputs.is_empty() {
                self.state.wallpaper_path = Some(path.clone());
                responder.send(&IpcResponse::ok(format!("queued {}", path.display())));
                return;
            }
            if let Some(prev) = self.pending_wallpaper_set.take() {
                prev.send(&IpcResponse::err("superseded by newer wallpaper-set"));
            }
            self.pending_wallpaper_set = Some(responder);
            self.reset_wallpaper_slideshow();
            self.request_wallpaper(path, outputs, self.state.config.wallpaper.dynamic_palette);
            return;
        }

        let resp = match req.cmd.as_str() {
            "plugins-reload" => {
                self.reload_plugin_ipc(&req.args, responder);
                return;
            }
            "plugin" | "plugins-list" | "plugins-refresh" => self.plugin_ipc(&req.cmd, &req.args),
            "greeter-source" if req.args.is_empty() => IpcResponse::ok_data(
                "public greeter inputs",
                serde_json::json!(kaze_greeter::SyncSource::from_state(&self.state)),
            ),
            "ping" => IpcResponse::ok("pong"),
            "workspace-switch" | "window-focus" | "window-close" => {
                let action = match req.args.as_slice() {
                    [id] if req.cmd == "workspace-switch" => id
                        .parse::<i32>()
                        .ok()
                        .filter(|id| {
                            *id > 0
                                && (self.state.compositor == WmKind::Hyprland
                                    || self.state.workspaces.iter().any(|ws| ws.id == *id))
                        })
                        .map(WmAction::Workspace),
                    [address]
                        if self.state.windows.iter().any(|w| w.address == *address)
                            || (matches!(self.state.compositor, WmKind::Sway | WmKind::Scroll)
                                && address
                                    .strip_prefix("i3:")
                                    .unwrap_or(address)
                                    .parse::<u64>()
                                    .is_ok()) =>
                    {
                        Some(if req.cmd == "window-focus" {
                            WmAction::Focus(address.clone())
                        } else {
                            WmAction::Close(address.clone())
                        })
                    }
                    _ => None,
                };
                match action.map(|action| self.perform_wm_action(action)) {
                    Some(Ok(true)) => IpcResponse::ok("ok"),
                    Some(Err(err)) => IpcResponse::err(err),
                    Some(Ok(false)) => IpcResponse::err("compositor action unavailable"),
                    None => IpcResponse::err("expected a workspace or window id"),
                }
            }
            "wallpaper-transition" => {
                use kaze_core::config::WallpaperTransition;
                match req.args.first().map(|fx| WallpaperTransition::parse(fx)) {
                    Some(Ok(fx)) => {
                        self.state.config.wallpaper.transition = fx;
                        IpcResponse::ok(req.args[0].clone())
                    }
                    Some(Err(err)) => IpcResponse::err(err),
                    None => IpcResponse::err("usage: wallpaper-transition <fx>"),
                }
            }
            "overview-backdrop" => {
                let show = match req.args.first().map(String::as_str) {
                    Some("on") => true,
                    Some("off") => false,
                    Some("toggle") => !self.ui.overview_backdrop_enabled(),
                    _ => {
                        responder.send(&IpcResponse::err(
                            "usage: overview-backdrop <on|off|toggle>",
                        ));
                        return;
                    }
                };
                self.set_overview_backdrop(show);
                IpcResponse::ok(if show { "on" } else { "off" })
            }
            "theme-mode-toggle" => match self.toggle_theme_mode() {
                Ok(mode) => IpcResponse::ok(mode.as_str()),
                Err(err) => IpcResponse::err(err),
            },
            "theme-list" => {
                let names = ResolvedPalette::available_names(
                    self.state.config.theme.palettes_dir.as_deref(),
                );
                IpcResponse::ok_data(names.join("\n"), serde_json::json!(names))
            }
            "theme-set" => {
                let Some(name) = req.args.first() else {
                    responder.send(&IpcResponse::err("usage: theme-set <name|dynamic>"));
                    return;
                };
                let palettes = ResolvedPalette::available_names(
                    self.state.config.theme.palettes_dir.as_deref(),
                );
                let Some(name) = palettes
                    .iter()
                    .find(|candidate| candidate.eq_ignore_ascii_case(name))
                else {
                    responder.send(&IpcResponse::err(format!("unknown theme '{name}'")));
                    return;
                };
                let Some(settings) = self.settings_path.as_deref() else {
                    responder.send(&IpcResponse::err("settings location unavailable"));
                    return;
                };
                let result = SettingsStore::set_override(
                    &self.config_path,
                    settings,
                    "theme.palette",
                    &serde_json::Value::String(name.clone()).to_string(),
                )
                .and_then(|()| self.reload_config());
                match result {
                    Ok(()) => IpcResponse::ok(name),
                    Err(err) => IpcResponse::err(err),
                }
            }
            "reload" => match self.reload_config() {
                Ok(()) => {
                    self.sync_calendar_watches();
                    self.calendar_sync_now();
                    IpcResponse::ok("reloaded")
                }
                Err(err) => IpcResponse::err(err),
            },
            "layout-set" => {
                let Some(name) = req.args.first().map(String::as_str) else {
                    responder.send(&IpcResponse::err(
                        "usage: layout-set <zentui|island|swiss|ghost>",
                    ));
                    return;
                };
                match LayoutPreset::from_name(name) {
                    Some(preset) => match self.apply_layout_preset(preset, true) {
                        Ok(()) => IpcResponse::ok(preset.as_str()),
                        Err(err) => IpcResponse::err(err),
                    },
                    None => IpcResponse::err(format!(
                        "unknown layout preset '{name}' (expected zentui|island|swiss|ghost)"
                    )),
                }
            }
            "layout-next" => {
                let next = self.state.layout_preset.next();
                match self.apply_layout_preset(next, true) {
                    Ok(()) => IpcResponse::ok(next.as_str()),
                    Err(err) => IpcResponse::err(err),
                }
            }
            "layout-list" => {
                let lines: Vec<String> = LayoutPreset::ALL
                    .iter()
                    .map(|p| {
                        let mark = if *p == self.state.layout_preset {
                            "*"
                        } else {
                            " "
                        };
                        format!("{mark} {:<8} {}", p.as_str(), p.label())
                    })
                    .collect();
                IpcResponse::ok(lines.join("\n"))
            }
            "layout-status" => IpcResponse::ok(self.state.layout_preset.as_str()),
            "volume-up" => {
                let step = parse_step(&req.args, 5);
                self.execute_actions(vec![ShellAction::AudioStepVolume(step)]);
                IpcResponse::ok(format!("volume +{step}"))
            }
            "volume-down" => {
                let step = parse_step(&req.args, 5);
                self.execute_actions(vec![ShellAction::AudioStepVolume(-step)]);
                IpcResponse::ok(format!("volume -{step}"))
            }
            "volume-mute" => {
                self.execute_actions(vec![ShellAction::AudioToggleMute]);
                IpcResponse::ok("volume mute toggled")
            }
            "mic-mute" => {
                self.execute_actions(vec![ShellAction::AudioToggleMicMute]);
                IpcResponse::ok("mic mute toggled")
            }
            "brightness-up" => {
                let step = parse_step(&req.args, 5);
                self.execute_actions(vec![ShellAction::BacklightStep(step)]);
                IpcResponse::ok(format!("brightness +{step}"))
            }
            "brightness-down" => {
                let step = parse_step(&req.args, 5);
                self.execute_actions(vec![ShellAction::BacklightStep(-step)]);
                IpcResponse::ok(format!("brightness -{step}"))
            }
            "media" => {
                let action = req
                    .args
                    .first()
                    .map(String::as_str)
                    .unwrap_or("play-pause")
                    .to_string();
                self.execute_actions(vec![ShellAction::MediaCommand(action.clone())]);
                IpcResponse::ok(format!("media {action}"))
            }
            "osd-show" | "osd" => {
                let kind = match req.args.as_slice() {
                    [] => Some(OsdKind::Volume),
                    [kind] => match kind.as_str() {
                        "volume" => Some(OsdKind::Volume),
                        "mic" => Some(OsdKind::Mic),
                        "brightness" => Some(OsdKind::Brightness),
                        "keyboard-layout" => Some(OsdKind::KeyboardLayout),
                        "lock-keys" => Some(OsdKind::LockKeys),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(kind) = kind {
                    self.dispatch_system_event(SystemEvent::OsdRequested(kind));
                    IpcResponse::ok("OSD requested")
                } else {
                    IpcResponse::err(
                        "usage: osd-show [volume|mic|brightness|keyboard-layout|lock-keys]",
                    )
                }
            }
            "dnd-status" => IpcResponse::ok(if self.state.dnd { "on" } else { "off" }),
            "dnd-on" => {
                self.dispatch_system_event(SystemEvent::DndChanged(true));
                IpcResponse::ok("on")
            }
            "dnd-off" => {
                self.dispatch_system_event(SystemEvent::DndChanged(false));
                IpcResponse::ok("off")
            }
            "dnd-toggle" => {
                let next = !self.state.dnd;
                self.dispatch_system_event(SystemEvent::DndChanged(next));
                IpcResponse::ok(if next { "on" } else { "off" })
            }
            "notify-clear" => {
                self.dispatch_system_event(SystemEvent::NotificationClearAll);
                IpcResponse::ok("cleared")
            }
            "nightlight-status" => IpcResponse::ok(if self.state.nightlight_enabled {
                format!("on {}K", self.state.nightlight_temp_k)
            } else {
                "off".into()
            }),
            "nightlight-toggle" => {
                let next = !self.state.nightlight_enabled;
                self.state.nightlight_manual_override = true;
                self.state.nightlight_auto = false;
                self.apply_nightlight(next, self.state.nightlight_temp_k);
                IpcResponse::ok(if next {
                    format!("on {}K", self.state.nightlight_temp_k)
                } else {
                    "off".into()
                })
            }
            "nightlight-set" => match req.args.first().map(String::as_str) {
                Some("auto") => {
                    self.state.nightlight_auto = true;
                    self.state.nightlight_manual_override = false;
                    self.sync_solar_schedule(true);
                    IpcResponse::ok(if self.state.nightlight_enabled {
                        format!("auto {}K", self.state.nightlight_temp_k)
                    } else {
                        "auto day".into()
                    })
                }
                Some("off" | "0" | "false") => {
                    self.state.nightlight_auto = false;
                    self.state.nightlight_manual_override = true;
                    self.apply_nightlight(false, self.state.nightlight_temp_k);
                    IpcResponse::ok("off")
                }
                Some("on" | "true") => {
                    self.state.nightlight_auto = false;
                    self.state.nightlight_manual_override = true;
                    self.apply_nightlight(true, self.state.nightlight_temp_k);
                    IpcResponse::ok(format!("on {}K", self.state.nightlight_temp_k))
                }
                Some(raw) => match raw.trim_end_matches(['K', 'k']).parse::<u32>() {
                    Ok(temp_k) => {
                        self.state.nightlight_auto = false;
                        self.state.nightlight_manual_override = true;
                        let enabled = temp_k < 6500;
                        self.apply_nightlight(enabled, temp_k);
                        IpcResponse::ok(if enabled {
                            format!("on {}K", self.state.nightlight_temp_k)
                        } else {
                            "off".into()
                        })
                    }
                    Err(_) => IpcResponse::err("usage: nightlight-set <on|off|auto|2500..6500>"),
                },
                None => IpcResponse::err("usage: nightlight-set <on|off|auto|2500..6500>"),
            },
            "brightness-set" => {
                let Some(target) = req.args.first().map(String::as_str) else {
                    responder.send(&IpcResponse::err(
                        "usage: brightness-set <mon|all> <1..=100>",
                    ));
                    return;
                };
                let Some(pct) = req.args.get(1).and_then(|v| v.parse::<u8>().ok()) else {
                    responder.send(&IpcResponse::err(
                        "usage: brightness-set <mon|all> <1..=100>",
                    ));
                    return;
                };
                self.state.nightlight_manual_override = true;
                self.apply_monitor_brightness(target, pct);
                IpcResponse::ok(format!("{target} {}%", pct.clamp(1, 100)))
            }
            "power-profile-status" => IpcResponse::ok_data(
                if self.state.power_profile.available {
                    self.state.power_profile.active.clone()
                } else {
                    "unavailable".into()
                },
                serde_json::to_value(&self.state.power_profile).unwrap_or(serde_json::Value::Null),
            ),
            "power-profile-set" => {
                let Some(prof) = req.args.first().cloned() else {
                    responder.send(&IpcResponse::err(
                        "usage: power-profile-set <power-saver|balanced|performance>",
                    ));
                    return;
                };
                if let Some(ref sys) = self.sys {
                    sys.send(SysCommand::SetPowerProfile(prof.clone()));
                }
                IpcResponse::ok(prof)
            }
            "power-profile-next" => {
                let profiles = if self.state.power_profile.available_profiles.is_empty() {
                    vec![
                        "power-saver".to_string(),
                        "balanced".to_string(),
                        "performance".to_string(),
                    ]
                } else {
                    self.state.power_profile.available_profiles.clone()
                };
                let cur_idx = profiles
                    .iter()
                    .position(|p| p == &self.state.power_profile.active)
                    .unwrap_or(0);
                let next = profiles[(cur_idx + 1) % profiles.len()].clone();
                if let Some(ref sys) = self.sys {
                    sys.send(SysCommand::SetPowerProfile(next.clone()));
                }
                IpcResponse::ok(next)
            }
            "privacy-status" => IpcResponse::ok_data(
                "ok",
                serde_json::to_value(&self.state.privacy).unwrap_or(serde_json::Value::Null),
            ),
            "audio-sinks" => IpcResponse::ok_data(
                "ok",
                serde_json::to_value(&self.state.audio.sinks).unwrap_or(serde_json::Value::Null),
            ),
            "audio-sources" => IpcResponse::ok_data(
                "ok",
                serde_json::to_value(&self.state.audio.sources).unwrap_or(serde_json::Value::Null),
            ),
            "audio-streams" => IpcResponse::ok_data(
                "ok",
                serde_json::to_value(&self.state.audio.streams).unwrap_or(serde_json::Value::Null),
            ),
            "audio-sink-set" => match req.args.first() {
                Some(name) => {
                    self.execute_actions(vec![ShellAction::AudioSetDefaultSink(name.clone())]);
                    IpcResponse::ok(name.clone())
                }
                None => IpcResponse::err("usage: audio-sink-set <name>"),
            },
            "audio-source-set" => match req.args.first() {
                Some(name) => {
                    self.execute_actions(vec![ShellAction::AudioSetDefaultSource(name.clone())]);
                    IpcResponse::ok(name.clone())
                }
                None => IpcResponse::err("usage: audio-source-set <name>"),
            },
            "audio-stream-volume" => {
                if let (Some(idx), Some(pct)) = (
                    req.args.first().and_then(|s| s.parse::<u32>().ok()),
                    req.args.get(1).and_then(|s| s.parse::<u8>().ok()),
                ) {
                    self.execute_actions(vec![ShellAction::AudioSetStreamVolume {
                        index: idx,
                        pct,
                    }]);
                    IpcResponse::ok(format!("stream {idx} {pct}%"))
                } else {
                    IpcResponse::err("usage: audio-stream-volume <index> <pct>")
                }
            }
            "audio-stream-mute" => {
                if let Some(idx) = req.args.first().and_then(|s| s.parse::<u32>().ok()) {
                    let muted = req
                        .args
                        .get(1)
                        .map(|s| matches!(s.as_str(), "on" | "true" | "1"))
                        .unwrap_or_else(|| {
                            !self
                                .state
                                .audio
                                .streams
                                .iter()
                                .find(|s| s.index == idx)
                                .is_some_and(|s| s.muted)
                        });
                    self.execute_actions(vec![ShellAction::AudioSetStreamMute {
                        index: idx,
                        muted,
                    }]);
                    IpcResponse::ok(format!("stream {idx} muted={muted}"))
                } else {
                    IpcResponse::err("usage: audio-stream-mute <index> [on|off]")
                }
            }
            "spectrum-subscribe" => {
                let count = req
                    .args
                    .first()
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(1);
                self.execute_actions(vec![ShellAction::AudioSetSpectrumSubscribed(count)]);
                IpcResponse::ok(format!("subscribers={count}"))
            }
            "caffeine-status" => IpcResponse::ok(if self.state.caffeine_enabled {
                "on"
            } else {
                "off"
            }),
            "caffeine-toggle" | "inhibit" => match req.args.first().map(String::as_str) {
                Some("on" | "true" | "1") => {
                    self.apply_caffeine(true);
                    IpcResponse::ok("on")
                }
                Some("off" | "false" | "0") => {
                    self.apply_caffeine(false);
                    IpcResponse::ok("off")
                }
                _ => {
                    let next = !self.state.caffeine_enabled;
                    self.apply_caffeine(next);
                    IpcResponse::ok(if next { "on" } else { "off" })
                }
            },
            "lock" => {
                self.request_lock_worker();
                if let Some(pid) = self.active_lock_pid {
                    IpcResponse::ok(format!("locked pid={pid}"))
                } else if self.lock_spawn_pending {
                    IpcResponse::ok("locking")
                } else {
                    IpcResponse::err("failed to start lock worker")
                }
            }
            "unlock-status" => {
                self.reap_children();
                if let Some(pid) = self.active_lock_pid {
                    IpcResponse::ok(format!(
                        "locked pid={pid} committed={}",
                        self.lock_committed
                    ))
                } else {
                    IpcResponse::ok("unlocked")
                }
            }
            "caffeine-set" => match req.args.first().map(String::as_str) {
                Some("on" | "true" | "1") => {
                    self.apply_caffeine(true);
                    IpcResponse::ok("on")
                }
                Some("off" | "false" | "0") => {
                    self.apply_caffeine(false);
                    IpcResponse::ok("off")
                }
                _ => IpcResponse::err("usage: caffeine-set <on|off>"),
            },
            "offline-mode-status" => {
                IpcResponse::ok(if self.state.offline_mode { "on" } else { "off" })
            }
            "offline-mode-toggle" => {
                let next = !self.state.offline_mode;
                self.dispatch_system_event(SystemEvent::OfflineModeChanged(next));
                IpcResponse::ok(if next { "on" } else { "off" })
            }
            "offline-mode-set" => match req.args.first().map(String::as_str) {
                Some("on" | "true" | "1") => {
                    self.dispatch_system_event(SystemEvent::OfflineModeChanged(true));
                    IpcResponse::ok("on")
                }
                Some("off" | "false" | "0") => {
                    self.dispatch_system_event(SystemEvent::OfflineModeChanged(false));
                    IpcResponse::ok("off")
                }
                _ => IpcResponse::err("usage: offline-mode-set <on|off>"),
            },
            "locale-status" => IpcResponse::ok("en"),
            "locale-set" => match req.args.as_slice() {
                [code] if code == "en" => IpcResponse::ok("en"),
                _ => IpcResponse::err("the shell only supports English"),
            },
            "config-set" => {
                let (Some(key), Some(val)) = (req.args.first(), req.args.get(1)) else {
                    responder.send(&IpcResponse::err("usage: config-set <dotted_key> <value>"));
                    return;
                };
                let Some(ref sp) = self.settings_path else {
                    responder.send(&IpcResponse::err("settings.toml path unavailable"));
                    return;
                };
                match SettingsStore::set_override(&self.config_path, sp, key, val) {
                    Ok(()) => match self.reload_config() {
                        Ok(()) => IpcResponse::ok(format!("set {key}")),
                        Err(err) => IpcResponse::err(err),
                    },
                    Err(err) => IpcResponse::err(err),
                }
            }
            "config-unset" => {
                let Some(key) = req.args.first() else {
                    responder.send(&IpcResponse::err("usage: config-unset <dotted_key>"));
                    return;
                };
                let Some(ref sp) = self.settings_path else {
                    responder.send(&IpcResponse::err("settings.toml path unavailable"));
                    return;
                };
                match SettingsStore::remove_override(&self.config_path, sp, key) {
                    Ok(_) => match self.reload_config() {
                        Ok(()) => IpcResponse::ok(format!("unset {key}")),
                        Err(err) => IpcResponse::err(err),
                    },
                    Err(err) => IpcResponse::err(err),
                }
            }
            "settings-open" | "settings-toggle" if !self.ui.has_xdg_shell() => {
                IpcResponse::err("xdg-shell is not available")
            }
            "status" | "inspect" => {
                let outputs: Vec<&String> = self.state.outputs.keys().collect();
                let hidden: Vec<&String> = self.state.hidden_bars.iter().collect();
                let mut data = serde_json::json!({
                    "pid": std::process::id(),
                    "version": env!("CARGO_PKG_VERSION"),
                    "layout_preset": self.state.layout_preset.as_str(),
                    "theme_mode": self.state.theme_mode.as_str(),
                    "palette": self.state.palette.name,
                    "offline_mode": self.state.offline_mode,
                    "user_account": self.state.user_account,
                    "hypr_connected": self.state.hypr_connected,
                    "active_workspace_id": self.state.active_workspace_id,
                    "display_status": self.state.display_status.kind_name(),
                    "island_expanded": self.state.island_expanded,
                    "live_activities": self.state.active_live_activity_ids(),
                    "dnd": self.state.dnd,
                    "cc_open": self.state.cc_open,
                    "nightlight_enabled": self.state.nightlight_enabled,
                    "nightlight_temp_k": self.state.nightlight_temp_k,
                    "caffeine_enabled": self.state.caffeine_enabled,
                    "wayland_idle_protocol": self.ui.has_idle_inhibit(),
                    "has_gamma_control": self.ui.has_gamma_control(),
                    "has_data_control": self.ui.has_data_control(),
                    "tray_bus_owned": self.state.tray_bus_owned,
                    "tray_items_count": self.state.tray_items.len(),
                    "wallpaper_path": self.state.wallpaper_path.as_ref().map(|p| p.display().to_string()),
                    "wallpaper_count": self.ui.wallpaper_count(),
                    "unread_notifications": self.state.unread_notifications,
                    "active_notifications": self.state.active_notifications,
                    "history_notifications": self.state.history_notifications,
                    "notifications_bus_owned": self.state.notifications_bus_owned,
                    "audio": self.state.audio,
                    "network": self.state.network,
                    "bluetooth": self.state.bluetooth,
                    "battery": self.state.battery,
                    "backlight": self.state.backlight,
                    "media": self.state.media,
                    "outputs": outputs,
                    "hidden_bars": hidden,
                    "hide_all_bars": self.state.hide_all_bars,
                    "surface_count": self.ui.surface_count(),
                    "animating_surfaces": self.ui.animating_surface_count(),
                    "namespaces": self.ui.active_namespaces(),
                });
                data["overview_backdrop"] = serde_json::json!(self.ui.overview_backdrop_enabled());
                data["template_status"] = serde_json::json!(self.theme_jobs.statuses());
                data["plugins"] =
                    serde_json::json!(self.state.plugin_info.values().collect::<Vec<_>>());
                data["compositor"] = serde_json::json!({
                    "detected": self.state.compositor,
                    "socket_connected": self.wm.connected,
                    "capabilities": self.state.capabilities,
                });
                data["workspaces"] = serde_json::json!(self.state.workspaces);
                data["windows"] = serde_json::json!(self.state.windows.iter().take(48).map(|w| serde_json::json!({"address":w.address,"app_id":w.class,"workspace":w.workspace_id,"output":w.monitor})).collect::<Vec<_>>());
                data["active_window_address"] = serde_json::json!(self.state.active_window_address);
                data["widget_instances"] =
                    serde_json::json!(self.state.config.widget.keys().collect::<Vec<_>>());
                let mut usage = serde_json::json!(self.screentime.snapshot(Instant::now()));
                if let Some(usage) = usage.as_object_mut() {
                    usage.remove("ignore_apps");
                }
                data["screentime"] = usage;
                data["weather"] = serde_json::json!(self.state.weather);
                data["calendar"] = serde_json::json!({
                    "event_count": self.state.calendar.events.len(),
                    "sources": self.state.calendar.sources.iter().map(|source| serde_json::json!({
                        "id": source.id, "kind": source.kind, "ok": source.ok,
                        "last_sync_epoch_secs": source.last_sync_epoch_secs, "error": source.error,
                    })).collect::<Vec<_>>(),
                });
                if let Some(obj) = data.as_object_mut() {
                    obj.insert("locale".into(), serde_json::json!("en"));
                    obj.insert(
                        "effective_font_scale".into(),
                        serde_json::json!(self.state.effective_font_scale),
                    );
                    obj.insert(
                        "high_contrast".into(),
                        serde_json::json!(self.state.config.accessibility.high_contrast),
                    );
                    obj.insert(
                        "power_profile".into(),
                        serde_json::json!(self.state.power_profile),
                    );
                    obj.insert("privacy".into(), serde_json::json!(self.state.privacy));
                    obj.insert(
                        "lock_active".into(),
                        serde_json::json!(self.active_lock_pid.is_some()),
                    );
                    obj.insert("lock_pid".into(), serde_json::json!(self.active_lock_pid));
                    obj.insert(
                        "has_idle_notify".into(),
                        serde_json::json!(self.ui.has_idle_notify()),
                    );
                    obj.insert(
                        "has_output_power".into(),
                        serde_json::json!(self.ui.has_output_power()),
                    );
                    obj.insert(
                        "power_capabilities".into(),
                        serde_json::json!(self.state.power_capabilities),
                    );
                    obj.insert(
                        "polkit_bus_owned".into(),
                        serde_json::json!(self.state.polkit_bus_owned),
                    );
                    obj.insert(
                        "has_screencopy".into(),
                        serde_json::json!(self.ui.has_screencopy()),
                    );
                    obj.insert(
                        "has_toplevel_capture".into(),
                        serde_json::json!(self.ui.has_toplevel_capture()),
                    );
                    obj.insert(
                        "spectrum_subscribers".into(),
                        serde_json::json!(self.state.spectrum_subscribers.len()),
                    );
                    obj.insert(
                        "sysmon_subscribers".into(),
                        serde_json::json!(self.state.sysmon_subscribers.len()),
                    );
                    obj.insert(
                        "last_settings_target".into(),
                        serde_json::json!(self.state.last_settings_target),
                    );
                    obj.insert("keyboard".into(), serde_json::json!(&self.state.keyboard));
                    obj.insert(
                        "windows_count".into(),
                        serde_json::json!(self.state.windows.len()),
                    );
                    obj.insert(
                        "bt_discovering".into(),
                        serde_json::json!(self.state.bluetooth.discovering),
                    );
                    obj.insert(
                        "weather_stale".into(),
                        serde_json::json!(self.state.weather.stale),
                    );
                    obj.insert(
                        "calendar_sources".into(),
                        serde_json::json!(self.state.calendar.sources.len()),
                    );
                    obj.insert(
                        "canvas_widget_count".into(),
                        serde_json::json!(self.state.config.canvas.widgets.len()),
                    );
                }
                IpcResponse::ok_data("ok", data)
            }
            _ => {
                let prev_cc_open = self.state.cc_open;
                let mut handled_resp: Option<IpcResponse> = None;
                let mut dirty = DirtyFlags::NONE;
                let mut actions = Vec::new();
                if matches!(req.cmd.as_str(), "cc-open" | "cc-tab" | "cc-toggle") {
                    self.state.screentime = self.screentime.snapshot(Instant::now());
                }
                {
                    let mut ctx = ShellContext::new(&mut self.state);
                    for ext in &mut self.extensions {
                        match ext.on_ipc(&req.cmd, &req.args, &mut ctx) {
                            IpcResult::Handled {
                                ok,
                                message,
                                dirty: ext_dirty,
                            } => {
                                dirty |= ext_dirty | ctx.dirty;
                                handled_resp = Some(if ok {
                                    IpcResponse::ok(message)
                                } else {
                                    IpcResponse::err(message)
                                });
                                break;
                            }
                            IpcResult::Unhandled => {}
                        }
                    }
                    actions.extend(ctx.actions);
                }
                if matches!(req.cmd.as_str(), "capture" | "annotate" | "color-picker")
                    && handled_resp.as_ref().is_some_and(|resp| resp.ok)
                {
                    if let Some(prev) = self.pending_capture_reply.take() {
                        prev.send(&IpcResponse::err("capture superseded"));
                    }
                    if req.cmd == "annotate" {
                        self.ui.cancel_screencopy();
                        self.cancel_named_timer(CAPTURE_TIMEOUT);
                    }
                }
                self.execute_actions(actions);
                self.settle_overlay_exclusion(&mut dirty);
                if self.state.cc_open != prev_cc_open {
                    self.dispatch_system_event(SystemEvent::ControlCenterChanged(
                        self.state.cc_open,
                    ));
                }
                self.sync_popover_state();
                if !dirty.is_empty() {
                    self.sync_ui_surfaces(dirty);
                }
                handled_resp
                    .unwrap_or_else(|| IpcResponse::err(format!("unknown command '{}'", req.cmd)))
            }
        };
        responder.send(&resp);
    }

    fn sync_config_symlink_watch(&mut self) {
        let resolved = fs::canonicalize(&self.config_path).ok();
        let config_parent = self
            .config_path
            .parent()
            .and_then(|p| fs::canonicalize(p).ok().or_else(|| Some(p.to_path_buf())));
        let new_target = resolved.filter(|p| p != &self.config_path);
        let new_dir = new_target
            .as_ref()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .filter(|dir| config_parent.as_ref() != Some(dir));

        if let Ok(mut guard) = self.watch_targets.config_symlink.lock() {
            *guard = new_target;
        }

        if self.watched_symlink_dir != new_dir {
            if let Some(ref mut watcher) = self.fs_watcher {
                if let Some(old_dir) = self.watched_symlink_dir.take() {
                    if !watcher.fixed.contains(&old_dir)
                        && !self.calendar_watch_dirs.contains(&old_dir)
                    {
                        let _ = watcher.watcher.unwatch(&old_dir);
                    }
                }
                if let Some(ref dir) = new_dir {
                    if watcher.fixed.contains(dir)
                        || self.calendar_watch_dirs.contains(dir)
                        || watcher
                            .watcher
                            .watch(dir, RecursiveMode::NonRecursive)
                            .is_ok()
                    {
                        self.watched_symlink_dir = Some(dir.clone());
                    }
                }
            }
        }
    }

    fn schedule_config_reload(&mut self) {
        if self.config_reload_armed {
            return;
        }
        self.config_reload_armed = true;
        let timer = Timer::from_duration(Duration::from_millis(60));
        if self
            .loop_handle
            .insert_source(timer, |_, _, daemon| {
                daemon.config_reload_armed = false;
                let result = daemon.reload_config();
                if daemon.ui.has_settings_window() {
                    daemon.sync_settings_status(result.err());
                }
                TimeoutAction::Drop
            })
            .is_err()
        {
            self.config_reload_armed = false;
        }
    }

    fn handle_backlight_fs_event(&mut self) {
        let Some(ref dir) = self.backlight_dir else {
            return;
        };
        if let Some(next) = backlight::read_backlight_from_dir(dir) {
            if next != self.state.backlight {
                self.dispatch_system_event(SystemEvent::BacklightChanged {
                    state: next,
                    trigger_osd: true,
                });
            }
        }
    }
}

fn parse_step(args: &[String], default: i32) -> i32 {
    args.first()
        .and_then(|s| s.parse::<i32>().ok())
        .map(|v| v.clamp(1, 50))
        .unwrap_or(default)
}

fn wayland_display_path(display: &Path, runtime: &Path, session_runtime: &Path) -> PathBuf {
    if display.is_absolute() {
        return display.to_owned();
    }
    let local = runtime.join(display);
    let session = session_runtime.join(display);
    // Respect a local compositor socket and only recover a bare display name.
    if display.file_name() == Some(display.as_os_str())
        && !local.exists()
        && fs::metadata(&session).is_ok_and(|meta| meta.file_type().is_socket())
    {
        session
    } else {
        local
    }
}

pub fn run(config_path: PathBuf) -> Result<(), String> {
    // Keep glibc M_MMAP_THRESHOLD fixed at 128 KiB so transient Pixmap/wallpaper buffers
    // munmap straight back to Linux on drop instead of inflating the brk heap arena.
    #[cfg(target_env = "gnu")]
    // SAFETY: standard glibc mallopt configuration before spawning worker threads.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 128 * 1024);
    }

    // Block SIGTERM/SIGINT/SIGCHLD on the main thread BEFORE spawning any worker threads
    // (`notify`, `kaze-sys`) so every child thread inherits the signal mask and shutdown
    // routes deterministically through `calloop::signals::Signals` with exit code 0.
    let signals = Signals::new(&[Signal::SIGTERM, Signal::SIGINT, Signal::SIGCHLD])
        .map_err(|e| format!("failed registering signal handler: {e}"))?;

    let settings_path = Config::settings_path().ok();
    let config = match Config::load_layered(&config_path, settings_path.as_deref()) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("kaze-shell: initial config warning (using defaults): {err}");
            Config::default()
        }
    };

    // Daemon IPC may live in an isolated runtime dir while Wayland still uses the session's.
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let display = std::env::var_os("WAYLAND_DISPLAY").filter(|d| !d.is_empty());
    // SAFETY: geteuid has no preconditions.
    let session_runtime = PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() }));
    let display_path = display.as_deref().and_then(|d| {
        let path = wayland_display_path(
            Path::new(d),
            runtime.as_deref().unwrap_or(Path::new("")),
            &session_runtime,
        );
        path.is_absolute().then_some(path)
    });
    if let Some(path) = display_path
        .as_ref()
        .filter(|path| Some(path.as_os_str()) != display.as_deref())
    {
        std::env::set_var("WAYLAND_DISPLAY", path);
    }
    let (wayland_conn, mut event_queue, mut ui) = UiState::connect(
        &config.bar.font,
        &config.theme.font,
        &config.theme.clock_font,
    )?;
    event_queue
        .roundtrip(&mut ui)
        .map_err(|e| format!("initial Wayland roundtrip failed: {e}"))?;
    event_queue
        .roundtrip(&mut ui)
        .map_err(|e| format!("second Wayland roundtrip failed: {e}"))?;
    ui.ensure_text_input();
    let _ = wayland_conn.flush();

    let initial_events = ui.drain_events();

    let sock_path = default_socket_path()?;
    let ipc_server = IpcServer::bind(sock_path)?;

    let mut event_loop: EventLoop<'static, Daemon> =
        EventLoop::try_new().map_err(|e| format!("failed creating calloop EventLoop: {e}"))?;
    let loop_handle = event_loop.handle();
    let loop_signal = event_loop.get_signal();

    // Shared single-thread `notify` watcher for `config.toml` (+ symlink target),
    // `settings.toml`, `/sys/class/backlight/*`, and `.desktop` application directories (1 thread total).
    let backlight_dir = backlight::discover_device();
    let app_dirs = launcher_desktop::existing_watch_dirs();
    let (fs_tx, fs_rx) = channel::channel::<WatchNotice>();
    let watch_targets = Arc::new(WatchTargets::default());
    let plugin_store = PluginStore::from_env()
        .and_then(|store| {
            store.prepare()?;
            Ok(store)
        })
        .ok();
    let fs_watcher = start_shared_watcher(
        &config_path,
        settings_path.as_deref(),
        backlight_dir.as_deref(),
        &app_dirs,
        plugin_store.as_ref().map(PluginStore::root),
        fs_tx,
        Arc::clone(&watch_targets),
    );

    // Single background `tokio` current_thread runtime for D-Bus + native pipewire-pulse (1 thread).
    let (sys_tx, sys_rx) = channel::channel::<SystemEvent>();
    let (wallpaper_tx, wallpaper_rx) = channel::channel();
    let (theme_tx, theme_rx) = channel::channel();
    let (plugin_tx, plugin_rx) = channel::sync_channel(16);
    let sys_handle = match SysHandle::spawn(sys_tx.clone()) {
        Ok(h) => Some(h),
        Err(err) => {
            eprintln!("kaze-shell: kaze-sys disabled: {err}");
            None
        }
    };

    let layout_state_file = layout_state_path().ok();
    let mut state = AppState::new(config);
    state.compositor = kaze_wm::detect(state.config.compositor.backend);
    if state.config.compositor.backend.is_none()
        && state.compositor == WmKind::Generic
        && ui.has_dwl_workspace()
    {
        state.compositor = WmKind::Dwl;
    }
    let mut wm = WmRuntime::new(state.compositor);
    if state.compositor == WmKind::Hyprland {
        if let (Some(dir), Ok(paths)) = (
            display_path.as_deref().and_then(Path::parent),
            kaze_hypr::HyprPaths::from_env(),
        ) {
            if runtime.as_deref() != Some(dir) && !paths.command_sock.exists() {
                if let Some(runtime) = runtime.as_deref() {
                    if let (Ok(command), Ok(event)) = (
                        paths.command_sock.strip_prefix(runtime),
                        paths.event_sock.strip_prefix(runtime),
                    ) {
                        wm.backend = Box::new(kaze_hypr::HyprClient::new(kaze_hypr::HyprPaths {
                            command_sock: dir.join(command),
                            event_sock: dir.join(event),
                        }));
                    }
                }
            }
        }
    }
    state.desktop_apps = scan_applications();
    ui.set_accessibility(
        state.effective_font_scale,
        state.config.accessibility.high_contrast,
    );
    ui.set_reduced_motion(state.config.accessibility.reduced_motion);
    ui.configure_clipboard(
        state.config.clipboard.ignore_mimes.clone(),
        state.config.clipboard.max_item_bytes,
        state.config.clipboard.persist,
    );
    let last_persisted_layout = layout_state_file.as_deref().and_then(load_persisted_preset);
    let has_persisted_layout = if let Some(saved) = last_persisted_layout {
        state.layout_preset = saved;
        state.refresh_design();
        true
    } else {
        false
    };
    if let Some(ref dir) = backlight_dir {
        if let Some(bl) = backlight::read_backlight_from_dir(dir) {
            state.backlight = bl;
        }
    }
    let master_key = sys_handle.as_ref().and_then(|s| {
        kaze_core::crypto::default_master_key_path()
            .ok()
            .and_then(|kp| s.resolve_master_key(kp).ok())
    });
    let monotonic_now = Instant::now();
    let screentime = ScreenTimeTracker::new(
        &state.config.screentime,
        ScreenTimeTracker::default_store_path().ok(),
        master_key.clone(),
        epoch_secs_now(),
        monotonic_now,
    );
    state.screentime = screentime.snapshot(monotonic_now);
    let clipboard_ext = {
        let store_path = default_clipboard_store_path().ok();
        ClipboardExtension::new(store_path, master_key)
    };
    let extensions: Vec<Box<dyn KazeExtension>> = vec![
        Box::new(BarExtension::new()),
        Box::new(DockExtension::new()),
        Box::new(SwitcherExtension::new()),
        Box::new(CornersExtension::new()),
        Box::new(IslandExtension::new()),
        Box::new(ControlCenterExtension::new()),
        Box::new(TrayExtension::new()),
        Box::new(WallpaperExtension::new()),
        Box::new(OsdExtension::new()),
        Box::new(NotifyExtension::new()),
        Box::new(clipboard_ext),
        Box::new(LauncherExtension::new()),
        Box::new(IdleExtension::new()),
        Box::new(SessionMenuExtension::new()),
        Box::new(PolkitExtension::new()),
        Box::new(CaptureExtension::new()),
        Box::new(CanvasExtension::new()),
        Box::new(SettingsExtension::default()),
    ];

    let mut daemon = Daemon {
        loop_handle: loop_handle.clone(),
        loop_signal: loop_signal.clone(),
        wayland_conn: wayland_conn.clone(),
        ui,
        state,
        config_path,
        settings_path,
        settings_jobs: SettingsJobs::default(),
        plugins: Plugins::new(plugin_store, plugin_tx),
        event_tx: sys_tx,
        layout_state_file,
        last_persisted_layout,
        backlight_dir,
        theme_jobs: ThemeJobs::default(),
        theme_tx,
        theme_responder: None,
        extensions,
        wm,
        config_reload_armed: false,
        timers: HashMap::new(),
        pending_dmenu: None,
        pending_wallpaper_set: None,
        wallpaper_jobs: WallpaperJobs::default(),
        wallpaper_tx,
        pending_capture_reply: None,
        sys: sys_handle,
        fs_watcher,
        watched_symlink_dir: None,
        watch_targets,
        calendar_watch_dirs: HashSet::new(),
        children: Vec::new(),
        active_lock_pid: None,
        lock_spawn_pending: false,
        lock_committed: false,
        pre_lock_dnd: None,
        lock_pipe_token: None,
        lock_hook_depth: 0,
        resume_waiting_for_unlock: false,
        pending_resume_canvas: None,
        hook_depth: kaze_sys::hooks::inherited_depth(),
        screentime,
        screentime_idle: false,
        fired_cal_reminders: HashSet::new(),
        next_internal_notification_id: 0,
        open_overlays: BTreeSet::new(),
    };
    daemon.sync_config_symlink_watch();

    loop_handle
        .insert_source(wallpaper_rx, |event, _, daemon| {
            if let channel::Event::Msg(result) = event {
                daemon.accept_wallpaper_result(result);
            }
        })
        .map_err(|e| format!("failed inserting wallpaper channel: {e}"))?;

    loop_handle
        .insert_source(theme_rx, |event, _, daemon| {
            if let channel::Event::Msg(result) = event {
                daemon.accept_theme_result(result);
            }
        })
        .map_err(|e| format!("failed inserting theme channel: {e}"))?;

    loop_handle
        .insert_source(plugin_rx, |event, _, daemon| {
            if let channel::Event::Msg(result) = event {
                daemon.accept_plugin_event(result);
            }
        })
        .map_err(|e| format!("failed inserting plugin channel: {e}"))?;

    // 1. Signals: clean shutdown on SIGTERM/SIGINT + child reaping on SIGCHLD (0 zombies).
    loop_handle
        .insert_source(signals, |event, _, daemon| match event.signal() {
            Signal::SIGTERM | Signal::SIGINT => {
                daemon.loop_signal.stop();
            }
            Signal::SIGCHLD => {
                daemon.reap_children();
            }
            _ => {}
        })
        .map_err(|e| format!("failed inserting signal source: {e}"))?;

    // 2. Wayland display FD source.
    let wayland_source = WaylandSource::new(wayland_conn, event_queue);
    loop_handle
        .insert_source(wayland_source, |_, queue, daemon| {
            let dispatched = queue.dispatch_pending(&mut daemon.ui)?;
            daemon.pump_clipboard_pipes();
            let events = daemon.ui.drain_events();
            for mut ev in events {
                if matches!(&ev, SystemEvent::PointerScroll { surface_id, .. } if surface_id.starts_with("bar:"))
                    && daemon.wm.connected
                    && daemon.wm.backend.kind() == kaze_wm::Kind::Hyprland
                    && !daemon.ui.has_keyboard_focus()
                {
                    // Let socket2 deliver pending modifier transitions from the same input batch.
                    daemon.loop_handle.insert_idle(move |daemon| {
                        if let SystemEvent::PointerScroll { modifiers, .. } = &mut ev {
                            if let Some(shift) = daemon.wm.pointer_shift() {
                                modifiers.shift = shift;
                            }
                        }
                        daemon.dispatch_system_event(ev);
                    });
                } else {
                    daemon.dispatch_system_event(ev);
                }
            }
            let _ = daemon.wayland_conn.flush();
            Ok(dispatched)
        })
        .map_err(|e| format!("failed inserting Wayland source: {e}"))?;

    // 3. Unix socket IPC source (`$XDG_RUNTIME_DIR/kaze/shell.sock`).
    let ipc_source = Generic::new(ipc_server, Interest::READ, Mode::Level);
    loop_handle
        .insert_source(ipc_source, |_, server, daemon| {
            server.accept_with_responder(|req, responder| daemon.handle_ipc(req, responder));
            Ok(PostAction::Continue)
        })
        .map_err(|e| format!("failed inserting IPC source: {e}"))?;

    // 4. Shared filesystem watcher channel (`notify` -> `calloop`: config.toml, backlight, .desktop dirs).
    loop_handle
        .insert_source(fs_rx, |ev, _, daemon| {
            if let channel::Event::Msg(notice) = ev {
                match notice {
                    WatchNotice::Config => {
                        daemon.sync_config_symlink_watch();
                        daemon.schedule_config_reload();
                    }
                    WatchNotice::Backlight => daemon.handle_backlight_fs_event(),
                    WatchNotice::AudioSocket => {
                        // Re-add the child watch if PipeWire replaced its runtime directory.
                        if let Some((watcher, socket)) = daemon
                            .fs_watcher
                            .as_mut()
                            .zip(kaze_sys::pulse_native::pulse_socket_path())
                        {
                            if let Some(dir) = socket.parent().filter(|d| d.is_dir()) {
                                let _ = watcher.watch_fixed(dir, RecursiveMode::NonRecursive);
                            }
                        }
                        if let Some(sys) = &daemon.sys {
                            sys.send(SysCommand::AudioSocketChanged { core: false });
                        }
                    }
                    WatchNotice::PipewireSocket => {
                        if let Some(sys) = &daemon.sys {
                            sys.send(SysCommand::AudioSocketChanged { core: true });
                        }
                    }
                    WatchNotice::Plugins => daemon.schedule_plugin_refresh(),
                    WatchNotice::Calendar => {
                        daemon.sync_calendar_watches();
                        if let Some(sys) = &daemon.sys {
                            sys.send(SysCommand::CalendarLocalChanged);
                        }
                    }
                    WatchNotice::Applications => {
                        daemon.dispatch_system_event(SystemEvent::ApplicationsChanged);
                    }
                }
            }
        })
        .map_err(|e| format!("failed inserting fs watcher channel: {e}"))?;

    // 5. System services channel (`kaze-sys` 1-thread tokio -> `calloop`).
    loop_handle
        .insert_source(sys_rx, |ev, _, daemon| {
            if let channel::Event::Msg(sys_ev) = ev {
                daemon.dispatch_system_event(sys_ev);
            }
        })
        .map_err(|e| format!("failed inserting kaze-sys channel: {e}"))?;

    // 6. Minute-boundary Clock timer (0 per-second polling).
    let (clock, first_wait) = ClockTime::now_and_duration_to_next_minute();
    daemon.state.clock = clock;
    let clock_timer = Timer::from_duration(first_wait);
    loop_handle
        .insert_source(clock_timer, |_, _, daemon| {
            let (now_clock, next_wait) = ClockTime::now_and_duration_to_next_minute();
            daemon.dispatch_system_event(SystemEvent::ClockTick(now_clock));
            TimeoutAction::ToDuration(next_wait)
        })
        .map_err(|e| format!("failed inserting clock timer: {e}"))?;

    if let Err(err) = daemon.apply_templates() {
        eprintln!("kaze-shell: initial template apply warning: {err}");
    }
    if has_persisted_layout || daemon.state.layout_preset != LayoutPreset::Zentui {
        daemon.push_compositor_layout(daemon.state.layout_preset);
    }
    daemon.refresh_compositor_blur();
    for ev in initial_events {
        daemon.dispatch_system_event(ev);
    }
    daemon.init_extensions();
    if daemon.plugins.store.is_some() {
        let _ = daemon.refresh_plugins(None);
    }
    daemon.sync_solar_schedule(false);
    daemon.sync_wave2_services();
    daemon.connect_compositor();
    daemon.fire_hook("started", None, None, None);

    event_loop
        .run(None, &mut daemon, |_| {})
        .map_err(|e| format!("event loop exited with error: {e}"))?;

    daemon.fire_hook("stopping", None, None, None);
    Ok(())
}

fn start_shared_watcher(
    config_path: &Path,
    settings_path: Option<&Path>,
    backlight_dir: Option<&Path>,
    app_dirs: &[PathBuf],
    plugin_dir: Option<&Path>,
    tx: channel::Sender<WatchNotice>,
    targets: Arc<WatchTargets>,
) -> Option<SharedWatcher> {
    let config_parent = config_path.parent().map(Path::to_path_buf);
    if let Some(ref parent) = config_parent {
        let _ = fs::create_dir_all(parent);
    }
    let settings_parent = settings_path
        .and_then(|p| p.parent())
        .map(Path::to_path_buf);
    if let Some(ref parent) = settings_parent {
        let _ = fs::create_dir_all(parent);
    }

    let config_name = config_path.file_name().map(|n| n.to_os_string());
    let config_parent_for_cb = config_parent.clone();
    let settings_name = settings_path
        .and_then(|p| p.file_name())
        .map(|n| n.to_os_string());
    let settings_parent_for_cb = settings_parent.clone();
    let bl_dir_owned = backlight_dir.map(Path::to_path_buf);
    let audio_path = kaze_sys::pulse_native::pulse_socket_path();
    let audio_socket = audio_path.clone();
    let pipewire_socket = kaze_sys::pipewire_privacy::pipewire_socket_path();
    let app_dirs_owned: Vec<PathBuf> = app_dirs.to_vec();
    let plugin_dir_owned = plugin_dir.map(Path::to_path_buf);

    let mut watcher =
        match notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(ev) = res else {
                return;
            };
            let relevant_kind = matches!(
                ev.kind,
                EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_) | EventKind::Any
            );
            if !relevant_kind {
                return;
            }
            if targets.calendars.lock().is_ok_and(|dirs| {
                ev.paths.iter().any(|path| {
                    dirs.iter().any(|dir| {
                        dir.starts_with(path)
                            || (path.parent() == Some(dir.as_path())
                                && path.extension().is_some_and(|ext| ext == "ics"))
                    })
                })
            }) {
                let _ = tx.send(WatchNotice::Calendar);
            }
            let symlink_target = targets.config_symlink.lock().ok().and_then(|g| g.clone());
            for path in &ev.paths {
                if pipewire_socket.as_ref() == Some(path) {
                    let _ = tx.send(WatchNotice::PipewireSocket);
                    continue;
                }
                if audio_socket
                    .as_deref()
                    .is_some_and(|socket| path == socket || Some(path.as_path()) == socket.parent())
                {
                    let _ = tx.send(WatchNotice::AudioSocket);
                    continue;
                }
                let matches_config = config_name.as_ref().is_some_and(|expected| {
                    path.file_name().is_some_and(|n| n == expected.as_os_str())
                        && config_parent_for_cb
                            .as_ref()
                            .is_none_or(|p| path.parent() == Some(p.as_path()))
                }) || settings_name.as_ref().is_some_and(|expected| {
                    path.file_name().is_some_and(|n| n == expected.as_os_str())
                        && settings_parent_for_cb
                            .as_ref()
                            .is_none_or(|p| path.parent() == Some(p.as_path()))
                }) || symlink_target.as_ref().is_some_and(|target| {
                    path == target
                        || path.file_name() == target.file_name()
                            && path.parent() == target.parent()
                });
                if matches_config {
                    let _ = tx.send(WatchNotice::Config);
                    continue;
                }
                if let Some(ref bl) = bl_dir_owned {
                    if path.starts_with(bl)
                        && path
                            .file_name()
                            .is_some_and(|n| n == "brightness" || n == "actual_brightness")
                    {
                        let _ = tx.send(WatchNotice::Backlight);
                        continue;
                    }
                }
                if plugin_dir_owned.as_ref().is_some_and(|root| {
                    path.strip_prefix(root).is_ok_and(|path| {
                        let mut parts = path.components();
                        parts.next().is_some_and(|first| {
                            !first.as_os_str().as_encoded_bytes().starts_with(b".")
                        }) && (path == Path::new("enabled.toml")
                            || path.components().count() == 1
                            || path.extension().is_some_and(|ext| ext == "luau")
                            || path.file_name().is_some_and(|file| file == "plugin.toml"))
                    })
                }) {
                    let _ = tx.send(WatchNotice::Plugins);
                    continue;
                }
                if app_dirs_owned.iter().any(|dir| path.starts_with(dir)) {
                    let _ = tx.send(WatchNotice::Applications);
                }
            }
        }) {
            Ok(watcher) => SharedWatcher {
                watcher,
                fixed: HashSet::new(),
            },
            Err(err) => {
                eprintln!("kaze-shell: failed initializing shared notify watcher: {err}");
                return None;
            }
        };
    if let Some(ref parent) = config_parent {
        if let Err(err) = watcher.watch_fixed(parent, RecursiveMode::NonRecursive) {
            eprintln!("kaze-shell: failed watching {}: {err}", parent.display());
        }
    }
    if let Some(ref sp) = settings_parent {
        if config_parent.as_ref() != Some(sp) {
            if let Err(err) = watcher.watch_fixed(sp, RecursiveMode::NonRecursive) {
                eprintln!("kaze-shell: failed watching {}: {err}", sp.display());
            }
        }
    }
    if let Some(bl_dir) = backlight_dir {
        let _ = watcher.watch_fixed(bl_dir, RecursiveMode::NonRecursive);
    }
    if let Some(dir) = audio_path.as_deref().and_then(Path::parent) {
        if let Some(runtime) = dir.parent() {
            let _ = watcher.watch_fixed(runtime, RecursiveMode::NonRecursive);
        }
        if dir.is_dir() {
            let _ = watcher.watch_fixed(dir, RecursiveMode::NonRecursive);
        }
    }
    for dir in app_dirs {
        let _ = watcher.watch_fixed(dir, RecursiveMode::NonRecursive);
    }
    if let Some(dir) = plugin_dir {
        let _ = watcher.watch_fixed(dir, RecursiveMode::Recursive);
    }
    Some(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_sys::calendar::load_vdir_events;

    #[test]
    fn isolated_ipc_runtime_does_not_hide_the_session_wayland_socket() {
        let dir = std::env::temp_dir().join(format!("kaze-wl-runtime-{}", std::process::id()));
        let runtime = dir.join("isolated");
        fs::create_dir_all(&runtime).expect("isolated runtime dir");
        let display = Path::new("wayland-1");
        let absolute = dir.join(display);
        assert_eq!(wayland_display_path(&absolute, &runtime, &dir), absolute);
        assert_eq!(
            wayland_display_path(display, &runtime, &dir),
            runtime.join(display)
        );
        let _session = std::os::unix::net::UnixListener::bind(&absolute).expect("session socket");
        assert_eq!(wayland_display_path(display, &runtime, &dir), absolute);
        let _local =
            std::os::unix::net::UnixListener::bind(runtime.join(display)).expect("isolated socket");
        assert_eq!(
            wayland_display_path(display, &runtime, &dir),
            runtime.join(display)
        );
        fs::remove_dir_all(&dir).expect("remove fixture");
    }

    #[test]
    fn offline_zero_minute_display_alarm_arms_one_shot_and_reaches_notification_history() {
        let dir =
            std::env::temp_dir().join(format!("kaze-offline-reminder-{}", std::process::id()));
        fs::create_dir(&dir).expect("private vdir");
        let config = Config::parse_toml(&format!(
            "offline_mode = true\n[calendar]\nvdir_paths = [{:?}]\n",
            dir.display().to_string(),
        ))
        .expect("calendar config");
        let mut state = AppState::new(config);
        assert!(state.offline_mode);
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:meeting\r\nSUMMARY:Standup\r\n\
            DTSTART:20300608T101500Z\r\nBEGIN:VALARM\r\nTRIGGER:-PT0M\r\nACTION:DISPLAY\r\n\
            END:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        fs::write(dir.join("meeting.ics"), ics).expect("local ICS");
        state.calendar.events = load_vdir_events(&dir, "vdir:0", 10).expect("read calendar");
        let fire = u64::try_from(state.calendar.events[0].start_epoch_secs).expect("future date");
        assert_eq!(state.calendar.events[0].alarm_epoch_secs, Some(fire as i64));
        let mut fired = HashSet::new();
        assert!(due_calendar_notifications(&state, fire - 1, &mut fired).is_empty());
        let next = next_reminder_fire(&state.calendar, fire - 1, 10, &fired).expect("one alarm");
        assert_eq!(next.fire_epoch_secs, fire);

        let mut event_loop = EventLoop::<AppState>::try_new().expect("headless calloop loop");
        let mut center = NotifyExtension::new();
        let mut next_id = 0;
        let clock = std::time::UNIX_EPOCH + Duration::from_millis(fire * 1000 - 5);
        let delay = calendar_reminder_delay(next.fire_epoch_secs, clock);
        assert_eq!(delay, Duration::from_millis(5));
        event_loop
            .handle()
            .insert_source(Timer::from_duration(delay), move |_, _, state| {
                for action in due_calendar_notifications(state, fire, &mut fired) {
                    let ShellAction::SendNotification {
                        app_name,
                        summary,
                        body,
                        transient,
                    } = action
                    else {
                        panic!("calendar reminders only enqueue notifications");
                    };
                    let item =
                        internal_notification(&mut next_id, app_name, summary, body, transient);
                    center.on_event(
                        &SystemEvent::NotificationReceived(item),
                        &mut ShellContext::new(state),
                    );
                }
                assert!(next_reminder_fire(&state.calendar, fire, 10, &fired).is_none());
                TimeoutAction::Drop
            })
            .expect("register one shot");
        event_loop
            .dispatch(Duration::from_secs(1), &mut state)
            .expect("fire one shot");
        assert_eq!(state.notification_history.len(), 1);
        assert_eq!(state.notification_history[0].summary, "Standup");
        assert_eq!(state.notification_history[0].app_name, "kaze-calendar");
        fs::remove_dir_all(dir).expect("test cleanup");
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;
    use kaze_core::KeyboardMode;

    #[test]
    fn competing_keyboard_layers_cannot_remap_during_lock_handoff() {
        for id in [
            "polkit:modal",
            "session:main",
            "capture:editor",
            "switcher",
            "launcher",
        ] {
            assert!(!can_map_while_locking(id, KeyboardMode::Exclusive));
            assert!(!can_map_while_locking(id, KeyboardMode::OnDemand));
        }
        assert!(can_map_while_locking("bar:main", KeyboardMode::None));
        assert!(can_map_while_locking(
            kaze_core::surface::SETTINGS_SURFACE,
            KeyboardMode::OnDemand
        ));
    }

    #[test]
    fn reload_reconciles_external_layout_state_changes() {
        // Unrelated reload keeps runtime layout-set when layout-state.toml is unchanged.
        assert_eq!(
            resolve_reloaded_layout(
                LayoutPreset::Zentui,
                LayoutPreset::Zentui,
                LayoutPreset::Island,
                Some(LayoutPreset::Island),
                Some(LayoutPreset::Island),
            ),
            None
        );
        // Removing layout-state.toml externally restores the configured preset.
        assert_eq!(
            resolve_reloaded_layout(
                LayoutPreset::Zentui,
                LayoutPreset::Zentui,
                LayoutPreset::Island,
                Some(LayoutPreset::Island),
                None,
            ),
            Some(LayoutPreset::Zentui)
        );
        // Editing config preset overrides persisted state.
        assert_eq!(
            resolve_reloaded_layout(
                LayoutPreset::Zentui,
                LayoutPreset::Swiss,
                LayoutPreset::Island,
                Some(LayoutPreset::Island),
                Some(LayoutPreset::Island),
            ),
            Some(LayoutPreset::Swiss)
        );
    }

    #[test]
    fn overlay_mutual_exclusion_closes_previous_menu_before_sync() {
        let mut cfg = Config::default();
        cfg.dock.enabled = true;
        cfg.dock.pinned_apps = vec!["foot.desktop".into()];
        let mut state = AppState::new(cfg);
        state.outputs.insert(
            "DP-1".into(),
            kaze_core::OutputInfo {
                name: "DP-1".into(),
                width: 1920,
                height: 1080,
                scale: 1,
                ..kaze_core::OutputInfo::default()
            },
        );

        let mut extensions: Vec<Box<dyn KazeExtension>> = vec![
            Box::new(ControlCenterExtension::new()),
            Box::new(TrayExtension::new()),
            Box::new(SessionMenuExtension::new()),
            Box::new(DockExtension::new()),
            Box::new(LauncherExtension::new()),
            Box::new(ClipboardExtension::new(None, None)),
        ];
        {
            let mut ctx = ShellContext::new(&mut state);
            for ext in &mut extensions {
                ext.on_init(&mut ctx);
            }
        }
        let mut prev_open = BTreeSet::new();

        {
            let mut ctx = ShellContext::new(&mut state);
            extensions[0].on_ipc("cc-open", &[], &mut ctx);
        }
        let _ = enforce_overlay_mutual_exclusion(&mut extensions, &mut state, &mut prev_open);
        assert_eq!(
            open_overlay_menus(&extensions),
            BTreeSet::from(["cc:main".into()])
        );
        assert!(state.cc_open);

        {
            let mut ctx = ShellContext::new(&mut state);
            let menu = kaze_core::TrayMenuState {
                service: ":1.42".into(),
                menu_path: "/Menu".into(),
                items: vec![kaze_core::TrayMenuEntry {
                    id: 1,
                    label: "Open".into(),
                    enabled: true,
                    ..kaze_core::TrayMenuEntry::default()
                }],
            };
            extensions[1].on_event(&SystemEvent::TrayMenuLoaded(menu), &mut ctx);
        }
        let (_, actions) =
            enforce_overlay_mutual_exclusion(&mut extensions, &mut state, &mut prev_open);
        assert_eq!(
            open_overlay_menus(&extensions),
            BTreeSet::from(["tray:menu".into()])
        );
        assert!(!state.cc_open);
        let _ = actions;

        {
            let mut ctx = ShellContext::new(&mut state);
            extensions[2].on_ipc("session-menu-toggle", &[], &mut ctx);
        }
        let (_, actions) =
            enforce_overlay_mutual_exclusion(&mut extensions, &mut state, &mut prev_open);
        assert_eq!(
            open_overlay_menus(&extensions),
            BTreeSet::from(["session:main".into()])
        );
        assert!(actions.contains(&ShellAction::TrayMenuVisibility(false)));

        {
            let mut ctx = ShellContext::new(&mut state);
            extensions[3].on_ipc("dock-menu-open", &["foot.desktop".into()], &mut ctx);
        }
        let _ = enforce_overlay_mutual_exclusion(&mut extensions, &mut state, &mut prev_open);
        assert_eq!(
            open_overlay_menus(&extensions),
            BTreeSet::from(["dock:menu".into()])
        );

        {
            let mut ctx = ShellContext::new(&mut state);
            extensions[4].on_ipc("launcher-toggle", &[], &mut ctx);
        }
        let _ = enforce_overlay_mutual_exclusion(&mut extensions, &mut state, &mut prev_open);
        assert_eq!(
            open_overlay_menus(&extensions),
            BTreeSet::from(["launcher:main".into()])
        );

        {
            let mut ctx = ShellContext::new(&mut state);
            extensions[5].on_ipc("clipboard-toggle", &[], &mut ctx);
        }
        let _ = enforce_overlay_mutual_exclusion(&mut extensions, &mut state, &mut prev_open);
        assert_eq!(
            open_overlay_menus(&extensions),
            BTreeSet::from(["clipboard:main".into()])
        );
    }
}
