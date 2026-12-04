#![deny(clippy::unwrap_used)]

use kaze_config::{ConfigPaths, ConfigService};
use kaze_core::time::time_format::{format_local_time, format_local_unix_time};
use kaze_ipc::resolve_socket_path;
use kaze_launcher::launcher_provider::LauncherResult;
use kaze_notification::notification::{CloseReason, Notification, NotificationRequest, Origin};
use kaze_pipewire::pipewire_poll_source::PollFd;
use kaze_render::core::styles::ColorF;
use kaze_render::{Color, Scene};
use kaze_scripting::ui::ui_tree::{UiTreeNode, UiTreeValue};
use kaze_shell_bar::bar::Workspace;
use kaze_shell_bar::bar_layout::ConfiguredBar;
use kaze_shell_bar::corners::{concave_corner_scene, HotCornerEdge};
use kaze_shell_bar::dock::{Dock, DockApp, DockState};
use kaze_shell_bar::tray_menu::{TrayMenu, TrayMenuView};
use kaze_shell_bar::wallpaper::{wallpaper_scene, WallpaperFillMode};
use kaze_shell_bar::widget::{
    BarEvent, BarSnapshot, TrayItemSnapshot, WindowSnapshot, WorkspaceSnapshot,
};
use kaze_shell_bar::widget_action::WidgetAction;
use kaze_shell_bar::widget_factory::build_configured_bar;
use kaze_shell_bar::widget_gesture::Gesture;
use kaze_shell_panels::calendar_panel::{CalendarAction, CalendarPanel};
use kaze_shell_panels::clipboard_panel::{ClipboardAction, ClipboardEntry, ClipboardPanel};
use kaze_shell_panels::control_center::{
    ControlCenter, ControlCenterAction, ControlCenterTab, QuickToggle,
};
use kaze_shell_panels::launcher_panel::{LauncherAction, LauncherPanel};
use kaze_shell_panels::notification_toast::NotificationToast;
use kaze_shell_panels::osd::{Osd, OsdKind};
use kaze_shell_panels::overview::{Overview, OverviewAction, OverviewWindow, OverviewWorkspace};
use kaze_shell_panels::panel_manager::{PanelContext, PanelId, PanelManager};
use kaze_shell_panels::switcher::{Switcher, SwitcherAction};
use kaze_shell_panels::wallpaper_panel::{WallpaperEntry, WallpaperPanel, WallpaperPanelAction};
use kaze_shell_panels::{parity_extras as extras, parity_panels as panels};
use kaze_shell_session::desktop_widgets::{DesktopSnapshot, DesktopWidgetKind, DesktopWidgetsHost};
use kaze_shell_session::dialogs::{ConfirmAction, ConfirmDialog};
use kaze_shell_session::lockscreen::{AuthState, LockScreenAction, LockScreenView};
use kaze_shell_session::parity_session::{
    self, Countdown, DialogParity, LockscreenParity, PolkitParity, SessionParity, SettingsParity,
};
use kaze_shell_session::plugin_layer::PluginLayer;
use kaze_shell_session::polkit_dialog::{PolkitAction, PolkitDialog};
use kaze_shell_session::session_menu::{SessionAction, SessionMenu};
use kaze_shell_session::settings_window::{SettingsPatch, SettingsTab, SettingsWindow};
use kaze_shell_session::setup_wizard::SetupWizard;
use kaze_shell_wayland::draw_bridge::ui_draw_list_to_scene;
use kaze_shell_wayland::{
    Anchor, KeyboardMode, LayerRole, OutputInfo, SurfaceSpec, WaylandPresenter,
};
use kaze_system::desktop_entry::{DesktopEntry, DesktopSources};
use kaze_system::system_monitor_service::{MonitorConfig, SystemMonitorService, SystemStats};
use kaze_ui::geometry::{Point, Rect};
use kaze_ui::input::{InputEvent, TextEvent};
use kaze_ui::{HitRegion, ThemeStyle};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::application_ipc::ApplicationIpc;
use crate::application_services::BackendServices;
use crate::application_ui::UiSurfaceHost;
use crate::live_backends::{LiveBackendEvent, LiveBackends, LiveTrayCommand};
use crate::live_compositor::{LiveCompositor, LiveWindow};
use crate::live_features::LiveFeatures;
use crate::live_media_net::{LiveMediaNet, LiveMediaNetCommand, LiveMediaNetEvent};
use crate::live_services::{LivePowerCommand, LivePowerEvent, LivePowerServices};
use crate::live_session;
use crate::parity_bridge::{
    self, BarGeometry, ControlCenterMetadata, RenderedPanel, SessionPanelState,
};

static SIGNAL_STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_termination_signal(_sig: libc::c_int) {
    SIGNAL_STOP.store(true, Ordering::Release);
}

pub fn default_theme_style() -> ThemeStyle {
    let color = kaze_theme::color::RgbaColor::rgb_hex;
    ThemeStyle {
        surface: color(0x0d1013),
        surface_variant: color(0x171a1d),
        primary: color(0x89b4fa),
        on_primary: color(0x080a0d),
        text: color(0xe8edf5),
        muted: color(0x9aa4b2),
        outline: kaze_theme::color::RgbaColor::rgba(1.0, 1.0, 1.0, 0.10),
        danger: color(0xe26b5c),
        radius: 12.0,
        spacing: 8.0,
        elevation: 4.0,
        typography_scale: 1.0,
        resolved_palette: None,
    }
}

fn format_local_clock() -> (String, String) {
    (
        kaze_core::time::time_format::format_local_time("%H:%M"),
        kaze_core::time::time_format::format_local_time("%a %b %d"),
    )
}

struct ActiveTrayMenu {
    item_id: String,
    menu_path: String,
    anchor_x: i32,
    anchor_y: i32,
    view: TrayMenuView,
}

enum NotificationSyncOp {
    SetDnd(bool),
    ClearAll,
    Dismiss(u32),
}

pub struct ShellGuiState {
    pub style: ThemeStyle,
    pub bar_visible: bool,
    pub dock_visible: bool,
    pub locked: bool,
    pub lock_confirmed: bool,
    pub active_workspace: i32,
    pub audio_volume: u8,
    pub audio_muted: bool,
    pub clock_text: String,
    pub date_text: String,
    pub panel_manager: PanelManager,
    pub launcher: LauncherPanel,
    pub control_center: ControlCenter,
    pub notifications: NotificationToast,
    pub calendar: CalendarPanel,
    pub clipboard: ClipboardPanel,
    pub wallpaper_panel: WallpaperPanel,
    pub osd: Osd,
    pub overview: Overview,
    pub switcher: Switcher,
    pub settings: SettingsWindow,
    pub session_menu: SessionMenu,
    session_keyboard_selected: bool,
    pub lockscreen: LockScreenView,
    pub polkit: PolkitDialog,
    pub dirty: bool,
    desktop_entries: Vec<DesktopEntry>,
    icon_paths: HashMap<String, String>,
    pinned_apps: Vec<String>,
    wallpaper_path: Option<String>,
    cpu_percent: f32,
    ram_percent: f32,
    workspaces: Vec<Workspace>,
    active_window_title: String,
    running_windows: Vec<LiveWindow>,
    tray_items: Vec<String>,
    network_status: String,
    wifi_enabled: bool,
    bluetooth_powered: bool,
    bluetooth_available: bool,
    bluetooth_connected_count: u32,
    media_playing: bool,
    media_title: String,
    media_artist: String,
    battery_percent: Option<u8>,
    pub brightness_percent: Option<u8>,
    pub power_profile: String,
    pub battery_charging: bool,
    pub battery_plugged: bool,
    pub caffeine_active: bool,
    pub nightlight_active: bool,
    pub nightlight_temp_override: Option<u32>,
    pub nightlight_forced: bool,
    pub dark_mode: bool,
    pub settings_target_widget: Option<String>,
    workspace_alerts: Vec<String>,
    pending_power_commands: Vec<LivePowerCommand>,
    dock_hover_pos: Option<kaze_ui::geometry::Point>,
    bar_hover_pos: Option<kaze_ui::geometry::Point>,
    last_panel_hits: Vec<HitRegion>,
    rendered_panel: Option<PanelId>,
    panel_hover: Option<String>,
    panel_slider: Option<HitRegion>,
    settings_page: Option<(SettingsTab, usize)>,
    settings_subtab: usize,
    settings_scroll: f32,
    settings_sidebar_scroll: f32,
    settings_focus: Option<String>,
    settings_advanced: Option<bool>,
    settings_overridden_only: bool,
    clipboard_query: String,
    clipboard_scroll: f32,
    session_pending_entry: Option<usize>,
    toast_dismiss: HashMap<String, (u32, Rect)>,
    audio_output_device: Option<String>,
    audio_input_device: Option<String>,
    hostname: String,
    wallpaper_sort_mode: usize,
    wallpaper_flatten: bool,
    wallpaper_favorites: HashSet<String>,
    wallpaper_keyboard_selected: bool,
    monitor_w: u32,
    monitor_h: u32,
    bar_height: u32,
    bar_margin_edge: i32,
    bar_margin_ends: i32,
    bar_bg_opacity: f32,
    bar_floating_islands: bool,
    request_shutdown: bool,
    dmenu_active: bool,
    dmenu_finished: Option<Option<String>>,
    polkit_cookie: Option<String>,
    polkit_uids: Vec<u32>,
    pending_volume: Option<u8>,
    pending_mute_toggle: bool,
    pending_mic_volume: Option<u8>,
    pending_mic_mute_toggle: bool,
    pending_brightness: Option<u8>,
    pending_launcher_query: Option<String>,
    pending_settings_patches: Vec<SettingsPatch>,
    pending_notification_ops: Vec<NotificationSyncOp>,
    pending_dbus_notif_closes: Vec<u32>,
    pending_workspace_switch: Option<String>,
    pending_focus_window: Option<String>,
    pending_close_window: Option<String>,
    pending_workspace_alerts: Vec<String>,
    pending_media_net: Vec<LiveMediaNetCommand>,
    pending_screenshot: Option<String>,
    password_verifier: fn(&str) -> Result<bool, String>,
    session_runner: fn(SessionAction) -> Result<(), String>,
    pub motion: crate::motion::ShellMotion,
    last_panel_spec: Option<SurfaceSpec>,
    last_panel_scene: Option<Scene>,
    last_wallpaper_scene: Option<Scene>,
    settings_window_size: Option<(u32, u32)>,
    pending_tray_commands: Vec<LiveTrayCommand>,
    active_tray_menu: Option<ActiveTrayMenu>,
    desktop_widgets: DesktopWidgetsHost,
    hot_corner_armed: Option<(HotCornerEdge, Instant)>,
    hot_corner_triggered: Option<HotCornerEdge>,
    setup_wizard: SetupWizard,
    wizard_telemetry: bool,
    wizard_wallpaper_colors: bool,
    color_picker_hsv: (f32, f32, f32, f32),
    plugin_layer_title: String,
    plugin_layer_tree: Option<UiTreeNode>,
    confirm_dialog: Option<(ConfirmDialog, String)>,
    pub layout_preset: kaze_ui::LayoutPreset,
    pub island_expanded: bool,
    pub island_activity: Option<(String, String)>,
    pub display_status: String,
}

fn theme_style_from_config(config: &kaze_config::config_types::Config) -> ThemeStyle {
    LiveFeatures::resolve_theme_style(config)
}

impl Default for ShellGuiState {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellGuiState {
    pub fn new() -> Self {
        let (clock_text, date_text) = format_local_clock();
        let config_service = ConfigService::with_watch(ConfigPaths::from_environment(), false).ok();
        let config = config_service
            .as_ref()
            .map(|service| service.config().clone())
            .unwrap_or_default();
        static I18N_INIT: std::sync::Once = std::sync::Once::new();
        I18N_INIT.call_once(|| {
            crate::shell_identity::shell_application_identity();
            if let Ok(mut i18n) = kaze_core::i18n::i18n_service::Service::instance().write() {
                i18n.init(&config.shell.lang);
            }
        });
        let hostname = std::fs::read_to_string("/proc/sys/kernel/hostname")
            .unwrap_or_default()
            .trim()
            .to_owned();
        let wallpaper_path = config_service
            .as_ref()
            .map(|service| service.wallpaper().default_wallpaper_path(None).to_owned())
            .filter(|path| Path::new(path).is_file());
        let sources = DesktopSources {
            user_data: std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join(".local/share")),
            data_dirs: vec![PathBuf::from("/usr/share")],
            desktops: std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        };
        let desktop_entries = sources.scan(&std::env::var("LANG").unwrap_or_default());
        let icon_paths = HashMap::new();
        let launcher = launcher_panel_for(&desktop_entries, &icon_paths);
        let pinned_apps = config.dock.pinned.clone();
        let style = theme_style_from_config(&config);
        let bar_cfg = config.bars.first();
        let bar_visible = bar_cfg.is_none_or(|bar| bar.enabled);
        let bar_height = bar_cfg.map_or(38, |bar| bar.thickness.clamp(28, 72) as u32);
        let bar_margin_edge = bar_cfg.map_or(0, |bar| bar.margin_edge.max(0));
        let bar_margin_ends = bar_cfg.map_or(0, |bar| bar.margin_ends.value.clamp(0, 64));
        let bar_bg_opacity = bar_cfg.map_or(0.92, |bar| bar.background_opacity);
        let bar_floating_islands = bar_cfg.is_some_and(|bar| {
            bar.background_opacity < 0.05 || !bar.widget_capsule_groups.is_empty()
        });
        let dock_visible = if config_service.is_some() {
            config.dock.enabled
        } else {
            true
        };
        let mut state = Self {
            style,
            bar_visible,
            dock_visible,
            locked: false,
            lock_confirmed: false,
            active_workspace: 0,
            audio_volume: 0,
            audio_muted: false,
            clock_text,
            date_text,
            panel_manager: PanelManager::default(),
            launcher,
            control_center: ControlCenter {
                volume: 0.0,
                brightness: 0.7,
                ..ControlCenter::default()
            },
            notifications: NotificationToast::default(),
            calendar: CalendarPanel {
                year: format_local_time("%Y").parse().unwrap_or(1970),
                month: format_local_time("%m").parse().unwrap_or(1),
                selected_day: format_local_time("%d").parse().unwrap_or(1),
                ..CalendarPanel::default()
            },
            clipboard: ClipboardPanel::default(),
            wallpaper_panel: WallpaperPanel::new(),
            osd: Osd::new(OsdKind::Volume, 0.5, Duration::ZERO),
            overview: Overview {
                columns: 3,
                selected: 0,
                windows: Vec::new(),
            },
            switcher: Switcher::default(),
            settings: SettingsWindow::new(config),
            session_menu: SessionMenu::default(),
            session_keyboard_selected: false,
            lockscreen: LockScreenView::default(),
            polkit: PolkitDialog::default(),
            dirty: true,
            desktop_entries,
            icon_paths,
            pinned_apps,
            wallpaper_path,
            cpu_percent: 0.0,
            ram_percent: 0.0,
            workspaces: Vec::new(),
            active_window_title: String::new(),
            running_windows: Vec::new(),
            tray_items: Vec::new(),
            network_status: String::new(),
            wifi_enabled: false,
            bluetooth_powered: false,
            bluetooth_available: false,
            bluetooth_connected_count: 0,
            media_playing: false,
            media_title: String::new(),
            media_artist: String::new(),
            battery_percent: None,
            brightness_percent: None,
            power_profile: String::new(),
            battery_charging: false,
            battery_plugged: false,
            caffeine_active: false,
            nightlight_active: false,
            nightlight_temp_override: None,
            nightlight_forced: false,
            dark_mode: true,
            settings_target_widget: None,
            workspace_alerts: Vec::new(),
            pending_power_commands: Vec::new(),
            dock_hover_pos: None,
            bar_hover_pos: None,
            last_panel_hits: Vec::new(),
            rendered_panel: None,
            panel_hover: None,
            panel_slider: None,
            settings_page: None,
            settings_subtab: 0,
            settings_scroll: 0.0,
            settings_sidebar_scroll: 0.0,
            settings_focus: None,
            settings_advanced: None,
            settings_overridden_only: false,
            clipboard_query: String::new(),
            clipboard_scroll: 0.0,
            session_pending_entry: None,
            toast_dismiss: HashMap::new(),
            audio_output_device: None,
            audio_input_device: None,
            hostname,
            wallpaper_sort_mode: 0,
            wallpaper_flatten: false,
            wallpaper_favorites: HashSet::new(),
            wallpaper_keyboard_selected: false,
            monitor_w: 1920,
            monitor_h: 1080,
            bar_height,
            bar_margin_edge,
            bar_margin_ends,
            bar_bg_opacity,
            bar_floating_islands,
            request_shutdown: false,
            dmenu_active: false,
            dmenu_finished: None,
            polkit_cookie: None,
            polkit_uids: Vec::new(),
            pending_volume: None,
            pending_mute_toggle: false,
            pending_mic_volume: None,
            pending_mic_mute_toggle: false,
            pending_brightness: None,
            pending_launcher_query: None,
            pending_settings_patches: Vec::new(),
            pending_notification_ops: Vec::new(),
            pending_dbus_notif_closes: Vec::new(),
            pending_workspace_switch: None,
            pending_focus_window: None,
            pending_close_window: None,
            pending_workspace_alerts: Vec::new(),
            pending_media_net: Vec::new(),
            pending_screenshot: None,
            password_verifier: live_session::verify_user_password,
            session_runner: live_session::run_session_action,
            motion: crate::motion::ShellMotion::new(),
            last_panel_spec: None,
            last_panel_scene: None,
            last_wallpaper_scene: None,
            settings_window_size: None,
            pending_tray_commands: Vec::new(),
            active_tray_menu: None,
            desktop_widgets: DesktopWidgetsHost::default(),
            hot_corner_armed: None,
            hot_corner_triggered: None,
            setup_wizard: SetupWizard::default(),
            wizard_telemetry: false,
            wizard_wallpaper_colors: false,
            color_picker_hsv: (0.55, 0.55, 0.78, 1.0),
            plugin_layer_title: String::new(),
            plugin_layer_tree: None,
            confirm_dialog: None,
            layout_preset: kaze_ui::LayoutPreset::load_persisted(),
            island_expanded: false,
            island_activity: None,
            display_status: String::new(),
        };
        parity_bridge::set_active_preset(state.layout_preset);
        state.apply_preset_bar_geometry(state.layout_preset);
        state.sync_desktop_widgets_from_config();
        state.refresh_live_data();
        state
    }

    fn apply_preset_bar_geometry(&mut self, preset: kaze_ui::LayoutPreset) {
        let geom = preset.geometry();
        self.bar_height = geom.bar_thickness as u32;
        match preset {
            kaze_ui::LayoutPreset::Island => {
                self.bar_visible = true;
                self.bar_margin_edge = 8;
                self.bar_margin_ends = 12;
                self.bar_bg_opacity = 0.0;
                if let Some(bar) = self.settings.config.bars.first_mut() {
                    bar.enabled = true;
                    bar.position = "top".to_owned();
                    bar.thickness = geom.bar_thickness;
                    bar.margin_edge = 8;
                    bar.background_opacity = 0.0;
                    bar.radius = 0;
                    bar.border_width = 0.0;
                }
            }
            kaze_ui::LayoutPreset::Zentui => {
                self.bar_visible = true;
                self.bar_margin_edge = 8;
                self.bar_margin_ends = 8;
                self.bar_bg_opacity = 0.96;
                if let Some(bar) = self.settings.config.bars.first_mut() {
                    bar.enabled = true;
                    bar.position = "left".to_owned();
                    bar.thickness = geom.bar_thickness;
                    bar.margin_edge = 8;
                    bar.background_opacity = 0.96;
                    bar.radius = 16;
                    bar.border_width = 1.0;
                }
            }
            kaze_ui::LayoutPreset::Swiss => {
                self.bar_visible = true;
                self.bar_margin_edge = 0;
                self.bar_margin_ends = 0;
                self.bar_bg_opacity = 1.0;
                if let Some(bar) = self.settings.config.bars.first_mut() {
                    bar.enabled = true;
                    bar.position = "top".to_owned();
                    bar.thickness = geom.bar_thickness;
                    bar.margin_edge = 0;
                    bar.background_opacity = 1.0;
                    bar.radius = 0;
                    bar.border_width = 1.0;
                }
            }
            kaze_ui::LayoutPreset::Ghost => {
                self.bar_visible = false;
                self.bar_margin_edge = 0;
                self.bar_margin_ends = 0;
                self.bar_bg_opacity = 0.96;
                if let Some(bar) = self.settings.config.bars.first_mut() {
                    bar.enabled = true;
                    bar.position = "top".to_owned();
                    bar.thickness = geom.bar_thickness;
                    bar.margin_edge = 0;
                    bar.background_opacity = 0.96;
                    bar.radius = 0;
                    bar.border_width = 1.0;
                }
            }
        }
    }

    pub fn apply_layout_preset(&mut self, preset: kaze_ui::LayoutPreset) {
        self.layout_preset = preset;
        parity_bridge::set_active_preset(preset);
        preset.persist();
        self.apply_preset_bar_geometry(preset);
        if preset != kaze_ui::LayoutPreset::Island {
            self.island_expanded = false;
        }
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|v| !v.is_empty()) {
            let geom = preset.geometry();
            let batch = format!(
                "keyword general:gaps_in {};keyword general:gaps_out {};keyword general:border_size {};keyword decoration:rounding {};keyword decoration:blur:enabled {}",
                geom.hypr_gaps_in,
                geom.hypr_gaps_out,
                geom.hypr_border,
                geom.hypr_rounding,
                if geom.blur_enabled { "true" } else { "false" }
            );
            let _ = std::process::Command::new("hyprctl")
                .args(["--batch", &batch])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
        self.dirty = true;
    }

    pub fn set_password_verifier(&mut self, verifier: fn(&str) -> Result<bool, String>) {
        self.password_verifier = verifier;
    }

    pub fn set_session_runner(&mut self, runner: fn(SessionAction) -> Result<(), String>) {
        self.session_runner = runner;
    }

    pub fn init_from_live_backends(&mut self, backends: &mut LiveBackends) {
        let (volume, muted) = backends.audio_state();
        let (out_dev, in_dev) = backends.audio_devices();
        self.audio_output_device = out_dev;
        self.audio_input_device = in_dev;
        if volume > 0 || muted {
            self.audio_volume = volume;
            self.audio_muted = muted;
            self.control_center.volume = f32::from(volume) / 100.0;
        }
        if let Some(brightness) = backends.brightness_percent() {
            self.control_center.brightness = f32::from(brightness) / 100.0;
        }
        let mut icon_paths = HashMap::new();
        for entry in &self.desktop_entries {
            if !entry.icon.is_empty() {
                if let Some(path) = backends.resolve_app_icon(&entry.icon) {
                    icon_paths.insert(entry.path.to_string_lossy().into_owned(), path);
                }
            }
        }
        self.icon_paths = icon_paths;
        self.launcher = launcher_panel_for(&self.desktop_entries, &self.icon_paths);
        self.dirty = true;
    }

    pub fn apply_live_events(
        &mut self,
        events: Vec<LiveBackendEvent>,
        services: Option<&mut BackendServices>,
        dbus_to_mgr: &mut HashMap<u32, u32>,
    ) -> bool {
        if events.is_empty() {
            return false;
        }
        let mut manager_mutated = false;
        let now = Instant::now();
        let wall_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        if let Some(services) = services {
            for event in events {
                match event {
                    LiveBackendEvent::NotificationAdded {
                        id,
                        app_name,
                        summary,
                        body,
                        actions,
                        urgency,
                        timeout_ms,
                    } => {
                        let replaces_id = dbus_to_mgr.get(&id).copied().unwrap_or(0);
                        let flat_actions: Vec<String> = actions
                            .into_iter()
                            .flat_map(|(key, label)| [key, label])
                            .collect();
                        let urgency = match urgency {
                            0 => kaze_notification::Urgency::Low,
                            2 => kaze_notification::Urgency::Critical,
                            _ => kaze_notification::Urgency::Normal,
                        };
                        let mgr_id = services.notifications.add_or_replace(
                            NotificationRequest {
                                replaces_id,
                                origin: Origin::External,
                                app_name,
                                summary,
                                body,
                                actions: flat_actions,
                                urgency,
                                timeout: timeout_ms,
                                persist_in_history: true,
                                ..NotificationRequest::default()
                            },
                            now,
                            wall_ms,
                        );
                        dbus_to_mgr.insert(id, mgr_id);
                        manager_mutated = true;
                    }
                    LiveBackendEvent::NotificationClosed(id) => {
                        if let Some(mgr_id) = dbus_to_mgr.remove(&id) {
                            let _ = services
                                .notifications
                                .close(mgr_id, CloseReason::ClosedByCall);
                            manager_mutated = true;
                        }
                    }
                    LiveBackendEvent::ScreenSaverInhibited(inhibited) => {
                        self.control_center.caffeine = inhibited;
                    }
                    LiveBackendEvent::AudioChanged { volume, muted } => {
                        self.audio_volume = volume;
                        self.audio_muted = muted;
                        self.control_center.volume = f32::from(volume) / 100.0;
                    }
                    LiveBackendEvent::TrayChanged(items) => {
                        self.tray_items = items;
                    }
                    LiveBackendEvent::TrayMenuLoaded {
                        item_id,
                        menu_path,
                        anchor_x,
                        anchor_y,
                        items,
                    } => {
                        self.active_tray_menu = Some(ActiveTrayMenu {
                            item_id,
                            menu_path,
                            anchor_x,
                            anchor_y,
                            view: TrayMenuView { items },
                        });
                    }
                }
            }
            if manager_mutated {
                self.sync_notifications_from_backend(services);
            }
        } else {
            for event in events {
                match event {
                    LiveBackendEvent::NotificationAdded {
                        id,
                        app_name,
                        summary,
                        body,
                        ..
                    } => {
                        self.push_notification(id, app_name, summary, body);
                    }
                    LiveBackendEvent::NotificationClosed(id) => {
                        self.notifications.dismiss(id);
                    }
                    LiveBackendEvent::ScreenSaverInhibited(inhibited) => {
                        self.control_center.caffeine = inhibited;
                    }
                    LiveBackendEvent::AudioChanged { volume, muted } => {
                        self.audio_volume = volume;
                        self.audio_muted = muted;
                        self.control_center.volume = f32::from(volume) / 100.0;
                    }
                    LiveBackendEvent::TrayChanged(items) => {
                        self.tray_items = items;
                    }
                    LiveBackendEvent::TrayMenuLoaded {
                        item_id,
                        menu_path,
                        anchor_x,
                        anchor_y,
                        items,
                    } => {
                        self.active_tray_menu = Some(ActiveTrayMenu {
                            item_id,
                            menu_path,
                            anchor_x,
                            anchor_y,
                            view: TrayMenuView { items },
                        });
                    }
                }
            }
        }
        self.dirty = true;
        true
    }

    pub fn sync_notifications_from_backend(&mut self, services: &BackendServices) {
        self.notifications.items = services.notifications.all().iter().cloned().collect();
        self.notifications.dnd = services.notifications.dnd();
        self.control_center.dnd = self.notifications.dnd;
        self.dirty = true;
    }

    pub fn flush_backend_services(
        &mut self,
        services: &mut BackendServices,
        dbus_to_mgr: Option<&mut HashMap<u32, u32>>,
        live_backends: Option<&LiveBackends>,
    ) {
        let patches = std::mem::take(&mut self.pending_settings_patches);
        if !patches.is_empty() {
            let mut applied = false;
            for patch in patches {
                let segments: Vec<&str> = patch
                    .path
                    .split('.')
                    .filter(|segment| !segment.is_empty())
                    .collect();
                if segments.is_empty() {
                    continue;
                }
                if let Some(value) = json_to_toml(&patch.value) {
                    if services.config.set_override(&segments, value).is_ok() {
                        applied = true;
                    }
                }
            }
            if applied {
                let wallpaper = Some(
                    services
                        .config
                        .wallpaper()
                        .default_wallpaper_path(None)
                        .to_owned(),
                )
                .filter(|path| Path::new(path).is_file());
                self.apply_config(services.config.config().clone(), wallpaper);
            }
        }
        let ops = std::mem::take(&mut self.pending_notification_ops);
        if !ops.is_empty() {
            let mut dbus_map = dbus_to_mgr;
            for op in ops {
                match op {
                    NotificationSyncOp::SetDnd(enabled) => {
                        services.notifications.set_dnd(enabled);
                    }
                    NotificationSyncOp::ClearAll => {
                        let ids: Vec<u32> = services
                            .notifications
                            .all()
                            .iter()
                            .map(|item| item.id)
                            .collect();
                        for id in ids {
                            let _ = services.notifications.close(id, CloseReason::Dismissed);
                        }
                        if let Some(map) = dbus_map.as_deref_mut() {
                            for dbus_id in map.keys().copied().collect::<Vec<_>>() {
                                map.remove(&dbus_id);
                                self.pending_dbus_notif_closes.push(dbus_id);
                            }
                        }
                    }
                    NotificationSyncOp::Dismiss(id) => {
                        let _ = services.notifications.close(id, CloseReason::Dismissed);
                        if let Some(map) = dbus_map.as_deref_mut() {
                            let matched: Vec<u32> = map
                                .iter()
                                .filter_map(|(&dbus_id, &mgr_id)| (mgr_id == id).then_some(dbus_id))
                                .collect();
                            for dbus_id in matched {
                                map.remove(&dbus_id);
                                self.pending_dbus_notif_closes.push(dbus_id);
                            }
                        }
                    }
                }
            }
            if let Some(live) = live_backends {
                for dbus_id in std::mem::take(&mut self.pending_dbus_notif_closes) {
                    live.close_notification(dbus_id);
                }
            }
            self.sync_notifications_from_backend(services);
        }
    }

    pub fn sync_from_compositor(&mut self, compositor: &LiveCompositor) {
        let workspaces = compositor.workspaces().to_vec();
        let alerts = compositor
            .alerts()
            .tokens()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let title = compositor.active_window_title().to_owned();
        let windows = compositor.windows().to_vec();
        if workspaces != self.workspaces
            || title != self.active_window_title
            || windows != self.running_windows
            || alerts != self.workspace_alerts
        {
            self.workspace_alerts = alerts;
            if let Some(ws) = workspaces.iter().find(|w| w.active) {
                self.active_workspace = ws.id;
                self.motion.notify_workspace(ws.id);
            }
            self.workspaces = workspaces;
            self.active_window_title = title;
            self.switcher.set_windows(
                windows
                    .iter()
                    .map(|w| (w.id.clone(), w.title.clone()))
                    .collect(),
            );
            self.running_windows = windows;
            self.dirty = true;
        }
    }

    pub fn flush_compositor(&mut self, compositor: &mut LiveCompositor) {
        if let Some(target) = self.pending_workspace_switch.take() {
            let _ = compositor.switch_workspace(&target);
            compositor.refresh();
            self.sync_from_compositor(compositor);
        }
        if let Some(window_id) = self.pending_focus_window.take() {
            let _ = compositor.focus_window(&window_id);
            compositor.refresh();
            self.sync_from_compositor(compositor);
        }
        if let Some(window_id) = self.pending_close_window.take() {
            let _ = compositor.close_window(&window_id);
            compositor.refresh();
            self.sync_from_compositor(compositor);
        }
        let mut alerts_mutated = false;
        for alert_cmd in std::mem::take(&mut self.pending_workspace_alerts) {
            let (verb, rest) = alert_cmd.split_once(' ').unwrap_or((&alert_cmd, ""));
            let rest = rest.trim();
            match verb {
                "workspace-alert-add" => {
                    if !rest.is_empty() {
                        let _ = compositor.alerts_mut().add(rest);
                        alerts_mutated = true;
                    }
                }
                "workspace-alert-add-window" => {
                    if let Some(ws) = compositor
                        .windows()
                        .iter()
                        .find(|w| w.id == rest || w.app_id == rest)
                        .map(|w| w.workspace.clone())
                    {
                        if !ws.is_empty() {
                            let _ = compositor.alerts_mut().add(&ws);
                            alerts_mutated = true;
                        }
                    }
                }
                "workspace-alert-clear" => {
                    if !rest.is_empty() {
                        compositor.alerts_mut().clear(rest);
                        alerts_mutated = true;
                    }
                }
                "workspace-alert-clear-all" => {
                    compositor.alerts_mut().clear_all();
                    alerts_mutated = true;
                }
                _ => {}
            }
        }
        for ws in &self.workspaces {
            if ws.active
                && (self.workspace_alerts.contains(&ws.name)
                    || self.workspace_alerts.contains(&ws.id.to_string()))
            {
                compositor.alerts_mut().clear(&ws.name);
                compositor.alerts_mut().clear(&ws.id.to_string());
                alerts_mutated = true;
            }
        }
        if alerts_mutated {
            self.workspace_alerts = compositor
                .alerts()
                .tokens()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            self.dirty = true;
        }
    }

    pub fn flush_live_backends(
        &mut self,
        backends: &mut LiveBackends,
        features: &mut LiveFeatures,
        media_net: &LiveMediaNet,
        power_services: &LivePowerServices,
    ) {
        for command in std::mem::take(&mut self.pending_power_commands) {
            power_services.send_command(command);
        }
        if let Some(percent) = self.pending_volume.take() {
            if let Ok(actual) = backends.set_volume(percent) {
                self.audio_volume = actual;
                self.control_center.volume = f32::from(actual) / 100.0;
                self.dirty = true;
            }
        }
        if self.pending_mute_toggle {
            self.pending_mute_toggle = false;
            if let Ok(muted) = backends.toggle_mute() {
                self.audio_muted = muted;
                self.dirty = true;
            }
        }
        if let Some(percent) = self.pending_mic_volume.take() {
            if let Ok(actual) = backends.set_mic_volume(percent) {
                self.control_center.mic_volume = f32::from(actual) / 100.0;
                self.dirty = true;
            }
        }
        if self.pending_mic_mute_toggle {
            self.pending_mic_mute_toggle = false;
            if let Ok(muted) = backends.toggle_mic_mute() {
                self.control_center.mic_muted = muted;
                self.dirty = true;
            }
        }
        for dbus_id in std::mem::take(&mut self.pending_dbus_notif_closes) {
            backends.close_notification(dbus_id);
        }
        for cmd in std::mem::take(&mut self.pending_tray_commands) {
            backends.send_tray_command(cmd);
        }
        if let Some(percent) = self.pending_brightness.take() {
            if let Ok(actual) = backends.set_brightness(percent) {
                self.control_center.brightness = f32::from(actual) / 100.0;
                self.dirty = true;
            }
        }
        if let Some(query) = self.pending_launcher_query.take() {
            let extras = if query.is_empty() || self.dmenu_active {
                Vec::new()
            } else {
                let mut combined = backends.search_launcher_extras(&query);
                let win_pairs: Vec<(String, String)> = self
                    .running_windows
                    .iter()
                    .map(|w| (w.id.clone(), w.title.clone()))
                    .collect();
                combined.extend(features.search_providers(&query, &win_pairs, &[]));
                combined
            };
            self.launcher.set_extra_results(extras);
            self.dirty = true;
        }
        if let Some(selection) = self.dmenu_finished.take() {
            features.finish_dmenu(selection.as_deref());
            self.dmenu_active = false;
            self.launcher = launcher_panel_for(&self.desktop_entries, &self.icon_paths);
            self.dirty = true;
        }
        for cmd in std::mem::take(&mut self.pending_media_net) {
            media_net.send_command(cmd);
        }
        if let Some(mode) = self.pending_screenshot.take() {
            let dir = std::env::var_os("XDG_PICTURES_DIR")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Pictures")))
                .unwrap_or_else(std::env::temp_dir);
            let _ = features.take_screenshot(&mode, &dir);
        }
    }

    fn sync_lockscreen_status(&mut self) {
        self.lockscreen.clock = self.clock_text.clone();
        self.lockscreen.date = self.date_text.clone();
        self.lockscreen.battery_percent = self.battery_percent;
        self.lockscreen.battery_charging = self.battery_charging;
        self.lockscreen.media_summary = if !self.media_title.is_empty() {
            if self.media_artist.is_empty() {
                self.media_title.clone()
            } else {
                format!("{} - {}", self.media_artist, self.media_title)
            }
        } else {
            String::new()
        };
        if self.lockscreen.user_name.is_empty() {
            self.lockscreen.user_name = std::env::var("USER").unwrap_or_else(|_| "user".to_owned());
        }
    }

    pub fn render_lock_scene_for(&mut self, width: u32, height: u32) -> Scene {
        let monitor_w = width.max(640);
        let monitor_h = height.max(480);
        self.sync_lockscreen_status();
        let wallpaper = self
            .wallpaper_path
            .as_deref()
            .and_then(|path| kaze_render::load_scaled_image_texture(path, monitor_w, monitor_h));
        let avatar = kaze_render::load_scaled_image_texture(
            &self.settings.config.shell.avatar_path,
            128,
            128,
        );
        let mut state = self.lock_parity_state(monitor_w, monitor_h);
        state.wallpaper = wallpaper.as_ref();
        state.avatar = avatar.as_ref();
        let mut scene = parity_bridge::render_lockscreen_scene_parity(&self.style, &state);
        self.motion
            .apply_lock_transition(monitor_w, monitor_h, &mut scene);
        scene
    }

    fn lock_parity_state(&self, width: u32, height: u32) -> LockscreenParity<'_> {
        LockscreenParity {
            width,
            height,
            username: &self.lockscreen.user_name,
            clock: &self.lockscreen.clock,
            date: &self.lockscreen.date,
            password_chars: self.lockscreen.password_mask().chars().count(),
            authenticating: self.lockscreen.authenticating,
            caps_lock: self.lockscreen.caps_lock,
            pam_error: (self.lockscreen.auth_state == AuthState::Failed)
                .then_some("Authentication failed"),
            ..LockscreenParity::default()
        }
    }

    fn push_notification(&mut self, id: u32, app_name: String, summary: String, body: String) {
        self.notifications.items.retain(|item| item.id != id);
        self.notifications.push(Notification {
            id,
            data: NotificationRequest {
                app_name,
                summary,
                body,
                ..NotificationRequest::default()
            },
            ..Notification::default()
        });
    }

    fn apply_config(
        &mut self,
        config: kaze_config::config_types::Config,
        wallpaper_path: Option<String>,
    ) {
        let bar_cfg = config.bars.first();
        self.style = theme_style_from_config(&config);
        self.bar_visible = bar_cfg.is_none_or(|bar| bar.enabled);
        self.bar_height = bar_cfg.map_or(38, |bar| bar.thickness.clamp(28, 72) as u32);
        self.bar_margin_edge = bar_cfg.map_or(0, |bar| bar.margin_edge.max(0));
        self.bar_margin_ends = bar_cfg.map_or(0, |bar| bar.margin_ends.value.clamp(0, 64));
        self.bar_bg_opacity = bar_cfg.map_or(0.92, |bar| bar.background_opacity);
        self.bar_floating_islands = bar_cfg.is_some_and(|bar| {
            bar.background_opacity < 0.05 || !bar.widget_capsule_groups.is_empty()
        });
        self.dock_visible = config.dock.enabled;
        self.pinned_apps = config.dock.pinned.clone();
        if wallpaper_path.is_some() {
            self.wallpaper_path = wallpaper_path;
        }
        self.motion.sync_config(
            config.shell.animation.enabled,
            config.shell.animation.speed,
            !config.shell.animation.enabled,
        );
        self.motion.invalidate_panel_cache();
        self.wizard_telemetry = config.shell.telemetry_enabled;
        self.wizard_wallpaper_colors =
            config.theme.source == kaze_config::config_types::PaletteSource::Wallpaper;
        let show_wizard = config.shell.setup_wizard_enabled;
        self.settings.config = config;
        self.sync_desktop_widgets_from_config();
        if show_wizard && !self.setup_wizard.completed() && self.panel_manager.active().is_none() {
            self.panel_manager
                .open(PanelId::Custom("setup-wizard".to_owned()));
        }
        self.dirty = true;
    }

    fn sync_desktop_widgets_from_config(&mut self) {
        let was_editing = self.desktop_widgets.is_editing();
        self.desktop_widgets.remove_layout();
        self.desktop_widgets.set_edit_mode(was_editing);
        let cfg = &self.settings.config.desktop_widgets;
        for widget in &cfg.widgets {
            if !widget.enabled {
                continue;
            }
            let width = if widget.box_width > 0.0 {
                widget.box_width
            } else if widget.placement_width > 0.0 {
                widget.placement_width
            } else {
                240.0
            };
            let height = if widget.box_height > 0.0 {
                widget.box_height
            } else if widget.placement_height > 0.0 {
                widget.placement_height
            } else {
                112.0
            };
            let x = (widget.cx - width * 0.5).max(16.0);
            let y = (widget.cy - height * 0.5).max(56.0);
            let kind =
                DesktopWidgetKind::from_name(&widget.r#type).unwrap_or(DesktopWidgetKind::Clock);
            self.desktop_widgets.add_builtin(
                kind,
                widget.output_name.clone(),
                Rect {
                    x,
                    y,
                    width,
                    height,
                },
            );
        }
        if was_editing && self.desktop_widgets.cards().is_empty() {
            self.desktop_widgets.add_builtin(
                DesktopWidgetKind::Clock,
                "",
                Rect {
                    x: 32.0,
                    y: 72.0,
                    width: 240.0,
                    height: 112.0,
                },
            );
            self.desktop_widgets.add_builtin(
                DesktopWidgetKind::SystemStats,
                "",
                Rect {
                    x: 32.0,
                    y: 200.0,
                    width: 240.0,
                    height: 112.0,
                },
            );
        }
    }

    fn hot_corner_config(
        &self,
        edge: HotCornerEdge,
    ) -> &kaze_config::config_types::HotCornerConfig {
        let hc = &self.settings.config.hot_corners;
        match edge {
            HotCornerEdge::TopLeft => &hc.top_left,
            HotCornerEdge::TopRight => &hc.top_right,
            HotCornerEdge::BottomLeft => &hc.bottom_left,
            HotCornerEdge::BottomRight => &hc.bottom_right,
        }
    }

    fn trigger_hot_corner(&mut self, edge: HotCornerEdge) {
        let cfg = self.hot_corner_config(edge).clone();
        let action = cfg.action.trim().to_ascii_lowercase();
        if action.is_empty() || action == "none" {
            return;
        }
        self.hot_corner_triggered = Some(edge);
        self.hot_corner_armed = None;
        match action.as_str() {
            "launcher" => {
                let _ = self.handle_action("panel-toggle launcher");
            }
            "overview" => {
                let _ = self.handle_action("panel-toggle overview");
            }
            "control-center" | "control_center" => {
                let _ = self.handle_action("panel-toggle control-center");
            }
            "session" => {
                let _ = self.handle_action("panel-toggle session");
            }
            "lock" => {
                let _ = self.handle_action("session lock");
            }
            "wallpaper" => {
                let _ = self.handle_action("panel-toggle wallpaper");
            }
            "clipboard" => {
                let _ = self.handle_action("panel-toggle clipboard");
            }
            "settings" => {
                let _ = self.handle_action("panel-toggle settings");
            }
            "notifications" => {
                let _ = self.handle_action("panel-toggle notifications");
            }
            "command" | "exec" => {
                if !cfg.command.trim().is_empty() {
                    let _ = crate::live_features::spawn_detached_shell_command(&cfg.command);
                }
            }
            other => {
                let _ = self.handle_action(other);
            }
        }
        self.dirty = true;
    }

    fn tick_hot_corners(&mut self, now: Instant) {
        if let Some((edge, deadline)) = self.hot_corner_armed {
            if now >= deadline {
                self.trigger_hot_corner(edge);
            }
        }
    }

    fn reload_from_disk(&mut self) {
        if let Ok(service) = ConfigService::with_watch(ConfigPaths::from_environment(), false) {
            let wallpaper = Some(service.wallpaper().default_wallpaper_path(None).to_owned())
                .filter(|path| Path::new(path).is_file());
            self.apply_config(service.config().clone(), wallpaper);
        }
    }

    fn persist_settings_patches(&mut self) {
        let patches = self.settings.drain_patches();
        self.pending_settings_patches.extend(patches);
    }

    fn show_osd(&mut self, kind: OsdKind, value: f32, muted: bool) {
        self.osd.kind = kind;
        self.osd.value = value.clamp(0.0, 1.0);
        self.osd.set_muted(muted);
        self.osd.show_for_ms(1500);
    }

    fn populate_wallpapers_if_needed(&mut self) {
        if !self.wallpaper_panel.items.is_empty() {
            return;
        }
        let mut entries = Vec::new();
        let mut dirs = Vec::new();
        if let Some(current) = &self.wallpaper_path {
            if let Some(parent) = Path::new(current).parent() {
                dirs.push(parent.to_path_buf());
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            let h = PathBuf::from(home);
            dirs.push(h.join("Pictures/Wallpapers"));
            dirs.push(h.join("Pictures"));
        }
        let mut seen = HashSet::new();
        for dir in dirs {
            if let Ok(read) = fs::read_dir(&dir) {
                for item in read.flatten() {
                    let path = item.path();
                    if !path.is_file() {
                        continue;
                    }
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(str::to_ascii_lowercase)
                        .unwrap_or_default();
                    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp") {
                        continue;
                    }
                    let path_str = path.to_string_lossy().into_owned();
                    if seen.insert(path_str.clone()) {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path_str.clone());
                        let active = self.wallpaper_path.as_deref() == Some(path_str.as_str());
                        entries.push(WallpaperEntry {
                            path: path_str,
                            name,
                            active,
                        });
                    }
                }
            }
        }
        if let Some(current) = &self.wallpaper_path {
            if seen.insert(current.clone()) {
                let name = Path::new(current)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| current.clone());
                entries.insert(
                    0,
                    WallpaperEntry {
                        path: current.clone(),
                        name,
                        active: true,
                    },
                );
            }
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        self.wallpaper_panel.set_items(entries);
    }

    fn open_or_toggle_panel(
        &mut self,
        toggle: bool,
        target: &str,
        page: Option<&str>,
        anchor: Option<(f32, f32)>,
    ) {
        let id = parse_panel_id(target);
        let mut context = PanelContext::default();
        if let Some((x, y)) = anchor {
            context.anchor_x = Some(x);
            context.anchor_y = Some(y);
        }
        if id == PanelId::ControlCenter {
            let tab = page
                .and_then(ControlCenterTab::parse)
                .unwrap_or(ControlCenterTab::Home);
            context.page = Some(tab.id().to_owned());
            let opened = if toggle {
                self.panel_manager
                    .toggle_with_context(PanelId::ControlCenter, context)
            } else {
                self.panel_manager
                    .open_with_context(PanelId::ControlCenter, context);
                true
            };
            if opened {
                self.control_center.active_tab = tab;
            }
            return;
        }
        if matches!(&id, PanelId::Custom(name) if name == "wallpaper") {
            self.populate_wallpapers_if_needed();
        }
        if toggle {
            self.panel_manager.toggle_with_context(id, context);
        } else {
            self.panel_manager.open_with_context(id, context);
        }
    }

    fn cancel_polkit_if_inactive(&mut self) {
        let polkit_active = matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "polkit"
        );
        if !polkit_active {
            if let Some(cookie) = self.polkit_cookie.take() {
                self.pending_media_net
                    .push(LiveMediaNetCommand::CancelPolkit { cookie });
            }
            if !self.polkit.password_mask().is_empty() {
                let _ = self.polkit.cancel();
            }
        }
    }

    fn set_mic_volume_live(&mut self, percent: u8) {
        let clamped = percent.min(100);
        self.control_center.mic_volume = f32::from(clamped) / 100.0;
        self.pending_mic_volume = Some(clamped);
    }

    fn toggle_mic_mute_live(&mut self) {
        self.control_center.mic_muted = !self.control_center.mic_muted;
        self.pending_mic_mute_toggle = true;
    }

    fn set_volume_live(&mut self, percent: u8) {
        let clamped = percent.min(100);
        self.audio_volume = clamped;
        self.control_center.volume = f32::from(clamped) / 100.0;
        self.pending_volume = Some(clamped);
        self.show_osd(
            OsdKind::Volume,
            f32::from(clamped) / 100.0,
            self.audio_muted,
        );
    }

    fn toggle_mute_live(&mut self) {
        self.audio_muted = !self.audio_muted;
        self.control_center.audio_muted = self.audio_muted;
        self.pending_mute_toggle = true;
        self.show_osd(
            OsdKind::Volume,
            f32::from(self.audio_volume) / 100.0,
            self.audio_muted,
        );
    }

    fn set_brightness_live(&mut self, percent: u8) {
        let clamped = percent.min(100);
        self.brightness_percent = Some(clamped);
        self.control_center.brightness = f32::from(clamped) / 100.0;
        self.pending_brightness = Some(clamped);
        self.show_osd(OsdKind::Brightness, f32::from(clamped) / 100.0, false);
    }

    fn update_launcher_extras(&mut self) {
        let query = self.launcher.query().to_owned();
        if query.is_empty() {
            self.launcher.set_extra_results(Vec::new());
            self.pending_launcher_query = None;
        } else {
            self.pending_launcher_query = Some(query);
        }
    }

    pub fn refresh_live_data(&mut self) -> bool {
        let mut changed = false;
        let battery_percent = read_battery_percentage(Path::new("/sys/class/power_supply"));
        if battery_percent != self.battery_percent {
            self.battery_percent = battery_percent;
            changed = true;
        }
        let (workspaces, active_window_title) = hyprland_snapshot();
        if workspaces != self.workspaces || active_window_title != self.active_window_title {
            self.workspaces = workspaces;
            self.active_window_title = active_window_title;
            changed = true;
        }
        if changed {
            self.dirty = true;
        }
        changed
    }

    pub fn refresh_clock(&mut self) -> bool {
        let (clock, date) = format_local_clock();
        if clock != self.clock_text || date != self.date_text {
            self.clock_text = clock;
            self.date_text = date;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn handle_action(&mut self, action: &str) -> Result<(), String> {
        let was_launcher = self.panel_manager.active() == Some(&PanelId::Launcher);
        let trimmed = action.trim();
        let (verb, rest) = trimmed.split_once(' ').unwrap_or((trimmed, ""));
        let rest = rest.trim();
        let target = rest.split_whitespace().next().unwrap_or("");
        match verb {
            "bar-show" => self.bar_visible = true,
            "bar-hide" => {
                if !rest.is_empty()
                    && !matches!(target, "main" | "bar")
                    && !self
                        .settings
                        .config
                        .bars
                        .iter()
                        .any(|bar| bar.name == target)
                {
                    return Err(format!("bar-hide: unknown bar '{}'", target));
                }
                self.bar_visible = false;
            }
            "bar-toggle" => self.bar_visible = !self.bar_visible,
            "bar-auto-hide-set" => {
                if !matches!(
                    target,
                    "on" | "off" | "smart" | "true" | "false" | "1" | "0"
                ) {
                    return Err("usage: bar-auto-hide-set <on|off|smart|true|false|1|0> [bar-name] [monitor-selector]".to_owned());
                }
                if let Some(bar) = self.settings.config.bars.first_mut() {
                    bar.auto_hide = matches!(target, "on" | "smart" | "true" | "1");
                    bar.smart_auto_hide = target == "smart";
                }
                self.dirty = true;
            }
            "bar-layer-set" => {
                if !matches!(target, "top" | "overlay" | "auto") {
                    return Err("bar-layer-set requires <top|overlay|auto>".to_owned());
                }
                if let Some(bar) = self.settings.config.bars.first_mut() {
                    bar.layer = target.to_owned();
                }
                self.dirty = true;
            }
            "bar-reserve-toggle" => {
                if let Some(bar) = self.settings.config.bars.first_mut() {
                    bar.reserve_space = !bar.reserve_space;
                }
                self.dirty = true;
            }
            "dock-reload" => {}
            "dock-show" => self.dock_visible = true,
            "dock-hide" => self.dock_visible = false,
            "dock-toggle" => self.dock_visible = !self.dock_visible,
            "panel-close" => {
                let should_close = target.is_empty()
                    || self.panel_manager.active() == Some(&parse_panel_id(target));
                if should_close {
                    self.panel_manager.close();
                    if self.dmenu_active {
                        self.dmenu_finished = Some(None);
                    }
                }
            }
            "panel-open" => {
                let mut parts = rest.split_whitespace();
                let panel = parts.next().unwrap_or("");
                let page = parts.next();
                self.open_or_toggle_panel(false, panel, page, None);
            }
            "panel-toggle" => {
                let mut parts = rest.split_whitespace();
                let panel = parts.next().unwrap_or("");
                let page = parts.next();
                self.open_or_toggle_panel(true, panel, page, None);
            }
            "launcher" => {
                self.panel_manager.toggle(PanelId::Launcher);
            }
            "control-center" => {
                self.panel_manager.toggle(PanelId::ControlCenter);
            }
            "notifications" => {
                self.panel_manager.toggle(PanelId::Notifications);
            }
            "calendar" => {
                self.panel_manager.toggle(PanelId::Calendar);
            }
            "settings" | "settings-toggle" => {
                self.panel_manager
                    .toggle(PanelId::Custom("settings".into()));
            }
            "settings-open" | "settings-open-widget" => {
                let widget_parts: Vec<_> = rest.split_whitespace().collect();
                if verb == "settings-open-widget" && widget_parts.len() != 2 {
                    return Err("settings-open-widget needs <bar-name> <widget-name> unless invoked from a bar widget".to_owned());
                }
                let widget_target = if verb == "settings-open-widget" {
                    widget_parts.last().map(|value| (*value).to_owned())
                } else {
                    None
                };
                self.settings_target_widget = widget_target;
                if let Some(widget_name) = self.settings_target_widget.as_deref() {
                    self.settings.open_widget(widget_name);
                    self.settings_page = Some((self.settings.active_tab(), 2));
                } else if let Some(page) = resolve_settings_section(rest.trim()) {
                    if let Some(tab) = SettingsTab::ALL
                        .into_iter()
                        .find(|&tab| settings_page(tab) == page)
                    {
                        self.settings.select_tab(tab);
                    }
                    self.settings_page = Some((self.settings.active_tab(), page));
                    self.settings_subtab = 0;
                    self.settings_scroll = 0.0;
                }
                self.panel_manager.open(PanelId::Custom("settings".into()));
            }
            "settings-close" => {
                if matches!(
                    self.panel_manager.active(),
                    Some(PanelId::Custom(name)) if name == "settings"
                ) {
                    self.panel_manager.close();
                }
            }
            "window-switcher" | "switcher" => {
                let parts: Vec<_> = rest.split_whitespace().collect();
                if parts.is_empty() {
                    self.switcher.selected = 0;
                    self.panel_manager.toggle(PanelId::Switcher);
                    self.dirty = true;
                } else if matches!(parts.as_slice(), ["close"] | ["hide"]) {
                    if self.panel_manager.active() == Some(&PanelId::Switcher) {
                        self.panel_manager.close();
                        self.dirty = true;
                    }
                } else if parts == ["reverse"] {
                    self.switcher.cycle(false);
                    self.dirty = true;
                } else if parts.first() == Some(&"hold") {
                    let mut reverse = false;
                    for token in &parts[1..] {
                        match *token {
                            "all" | "output" | "workspace" | "current" => {}
                            "reverse" => reverse = true,
                            _ => return Err("invalid window-switcher argument".to_owned()),
                        }
                    }
                    if self.panel_manager.active() == Some(&PanelId::Switcher) {
                        self.switcher.cycle(!reverse);
                    } else {
                        self.switcher.selected = 0;
                        self.panel_manager.open(PanelId::Switcher);
                        if self.switcher.windows.len() > 1 {
                            self.switcher.cycle(!reverse);
                        }
                    }
                    self.dirty = true;
                } else {
                    return Err("invalid window-switcher argument".to_owned());
                }
            }
            "window-switcher-close" => {
                if self.panel_manager.active() == Some(&PanelId::Switcher) {
                    self.panel_manager.close();
                    self.dirty = true;
                }
            }
            "lockscreen-widgets-edit"
            | "lockscreen-widgets-exit"
            | "lockscreen-widgets-toggle-edit" => {}
            "session" if target == "lock" => {
                self.locked = true;
                self.lockscreen.reset_for_lock();
                self.panel_manager.close();
            }
            "session" if target == "suspend" => {
                (self.session_runner)(SessionAction::Suspend)?;
            }
            "session" if target == "hibernate" => {
                (self.session_runner)(SessionAction::Hibernate)?;
            }
            "session" if target == "reboot" => {
                (self.session_runner)(SessionAction::Reboot)?;
            }
            "session" if target == "shutdown" => {
                (self.session_runner)(SessionAction::Shutdown)?;
            }
            "session" if target == "logout" => {
                (self.session_runner)(SessionAction::Logout)?;
            }
            "session" if target.is_empty() || target == "menu" => {
                self.panel_manager.toggle(PanelId::Custom("session".into()));
            }
            "session" => {
                return Err(format!("invalid session action: {target}"));
            }
            "config-reload" => {
                self.reload_from_disk();
            }
            "apply-templates" | "templates-apply" => {
                self.style = theme_style_from_config(&self.settings.config);
            }
            "theme-mode" => {
                let mode = match target {
                    "light" => kaze_config::config_types::ThemeMode::Light,
                    "dark" => kaze_config::config_types::ThemeMode::Dark,
                    "auto" => kaze_config::config_types::ThemeMode::Auto,
                    _ => return Err(format!("invalid theme mode: {target}")),
                };
                self.settings.config.theme.mode = mode;
                self.dark_mode = mode != kaze_config::config_types::ThemeMode::Light;
                self.style = theme_style_from_config(&self.settings.config);
            }
            "wallpaper-set" => {
                self.wallpaper_path = (!rest.is_empty()).then(|| rest.to_owned());
            }
            "dnd" => {
                let enabled = matches!(target, "true" | "1" | "on");
                self.notifications.dnd = enabled;
                self.control_center.dnd = enabled;
            }
            "notifications-clear" => {
                self.notifications.clear_all();
            }
            "notification-add" => {
                let mut fields = rest.splitn(3, '\t');
                let id = fields
                    .next()
                    .and_then(|value| value.parse::<u32>().ok())
                    .unwrap_or(1);
                let summary = fields.next().unwrap_or("").to_owned();
                let body = fields.next().unwrap_or("").to_owned();
                self.push_notification(id, "Kaze Shell".to_owned(), summary, body);
            }
            "caffeine" => {
                self.caffeine_active = matches!(target, "true" | "1" | "on");
                self.control_center.caffeine = self.caffeine_active;
                self.pending_power_commands
                    .push(LivePowerCommand::SetCaffeine(self.caffeine_active));
            }
            "caffeine-toggle" => {
                self.caffeine_active = !self.caffeine_active;
                self.control_center.caffeine = self.caffeine_active;
                self.pending_power_commands
                    .push(LivePowerCommand::SetCaffeine(self.caffeine_active));
            }
            "power-cycle" => {
                let direction = if target == "prev" { -1 } else { 1 };
                self.pending_power_commands
                    .push(LivePowerCommand::CyclePowerProfile(direction));
            }
            "nightlight-temperature-set" => {
                let temperature = target
                    .parse::<i32>()
                    .map_err(|_| "nightlight-temperature-set requires <kelvin>".to_owned())?;
                if !(1000..=9900).contains(&temperature) {
                    return Err(
                        "nightlight temperature must be between 1000 and 9900 kelvin".to_owned(),
                    );
                }
                self.nightlight_temp_override = Some(temperature as u32);
            }
            "nightlight-temperature-clear" => self.nightlight_temp_override = None,
            "nightlight-toggle" => self.nightlight_active = !self.nightlight_active,
            "nightlight-force-toggle" => self.nightlight_forced = !self.nightlight_forced,
            "theme-mode-toggle" => {
                self.dark_mode = !self.dark_mode;
                self.settings.config.theme.mode = if self.dark_mode {
                    kaze_config::config_types::ThemeMode::Dark
                } else {
                    kaze_config::config_types::ThemeMode::Light
                };
                self.style = theme_style_from_config(&self.settings.config);
            }
            "layout-set" => {
                let Some(preset) = kaze_ui::LayoutPreset::parse(rest) else {
                    return Err(format!("unknown layout preset: {rest}"));
                };
                self.apply_layout_preset(preset);
            }
            "layout-next" => {
                let next = self.layout_preset.next();
                self.apply_layout_preset(next);
            }
            "theme-set" => {
                let name = rest.trim();
                if name.is_empty() {
                    return Err("theme-set requires <name>".to_owned());
                }
                if let Some(builtin) = kaze_theme::builtin_palettes::builtin_palettes()
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(name))
                {
                    self.settings.config.theme.source =
                        kaze_config::config_types::PaletteSource::Builtin;
                    self.settings.config.theme.builtin_palette = builtin.name.to_owned();
                } else {
                    self.settings.config.theme.source =
                        kaze_config::config_types::PaletteSource::Custom;
                    self.settings.config.theme.custom_palette = name.to_owned();
                }
                self.style = theme_style_from_config(&self.settings.config);
            }
            "island-toggle" => {
                self.island_expanded = !self.island_expanded;
            }
            "island-activity" => {
                let mut parts = rest.splitn(2, char::is_whitespace);
                let kind = parts.next().unwrap_or("").trim();
                let payload = parts.next().unwrap_or("").trim();
                if !kind.is_empty() {
                    self.island_activity = Some((kind.to_owned(), payload.to_owned()));
                }
            }
            "island-clear" => {
                let kind = rest.trim();
                if kind.is_empty()
                    || self
                        .island_activity
                        .as_ref()
                        .is_some_and(|(active, _)| active == kind)
                {
                    self.island_activity = None;
                }
            }
            "display-status" => {
                let mode = rest.trim();
                self.display_status = mode.to_owned();
                if matches!(mode, "" | "idle" | "off" | "normal") {
                    if self
                        .island_activity
                        .as_ref()
                        .is_some_and(|(active, _)| active == "display")
                    {
                        self.island_activity = None;
                    }
                } else {
                    self.island_activity = Some(("display".to_owned(), mode.to_owned()));
                }
            }
            "audio-volume-set" => {
                let value = parse_percent_arg(target, self.audio_volume);
                self.set_volume_live(value);
            }
            "audio-volume-up" => {
                let step = parse_percent_arg(target, 5);
                self.set_volume_live(self.audio_volume.saturating_add(step).min(100));
            }
            "audio-volume-down" => {
                let step = parse_percent_arg(target, 5);
                self.set_volume_live(self.audio_volume.saturating_sub(step));
            }
            "audio-mute-toggle" => {
                self.toggle_mute_live();
            }
            "mic-mute" => {
                self.toggle_mic_mute_live();
                self.show_osd(
                    OsdKind::Microphone,
                    self.control_center.mic_volume,
                    self.control_center.mic_muted,
                );
            }
            "mic-volume-set" => {
                let current = (self.control_center.mic_volume * 100.0).round() as u8;
                let value = parse_percent_arg(target, current);
                self.set_mic_volume_live(value);
                self.show_osd(
                    OsdKind::MicVolume,
                    self.control_center.mic_volume,
                    self.control_center.mic_muted,
                );
            }
            "mic-volume-up" | "mic-volume-down" => {
                let step = parse_percent_arg(target, 5);
                let current = (self.control_center.mic_volume * 100.0).round() as u8;
                let value = if verb == "mic-volume-up" {
                    current.saturating_add(step).min(100)
                } else {
                    current.saturating_sub(step)
                };
                self.set_mic_volume_live(value);
                self.show_osd(
                    OsdKind::MicVolume,
                    self.control_center.mic_volume,
                    self.control_center.mic_muted,
                );
            }
            "mic-volume-osd" => {
                self.show_osd(
                    OsdKind::MicVolume,
                    self.control_center.mic_volume,
                    self.control_center.mic_muted,
                );
            }
            "brightness-set" => {
                let value = parse_percent_arg(target, self.brightness_percent.unwrap_or(70));
                self.brightness_percent = Some(value);
                self.control_center.brightness = f32::from(value) / 100.0;
                self.pending_power_commands
                    .push(LivePowerCommand::SetBrightness(value));
                self.show_osd(OsdKind::Brightness, f32::from(value) / 100.0, false);
            }
            "brightness-up" | "brightness-down" => {
                let step = parse_percent_arg(target, 5);
                let current = self.brightness_percent.unwrap_or(70);
                let value = if verb == "brightness-up" {
                    current.saturating_add(step).min(100)
                } else {
                    current.saturating_sub(step)
                };
                self.brightness_percent = Some(value);
                self.control_center.brightness = f32::from(value) / 100.0;
                let delta = i32::from(step) * if verb == "brightness-up" { 1 } else { -1 };
                self.pending_power_commands
                    .push(LivePowerCommand::AdjustBrightness(delta));
                self.show_osd(OsdKind::Brightness, f32::from(value) / 100.0, false);
            }
            "workspace-switch" => {
                let parts: Vec<_> = rest.split_whitespace().collect();
                if parts.len() != 1 || !matches!(parts[0], "next" | "prev") {
                    return Err("workspace-switch requires <next|prev>".to_owned());
                }
                self.pending_workspace_switch = Some(parts[0].to_owned());
            }
            "taskbar-cycle" => {
                if !self.running_windows.is_empty() {
                    let active = self
                        .running_windows
                        .iter()
                        .position(|window| window.focused)
                        .unwrap_or(0);
                    let next = if target == "prev" {
                        (active + self.running_windows.len() - 1) % self.running_windows.len()
                    } else {
                        (active + 1) % self.running_windows.len()
                    };
                    self.pending_focus_window = Some(self.running_windows[next].id.clone());
                }
            }
            "media" => {
                let command = match target {
                    "toggle" | "play-pause" => LiveMediaNetCommand::MediaPlayPause,
                    "play" => LiveMediaNetCommand::MediaPlay,
                    "pause" => LiveMediaNetCommand::MediaPause,
                    "stop" => LiveMediaNetCommand::MediaStop,
                    "next" => LiveMediaNetCommand::MediaNext,
                    "previous" | "prev" => LiveMediaNetCommand::MediaPrev,
                    _ => return Err(format!("invalid media action: {target}")),
                };
                self.pending_media_net.push(command);
            }
            "network-toggle" => self
                .pending_media_net
                .push(LiveMediaNetCommand::SetWifiEnabled(!self.wifi_enabled)),
            "bluetooth-toggle" => {
                if !self.bluetooth_available {
                    return Err("bluetooth state unavailable".to_owned());
                }
                self.bluetooth_powered = !self.bluetooth_powered;
                self.pending_media_net
                    .push(LiveMediaNetCommand::SetBluetoothPowered(
                        self.bluetooth_powered,
                    ));
            }
            "bluetooth-set" | "bluetooth-enable" | "bluetooth-disable" => {
                if !self.bluetooth_available {
                    return Err("bluetooth state unavailable".to_owned());
                }
                let enabled = match verb {
                    "bluetooth-enable" => true,
                    "bluetooth-disable" => false,
                    _ => match target {
                        "true" | "on" | "1" => true,
                        "false" | "off" | "0" => false,
                        _ => return Err("bluetooth-set requires <true|false>".to_owned()),
                    },
                };
                self.bluetooth_powered = enabled;
                self.pending_media_net
                    .push(LiveMediaNetCommand::SetBluetoothPowered(enabled));
            }
            "dnd-toggle" | "notification-dnd-toggle" => {
                self.notifications.dnd = !self.notifications.dnd;
                self.control_center.dnd = self.notifications.dnd;
                self.pending_notification_ops
                    .push(NotificationSyncOp::SetDnd(self.notifications.dnd));
            }
            "screenshot-region" => {
                self.pending_screenshot = Some("region".to_owned());
            }
            "screenshot-fullscreen" => {
                self.pending_screenshot = Some("fullscreen".to_owned());
            }
            "screenshot-window" => {
                self.pending_screenshot = Some("window".to_owned());
            }
            "keyboard-layout-cycle" => {}
            "color-pick" => {
                self.open_or_toggle_panel(true, "color-picker", None, None);
            }
            "setup-wizard" => {
                self.open_or_toggle_panel(false, "setup-wizard", None, None);
            }
            "plugin-layer-open" => {
                let title = if rest.is_empty() {
                    "Plugins".to_owned()
                } else {
                    rest.to_owned()
                };
                let mut root = UiTreeNode {
                    kind: "column".to_owned(),
                    key: "plugin-root".to_owned(),
                    props: std::collections::BTreeMap::new(),
                    children: Vec::new(),
                };
                let mut header = UiTreeNode {
                    kind: "label".to_owned(),
                    key: "plugin-title".to_owned(),
                    props: std::collections::BTreeMap::new(),
                    children: Vec::new(),
                };
                header
                    .props
                    .insert("text".to_owned(), UiTreeValue::String(title.clone()));
                root.children.push(header);
                if self.settings.config.plugins.enabled.is_empty() {
                    let mut empty = UiTreeNode {
                        kind: "label".to_owned(),
                        key: "plugin-empty".to_owned(),
                        props: std::collections::BTreeMap::new(),
                        children: Vec::new(),
                    };
                    empty.props.insert(
                        "text".to_owned(),
                        UiTreeValue::String("No enabled plugins".to_owned()),
                    );
                    root.children.push(empty);
                } else {
                    for plugin_id in &self.settings.config.plugins.enabled {
                        let mut row = UiTreeNode {
                            kind: "button".to_owned(),
                            key: format!("plugin:{plugin_id}"),
                            props: std::collections::BTreeMap::new(),
                            children: Vec::new(),
                        };
                        row.props
                            .insert("label".to_owned(), UiTreeValue::String(plugin_id.clone()));
                        root.children.push(row);
                    }
                }
                self.plugin_layer_title = title;
                self.plugin_layer_tree = Some(root);
                self.open_or_toggle_panel(false, "plugin-layer", None, None);
            }
            "plugin-layer-close" => {
                self.plugin_layer_tree = None;
                if matches!(
                    self.panel_manager.active(),
                    Some(PanelId::Custom(name)) if name == "plugin-layer"
                ) {
                    self.panel_manager.close();
                }
            }
            "confirm-open" => {
                let mut parts = rest.splitn(3, '|');
                let title = parts.next().filter(|s| !s.is_empty()).unwrap_or("Confirm");
                let message = parts
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Proceed with this action?");
                let action = parts.next().unwrap_or("").trim().to_owned();
                self.confirm_dialog = Some((ConfirmDialog::new(title, message), action));
                self.open_or_toggle_panel(false, "confirm", None, None);
            }
            "canvas-edit-toggle" | "desktop-widgets-toggle-edit" => {
                let next = !self.desktop_widgets.is_editing();
                self.desktop_widgets.set_edit_mode(next);
                self.sync_desktop_widgets_from_config();
            }
            "desktop-widgets-edit" => {
                self.desktop_widgets.set_edit_mode(true);
                self.sync_desktop_widgets_from_config();
            }
            "desktop-widgets-exit" => {
                self.desktop_widgets.set_edit_mode(false);
                self.sync_desktop_widgets_from_config();
            }
            "desktop-widgets-show" => {
                self.settings.config.desktop_widgets.enabled = true;
                self.sync_desktop_widgets_from_config();
            }
            "desktop-widgets-hide" => {
                self.settings.config.desktop_widgets.enabled = false;
                self.desktop_widgets.set_edit_mode(false);
                self.sync_desktop_widgets_from_config();
            }
            "desktop-widgets-toggle" => {
                let next = !self.settings.config.desktop_widgets.enabled;
                self.settings.config.desktop_widgets.enabled = next;
                if !next {
                    self.desktop_widgets.set_edit_mode(false);
                }
                self.sync_desktop_widgets_from_config();
            }
            "workspace-alert-add" => {
                if rest.is_empty() {
                    return Err("workspace-alert-add requires <workspace>".to_owned());
                }
                if !self
                    .workspaces
                    .iter()
                    .any(|workspace| workspace.name == rest || workspace.id.to_string() == rest)
                {
                    return Err(format!("unknown workspace '{}'", rest));
                }
                if !self.workspace_alerts.iter().any(|item| item == rest) {
                    self.workspace_alerts.push(rest.to_owned());
                }
                self.pending_workspace_alerts.push(trimmed.to_owned());
            }
            "workspace-alert-clear" => {
                if rest.is_empty() {
                    return Err("workspace-alert-clear requires <workspace>".to_owned());
                }
                if !rest.is_empty() {
                    self.workspace_alerts.retain(|item| item != rest);
                }
                self.pending_workspace_alerts.push(trimmed.to_owned());
            }
            "workspace-alert-clear-all" => {
                self.workspace_alerts.clear();
                self.pending_workspace_alerts.push(trimmed.to_owned());
            }
            "workspace-alert-add-window" => {
                let parts: Vec<_> = rest.split_whitespace().collect();
                if parts.len() != 1 {
                    return Err("workspace-alert-add-window requires <window-id>".to_owned());
                }
                if let Some(window) = self
                    .running_windows
                    .iter()
                    .find(|window| window.id == parts[0] || window.app_id == parts[0])
                {
                    self.pending_workspace_alerts
                        .push(format!("workspace-alert-add {}", window.workspace));
                } else {
                    return Err(format!(
                        "could not resolve workspace for window id '{}'",
                        parts[0]
                    ));
                }
            }
            "workspace-alert-status" => {
                if !rest.is_empty() {
                    return Err("workspace-alert-status takes no arguments".to_owned());
                }
                self.pending_workspace_alerts.push(trimmed.to_owned());
            }
            "clipboard-copy" => {
                if !rest.is_empty() {
                    if !copy_to_clipboard(rest) {
                        return Err("failed to set the clipboard selection".to_owned());
                    }
                    if !self
                        .clipboard
                        .entries
                        .iter()
                        .any(|entry| entry.text == rest)
                    {
                        self.clipboard.entries.insert(
                            0,
                            ClipboardEntry {
                                text: rest.to_owned(),
                                pinned: false,
                            },
                        );
                    }
                }
            }
            "clipboard-clear" => {
                if !clear_clipboard() {
                    return Err("failed to clear the clipboard selection".to_owned());
                }
                self.clipboard.entries.retain(|entry| entry.pinned);
                self.clipboard.selected = 0;
            }
            _ => return Err(format!("unsupported GUI action: {trimmed}")),
        }
        if was_launcher
            && self.panel_manager.active() != Some(&PanelId::Launcher)
            && self.dmenu_active
        {
            self.dmenu_finished = Some(None);
        }
        self.cancel_polkit_if_inactive();
        self.dirty = true;
        Ok(())
    }

    fn bar_surface_width(&self, monitor_w: u32) -> u32 {
        let inset = (self.bar_margin_ends.max(0) as u32).saturating_mul(2);
        monitor_w.saturating_sub(inset).max(320)
    }

    fn build_bar_snapshot(&self) -> BarSnapshot {
        let alerted: HashSet<&str> = self.workspace_alerts.iter().map(String::as_str).collect();
        BarSnapshot {
            workspaces: self
                .workspaces
                .iter()
                .map(|ws| {
                    let count = self
                        .running_windows
                        .iter()
                        .filter(|w| w.workspace == ws.name || w.workspace == ws.id.to_string())
                        .count() as u32;
                    let is_alerted = alerted.contains(ws.name.as_str())
                        || alerted.contains(ws.id.to_string().as_str());
                    WorkspaceSnapshot {
                        id: ws.id,
                        name: ws.name.clone(),
                        active: ws.active,
                        occupied: count > 0 || ws.active,
                        urgent: is_alerted,
                        alerted: is_alerted,
                        window_count: count,
                        monitor: String::new(),
                    }
                })
                .collect(),
            windows: self
                .running_windows
                .iter()
                .map(|w| WindowSnapshot {
                    id: w.id.clone(),
                    title: w.title.clone(),
                    app_id: w.app_id.clone(),
                    workspace_id: w.workspace.parse::<i32>().unwrap_or(0),
                    active: w.focused,
                    urgent: false,
                    minimized: false,
                })
                .collect(),
            active_window_title: self.active_window_title.clone(),
            clock: self.clock_text.clone(),
            date: self.date_text.clone(),
            cpu_percent: self.cpu_percent,
            ram_percent: self.ram_percent,
            volume_percent: self.audio_volume,
            volume_muted: self.audio_muted,
            brightness_percent: self.brightness_percent,
            battery_percent: self.battery_percent,
            battery_charging: self.battery_charging,
            battery_plugged: self.battery_plugged,
            power_profile: self.power_profile.clone(),
            network_connected: self.wifi_enabled || !self.network_status.is_empty(),
            network_kind: if self.wifi_enabled {
                "wifi".to_owned()
            } else {
                "wired".to_owned()
            },
            network_status: self.network_status.clone(),
            bluetooth_adapter_present: self.bluetooth_available,
            bluetooth_powered: self.bluetooth_powered,
            bluetooth_connected: self.bluetooth_connected_count > 0,
            bluetooth_connected_count: self.bluetooth_connected_count,
            media_playing: self.media_playing,
            media_title: self.media_title.clone(),
            media_artist: self.media_artist.clone(),
            media_has_player: self.media_playing
                || !self.media_title.is_empty()
                || !self.media_artist.is_empty(),
            tray_items: self
                .tray_items
                .iter()
                .map(|id| {
                    let lower = id.to_ascii_lowercase();
                    let icon_name = if lower.contains("fcitx")
                        || lower.contains("ibus")
                        || lower.contains("keyboard")
                        || lower.contains("input")
                    {
                        "keyboard".to_owned()
                    } else if lower.contains("network") || lower.contains("nm-") {
                        "wifi".to_owned()
                    } else if lower.contains("blue") {
                        "bluetooth".to_owned()
                    } else if id.contains('/') || id.starts_with(':') {
                        "keyboard".to_owned()
                    } else {
                        id.clone()
                    };
                    TrayItemSnapshot {
                        id: id.clone(),
                        title: id.clone(),
                        icon_name,
                        tooltip: id.clone(),
                        has_menu: true,
                        attention: false,
                    }
                })
                .collect(),
            notification_count: self.notifications.items.len() as u32,
            do_not_disturb: self.notifications.dnd,
            nightlight_active: self.nightlight_active,
            nightlight_forced: self.nightlight_forced,
            caffeine_active: self.caffeine_active,
            idle_inhibited: self.caffeine_active,
            dark_mode: self.dark_mode,
            wallpaper_name: self
                .wallpaper_path
                .as_deref()
                .and_then(|p| Path::new(p).file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            ..BarSnapshot::default()
        }
    }

    fn build_bar(
        &self,
        width: u32,
        height: u32,
        populate_hits: bool,
    ) -> (ConfiguredBar, BarSnapshot) {
        let mut bar_cfg = self
            .settings
            .config
            .bars
            .first()
            .cloned()
            .unwrap_or_default();
        bar_cfg.background_opacity = self.bar_bg_opacity;
        let snapshot = self.build_bar_snapshot();
        let is_vertical = matches!(bar_cfg.position.as_str(), "left" | "right");
        let (bar_w, bar_h) = if is_vertical {
            (width.max(24), height.max(320))
        } else {
            (width.max(320), height.max(24))
        };
        let mut bar = build_configured_bar(&bar_cfg, &self.settings.config.widgets, bar_w, bar_h);
        bar.set_motion(self.motion.bar_motion());
        if populate_hits {
            let _ = bar.scene(&snapshot, &self.style);
        }
        if let Some(position) = self.bar_hover_pos {
            let _ = bar.set_hover(position.x, position.y);
        }
        (bar, snapshot)
    }

    fn build_overview_workspaces(&self) -> Vec<OverviewWorkspace> {
        let alerted: HashSet<&str> = self.workspace_alerts.iter().map(String::as_str).collect();
        self.workspaces
            .iter()
            .map(|ws| {
                let windows = self
                    .running_windows
                    .iter()
                    .filter(|w| w.workspace == ws.name || w.workspace == ws.id.to_string())
                    .map(|w| OverviewWindow {
                        id: w.id.clone(),
                        title: w.title.clone(),
                        workspace: ws.id,
                    })
                    .collect();
                let urgent = alerted.contains(ws.name.as_str())
                    || alerted.contains(ws.id.to_string().as_str());
                OverviewWorkspace {
                    id: ws.id,
                    name: ws.name.clone(),
                    active: ws.active,
                    urgent,
                    windows,
                }
            })
            .collect()
    }

    fn build_dock(&self) -> Dock {
        let state = DockState {
            apps: if self.pinned_apps.is_empty() {
                self.desktop_entries
                    .iter()
                    .filter(|entry| !entry.no_display)
                    .take(5)
                    .map(|entry| {
                        let running = self.running_windows.iter().any(|w| {
                            w.app_id.eq_ignore_ascii_case(&entry.id)
                                || w.app_id.eq_ignore_ascii_case(&entry.name)
                                || w.title.eq_ignore_ascii_case(&entry.name)
                        });
                        DockApp {
                            id: entry.path.to_string_lossy().into_owned(),
                            title: entry.name.clone(),
                            running,
                            pinned: true,
                        }
                    })
                    .collect()
            } else {
                self.pinned_apps
                    .iter()
                    .filter_map(|pinned| {
                        self.desktop_entries
                            .iter()
                            .find(|entry| entry.id == *pinned || entry.name == *pinned)
                            .map(|entry| {
                                let running = self.running_windows.iter().any(|w| {
                                    w.app_id.eq_ignore_ascii_case(&entry.id)
                                        || w.app_id.eq_ignore_ascii_case(&entry.name)
                                        || w.title.eq_ignore_ascii_case(&entry.name)
                                });
                                DockApp {
                                    id: entry.path.to_string_lossy().into_owned(),
                                    title: entry.name.clone(),
                                    running,
                                    pinned: true,
                                }
                            })
                    })
                    .collect()
            },
            hovered: None,
            auto_hide: false,
            floating: true,
            visibility: Default::default(),
        };
        let width = (state.apps.len() as u32 * 52 + 24).clamp(160, 720);
        let mut dock = Dock::new(width, 56, state, &self.style);
        if !self.icon_paths.is_empty() {
            dock.set_icon_paths(self.icon_paths.clone());
        }
        let _ = dock.draw_list(&self.style);
        if let Some(position) = self.dock_hover_pos {
            dock.set_hover(position);
        }
        dock
    }

    fn handle_panel_input(&mut self, event: &InputEvent) -> Option<bool> {
        if self.locked
            || self.rendered_panel.is_none()
            || self.rendered_panel.as_ref() != self.panel_manager.active()
        {
            return None;
        }
        let position = match *event {
            InputEvent::Move(position) => Some(position),
            InputEvent::Leave => None,
            _ => return None,
        };
        if let Some((slider, position)) = self.panel_slider.clone().zip(position) {
            self.set_panel_slider(&slider, position);
            self.dirty = true;
            return Some(true);
        }
        if position.is_none() {
            self.panel_slider = None;
        }
        let hovered = position
            .and_then(|position| self.panel_hit(position))
            .map(|hit| hit.id.clone());
        let changed = self.panel_hover != hovered;
        self.panel_hover = hovered;
        self.dirty |= changed;
        Some(changed)
    }

    fn panel_hit(&self, position: Point) -> Option<&HitRegion> {
        self.last_panel_hits
            .iter()
            .rev()
            .find(|hit| hit.rect.contains(position))
    }

    fn set_panel_slider(&mut self, hit: &HitRegion, position: Point) -> bool {
        let value = ((position.x - hit.rect.x) / hit.rect.width).clamp(0.0, 1.0);
        let percent = (value * 100.0).round() as u8;
        match hit.id.as_str() {
            "slider:volume" => self.set_volume_live(percent),
            "slider:mic" => self.set_mic_volume_live(percent),
            "slider:brightness" => self.set_brightness_live(percent),
            _ => return false,
        }
        true
    }

    fn parity_control_action(&mut self, id: &str) -> Option<ControlCenterAction> {
        let action = match id {
            "settings" => ControlCenterAction::OpenSettings,
            "power" => ControlCenterAction::OpenSession,
            "wallpaper" => {
                self.panel_manager.open(PanelId::Custom("wallpaper".into()));
                self.dirty = true;
                return None;
            }
            "dnd" => self.control_center.toggle(QuickToggle::Dnd),
            "wifi" => self.control_center.toggle(QuickToggle::Wifi),
            "bluetooth" => self.control_center.toggle(QuickToggle::Bluetooth),
            "profile:0" => ControlCenterAction::SetPowerProfile("power-saver".into()),
            "profile:1" => ControlCenterAction::SetPowerProfile("balanced".into()),
            "profile:2" => ControlCenterAction::SetPowerProfile("performance".into()),
            "audio-mute" => ControlCenterAction::ToggleMute,
            "mic-mute" => ControlCenterAction::ToggleMicMute,
            "clear-notifications" => ControlCenterAction::ClearNotifications,
            "media-prev" => ControlCenterAction::MediaPrev,
            "media-next" => ControlCenterAction::MediaNext,
            "media-transport" => ControlCenterAction::MediaPlayPause,
            _ => {
                if let Some(tab) = id.strip_prefix("tab:").and_then(ControlCenterTab::parse) {
                    ControlCenterAction::SwitchTab(tab)
                } else {
                    let toggle = [
                        QuickToggle::Wifi,
                        QuickToggle::Bluetooth,
                        QuickToggle::Dnd,
                        QuickToggle::Caffeine,
                        QuickToggle::NightLight,
                        QuickToggle::PowerProfile,
                    ]
                    .get(hit_index(id, "toggle:")?)
                    .copied()?;
                    self.control_center.toggle(toggle)
                }
            }
        };
        Some(action)
    }

    fn apply_control_center_action(&mut self, action: ControlCenterAction) {
        match action {
            ControlCenterAction::SwitchTab(tab) => {
                self.control_center.active_tab = tab;
                self.panel_manager.set_page(Some(tab.id().to_owned()));
            }
            ControlCenterAction::ToggleMute => self.toggle_mute_live(),
            ControlCenterAction::ToggleMicMute => self.toggle_mic_mute_live(),
            ControlCenterAction::SetPowerProfile(profile) => {
                self.power_profile = profile.clone();
                self.pending_power_commands
                    .push(LivePowerCommand::SetPowerProfile(profile));
            }
            ControlCenterAction::ClearNotifications => {
                self.notifications.items.clear();
                self.pending_notification_ops
                    .push(NotificationSyncOp::ClearAll);
            }
            ControlCenterAction::ToggleNightLightForced => {
                self.nightlight_forced = !self.nightlight_forced;
                self.nightlight_active |= self.nightlight_forced;
                self.control_center.night_light = self.nightlight_active;
                self.control_center.nightlight_forced = self.nightlight_forced;
            }
            ControlCenterAction::Toggle(QuickToggle::PowerProfile, _enabled) => {
                let next = match self.power_profile.as_str() {
                    "power-saver" => "balanced",
                    "balanced" => "performance",
                    _ => "power-saver",
                };
                self.power_profile = next.to_owned();
                self.control_center.power_profile = next != "balanced";
                self.pending_power_commands
                    .push(LivePowerCommand::SetPowerProfile(next.to_owned()));
            }
            ControlCenterAction::Toggle(QuickToggle::Wifi, enabled) => {
                self.pending_media_net
                    .push(LiveMediaNetCommand::SetWifiEnabled(enabled));
            }
            ControlCenterAction::Toggle(QuickToggle::Bluetooth, enabled) => {
                self.bluetooth_powered = enabled;
                self.pending_media_net
                    .push(LiveMediaNetCommand::SetBluetoothPowered(enabled));
            }
            ControlCenterAction::Toggle(QuickToggle::Dnd, enabled) => {
                self.notifications.dnd = enabled;
                self.pending_notification_ops
                    .push(NotificationSyncOp::SetDnd(enabled));
            }
            ControlCenterAction::Toggle(QuickToggle::NightLight, enabled) => {
                self.nightlight_active = enabled;
                self.nightlight_forced &= enabled;
                self.control_center.nightlight_forced = self.nightlight_forced;
            }
            ControlCenterAction::Toggle(QuickToggle::Caffeine, enabled) => {
                self.caffeine_active = enabled;
                self.pending_power_commands
                    .push(LivePowerCommand::SetCaffeine(enabled));
            }
            ControlCenterAction::Volume(value) => {
                self.set_volume_live((value * 100.0).round() as u8)
            }
            ControlCenterAction::MicVolume(value) => {
                self.set_mic_volume_live((value * 100.0).round() as u8)
            }
            ControlCenterAction::Brightness(value) => {
                self.set_brightness_live((value * 100.0).round() as u8)
            }
            ControlCenterAction::MediaPlayPause => self
                .pending_media_net
                .push(LiveMediaNetCommand::MediaPlayPause),
            ControlCenterAction::MediaNext => {
                self.pending_media_net.push(LiveMediaNetCommand::MediaNext)
            }
            ControlCenterAction::MediaPrev => {
                self.pending_media_net.push(LiveMediaNetCommand::MediaPrev)
            }
            ControlCenterAction::OpenSettings => {
                self.panel_manager.open(PanelId::Custom("settings".into()));
            }
            ControlCenterAction::OpenSession => {
                self.panel_manager.open(PanelId::Custom("session".into()));
            }
        }
        self.dirty = true;
    }

    fn dismiss_notification(&mut self, id: u32) {
        self.notifications.dismiss(id);
        self.pending_notification_ops
            .push(NotificationSyncOp::Dismiss(id));
        self.dirty = true;
    }

    fn parity_launcher_action(&mut self, id: &str) -> Option<LauncherAction> {
        match id {
            "settings" => self.apply_control_center_action(ControlCenterAction::OpenSettings),
            "power" => self.apply_control_center_action(ControlCenterAction::OpenSession),
            "search:clear" | "search/clear" => {
                self.launcher.search("");
                self.dirty = true;
            }
            _ => {
                let result = self.launcher.results().get(hit_index(id, "result:")?)?;
                return Some(LauncherAction::Activate(result.id.clone()));
            }
        }
        None
    }

    fn parity_clipboard_input(&mut self, event: &InputEvent) -> Option<ClipboardAction> {
        match event {
            InputEvent::TextInput(TextEvent::Commit(text) | TextEvent::Paste(text)) => {
                self.clipboard_query.push_str(text);
                self.clipboard_scroll = 0.0;
                self.dirty = true;
            }
            InputEvent::KeyPress { key, .. }
                if matches!(key.as_str(), "BackSpace" | "Backspace") =>
            {
                self.clipboard_query.pop();
                self.clipboard_scroll = 0.0;
                self.dirty = true;
            }
            InputEvent::Scroll { dy, .. } => {
                self.clipboard_scroll = (self.clipboard_scroll + dy.signum() * 52.0).max(0.0);
                self.dirty = true;
            }
            InputEvent::KeyPress { key, .. } => {
                let indices = self.clipboard_indices();
                let position = indices
                    .iter()
                    .position(|&index| index == self.clipboard.selected)
                    .unwrap_or(0);
                match key.as_str() {
                    "ArrowDown" | "Down" | "ArrowUp" | "Up" => {
                        let position = if matches!(key.as_str(), "ArrowDown" | "Down") {
                            (position + 1).min(indices.len().saturating_sub(1))
                        } else {
                            position.saturating_sub(1)
                        };
                        self.clipboard.selected = *indices.get(position)?;
                        self.clipboard_scroll = position.saturating_sub(5) as f32 * 52.0;
                    }
                    "Enter" | "Return" | "KP_Enter" => {
                        return indices.get(position).copied().map(ClipboardAction::Select)
                    }
                    "Escape" => return Some(ClipboardAction::Close),
                    "Delete" => {
                        if let Some(&target) = indices.get(position) {
                            if target < self.clipboard.entries.len() {
                                self.clipboard.entries.remove(target);
                                self.clipboard.selected = self
                                    .clipboard
                                    .selected
                                    .min(self.clipboard.entries.len().saturating_sub(1));
                                return Some(ClipboardAction::Delete(target));
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }

    fn parity_clipboard_action(&mut self, id: &str) -> Option<ClipboardAction> {
        let resolve_index = |raw: Option<usize>, this: &Self| -> Option<usize> {
            match raw {
                Some(filtered_pos) => this.clipboard_indices().get(filtered_pos).copied(),
                None => Some(this.clipboard.selected),
            }
        };
        if id == "copy" || id.starts_with("copy:") {
            let target = resolve_index(hit_index(id, "copy:"), self)?;
            return Some(ClipboardAction::Select(target));
        }
        if id == "delete" || id.starts_with("delete:") {
            let target = resolve_index(hit_index(id, "delete:"), self)?;
            if target < self.clipboard.entries.len() {
                self.clipboard.entries.remove(target);
                self.clipboard.selected = self
                    .clipboard
                    .selected
                    .min(self.clipboard.entries.len().saturating_sub(1));
                return Some(ClipboardAction::Delete(target));
            }
            return None;
        }
        if id == "pin" || id.starts_with("pin:") {
            let target = resolve_index(hit_index(id, "pin:"), self)?;
            if let Some(entry) = self.clipboard.entries.get_mut(target) {
                entry.pinned = !entry.pinned;
                return Some(ClipboardAction::Pin(target));
            }
            return None;
        }
        match id {
            "clear" => Some(self.clipboard.clear()),
            "search:clear" | "search/clear" | "filter:clear" | "filter/clear" => {
                self.clipboard_query.clear();
                self.clipboard_scroll = 0.0;
                self.dirty = true;
                None
            }
            _ => {
                self.clipboard.selected = *self
                    .clipboard_indices()
                    .get(hit_index(id, "entry:").or_else(|| hit_index(id, "clip:"))?)?;
                self.dirty = true;
                None
            }
        }
    }

    fn parity_wallpaper_action(&mut self, id: &str) -> Option<WallpaperPanelAction> {
        match id {
            "random" | "shuffle" => Some(WallpaperPanelAction::Shuffle),
            "crop" => {
                let modes = ["fill", "fit", "stretch", "center", "tile"];
                let index = modes
                    .iter()
                    .position(|mode| *mode == self.wallpaper_panel.fill_mode)
                    .map_or(0, |index| (index + 1) % modes.len());
                self.wallpaper_panel.fill_mode = modes[index].to_owned();
                Some(WallpaperPanelAction::CycleFillMode(
                    self.wallpaper_panel.fill_mode.clone(),
                ))
            }
            "search:clear" | "search/clear" | "filter:clear" | "filter/clear" => {
                self.wallpaper_panel.query.clear();
                self.wallpaper_panel.scroll_offset = 0;
                self.dirty = true;
                None
            }
            "flatten" => {
                self.wallpaper_flatten = !self.wallpaper_flatten;
                self.dirty = true;
                None
            }
            "sort" => {
                self.wallpaper_sort_mode = (self.wallpaper_sort_mode + 1) % 4;
                match self.wallpaper_sort_mode {
                    0 => self
                        .wallpaper_panel
                        .items
                        .sort_by(|a, b| a.name.cmp(&b.name)),
                    1 => self
                        .wallpaper_panel
                        .items
                        .sort_by(|a, b| b.name.cmp(&a.name)),
                    2 => self
                        .wallpaper_panel
                        .items
                        .sort_by(|a, b| a.path.cmp(&b.path)),
                    _ => self
                        .wallpaper_panel
                        .items
                        .sort_by(|a, b| b.path.cmp(&a.path)),
                }
                self.dirty = true;
                None
            }
            "refresh" => {
                self.dirty = true;
                None
            }
            "favorite-current" => {
                if let Some(path) = self.wallpaper_path.clone() {
                    if !self.wallpaper_favorites.remove(&path) {
                        self.wallpaper_favorites.insert(path);
                    }
                    self.dirty = true;
                }
                None
            }
            "theme-mode/0" | "theme-mode/1" | "theme-mode/2" => {
                let mode = match id {
                    "theme-mode/0" => "dark",
                    "theme-mode/1" => "light",
                    _ => "auto",
                };
                self.settings
                    .set("theme.mode", serde_json::Value::String(mode.to_owned()));
                self.persist_settings_patches();
                self.dirty = true;
                None
            }
            "palette-source/0" | "palette-source/1" | "palette-source/2" => {
                let src = match id {
                    "palette-source/0" => "builtin",
                    "palette-source/1" => "wallpaper",
                    _ => "custom",
                };
                self.settings
                    .set("theme.source", serde_json::Value::String(src.to_owned()));
                self.persist_settings_patches();
                self.dirty = true;
                None
            }
            _ => {
                if let Some(index) = hit_index(id, "favorite:") {
                    if let Some(item) = self.wallpaper_panel.items.get(index) {
                        let path = item.path.clone();
                        if !self.wallpaper_favorites.remove(&path) {
                            self.wallpaper_favorites.insert(path);
                        }
                        self.dirty = true;
                    }
                    return None;
                }
                let index = hit_index(id, "wallpaper:")?;
                self.wallpaper_panel.selected = self
                    .wallpaper_panel
                    .filtered_indices()
                    .iter()
                    .position(|&item| item == index)
                    .unwrap_or(0);
                self.wallpaper_panel
                    .items
                    .get(index)
                    .map(|item| WallpaperPanelAction::Select(item.path.clone()))
            }
        }
    }

    fn parity_session_action(&mut self, id: &str) -> Option<SessionAction> {
        if id == "confirm-cancel" {
            self.session_pending_entry = None;
            self.session_menu.cancel_confirmation();
            self.dirty = true;
            return None;
        }
        let index = hit_index(id, "action:")?;
        if self.session_menu.confirming() {
            if self.session_pending_entry == Some(index) {
                self.session_pending_entry = None;
                return self.session_menu.confirm(true);
            }
            self.session_pending_entry = None;
            self.session_menu.cancel_confirmation();
            self.dirty = true;
            return None;
        }
        let session = SessionParity::from_config(&self.settings.config);
        let action = session_action(&session.entries.get(index)?.action)?;
        self.session_pending_entry = Some(index);
        self.session_menu.activate(action)
    }

    fn shift_calendar(&mut self, delta: i32) {
        let month = i32::from(self.calendar.month.clamp(1, 12)) - 1 + delta;
        self.calendar.year = self.calendar.year.saturating_add(month.div_euclid(12));
        self.calendar.month = (month.rem_euclid(12) + 1) as u8;
        let max_day = match self.calendar.month {
            2 if self.calendar.year % 4 == 0
                && (self.calendar.year % 100 != 0 || self.calendar.year % 400 == 0) =>
            {
                29
            }
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        self.calendar.selected_day = self.calendar.selected_day.clamp(1, max_day);
    }

    fn parity_settings_input(&mut self, event: &InputEvent) -> bool {
        match event {
            InputEvent::Scroll { position, dy, .. } => {
                let offset = if position.x < 220.0 {
                    &mut self.settings_sidebar_scroll
                } else {
                    &mut self.settings_scroll
                };
                *offset = (*offset + dy.signum() * 54.0).clamp(0.0, 2500.0);
            }
            InputEvent::TextInput(TextEvent::Commit(text) | TextEvent::Paste(text))
                if self.settings_focus.as_deref() == Some("search") =>
            {
                self.settings
                    .set_query(format!("{}{text}", self.settings.query()));
                self.settings_scroll = 0.0;
            }
            InputEvent::KeyPress { key, .. }
                if self.settings_focus.as_deref() == Some("search")
                    && matches!(key.as_str(), "Backspace" | "BackSpace") =>
            {
                let mut query = self.settings.query().to_owned();
                query.pop();
                self.settings.set_query(query);
                self.settings_scroll = 0.0;
            }
            _ => return false,
        }
        true
    }

    fn parity_settings_press(&mut self, hit: HitRegion, position: Point) -> bool {
        let id = hit.id.as_str();
        if let Some(index) =
            hit_index(id, "tab:").filter(|&index| index < parity_session::SETTINGS_TABS.len())
        {
            if let Some(tab) = SettingsTab::ALL
                .into_iter()
                .find(|&tab| settings_page(tab) == index)
            {
                self.settings.select_tab(tab);
            }
            self.settings_page = Some((self.settings.active_tab(), index));
            self.settings_subtab = 0;
            self.settings_scroll = 0.0;
        } else if let Some(index) = hit_index(id, "subtab:") {
            self.settings_subtab = index;
            self.settings_scroll = 0.0;
        } else if matches!(id, "search:clear" | "search/clear") {
            self.settings.set_query("");
            self.settings_scroll = 0.0;
        } else if id == "advanced-toggle" {
            let next = !self
                .settings_advanced
                .unwrap_or(self.settings.config.shell.settings_show_advanced);
            self.settings_advanced = Some(next);
            self.settings_scroll = 0.0;
        } else if id == "overridden-toggle" {
            self.settings_overridden_only = !self.settings_overridden_only;
            self.settings_scroll = 0.0;
        } else if let Some(index) = id
            .strip_prefix("setting:")
            .and_then(|suffix| suffix.split(['-', ':']).next()?.parse().ok())
        {
            if let Some(path) = parity_session::setting_path(index) {
                self.patch_parity_setting(path, &hit, position);
            }
        } else if id != "search" {
            return false;
        }
        self.settings_focus = Some(hit.id);
        true
    }

    fn patch_parity_setting(&mut self, path: &str, hit: &HitRegion, position: Point) {
        use serde_json::Value;

        if path == "kaze.layout_preset" {
            let presets = [
                kaze_ui::LayoutPreset::Island,
                kaze_ui::LayoutPreset::Zentui,
                kaze_ui::LayoutPreset::Swiss,
                kaze_ui::LayoutPreset::Ghost,
            ];
            let preset = hit
                .id
                .split(':')
                .nth(2)
                .and_then(|index| index.parse::<usize>().ok())
                .and_then(|index| presets.get(index).copied())
                .unwrap_or_else(|| self.layout_preset.next());
            self.apply_layout_preset(preset);
            return;
        }

        let Ok(config) = serde_json::to_value(&self.settings.config) else {
            return;
        };
        let Some(current) = path.split('.').try_fold(&config, |value, key| {
            value
                .get(key)
                .or_else(|| key.parse::<usize>().ok().and_then(|idx| value.get(idx)))
        }) else {
            return;
        };
        let id = hit.id.as_str();
        let next = match current {
            Value::Bool(enabled) => Value::Bool(!enabled),
            Value::Number(number) if id.ends_with("-dec") || id.ends_with("-inc") => {
                let Some(value) = number.as_i64() else {
                    return;
                };
                let step = if id.ends_with("-dec") { -1 } else { 1 };
                let raw = value.saturating_add(step);
                let clamped = parity_session::setting_stepper_bounds(path)
                    .map_or(raw, |(min, max)| raw.clamp(min, max));
                Value::from(clamped)
            }
            Value::Number(_) => {
                let fraction =
                    f64::from(((position.x - hit.rect.x) / hit.rect.width).clamp(0.0, 1.0));
                let Some((min, max, step)) = settings_slider_range(path) else {
                    return;
                };
                Value::from(((fraction * (max - min) / step).round() * step + min).clamp(min, max))
            }
            Value::String(current) => {
                let choices = setting_choices(path);
                let selected = id
                    .split(':')
                    .nth(2)
                    .and_then(|index| index.parse::<usize>().ok())
                    .or_else(|| {
                        choices
                            .iter()
                            .position(|choice| *choice == current)
                            .map(|index| (index + 1) % choices.len())
                    });
                let Some(choice) = selected.and_then(|index| choices.get(index)) else {
                    return;
                };
                Value::String((*choice).to_owned())
            }
            _ => return,
        };
        self.settings.set(path, next);
        self.persist_settings_patches();
    }

    pub fn handle_input(&mut self, surface_id: &str, event: InputEvent) -> bool {
        match surface_id {
            "kaze-bar" => {
                let bar_position = self
                    .settings
                    .config
                    .bars
                    .first()
                    .map(|bar| bar.position.as_str())
                    .unwrap_or("top");
                let (width, height) = if matches!(bar_position, "left" | "right") {
                    (
                        self.bar_height,
                        self.monitor_h
                            .saturating_sub((self.bar_margin_ends.max(0) as u32).saturating_mul(2))
                            .max(320),
                    )
                } else {
                    (self.bar_surface_width(self.monitor_w), self.bar_height)
                };
                let (mut bar, _snapshot) = self.build_bar(width, height, true);
                match event {
                    InputEvent::Move(position) => {
                        let changed = bar.set_hover(position.x, position.y);
                        self.bar_hover_pos = Some(position);
                        if changed {
                            self.motion.notify_bar_hover(bar.hovered_hit_rect());
                        }
                        self.dirty |= changed;
                        changed
                    }
                    InputEvent::Leave => {
                        let changed = self.bar_hover_pos.take().is_some();
                        if changed {
                            self.motion.notify_bar_hover(None);
                        }
                        self.dirty |= changed;
                        changed
                    }
                    InputEvent::Press { position, button } => {
                        let gesture = match button {
                            0x110 | 1 => Some(Gesture::Left),
                            0x111 | 3 => Some(Gesture::Right),
                            0x112 | 2 => Some(Gesture::Middle),
                            0x113 | 0x116 | 8 => Some(Gesture::Back),
                            0x114 | 0x115 | 9 => Some(Gesture::Forward),
                            _ => None,
                        };
                        if let Some(bar_event) =
                            gesture.and_then(|g| bar.dispatch_gesture(position.x, position.y, g))
                        {
                            self.apply_bar_event(bar_event);
                            true
                        } else {
                            false
                        }
                    }
                    InputEvent::Scroll { position, dy, .. } if dy != 0.0 => {
                        let gesture = if dy < 0.0 {
                            Gesture::ScrollUp
                        } else {
                            Gesture::ScrollDown
                        };
                        if let Some(bar_event) =
                            bar.dispatch_gesture(position.x, position.y, gesture)
                        {
                            self.apply_bar_event(bar_event);
                            true
                        } else {
                            false
                        }
                    }
                    _ => false,
                }
            }
            "kaze-island-shield" => {
                if matches!(event, InputEvent::Press { .. }) {
                    self.island_expanded = false;
                    self.dirty = true;
                    return true;
                }
                false
            }
            "kaze-island" => match event {
                InputEvent::KeyPress { ref key, .. } if key == "Escape" => {
                    self.island_expanded = false;
                    self.dirty = true;
                    true
                }
                InputEvent::Press { position, .. } => {
                    if position.y >= 92.0 && position.y <= 132.0 {
                        if position.x >= 162.0 && position.x <= 202.0 {
                            self.pending_media_net.push(LiveMediaNetCommand::MediaPrev);
                        } else if position.x >= 204.0 && position.x <= 244.0 {
                            self.pending_media_net
                                .push(LiveMediaNetCommand::MediaPlayPause);
                        } else if position.x >= 246.0 && position.x <= 286.0 {
                            self.pending_media_net.push(LiveMediaNetCommand::MediaNext);
                        }
                        self.dirty = true;
                        true
                    } else if position.x >= 404.0 && position.y <= 40.0 {
                        self.island_expanded = false;
                        self.dirty = true;
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            },
            "kaze-desktop-widgets" => {
                if matches!(event, InputEvent::KeyPress { ref key, .. } if key == "Escape")
                    && self.desktop_widgets.is_editing()
                {
                    self.desktop_widgets.set_edit_mode(false);
                    self.dirty = true;
                    return true;
                }
                let bounds = Rect {
                    x: 0.0,
                    y: 0.0,
                    width: self.monitor_w.max(1) as f32,
                    height: self.monitor_h.max(1) as f32,
                };
                if self.desktop_widgets.handle_pointer(&event, bounds) {
                    self.dirty = true;
                    return true;
                }
                false
            }
            "kaze-hot-corner-tl" | "kaze-hot-corner-tr" | "kaze-hot-corner-bl"
            | "kaze-hot-corner-br" => {
                let edge = match surface_id {
                    "kaze-hot-corner-tl" => HotCornerEdge::TopLeft,
                    "kaze-hot-corner-tr" => HotCornerEdge::TopRight,
                    "kaze-hot-corner-bl" => HotCornerEdge::BottomLeft,
                    _ => HotCornerEdge::BottomRight,
                };
                match event {
                    InputEvent::Move(_) => {
                        if self.hot_corner_triggered != Some(edge) {
                            let delay = self.settings.config.hot_corners.delay_ms.max(0) as u64;
                            if delay == 0 {
                                self.trigger_hot_corner(edge);
                            } else if self.hot_corner_armed.map(|(e, _)| e) != Some(edge) {
                                self.hot_corner_armed =
                                    Some((edge, Instant::now() + Duration::from_millis(delay)));
                            }
                        }
                        true
                    }
                    InputEvent::Leave => {
                        if self.hot_corner_armed.map(|(e, _)| e) == Some(edge) {
                            self.hot_corner_armed = None;
                        }
                        if self.hot_corner_triggered == Some(edge) {
                            self.hot_corner_triggered = None;
                        }
                        false
                    }
                    _ => false,
                }
            }
            "kaze-tray-shield" => {
                if matches!(event, InputEvent::Press { .. }) {
                    self.active_tray_menu = None;
                    self.dirty = true;
                    return true;
                }
                false
            }
            "kaze-tray-menu" => {
                if matches!(event, InputEvent::KeyPress { ref key, .. } if key == "Escape") {
                    self.active_tray_menu = None;
                    self.dirty = true;
                    return true;
                }
                if let InputEvent::Press {
                    position,
                    button: 0x110 | 1,
                } = event
                {
                    if let Some(active_menu) = self.active_tray_menu.take() {
                        let menu = TrayMenu::new(&active_menu.view, 220, &self.style);
                        if let Some(menu_item_id) = menu.hit_menu_id(position.x, position.y) {
                            self.pending_tray_commands
                                .push(LiveTrayCommand::ClickMenuItem {
                                    item_id: active_menu.item_id,
                                    menu_path: active_menu.menu_path,
                                    menu_item_id,
                                });
                        }
                        self.dirty = true;
                        return true;
                    }
                }
                false
            }
            "kaze-panel-shield" => {
                if matches!(event, InputEvent::Press { .. }) {
                    if self.dmenu_active {
                        self.dmenu_finished = Some(None);
                    }
                    if let Some(cookie) = self.polkit_cookie.take() {
                        self.pending_media_net
                            .push(LiveMediaNetCommand::CancelPolkit { cookie });
                    }
                    self.panel_manager.close();
                    self.dirty = true;
                    return true;
                }
                false
            }
            "kaze-dock" => {
                if let InputEvent::Move(position) = event {
                    let changed = self.dock_hover_pos != Some(position);
                    self.dock_hover_pos = Some(position);
                    self.dirty |= changed;
                    return changed;
                }
                if matches!(event, InputEvent::Leave) {
                    let changed = self.dock_hover_pos.take().is_some();
                    self.dirty |= changed;
                    return changed;
                }
                if let InputEvent::Press { position, button } = event {
                    let mut dock = self.build_dock();
                    if let Some(action) = dock.click_button(position, button) {
                        match action {
                            kaze_shell_bar::dock::DockAction::LaunchOrFocus(id) => {
                                match id.as_str() {
                                    "launcher" => {
                                        self.panel_manager.toggle(PanelId::Launcher);
                                    }
                                    "control-center" => {
                                        self.panel_manager.toggle(PanelId::ControlCenter);
                                    }
                                    "settings" => {
                                        self.panel_manager
                                            .toggle(PanelId::Custom("settings".into()));
                                    }
                                    path => {
                                        if let Some(entry) = self
                                            .desktop_entries
                                            .iter()
                                            .find(|entry| entry.path == Path::new(path))
                                        {
                                            let _ = spawn_desktop_entry(entry, "");
                                        }
                                    }
                                }
                            }
                            kaze_shell_bar::dock::DockAction::TogglePin(id) => {
                                if let Some(entry) = self
                                    .desktop_entries
                                    .iter()
                                    .find(|entry| entry.path == Path::new(&id))
                                {
                                    if let Some(pos) =
                                        self.pinned_apps.iter().position(|p| p == &entry.id)
                                    {
                                        self.pinned_apps.remove(pos);
                                    } else {
                                        self.pinned_apps.push(entry.id.clone());
                                    }
                                }
                            }
                            kaze_shell_bar::dock::DockAction::Focus(id) => {
                                self.pending_focus_window = Some(id);
                            }
                            kaze_shell_bar::dock::DockAction::CloseApp(id) => {
                                let target_window = self
                                    .desktop_entries
                                    .iter()
                                    .find(|entry| entry.path == Path::new(&id))
                                    .and_then(|entry| {
                                        self.running_windows.iter().find(|w| {
                                            w.app_id.eq_ignore_ascii_case(&entry.id)
                                                || w.app_id.eq_ignore_ascii_case(&entry.name)
                                                || w.title.eq_ignore_ascii_case(&entry.name)
                                        })
                                    })
                                    .map(|w| w.id.clone())
                                    .or_else(|| {
                                        self.running_windows
                                            .iter()
                                            .find(|w| w.id == id || w.app_id == id)
                                            .map(|w| w.id.clone())
                                    });
                                if let Some(window_id) = target_window {
                                    self.pending_close_window = Some(window_id);
                                }
                            }
                            kaze_shell_bar::dock::DockAction::Launch(_)
                            | kaze_shell_bar::dock::DockAction::ContextMenu(_) => {}
                        }
                        self.cancel_polkit_if_inactive();
                        self.dirty = true;
                        return true;
                    }
                }
                false
            }
            "kaze-panel" => {
                self.motion.invalidate_panel_cache();
                let is_escape = matches!(
                    &event,
                    InputEvent::KeyPress { key, .. } if key == "Escape"
                );
                if is_escape {
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "session"
                    ) && (self.session_menu.confirming()
                        || self.session_menu.pending_confirm.is_some())
                    {
                        self.session_pending_entry = None;
                        self.session_menu.cancel_confirmation();
                        self.dirty = true;
                        return true;
                    }
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "polkit"
                    ) {
                        if let Some(cookie) = self.polkit_cookie.take() {
                            self.pending_media_net
                                .push(LiveMediaNetCommand::CancelPolkit { cookie });
                        }
                        self.polkit.set_password("");
                    }
                }
                if self.panel_manager.dispatch(&event) {
                    if self.dmenu_active {
                        self.dmenu_finished = Some(None);
                    }
                    self.session_menu.cancel_confirmation();
                    self.cancel_polkit_if_inactive();
                    self.dirty = true;
                    return true;
                }
                if let Some(handled) = self.handle_panel_input(&event) {
                    return handled;
                }
                let parity = self.rendered_panel.is_some()
                    && self.rendered_panel.as_ref() == self.panel_manager.active();
                let parity_press = parity && matches!(event, InputEvent::Press { .. });
                let pressed = match event {
                    InputEvent::Press {
                        position,
                        button: 1 | 0x110,
                    } if parity => self.panel_hit(position).cloned().map(|hit| (hit, position)),
                    _ => None,
                };
                let hit_id = pressed.as_ref().map_or("", |(hit, _)| hit.id.as_str());
                if hit_id == "close" {
                    return self.handle_action("panel-close").is_ok();
                }
                if parity
                    && matches!(event, InputEvent::Release { .. })
                    && self.panel_slider.take().is_some()
                {
                    return true;
                }
                if let Some((hit, position)) = &pressed {
                    if self.panel_manager.active() == Some(&PanelId::ControlCenter)
                        && self.set_panel_slider(hit, *position)
                    {
                        self.panel_slider = Some(hit.clone());
                        self.dirty = true;
                        return true;
                    }
                }
                match self.panel_manager.active().cloned() {
                    Some(PanelId::ControlCenter) | Some(PanelId::Notifications) if parity_press => {
                        if let Some(action) = self.parity_control_action(hit_id) {
                            self.apply_control_center_action(action);
                            return true;
                        }
                        if let Some(id) = hit_id
                            .strip_prefix("notification:")
                            .and_then(|id| id.parse::<u32>().ok())
                        {
                            self.dismiss_notification(id);
                            return true;
                        }
                        return false;
                    }
                    Some(PanelId::ControlCenter) => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 420.0,
                            height: 520.0,
                        };
                        let prev_tab = self.control_center.active_tab;
                        let power_profile = match &event {
                            InputEvent::Press { position, button }
                                if (*button == 1 || *button == 0x110)
                                    && prev_tab == ControlCenterTab::Home
                                    && (196.0..250.0).contains(&position.y)
                                    && position.x >= 210.0 =>
                            {
                                Some(self.control_center.toggle(QuickToggle::PowerProfile))
                            }
                            _ => None,
                        };
                        if let Some(action) = power_profile
                            .or_else(|| self.control_center.handle_pointer(event.clone(), bounds))
                        {
                            self.apply_control_center_action(action);
                            return true;
                        }
                        if self.control_center.active_tab != prev_tab {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Clipboard) => {
                        let prev_selected = self.clipboard.selected;
                        let action = if parity_press {
                            self.parity_clipboard_action(hit_id)
                        } else if parity {
                            self.parity_clipboard_input(&event)
                        } else {
                            self.clipboard.handle_input(event.clone())
                        };
                        if let Some(action) = action {
                            match action {
                                ClipboardAction::Select(index) => {
                                    if let Some(entry) = self.clipboard.entries.get(index) {
                                        copy_to_clipboard(&entry.text);
                                    }
                                    self.panel_manager.close();
                                }
                                ClipboardAction::Close => {
                                    self.panel_manager.close();
                                }
                                ClipboardAction::Pin(_)
                                | ClipboardAction::Delete(_)
                                | ClipboardAction::Clear => {}
                            }
                            self.dirty = true;
                            return true;
                        }
                        if self.clipboard.selected != prev_selected || (parity && self.dirty) {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "wallpaper" => {
                        let before = (
                            self.wallpaper_panel.query.clone(),
                            self.wallpaper_panel.selected,
                            self.wallpaper_panel.scroll_offset,
                        );
                        let action = if parity_press {
                            self.parity_wallpaper_action(hit_id)
                        } else if let InputEvent::Scroll { dy, .. } = event {
                            if parity {
                                let max = self
                                    .wallpaper_panel
                                    .filtered_indices()
                                    .len()
                                    .div_ceil(5)
                                    .saturating_sub(1);
                                self.wallpaper_panel.scroll_offset =
                                    scroll_index(self.wallpaper_panel.scroll_offset, dy, max);
                            }
                            None
                        } else {
                            if matches!(event, InputEvent::KeyPress { .. }) {
                                self.wallpaper_keyboard_selected = true;
                            }
                            self.wallpaper_panel.handle_input(event.clone())
                        };
                        if let Some(action) = action {
                            match action {
                                WallpaperPanelAction::Select(path) => {
                                    self.wallpaper_path = Some(path.clone());
                                    self.wallpaper_panel.set_active(&path);
                                }
                                WallpaperPanelAction::Shuffle => {
                                    if !self.wallpaper_panel.items.is_empty() {
                                        let next = (self.wallpaper_panel.selected + 1)
                                            % self.wallpaper_panel.items.len();
                                        let path = self.wallpaper_panel.items[next].path.clone();
                                        self.wallpaper_path = Some(path.clone());
                                        self.wallpaper_panel.set_active(&path);
                                    }
                                }
                                WallpaperPanelAction::CycleFillMode(_) => {}
                                WallpaperPanelAction::Close => {
                                    self.panel_manager.close();
                                }
                            }
                            self.dirty = true;
                            return true;
                        }
                        if before
                            != (
                                self.wallpaper_panel.query.clone(),
                                self.wallpaper_panel.selected,
                                self.wallpaper_panel.scroll_offset,
                            )
                        {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Calendar) if parity => {
                        let action = match &event {
                            InputEvent::KeyPress { key, .. } => self.calendar.navigate(key),
                            _ => match hit_id {
                                "previous-month" => Some(CalendarAction::PreviousMonth),
                                "next-month" => Some(CalendarAction::NextMonth),
                                _ => hit_id.strip_prefix("day:").and_then(|rest| {
                                    if let Some((offset, day)) = rest.split_once(':') {
                                        let delta = offset.parse::<i32>().ok()?;
                                        let day = day.parse::<u8>().ok()?;
                                        self.shift_calendar(delta);
                                        Some(CalendarAction::SelectDay(day))
                                    } else {
                                        rest.parse().ok().map(CalendarAction::SelectDay)
                                    }
                                }),
                            },
                        };
                        if let Some(action) = action {
                            match action {
                                CalendarAction::PreviousMonth => self.shift_calendar(-1),
                                CalendarAction::NextMonth => self.shift_calendar(1),
                                CalendarAction::SelectDay(day) => self.calendar.selected_day = day,
                            }
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Calendar) => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 360.0,
                            height: 380.0,
                        };
                        if self.calendar.handle_pointer(event.clone(), bounds) {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Notifications) => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 400.0,
                            height: 460.0,
                        };
                        let before_ids: Vec<u32> = self
                            .notifications
                            .items
                            .iter()
                            .map(|item| item.id)
                            .collect();
                        if self.notifications.handle_pointer(event.clone(), bounds) {
                            if self.notifications.items.is_empty() && !before_ids.is_empty() {
                                self.pending_notification_ops
                                    .push(NotificationSyncOp::ClearAll);
                            } else {
                                for id in before_ids {
                                    if !self.notifications.items.iter().any(|item| item.id == id) {
                                        self.pending_notification_ops
                                            .push(NotificationSyncOp::Dismiss(id));
                                    }
                                }
                            }
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Overview) => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 760.0,
                            height: 480.0,
                        };
                        let workspaces = self.build_overview_workspaces();
                        let prev_selected = self.overview.selected;
                        let action =
                            match &event {
                                InputEvent::KeyPress { key, .. } => {
                                    self.overview.handle_key(key, &workspaces, "")
                                }
                                InputEvent::Move(pos) => {
                                    if self.overview.pointer_hover(*pos, bounds, &workspaces, "") {
                                        self.dirty = true;
                                        return true;
                                    }
                                    None
                                }
                                InputEvent::Press { position, button } => self
                                    .overview
                                    .pointer_click(*position, *button, bounds, &workspaces, ""),
                                _ => None,
                            };
                        if let Some(action) = action {
                            match action {
                                OverviewAction::SelectWorkspace(id) => {
                                    self.active_workspace = id;
                                    self.pending_workspace_switch = Some(id.to_string());
                                    self.panel_manager.close();
                                }
                                OverviewAction::FocusWindow(id) => {
                                    self.pending_focus_window = Some(id);
                                    self.panel_manager.close();
                                }
                                OverviewAction::Close => {
                                    self.panel_manager.close();
                                }
                            }
                            self.dirty = true;
                            return true;
                        }
                        if self.overview.selected != prev_selected {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Switcher) => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 560.0,
                            height: 180.0,
                        };
                        let prev_selected = self.switcher.selected;
                        let action = match &event {
                            InputEvent::KeyPress { key, .. } => self.switcher.handle_key(key),
                            _ if parity_press => {
                                if hit_id == "cancel" {
                                    Some(SwitcherAction::Close)
                                } else if let Some(index) = hit_index(hit_id, "close:") {
                                    self.pending_close_window =
                                        self.switcher.windows.get(index).map(|(id, _)| id.clone());
                                    self.dirty |= self.pending_close_window.is_some();
                                    None
                                } else {
                                    hit_index(hit_id, "window:")
                                        .and_then(|index| self.switcher.windows.get(index))
                                        .map(|(id, _)| SwitcherAction::Focus(id.clone()))
                                }
                            }
                            _ => self.switcher.handle_input(&event, bounds),
                        };
                        if let Some(action) = action {
                            match action {
                                SwitcherAction::Focus(address) => {
                                    self.pending_focus_window = Some(address);
                                    self.panel_manager.close();
                                }
                                SwitcherAction::Close => {
                                    self.panel_manager.close();
                                }
                            }
                            self.dirty = true;
                            return true;
                        }
                        if self.switcher.selected != prev_selected {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "settings" => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 720.0,
                            height: 520.0,
                        };
                        let prev_tab = self.settings.active_tab();
                        if parity {
                            if let Some((hit, position)) = pressed {
                                let changed = self.parity_settings_press(hit, position);
                                self.dirty |= changed;
                                return changed;
                            }
                            if parity_press {
                                return false;
                            }
                            if self.parity_settings_input(&event) {
                                self.dirty = true;
                                return true;
                            }
                            return false;
                        }
                        if self
                            .settings
                            .handle_pointer(event.clone(), bounds)
                            .is_some()
                        {
                            self.persist_settings_patches();
                            self.dirty = true;
                            return true;
                        }
                        if self.settings.active_tab() != prev_tab {
                            self.settings_page = None;
                            self.settings_scroll = 0.0;
                        }
                        if self.settings.active_tab() != prev_tab
                            || matches!(
                                event,
                                InputEvent::Scroll { .. }
                                    | InputEvent::KeyPress { .. }
                                    | InputEvent::TextInput(_)
                            )
                        {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "session" => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 520.0,
                            height: 310.0,
                        };
                        let prev_selected = self.session_menu.selected_index();
                        let prev_confirming = self.session_menu.confirming();
                        let prev_pending = self.session_menu.pending_confirm;
                        let action = match &event {
                            InputEvent::KeyPress { key, .. } if key == "Escape" => {
                                self.session_keyboard_selected = false;
                                self.panel_manager.close();
                                self.dirty = true;
                                return true;
                            }
                            InputEvent::KeyPress { key, .. } => {
                                let action = self.session_menu.key(key);
                                if self.session_menu.selected_index() != prev_selected {
                                    self.session_keyboard_selected = true;
                                }
                                action
                            }
                            _ if parity_press => self.parity_session_action(hit_id),
                            _ => self.session_menu.handle_pointer(event.clone(), bounds),
                        };
                        if let Some(action) = action {
                            match action {
                                SessionAction::Lock => {
                                    self.locked = true;
                                    self.lockscreen.reset_for_lock();
                                    self.panel_manager.close();
                                }
                                SessionAction::Logout
                                | SessionAction::Suspend
                                | SessionAction::Hibernate
                                | SessionAction::Reboot
                                | SessionAction::Shutdown => {
                                    self.panel_manager.close();
                                    let _ = (self.session_runner)(action);
                                }
                                SessionAction::Command => {}
                            }
                            self.dirty = true;
                            return true;
                        }
                        if self.session_menu.selected_index() != prev_selected
                            || self.session_menu.confirming() != prev_confirming
                            || self.session_menu.pending_confirm != prev_pending
                        {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "polkit" => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 460.0,
                            height: 260.0,
                        };
                        let prev_selected = self.polkit.selected_identity().map(str::to_owned);
                        let action = if parity_press {
                            match hit_id {
                                "authenticate" => self.polkit.authenticate(),
                                "cancel" => Some(self.polkit.cancel()),
                                _ => None,
                            }
                        } else {
                            self.polkit.handle_input(&event, bounds)
                        };
                        if let Some(action) = action {
                            if let Some(cookie) = self.polkit_cookie.take() {
                                match action {
                                    PolkitAction::Authenticate { identity, password } => {
                                        let uid = identity
                                            .strip_prefix("uid:")
                                            .and_then(|s| s.parse::<u32>().ok())
                                            .filter(|uid| self.polkit_uids.contains(uid))
                                            .or_else(|| self.polkit_uids.first().copied())
                                            .unwrap_or(0);
                                        self.pending_media_net.push(
                                            LiveMediaNetCommand::RespondPolkit {
                                                cookie,
                                                uid,
                                                password,
                                            },
                                        );
                                    }
                                    PolkitAction::Cancel => {
                                        self.pending_media_net
                                            .push(LiveMediaNetCommand::CancelPolkit { cookie });
                                    }
                                }
                            }
                            self.polkit.set_password("");
                            self.panel_manager.close();
                            self.dirty = true;
                            return true;
                        }
                        if self.polkit.selected_identity() != prev_selected.as_deref()
                            || matches!(
                                event,
                                InputEvent::TextInput(_)
                                    | InputEvent::KeyPress { .. }
                                    | InputEvent::Press { .. }
                            )
                        {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "setup-wizard" => {
                        if let Some((hit, _)) = pressed {
                            match hit.id.as_str() {
                                "close" | "cancel" => {
                                    self.panel_manager.close();
                                }
                                "browse" => {
                                    self.open_or_toggle_panel(false, "wallpaper", None, None);
                                }
                                "mode:dark" | "mode:light" | "mode:auto" => {
                                    let mode = hit.id.trim_start_matches("mode:");
                                    self.settings.config.theme.mode = match mode {
                                        "light" => kaze_config::config_types::ThemeMode::Light,
                                        "auto" => kaze_config::config_types::ThemeMode::Auto,
                                        _ => kaze_config::config_types::ThemeMode::Dark,
                                    };
                                    self.style = theme_style_from_config(&self.settings.config);
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "theme.mode".to_owned(),
                                        value: serde_json::Value::String(mode.to_owned()),
                                    });
                                }
                                "wallpaper-colors" => {
                                    self.wizard_wallpaper_colors = !self.wizard_wallpaper_colors;
                                    let src = if self.wizard_wallpaper_colors {
                                        self.settings.config.theme.source =
                                            kaze_config::config_types::PaletteSource::Wallpaper;
                                        "wallpaper"
                                    } else {
                                        self.settings.config.theme.source =
                                            kaze_config::config_types::PaletteSource::Builtin;
                                        "builtin"
                                    };
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "theme.source".to_owned(),
                                        value: serde_json::Value::String(src.to_owned()),
                                    });
                                }
                                "telemetry" => {
                                    self.wizard_telemetry = !self.wizard_telemetry;
                                    self.settings.config.shell.telemetry_enabled =
                                        self.wizard_telemetry;
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "shell.telemetry_enabled".to_owned(),
                                        value: serde_json::Value::Bool(self.wizard_telemetry),
                                    });
                                }
                                "apply" => {
                                    while !self.setup_wizard.completed() {
                                        self.setup_wizard.next();
                                    }
                                    self.settings.config.shell.setup_wizard_enabled = false;
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "shell.setup_wizard_enabled".to_owned(),
                                        value: serde_json::Value::Bool(false),
                                    });
                                    self.panel_manager.close();
                                }
                                _ => return false,
                            }
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "color-picker" => {
                        if let Some((hit, position)) = pressed {
                            match hit.id.as_str() {
                                "close" | "cancel" => {
                                    self.panel_manager.close();
                                }
                                "saturation-value" => {
                                    let sat = ((position.x - hit.rect.x) / hit.rect.width.max(1.0))
                                        .clamp(0.0, 1.0);
                                    let val = (1.0
                                        - (position.y - hit.rect.y) / hit.rect.height.max(1.0))
                                    .clamp(0.0, 1.0);
                                    self.color_picker_hsv.1 = sat;
                                    self.color_picker_hsv.2 = val;
                                }
                                "hue" => {
                                    let hue = ((position.x - hit.rect.x) / hit.rect.width.max(1.0))
                                        .clamp(0.0, 1.0);
                                    self.color_picker_hsv.0 = hue;
                                }
                                "opacity" => {
                                    let alpha = ((position.x - hit.rect.x)
                                        / hit.rect.width.max(1.0))
                                    .clamp(0.0, 1.0);
                                    self.color_picker_hsv.3 = alpha;
                                }
                                "apply" => {
                                    let color = hsv_to_colorf(
                                        self.color_picker_hsv.0,
                                        self.color_picker_hsv.1,
                                        self.color_picker_hsv.2,
                                        self.color_picker_hsv.3,
                                    );
                                    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                                    let hex = format!(
                                        "#{:02X}{:02X}{:02X}",
                                        byte(color.r),
                                        byte(color.g),
                                        byte(color.b)
                                    );
                                    copy_to_clipboard(&hex);
                                    self.clipboard.entries.insert(
                                        0,
                                        ClipboardEntry {
                                            text: hex,
                                            pinned: false,
                                        },
                                    );
                                    self.panel_manager.close();
                                }
                                _ => return false,
                            }
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "plugin-layer" => {
                        if matches!(event, InputEvent::KeyPress { ref key, .. } if key == "Escape")
                            || matches!(event, InputEvent::Press { .. })
                        {
                            self.plugin_layer_tree = None;
                            self.panel_manager.close();
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "confirm" => {
                        if let Some((dialog, action_cmd)) = self.confirm_dialog.as_mut() {
                            if let Some(decision) = dialog.handle_input(&event, 460, 240) {
                                let cmd = action_cmd.clone();
                                self.confirm_dialog = None;
                                self.panel_manager.close();
                                if decision == ConfirmAction::Confirm && !cmd.is_empty() {
                                    let _ = self.handle_action(&cmd);
                                }
                                self.dirty = true;
                                return true;
                            }
                        }
                    }
                    _ => {}
                }
                if matches!(self.panel_manager.active(), Some(PanelId::Launcher)) {
                    let bounds = Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 560.0,
                        height: 480.0,
                    };
                    let prev_query = self.launcher.query().to_owned();
                    let prev_selected = self.launcher.selected();
                    let action = if parity_press {
                        self.parity_launcher_action(hit_id)
                    } else if parity {
                        self.launcher.handle_input(&event)
                    } else {
                        self.launcher
                            .handle_pointer(event.clone(), bounds)
                            .or_else(|| self.launcher.handle_input(&event))
                    };
                    if !matches!(self.panel_manager.active(), Some(PanelId::Launcher)) {
                        self.dirty = true;
                        return true;
                    }
                    let query_changed = self.launcher.query() != prev_query;
                    if query_changed {
                        self.update_launcher_extras();
                    }
                    if let Some(action) = action {
                        match action {
                            LauncherAction::Close => {
                                if self.dmenu_active {
                                    self.dmenu_finished = Some(None);
                                }
                                self.panel_manager.close();
                            }
                            LauncherAction::Activate(id) => {
                                if self.dmenu_active {
                                    let chosen = self
                                        .launcher
                                        .results()
                                        .iter()
                                        .find(|item| item.id == id)
                                        .map(|item| item.title.clone())
                                        .unwrap_or(id);
                                    self.dmenu_finished = Some(Some(chosen));
                                    self.panel_manager.close();
                                } else if id == "settings" {
                                    self.panel_manager.open(PanelId::Custom("settings".into()));
                                } else if id == "lock" {
                                    self.locked = true;
                                    self.lockscreen.reset_for_lock();
                                    self.panel_manager.close();
                                } else if let Some(win_id) = id.strip_prefix("window:") {
                                    self.pending_focus_window = Some(win_id.to_owned());
                                    self.panel_manager.close();
                                } else if let Some(entry) = self
                                    .desktop_entries
                                    .iter()
                                    .find(|entry| entry.path == Path::new(&id))
                                {
                                    let _ = spawn_desktop_entry(entry, "");
                                    self.panel_manager.close();
                                } else if let Some(result) = self
                                    .launcher
                                    .results()
                                    .iter()
                                    .find(|item| item.id == id)
                                    .cloned()
                                {
                                    let text = if let Some(glyph) = result.id.strip_prefix("emoji-")
                                    {
                                        glyph
                                    } else if !result.badge.is_empty()
                                        && result.provider_id == "emoji"
                                    {
                                        &result.badge
                                    } else {
                                        result.title.strip_prefix("= ").unwrap_or(&result.title)
                                    };
                                    copy_to_clipboard(text);
                                    self.panel_manager.close();
                                } else {
                                    self.panel_manager.close();
                                }
                            }
                        }
                        self.dirty = true;
                        return true;
                    }
                    if query_changed
                        || self.launcher.selected() != prev_selected
                        || matches!(event, InputEvent::Move(_) | InputEvent::Scroll { .. })
                    {
                        self.dirty = true;
                        return true;
                    }
                }
                if let InputEvent::KeyPress { key, .. } = &event {
                    if key == "Escape" {
                        self.panel_manager.close();
                        self.dirty = true;
                        return true;
                    }
                }
                false
            }
            "kaze-lockscreen" => {
                let bounds = Rect {
                    x: 0.0,
                    y: 0.0,
                    width: self.monitor_w as f32,
                    height: self.monitor_h as f32,
                };
                let prev_mask = self.lockscreen.password_mask();
                let prev_state = self.lockscreen.auth_state;
                let action = if let InputEvent::Press {
                    position,
                    button: 1 | 0x110,
                } = event
                {
                    let (_, hits) = parity_session::render_lockscreen_parity(
                        &self.lock_parity_state(self.monitor_w.max(640), self.monitor_h.max(480)),
                        &kaze_ui::Palette::from_theme_style(&self.style),
                    );
                    match hits
                        .iter()
                        .rev()
                        .find(|hit| hit.rect.contains(position))
                        .map(|hit| hit.id.as_str())
                    {
                        Some("unlock") => self.lockscreen.handle_input(
                            &InputEvent::KeyPress {
                                key: "Enter".to_owned(),
                                modifiers: Default::default(),
                            },
                            bounds,
                        ),
                        Some("session:0") => Some(LockScreenAction::Suspend),
                        Some("session:1") => Some(LockScreenAction::Reboot),
                        Some("session:2") => Some(LockScreenAction::Shutdown),
                        _ => None,
                    }
                } else {
                    self.lockscreen.handle_input(&event, bounds)
                };
                if let Some(action) = action {
                    match action {
                        LockScreenAction::SubmitPassword(password) => {
                            match (self.password_verifier)(&password) {
                                Ok(true) => {
                                    self.locked = false;
                                    self.lockscreen.reset_for_lock();
                                }
                                Ok(false) => {
                                    self.lockscreen.set_auth_failed("Invalid password");
                                }
                                Err(error) => {
                                    self.lockscreen.set_auth_failed(error);
                                }
                            }
                        }
                        LockScreenAction::Suspend => {
                            let _ = (self.session_runner)(SessionAction::Suspend);
                        }
                        LockScreenAction::Reboot => {
                            let _ = (self.session_runner)(SessionAction::Reboot);
                        }
                        LockScreenAction::Shutdown => {
                            let _ = (self.session_runner)(SessionAction::Shutdown);
                        }
                    }
                    self.dirty = true;
                    return true;
                }
                if self.lockscreen.password_mask() != prev_mask
                    || self.lockscreen.auth_state != prev_state
                {
                    self.dirty = true;
                    return true;
                }
                false
            }
            id if self.toast_dismiss.contains_key(id) => {
                if let InputEvent::Press {
                    position,
                    button: 1 | 0x110,
                } = event
                {
                    if let Some(&(id, rect)) = self.toast_dismiss.get(id) {
                        if rect.contains(position) {
                            self.dismiss_notification(id);
                            return true;
                        }
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn apply_bar_event(&mut self, event: BarEvent) {
        match event {
            BarEvent::WidgetAction {
                widget_name,
                action,
                anchor_x,
                anchor_y,
            } => match action {
                WidgetAction::Ipc { verb, args } => {
                    if verb == "panel-toggle" || verb == "panel-open" {
                        let mut parts = args.split_whitespace();
                        let panel = parts.next().unwrap_or("");
                        let page = parts.next();
                        self.open_or_toggle_panel(
                            verb == "panel-toggle",
                            panel,
                            page,
                            Some((anchor_x + self.bar_margin_ends as f32, anchor_y)),
                        );
                        self.dirty = true;
                        return;
                    }
                    let mapped = match (verb.as_str(), args.as_str()) {
                        ("volume-mute", _) => "audio-mute-toggle".to_owned(),
                        ("volume-up", rest) => {
                            if rest.is_empty() {
                                "audio-volume-up".to_owned()
                            } else {
                                format!("audio-volume-up {rest}")
                            }
                        }
                        ("volume-down", rest) => {
                            if rest.is_empty() {
                                "audio-volume-down".to_owned()
                            } else {
                                format!("audio-volume-down {rest}")
                            }
                        }
                        ("settings-open-widget", "") if !widget_name.is_empty() => {
                            format!("settings-open-widget {widget_name}")
                        }
                        (_, "") => verb,
                        (_, rest) => format!("{verb} {rest}"),
                    };
                    let _ = self.handle_action(&mapped);
                }
                WidgetAction::Exec(command) => {
                    let _ = crate::live_features::spawn_detached_shell_command(&command);
                }
                WidgetAction::None => {}
            },
            BarEvent::DeadZoneAction {
                action,
                anchor_x,
                anchor_y,
            } => match action {
                WidgetAction::Ipc { verb, args } => {
                    if verb == "panel-toggle" || verb == "panel-open" {
                        let mut parts = args.split_whitespace();
                        let panel = parts.next().unwrap_or("");
                        let page = parts.next();
                        self.open_or_toggle_panel(
                            verb == "panel-toggle",
                            panel,
                            page,
                            Some((anchor_x + self.bar_margin_ends as f32, anchor_y)),
                        );
                        self.dirty = true;
                        return;
                    }
                    let mapped = match (verb.as_str(), args.as_str()) {
                        (_, "") => verb,
                        (_, rest) => format!("{verb} {rest}"),
                    };
                    let _ = self.handle_action(&mapped);
                }
                WidgetAction::Exec(command) => {
                    let _ = crate::live_features::spawn_detached_shell_command(&command);
                }
                WidgetAction::None => {}
            },
            BarEvent::SwitchWorkspace(id) => {
                self.active_workspace = id;
                self.motion.notify_workspace(id);
                self.pending_workspace_switch = Some(id.to_string());
            }
            BarEvent::FocusWindow(id) => {
                self.pending_focus_window = Some(id);
            }
            BarEvent::CloseWindow(id) => {
                self.pending_close_window = Some(id);
            }
            BarEvent::TrayActivate(id) => {
                self.active_tray_menu = None;
                self.pending_tray_commands.push(LiveTrayCommand::Activate {
                    id,
                    x: self.bar_margin_ends,
                    y: self.bar_margin_edge + self.bar_height as i32,
                });
            }
            BarEvent::TrayContextMenu { id, x, y } => {
                self.pending_tray_commands.push(LiveTrayCommand::OpenMenu {
                    id,
                    x: (x + self.bar_margin_ends as f32).round() as i32,
                    y: (y + self.bar_margin_edge as f32).round() as i32,
                });
            }
            BarEvent::ScreenshotMenu { .. } => {
                let _ = self.handle_action("screenshot-region");
            }
        }
        self.dirty = true;
    }

    fn launcher_categories(&self) -> Vec<String> {
        let mut categories: Vec<_> = self
            .desktop_entries
            .iter()
            .flat_map(|entry| &entry.categories)
            .cloned()
            .collect();
        categories.sort_unstable();
        categories.dedup();
        categories
    }

    fn clipboard_indices(&self) -> Vec<usize> {
        self.clipboard.search(&self.clipboard_query)
    }

    fn control_center_tab_index(&self, active: ControlCenterTab) -> usize {
        const ORDER: [ControlCenterTab; 12] = [
            ControlCenterTab::Home,
            ControlCenterTab::Media,
            ControlCenterTab::Audio,
            ControlCenterTab::Power,
            ControlCenterTab::Network,
            ControlCenterTab::Bluetooth,
            ControlCenterTab::Notifications,
            ControlCenterTab::Monitor,
            ControlCenterTab::System,
            ControlCenterTab::Weather,
            ControlCenterTab::Calendar,
            ControlCenterTab::ScreenTime,
        ];
        let cc = &self.settings.config.control_center;
        let hidden: Vec<ControlCenterTab> = cc
            .hidden_tabs
            .iter()
            .filter_map(|name| ControlCenterTab::parse(name))
            .collect();
        let mut tabs = vec![ControlCenterTab::Home];
        for tab in ORDER {
            if !tabs.contains(&tab)
                && !hidden.contains(&tab)
                && !(tab == ControlCenterTab::System && hidden.contains(&ControlCenterTab::Monitor))
            {
                tabs.push(tab);
            }
        }
        tabs.iter().position(|tab| *tab == active).unwrap_or(0)
    }

    fn render_control_center_parity(
        &mut self,
        bar: BarGeometry,
        notifications_only: bool,
        interaction: panels::PanelInteraction<'_>,
    ) -> RenderedPanel {
        let mut model = self.control_center.clone();
        if notifications_only {
            model.active_tab = ControlCenterTab::Notifications;
        }
        let tab_idx = self.control_center_tab_index(model.active_tab);
        let (sidebar_indicator, tab_offset_y, tab_fade, smooth_vol, smooth_mic, smooth_bright) =
            self.motion.sync_control_center(
                model.active_tab,
                tab_idx,
                model.volume,
                model.mic_volume,
                model.brightness,
                self.panel_slider.is_some(),
            );
        model.volume = smooth_vol;
        model.mic_volume = smooth_mic;
        model.brightness = smooth_bright;
        let config = &self.settings.config;
        model.audio_muted = self.audio_muted;
        model.dnd = self.notifications.dnd;
        model.network_status = self.network_status.clone();
        model.bluetooth_connected_count = self.bluetooth_connected_count;
        model.battery_percent = self.battery_percent;
        model.battery_charging = self.battery_charging;
        model.power_profile_name = self.power_profile.clone();
        model.nightlight_forced = self.nightlight_forced;
        model.media_playing = self.media_playing;
        model.media_title = self.media_title.clone();
        model.media_artist = self.media_artist.clone();
        model.notification_count = self.notifications.items.len() as u32;
        model.cpu_percent = self.cpu_percent;
        model.ram_percent = self.ram_percent;
        model.date_text = self.date_text.clone();
        let ids: Vec<_> = self
            .notifications
            .items
            .iter()
            .rev()
            .map(|item| item.id.to_string())
            .collect();
        let notifications: Vec<_> = self
            .notifications
            .items
            .iter()
            .rev()
            .zip(&ids)
            .map(|(item, id)| panels::NotificationEntry {
                id,
                title: &item.data.summary,
                body: &item.data.body,
                glyph: "bell",
                period: panels::NotificationPeriod::Today,
            })
            .collect();
        let uptime_raw = std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|text| text.split_whitespace().next()?.parse::<f64>().ok())
            .map(|secs| format_uptime_human(secs as i64))
            .unwrap_or_default();
        let uptime = if uptime_raw.is_empty() {
            String::new()
        } else {
            let localized =
                kaze_core::i18n::tr_with("control-center.home.uptime", &[("uptime", &uptime_raw)]);
            if localized.starts_with("!!") {
                format!("Uptime - {uptime_raw}")
            } else {
                localized
            }
        };
        let version = format!("Kaze Shell v{}", env!("CARGO_PKG_VERSION"));
        let compositor = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let state = panels::ControlCenterRenderState {
            model,
            interaction,
            time_text: &self.clock_text,
            output_device: self.audio_output_device.as_deref(),
            input_device: self.audio_input_device.as_deref(),
            network_available: self.wifi_enabled,
            network_details: &self.network_status,
            bluetooth_adapter_present: Some(self.bluetooth_available),
            notifications: &notifications,
            tab_offset_y,
            tab_fade,
            sidebar_indicator,
            ..panels::ControlCenterRenderState::default()
        };
        let metadata = ControlCenterMetadata {
            wallpaper_path: self.wallpaper_path.as_deref().map(Path::new),
            hostname: self.hostname.as_str(),
            uptime: &uptime,
            version: &version,
            compositor_label: &compositor,
        };
        if notifications_only {
            let mut config = config.clone();
            config.control_center.sidebar_mode =
                kaze_config::config_types::ControlCenterSidebarMode::None;
            parity_bridge::render_control_center_panel_parity(
                &config,
                &self.style,
                bar,
                &state,
                metadata,
            )
        } else {
            parity_bridge::render_control_center_panel_parity(
                config,
                &self.style,
                bar,
                &state,
                metadata,
            )
        }
    }

    fn render_parity_panel(
        &mut self,
        active: &PanelId,
        monitor_w: u32,
        monitor_h: u32,
    ) -> Option<RenderedPanel> {
        let bar = BarGeometry {
            bar_height: self.bar_height,
            bar_margin_edge: self.bar_margin_edge,
        };
        let panel = match active {
            PanelId::Launcher => {
                let categories = self.launcher_categories();
                let selected =
                    (!self.launcher.results().is_empty()).then_some(self.launcher.selected());
                let row_height = if self.settings.config.shell.launcher.compact {
                    36.0
                } else {
                    52.0
                };
                let target_scroll = self.launcher.scroll_offset as f32
                    * row_height
                    * self.settings.config.accessibility.ui_scale;
                let (selection_glide, scroll_offset) =
                    self.motion.sync_launcher(selected, target_scroll);
                let panel_input = panels::PanelInteraction {
                    hovered: self.panel_hover.as_deref(),
                    ..panels::PanelInteraction::default()
                };
                let state = panels::LauncherRenderState {
                    query: self.launcher.query(),
                    placeholder: self
                        .launcher
                        .prompt_title
                        .as_deref()
                        .unwrap_or("Search applications..."),
                    results: self.launcher.results(),
                    selected,
                    selection_glide,
                    scroll_offset,
                    category: categories
                        .iter()
                        .position(|name| Some(name.as_str()) == self.launcher.category())
                        .map_or(0, |i| i + 1),
                    interaction: panel_input,
                    ..panels::LauncherRenderState::default()
                };
                parity_bridge::render_launcher_panel_parity(
                    &self.settings.config,
                    &self.style,
                    bar,
                    &state,
                    &categories,
                )
            }
            PanelId::ControlCenter | PanelId::Notifications => {
                let hovered = self.panel_hover.clone();
                let panel_input = panels::PanelInteraction {
                    hovered: hovered.as_deref(),
                    ..panels::PanelInteraction::default()
                };
                self.render_control_center_parity(
                    bar,
                    *active == PanelId::Notifications,
                    panel_input,
                )
            }
            PanelId::Clipboard => {
                let list_offset = self.motion.sync_clipboard_scroll(self.clipboard_scroll);
                let indices = self.clipboard_indices();
                let entries: Vec<_> = indices
                    .iter()
                    .map(|&index| {
                        let entry = &self.clipboard.entries[index];
                        extras::ClipboardEntry {
                            mime: "text/plain",
                            text: &entry.text,
                            pinned: entry.pinned,
                            ..extras::ClipboardEntry::default()
                        }
                    })
                    .collect();
                let extra_input = extras::Interaction {
                    hovered: self.panel_hover.as_deref(),
                    ..extras::Interaction::default()
                };
                parity_bridge::render_clipboard_panel_parity(
                    &self.settings.config,
                    &self.style,
                    monitor_h,
                    &extras::ClipboardState {
                        entries: &entries,
                        query: &self.clipboard_query,
                        selected: indices
                            .iter()
                            .position(|&index| index == self.clipboard.selected),
                        list_offset,
                        interaction: extra_input,
                        ..extras::ClipboardState::default()
                    },
                )
            }
            PanelId::Calendar => {
                let year = self.calendar.year;
                let month = self.calendar.month;
                let current_month = format_local_time("%Y-%m") == format!("{year:04}-{month:02}");
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |time| time.as_secs() as i64);
                let events: Vec<_> = self
                    .calendar
                    .events
                    .iter()
                    .filter_map(|event| {
                        let start = format_local_unix_time(event.start, "%Y-%m-%d");
                        let end = format_local_unix_time(
                            event.end.saturating_sub(1).max(event.start),
                            "%Y-%m-%d",
                        );
                        let start_month = start.get(..7)?;
                        let end_month = end.get(..7)?;
                        let shown_month = format!("{year:04}-{month:02}");
                        if shown_month.as_str() < start_month || shown_month.as_str() > end_month {
                            return None;
                        }
                        Some(extras::CalendarEvent {
                            title: &event.title,
                            detail: &event.location,
                            days: (
                                if shown_month == start_month {
                                    start.get(8..)?.parse().ok()?
                                } else {
                                    1
                                },
                                if shown_month == end_month {
                                    end.get(8..)?.parse().ok()?
                                } else {
                                    31
                                },
                            ),
                            color: None,
                            passed: CalendarPanel::event_passed(event, now),
                            link: false,
                        })
                    })
                    .collect();
                let extra_input = extras::Interaction {
                    hovered: self.panel_hover.as_deref(),
                    ..extras::Interaction::default()
                };
                parity_bridge::render_calendar_panel_parity(
                    &self.settings.config,
                    &self.style,
                    bar,
                    &extras::CalendarState {
                        year,
                        month,
                        today: current_month
                            .then(|| format_local_time("%d").parse().ok())
                            .flatten(),
                        selected: Some(self.calendar.selected_day),
                        events: &events,
                        interaction: extra_input,
                        ..extras::CalendarState::default()
                    },
                )
            }
            PanelId::Switcher => {
                let items: Vec<_> = self
                    .switcher
                    .windows
                    .iter()
                    .map(|(id, title)| extras::SwitcherItem {
                        title,
                        subtitle: self
                            .running_windows
                            .iter()
                            .find(|window| &window.id == id)
                            .map_or("", |window| window.app_id.as_str()),
                        ..extras::SwitcherItem::default()
                    })
                    .collect();
                let extra_input = extras::Interaction {
                    hovered: self.panel_hover.as_deref(),
                    ..extras::Interaction::default()
                };
                parity_bridge::render_switcher_panel_parity(
                    &self.settings.config,
                    &self.style,
                    &extras::SwitcherState {
                        output_width: monitor_w,
                        output_height: monitor_h,
                        mode: extras::SwitcherMode::Compact,
                        items: &items,
                        selected: self.switcher.selected,
                        show_caption: false,
                        interaction: extra_input,
                        ..extras::SwitcherState::default()
                    },
                )
            }
            PanelId::Custom(name) if name == "wallpaper" => {
                let target_scroll = self.wallpaper_panel.scroll_offset as f32
                    * 152.4
                    * self.settings.config.accessibility.ui_scale;
                let scroll_offset = self.motion.sync_wallpaper_scroll(target_scroll);
                let config = &self.settings.config;
                let style = &self.style;
                let extra_input = extras::Interaction {
                    hovered: self.panel_hover.as_deref(),
                    ..extras::Interaction::default()
                };
                let tiles: Vec<_> = self
                    .wallpaper_panel
                    .items
                    .iter()
                    .map(|item| extras::WallpaperTile {
                        path: &item.path,
                        name: &item.name,
                        active: item.active,
                        favorite: self.wallpaper_favorites.contains(&item.path),
                        ..extras::WallpaperTile::default()
                    })
                    .collect();
                let filtered = self.wallpaper_panel.filtered_indices();
                let selected_tile = self
                    .wallpaper_keyboard_selected
                    .then(|| filtered.get(self.wallpaper_panel.selected).copied())
                    .flatten();
                let sort_glyph = match self.wallpaper_sort_mode {
                    1 => "sort-z-a",
                    2 => "sort-ascending-2",
                    3 => "sort-descending-2",
                    _ => "sort-a-z",
                };
                let theme_mode_idx = match config.theme.mode {
                    kaze_config::config_types::ThemeMode::Light => 1,
                    kaze_config::config_types::ThemeMode::Auto => 2,
                    kaze_config::config_types::ThemeMode::Dark => 0,
                };
                let palette_src_idx = match config.theme.source {
                    kaze_config::config_types::PaletteSource::Wallpaper => 1,
                    kaze_config::config_types::PaletteSource::Custom => 2,
                    kaze_config::config_types::PaletteSource::Builtin
                    | kaze_config::config_types::PaletteSource::Community => 0,
                };
                let current_fav = self
                    .wallpaper_path
                    .as_ref()
                    .is_some_and(|p| self.wallpaper_favorites.contains(p));
                parity_bridge::render_wallpaper_panel_parity(
                    config,
                    style,
                    bar,
                    &extras::WallpaperState {
                        tiles: &tiles,
                        filter: &self.wallpaper_panel.query,
                        flatten: self.wallpaper_flatten,
                        palette_name: &config.theme.builtin_palette,
                        source: palette_src_idx,
                        crop: &self.wallpaper_panel.fill_mode,
                        mode: theme_mode_idx,
                        sort_glyph,
                        selected: selected_tile,
                        current_favorite: current_fav,
                        scroll_offset,
                        interaction: extra_input,
                        ..extras::WallpaperState::default()
                    },
                )
            }
            PanelId::Custom(name) if name == "session" => {
                let config = &self.settings.config;
                let style = &self.style;
                let hovered = self.panel_hover.as_deref();
                let session = SessionParity::from_config(config);
                let selected = if self.session_keyboard_selected {
                    session.entries.iter().position(|entry| {
                        session_action(&entry.action) == Some(self.session_menu.selected())
                    })
                } else {
                    None
                };
                let confirming =
                    self.session_menu
                        .pending_confirm
                        .and_then(|action| {
                            self.session_pending_entry
                                .filter(|&index| {
                                    session.entries.get(index).is_some_and(|entry| {
                                        session_action(&entry.action) == Some(action)
                                    })
                                })
                                .or_else(|| {
                                    session.entries.iter().position(|entry| {
                                        session_action(&entry.action) == Some(action)
                                    })
                                })
                        })
                        .map(|entry| Countdown {
                            entry,
                            remaining_seconds: 1.0,
                            duration_seconds: 1.0,
                        });
                parity_bridge::render_session_panel_parity(
                    config,
                    style,
                    bar,
                    &SessionPanelState {
                        hovered: hovered.and_then(|hit| hit_index(hit, "action:")),
                        selected,
                        confirming,
                    },
                )
            }
            PanelId::Custom(name) if name == "settings" => {
                let content_scroll = self.motion.sync_settings_scroll(self.settings_scroll);
                let active_tab = self.settings.active_tab();
                let page = self.settings_page.filter(|(tab, _)| *tab == active_tab);
                parity_bridge::render_settings_panel_parity_sized(
                    &self.settings.config,
                    &self.style,
                    monitor_w,
                    monitor_h,
                    self.settings_window_size,
                    &SettingsParity {
                        tab: page.map_or_else(|| settings_page(active_tab), |(_, index)| index),
                        active_subtab: if page.is_some() {
                            self.settings_subtab
                        } else {
                            0
                        },
                        layout_preset: self.layout_preset,
                        query: self.settings.query(),
                        advanced: self.settings_advanced,
                        overridden_only: self.settings_overridden_only,
                        search_focused: self.settings_focus.as_deref() == Some("search"),
                        focused_hit: self.settings_focus.as_deref(),
                        hovered_hit: self.panel_hover.as_deref(),
                        content_scroll,
                        sidebar_scroll: self.settings_sidebar_scroll,
                        ..SettingsParity::default()
                    },
                )
            }
            PanelId::Custom(name) if name == "polkit" => parity_bridge::render_polkit_panel_parity(
                &self.style,
                &PolkitParity {
                    message: &self.polkit.action_message,
                    supplementary: if self.polkit.error_message.is_empty() {
                        self.polkit.selected_identity()
                    } else {
                        Some(&self.polkit.error_message)
                    },
                    error: !self.polkit.error_message.is_empty(),
                    password_chars: self.polkit.password_mask().chars().count(),
                    ..PolkitParity::default()
                },
            ),
            PanelId::Custom(name) if name == "setup-wizard" => {
                let theme_str = match self.settings.config.theme.mode {
                    kaze_config::config_types::ThemeMode::Light => "light",
                    kaze_config::config_types::ThemeMode::Auto => "auto",
                    kaze_config::config_types::ThemeMode::Dark => "dark",
                };
                parity_bridge::render_dialog_panel_parity(
                    &self.style,
                    &DialogParity::SetupWizard {
                        wallpaper: self.wallpaper_path.as_deref().unwrap_or(""),
                        telemetry: self.wizard_telemetry,
                        theme: theme_str,
                        use_wallpaper_colors: self.wizard_wallpaper_colors,
                    },
                )
            }
            PanelId::Custom(name) if name == "color-picker" => {
                let (hue, saturation, value, alpha) = self.color_picker_hsv;
                let color = hsv_to_colorf(hue, saturation, value, alpha);
                parity_bridge::render_dialog_panel_parity(
                    &self.style,
                    &DialogParity::ColorPicker {
                        color,
                        hue,
                        saturation,
                        value,
                    },
                )
            }
            PanelId::Custom(name) if name == "plugin-layer" => {
                let width = 420u32;
                let height = 320u32;
                let bounds = Rect {
                    x: 16.0,
                    y: 16.0,
                    width: width as f32 - 32.0,
                    height: height as f32 - 32.0,
                };
                let tree = self
                    .plugin_layer_tree
                    .clone()
                    .unwrap_or_else(|| UiTreeNode {
                        kind: "label".to_owned(),
                        key: "empty".to_owned(),
                        props: std::collections::BTreeMap::new(),
                        children: Vec::new(),
                    });
                let mut layer = PluginLayer::from_tree(&tree, bounds);
                let draw = layer.paint(&self.style);
                let mut scene = Scene::new(width, height);
                let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                scene.push(kaze_render::RenderCommand::RoundedRect {
                    rect: kaze_render::Rect::new(0.0, 0.0, width as f32, height as f32),
                    radius: kaze_render::core::CornerRadius::uniform(12.0),
                    color: Color::rgba(
                        to_u8(self.style.surface.r),
                        to_u8(self.style.surface.g),
                        to_u8(self.style.surface.b),
                        245,
                    ),
                });
                let fg = ui_draw_list_to_scene(&draw, width, height);
                for cmd in fg.commands {
                    scene.push(cmd);
                }
                RenderedPanel {
                    width,
                    height,
                    anchor: Anchor::empty(),
                    margins: (0, 0, 0, 0),
                    scene,
                    hits: Vec::new(),
                }
            }
            PanelId::Custom(name) if name == "confirm" => {
                let width = 460u32;
                let height = 240u32;
                let draw = self
                    .confirm_dialog
                    .as_ref()
                    .map(|(dialog, _)| dialog.paint_styled(&self.style, width, height))
                    .unwrap_or_default();
                RenderedPanel {
                    width,
                    height,
                    anchor: Anchor::empty(),
                    margins: (0, 0, 0, 0),
                    scene: ui_draw_list_to_scene(&draw, width, height),
                    hits: Vec::new(),
                }
            }
            _ => return None,
        };
        Some(panel)
    }

    fn render_fallback_panel(&self, active: &PanelId, monitor_w: u32) -> RenderedPanel {
        let (width, height, top) = if *active == PanelId::Overview {
            (760, 480, 80)
        } else {
            (480, 420, 60)
        };
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
        };
        let draw = if *active == PanelId::Overview {
            self.overview
                .render_workspaces(&self.style, bounds, &self.build_overview_workspaces(), "")
                .1
        } else {
            self.launcher.render(&self.style, bounds).1
        };
        let anchor_x = self.panel_manager.context().anchor_x;
        let (anchor, margins) = if anchor_x.is_some() {
            (
                Anchor::TOP | Anchor::LEFT,
                PanelManager::compute_anchored_margins(
                    anchor_x,
                    width,
                    monitor_w,
                    self.bar_height as i32 + self.bar_margin_edge + 6,
                ),
            )
        } else {
            (Anchor::TOP, (top, 0, 0, 0))
        };
        RenderedPanel {
            width,
            height,
            anchor,
            margins,
            scene: ui_draw_list_to_scene(&draw, width, height),
            hits: draw.hit_regions,
        }
    }

    fn osd_parity_state(&self, level: f32) -> extras::OsdState<'_> {
        let kind = match self.osd.kind {
            OsdKind::Volume | OsdKind::Microphone | OsdKind::MicVolume => extras::OsdKind::Audio {
                level,
                muted: self.osd.muted,
                input: !matches!(self.osd.kind, OsdKind::Volume),
                device: None,
            },
            OsdKind::Brightness => extras::OsdKind::Brightness(level),
            OsdKind::KeyboardBacklight => extras::OsdKind::KeyboardBacklight(level),
            OsdKind::CapsLock | OsdKind::LockKeys => extras::OsdKind::LockKeys {
                key: extras::LockKey::Caps,
                enabled: level > 0.0,
            },
            OsdKind::KeyboardLayout => extras::OsdKind::KeyboardLayout("Keyboard layout"),
            OsdKind::Media => extras::OsdKind::Media {
                label: &self.media_title,
                level: None,
            },
            OsdKind::Privacy => extras::OsdKind::Privacy {
                device: extras::PrivacyDevice::Microphone,
                active: level > 0.0,
            },
            OsdKind::PowerProfile => extras::OsdKind::Media {
                label: &self.power_profile,
                level: None,
            },
        };
        extras::OsdState {
            kind,
            ..extras::OsdState::default()
        }
    }

    fn render_toasts(&mut self, surfaces: &mut Vec<(SurfaceSpec, Scene)>) {
        use kaze_notification::notification::Urgency;

        let now = Instant::now();
        let mut top = self.bar_height as i32 + self.bar_margin_edge + 10;
        let mut live_ids = HashSet::new();
        let active_items: Vec<_> = self
            .notifications
            .items
            .iter()
            .filter(|item| item.expiry_time.is_none_or(|deadline| deadline > now))
            .take(3)
            .cloned()
            .collect();
        for (index, item) in active_items.iter().enumerate() {
            live_ids.insert(item.id);
            let actions: Vec<_> = item
                .data
                .actions
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[key, label]| extras::ToastAction { key, label })
                .collect();
            let timeout_fraction =
                item.expiry_time
                    .zip(item.received_time)
                    .and_then(|(deadline, received)| {
                        let total = deadline.saturating_duration_since(received).as_secs_f32();
                        (total > 0.0)
                            .then(|| deadline.saturating_duration_since(now).as_secs_f32() / total)
                    });
            let (width, height, mut scene) = parity_bridge::render_toast_scene_parity(
                &self.settings.config,
                &self.style,
                &extras::ToastState {
                    app: &item.data.app_name,
                    summary: &item.data.summary,
                    body: &item.data.body,
                    actions: &actions,
                    urgency: match item.data.urgency {
                        Urgency::Low => extras::ToastUrgency::Low,
                        Urgency::Normal => extras::ToastUrgency::Normal,
                        Urgency::Critical => extras::ToastUrgency::Critical,
                    },
                    timeout_fraction,
                    ..extras::ToastState::default()
                },
            );
            let id = if index == 0 {
                "kaze-toast".to_owned()
            } else {
                format!("kaze-toast-{index}")
            };
            if let Some(rect) = scene
                .paint_scene
                .iter()
                .flat_map(|paint| &paint.ops)
                .find_map(|op| match op {
                    kaze_render::PaintOp::Glyph { rect, payload, .. }
                        if payload.name == "close" =>
                    {
                        Some(rect)
                    }
                    _ => None,
                })
            {
                let pad = 4.0 * self.settings.config.accessibility.ui_scale;
                self.toast_dismiss.insert(
                    id.clone(),
                    (
                        item.id,
                        Rect {
                            x: rect.x - pad,
                            y: rect.y - pad,
                            width: rect.width + 2.0 * pad,
                            height: rect.height + 2.0 * pad,
                        },
                    ),
                );
            }
            let mut spec = SurfaceSpec {
                id,
                namespace: "kaze-toast".to_owned(),
                role: LayerRole::Overlay,
                anchor: Anchor::TOP | Anchor::RIGHT,
                width,
                height,
                exclusive_zone: -1,
                margins: (top, 12, 0, 0),
                keyboard_mode: KeyboardMode::None,
            };
            self.motion
                .animate_toast(item.id, top, &mut spec, &mut scene);
            surfaces.push((spec, scene));
            top += height as i32 + 4;
        }
        self.motion.collect_exiting_toasts(&live_ids, surfaces);
    }

    pub fn render_surface_specs(&mut self, width: u32, height: u32) -> Vec<(SurfaceSpec, Scene)> {
        self.render_surfaces(width, height, true)
    }

    fn render_surfaces(
        &mut self,
        width: u32,
        height: u32,
        include_wallpaper: bool,
    ) -> Vec<(SurfaceSpec, Scene)> {
        let monitor_w = width.max(640);
        let monitor_h = height.max(480);
        let mut surfaces = Vec::new();
        let active = (!self.locked)
            .then(|| self.panel_manager.active().cloned())
            .flatten();
        if self.rendered_panel != active {
            self.panel_hover = None;
            self.panel_slider = None;
            self.session_keyboard_selected = false;
            self.wallpaper_keyboard_selected = false;
        }
        self.rendered_panel = None;
        self.last_panel_hits.clear();
        self.toast_dismiss.clear();
        self.motion.notify_locked(self.locked);
        if self.motion.is_wallpaper_animating() {
            if let Some(wallpaper) = self.motion.wallpaper_transition_scene(monitor_w, monitor_h) {
                surfaces.push((
                    SurfaceSpec {
                        id: "kaze-wallpaper".to_owned(),
                        namespace: "kaze-wallpaper".to_owned(),
                        role: LayerRole::Background,
                        anchor: Anchor::TOP | Anchor::LEFT,
                        width: monitor_w,
                        height: monitor_h,
                        exclusive_zone: -1,
                        margins: (0, 0, 0, 0),
                        keyboard_mode: KeyboardMode::None,
                    },
                    wallpaper,
                ));
            }
        } else if include_wallpaper {
            let bg = self.style.surface;
            let bg_color = Color::rgba(
                (bg.r.clamp(0.0, 1.0) * 255.0).round() as u8,
                (bg.g.clamp(0.0, 1.0) * 255.0).round() as u8,
                (bg.b.clamp(0.0, 1.0) * 255.0).round() as u8,
                0xff,
            );
            let fill_mode = match self.wallpaper_panel.fill_mode.as_str() {
                "fit" => WallpaperFillMode::Fit,
                "stretch" => WallpaperFillMode::Stretch,
                "center" => WallpaperFillMode::Center,
                "tile" => WallpaperFillMode::Tile,
                _ => WallpaperFillMode::Fill,
            };
            let wallpaper = wallpaper_scene(
                monitor_w,
                monitor_h,
                self.wallpaper_path.as_deref(),
                fill_mode,
                bg_color,
            );
            self.motion.begin_wallpaper_transition(
                self.wallpaper_path.as_deref(),
                self.last_wallpaper_scene.as_ref(),
                &wallpaper,
            );
            self.last_wallpaper_scene = Some(wallpaper.clone());
            let final_wallpaper = self
                .motion
                .wallpaper_transition_scene(monitor_w, monitor_h)
                .unwrap_or(wallpaper);
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-wallpaper".to_owned(),
                    namespace: "kaze-wallpaper".to_owned(),
                    role: LayerRole::Background,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: monitor_w,
                    height: monitor_h,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode: KeyboardMode::None,
                },
                final_wallpaper,
            ));
        }

        if self.bar_visible && !self.locked {
            let bar_position = self
                .settings
                .config
                .bars
                .first()
                .map(|bar| bar.position.as_str())
                .unwrap_or("top");
            let (anchor, bar_w, bar_h, margins, exclusive_zone) = match bar_position {
                "bottom" => (
                    Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                    self.bar_surface_width(monitor_w),
                    self.bar_height,
                    (
                        0,
                        self.bar_margin_ends,
                        self.bar_margin_edge,
                        self.bar_margin_ends,
                    ),
                    self.bar_height as i32 + self.bar_margin_edge,
                ),
                "left" => (
                    Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM,
                    self.bar_height,
                    monitor_h
                        .saturating_sub((self.bar_margin_ends.max(0) as u32).saturating_mul(2))
                        .max(320),
                    (
                        self.bar_margin_ends,
                        0,
                        self.bar_margin_ends,
                        self.bar_margin_edge,
                    ),
                    self.bar_height as i32 + self.bar_margin_edge,
                ),
                "right" => (
                    Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM,
                    self.bar_height,
                    monitor_h
                        .saturating_sub((self.bar_margin_ends.max(0) as u32).saturating_mul(2))
                        .max(320),
                    (
                        self.bar_margin_ends,
                        self.bar_margin_edge,
                        self.bar_margin_ends,
                        0,
                    ),
                    self.bar_height as i32 + self.bar_margin_edge,
                ),
                _ => (
                    Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
                    self.bar_surface_width(monitor_w),
                    self.bar_height,
                    (
                        self.bar_margin_edge,
                        self.bar_margin_ends,
                        0,
                        self.bar_margin_ends,
                    ),
                    self.bar_height as i32 + self.bar_margin_edge,
                ),
            };
            let (mut bar, snapshot) = self.build_bar(bar_w, bar_h, false);
            let scene = bar.scene(&snapshot, &self.style);
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-bar".to_owned(),
                    namespace: "kaze-bar".to_owned(),
                    role: LayerRole::Top,
                    anchor,
                    width: bar_w,
                    height: bar_h,
                    exclusive_zone,
                    margins,
                    keyboard_mode: KeyboardMode::None,
                },
                scene,
            ));
        }

        if !self.locked
            && (self.settings.config.desktop_widgets.enabled || self.desktop_widgets.is_editing())
            && !self.desktop_widgets.cards().is_empty()
        {
            let snapshot = DesktopSnapshot {
                clock: self.clock_text.clone(),
                date: format_local_time("%a, %b %d"),
                cpu_percent: self.cpu_percent,
                ram_percent: self.ram_percent,
                media_title: self.media_title.clone(),
                media_artist: self.media_artist.clone(),
                weather_temp: String::new(),
                weather_desc: String::new(),
            };
            let draw =
                self.desktop_widgets
                    .paint_styled(&snapshot, &self.style, monitor_w, monitor_h);
            let scene = ui_draw_list_to_scene(&draw, monitor_w, monitor_h);
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-desktop-widgets".to_owned(),
                    namespace: "kaze-desktop-widgets".to_owned(),
                    role: LayerRole::Bottom,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: monitor_w,
                    height: monitor_h,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode: if self.desktop_widgets.is_editing() {
                        KeyboardMode::OnDemand
                    } else {
                        KeyboardMode::None
                    },
                },
                scene,
            ));
        }

        if !self.locked
            && self.settings.config.shell.screen_corners.enabled
            && self.settings.config.shell.screen_corners.size > 0
        {
            let size = self.settings.config.shell.screen_corners.size.clamp(4, 128) as u32;
            for (id, edge, anchor) in [
                (
                    "kaze-screen-corner-tl",
                    HotCornerEdge::TopLeft,
                    Anchor::TOP | Anchor::LEFT,
                ),
                (
                    "kaze-screen-corner-tr",
                    HotCornerEdge::TopRight,
                    Anchor::TOP | Anchor::RIGHT,
                ),
                (
                    "kaze-screen-corner-bl",
                    HotCornerEdge::BottomLeft,
                    Anchor::BOTTOM | Anchor::LEFT,
                ),
                (
                    "kaze-screen-corner-br",
                    HotCornerEdge::BottomRight,
                    Anchor::BOTTOM | Anchor::RIGHT,
                ),
            ] {
                surfaces.push((
                    SurfaceSpec {
                        id: id.to_owned(),
                        namespace: "kaze-screen-corners".to_owned(),
                        role: LayerRole::OverlayPassthrough,
                        anchor,
                        width: size,
                        height: size,
                        exclusive_zone: -1,
                        margins: (0, 0, 0, 0),
                        keyboard_mode: KeyboardMode::None,
                    },
                    concave_corner_scene(edge, size, Color::rgba(0, 0, 0, 255)),
                ));
            }
        }

        if !self.locked && self.settings.config.hot_corners.enabled {
            for (id, edge, anchor) in [
                (
                    "kaze-hot-corner-tl",
                    HotCornerEdge::TopLeft,
                    Anchor::TOP | Anchor::LEFT,
                ),
                (
                    "kaze-hot-corner-tr",
                    HotCornerEdge::TopRight,
                    Anchor::TOP | Anchor::RIGHT,
                ),
                (
                    "kaze-hot-corner-bl",
                    HotCornerEdge::BottomLeft,
                    Anchor::BOTTOM | Anchor::LEFT,
                ),
                (
                    "kaze-hot-corner-br",
                    HotCornerEdge::BottomRight,
                    Anchor::BOTTOM | Anchor::RIGHT,
                ),
            ] {
                let action = self.hot_corner_config(edge).action.trim();
                if !action.is_empty() && !action.eq_ignore_ascii_case("none") {
                    surfaces.push((
                        SurfaceSpec {
                            id: id.to_owned(),
                            namespace: "kaze-hot-corner".to_owned(),
                            role: LayerRole::Overlay,
                            anchor,
                            width: 2,
                            height: 2,
                            exclusive_zone: -1,
                            margins: (0, 0, 0, 0),
                            keyboard_mode: KeyboardMode::None,
                        },
                        Scene::new(2, 2),
                    ));
                }
            }
        }

        if self.dock_visible && !self.locked {
            let mut dock = self.build_dock();
            let scene = dock.scene(&self.style);
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-dock".to_owned(),
                    namespace: "kaze-dock".to_owned(),
                    role: LayerRole::Top,
                    anchor: Anchor::BOTTOM,
                    width: dock.size.0,
                    height: 56,
                    exclusive_zone: 0,
                    margins: (0, 0, 10, 0),
                    keyboard_mode: KeyboardMode::None,
                },
                scene,
            ));
        }

        self.motion.notify_panel_change(
            active.as_ref(),
            self.last_panel_spec.clone(),
            self.last_panel_scene.as_ref(),
        );
        if self.locked {
            self.last_panel_spec = None;
            self.last_panel_scene = None;
            let scene = self.render_lock_scene_for(monitor_w, monitor_h);
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-lockscreen".to_owned(),
                    namespace: "kaze-lockscreen".to_owned(),
                    role: LayerRole::Overlay,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: monitor_w,
                    height: monitor_h,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode: KeyboardMode::Exclusive,
                },
                scene,
            ));
        } else if let Some(active) = active {
            let panel = if let Some(panel) = self.render_parity_panel(&active, monitor_w, monitor_h)
            {
                self.rendered_panel = Some(active.clone());
                panel
            } else {
                self.render_fallback_panel(&active, monitor_w)
            };
            self.last_panel_hits = panel.hits;
            let is_settings_toplevel =
                matches!(&active, PanelId::Custom(name) if name == "settings");
            let mut panel_spec = SurfaceSpec {
                id: "kaze-panel".to_owned(),
                namespace: if is_settings_toplevel {
                    "kaze-settings".to_owned()
                } else {
                    "kaze-panel".to_owned()
                },
                role: if is_settings_toplevel {
                    LayerRole::Toplevel
                } else {
                    LayerRole::Overlay
                },
                anchor: panel.anchor,
                width: panel.width,
                height: panel.height,
                exclusive_zone: -1,
                margins: panel.margins,
                keyboard_mode: KeyboardMode::Exclusive,
            };
            let mut panel_scene = panel.scene;
            if !is_settings_toplevel {
                self.last_panel_spec = Some(panel_spec.clone());
                self.last_panel_scene = Some(panel_scene.clone());
                self.motion
                    .apply_panel_transition(&active, &mut panel_spec, &mut panel_scene);
                surfaces.push((
                    SurfaceSpec {
                        id: "kaze-panel-shield".to_owned(),
                        namespace: "kaze-panel-shield".to_owned(),
                        role: LayerRole::Overlay,
                        anchor: Anchor::TOP | Anchor::LEFT,
                        width: monitor_w,
                        height: monitor_h,
                        exclusive_zone: -1,
                        margins: (0, 0, 0, 0),
                        keyboard_mode: KeyboardMode::None,
                    },
                    Scene::new(monitor_w, monitor_h),
                ));
            } else {
                self.last_panel_spec = None;
                self.last_panel_scene = None;
            }
            surfaces.push((panel_spec, panel_scene));
        } else if let Some((closing_spec, closing_scene)) = self.motion.closing_panel_surface() {
            surfaces.push((closing_spec, closing_scene));
        } else {
            self.last_panel_spec = None;
            self.last_panel_scene = None;
        }

        if !self.locked {
            if let Some(active_menu) = &self.active_tray_menu {
                let mut menu = TrayMenu::new(&active_menu.view, 220, &self.style);
                let scene = menu.scene_for_preset(&self.style, self.layout_preset, None);
                let left = active_menu
                    .anchor_x
                    .clamp(8, (monitor_w as i32 - menu.size.0 as i32 - 8).max(8));
                let top = (self.bar_margin_edge + self.bar_height as i32 + 6)
                    .max(active_menu.anchor_y)
                    .clamp(8, (monitor_h as i32 - menu.size.1 as i32 - 8).max(8));
                surfaces.push((
                    SurfaceSpec {
                        id: "kaze-tray-shield".to_owned(),
                        namespace: "kaze-panel-shield".to_owned(),
                        role: LayerRole::Overlay,
                        anchor: Anchor::TOP | Anchor::LEFT,
                        width: monitor_w,
                        height: monitor_h,
                        exclusive_zone: -1,
                        margins: (0, 0, 0, 0),
                        keyboard_mode: KeyboardMode::None,
                    },
                    Scene::new(monitor_w, monitor_h),
                ));
                surfaces.push((
                    SurfaceSpec {
                        id: "kaze-tray-menu".to_owned(),
                        namespace: "kaze-panel".to_owned(),
                        role: LayerRole::Overlay,
                        anchor: Anchor::TOP | Anchor::LEFT,
                        width: menu.size.0,
                        height: menu.size.1,
                        exclusive_zone: -1,
                        margins: (top, 0, 0, left),
                        keyboard_mode: KeyboardMode::Exclusive,
                    },
                    scene,
                ));
            }
        }

        let osd_active = !self.locked && self.osd.is_active_at(Instant::now());
        let (osd_visible, smooth_level) = self.motion.sync_osd(osd_active, self.osd.value);
        let absorb_osd_in_island = self.layout_preset == kaze_ui::LayoutPreset::Island
            && matches!(
                self.osd.kind,
                OsdKind::Volume | OsdKind::MicVolume | OsdKind::Brightness | OsdKind::Microphone
            );
        if !self.locked && self.island_expanded {
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-island-shield".to_owned(),
                    namespace: "kaze-panel-shield".to_owned(),
                    role: LayerRole::Overlay,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width: monitor_w,
                    height: monitor_h,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode: KeyboardMode::None,
                },
                Scene::new(monitor_w, monitor_h),
            ));
            let island_scene = self.render_expanded_island_scene();
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-island".to_owned(),
                    namespace: "kaze-island".to_owned(),
                    role: LayerRole::Overlay,
                    anchor: Anchor::TOP,
                    width: island_scene.width,
                    height: island_scene.height,
                    exclusive_zone: -1,
                    margins: (self.bar_margin_edge.max(8), 0, 0, 0),
                    keyboard_mode: KeyboardMode::OnDemand,
                },
                island_scene,
            ));
        } else if osd_active && absorb_osd_in_island {
            let island_osd = self.render_compact_island_osd_scene(smooth_level);
            surfaces.push((
                SurfaceSpec {
                    id: "kaze-island".to_owned(),
                    namespace: "kaze-island".to_owned(),
                    role: LayerRole::Overlay,
                    anchor: Anchor::TOP,
                    width: island_osd.width,
                    height: island_osd.height,
                    exclusive_zone: -1,
                    margins: (self.bar_margin_edge.max(8), 0, 0, 0),
                    keyboard_mode: KeyboardMode::None,
                },
                island_osd,
            ));
        } else if osd_active {
            let (width, height, mut osd_scene) = parity_bridge::render_osd_scene_parity(
                &self.settings.config,
                &self.style,
                &self.osd_parity_state(smooth_level),
            );
            let mut osd_spec = SurfaceSpec {
                id: "kaze-osd".to_owned(),
                namespace: "kaze-osd".to_owned(),
                role: LayerRole::Overlay,
                anchor: Anchor::TOP | Anchor::RIGHT,
                width,
                height,
                exclusive_zone: 0,
                margins: (12, 12, 0, 0),
                keyboard_mode: KeyboardMode::None,
            };
            self.motion
                .apply_osd_transition(true, &mut osd_spec, &mut osd_scene);
            surfaces.push((osd_spec, osd_scene));
        } else if osd_visible && !absorb_osd_in_island {
            if let Some((osd_spec, osd_scene)) = self.motion.exiting_osd_surface() {
                surfaces.push((osd_spec, osd_scene));
            }
        }

        let notif_center_open = self.panel_manager.active() == Some(&PanelId::Notifications)
            || (self.panel_manager.active() == Some(&PanelId::ControlCenter)
                && self.control_center.active_tab == ControlCenterTab::Notifications);
        if !self.locked && !self.notifications.dnd && !notif_center_open {
            self.render_toasts(&mut surfaces);
        }

        self.dirty = false;
        surfaces
    }

    fn render_compact_island_osd_scene(&self, level: f32) -> Scene {
        use kaze_render::core::styles::{FillStyle, Mat3, Radii, RectStyle};
        use kaze_render::scene::graph::{
            GlyphPayload, TextAlign, TextBaselineMode, TextPayload, TextWrap,
        };
        use kaze_render::{PaintOp, PaintScene};
        let palette = kaze_ui::Palette::from_theme_style(&self.style);
        let width = 264u32;
        let height = 44u32;
        let surface = ColorF::rgba(
            palette.surface.r,
            palette.surface.g,
            palette.surface.b,
            0.94,
        );
        let accent = ColorF::rgba(palette.primary.r, palette.primary.g, palette.primary.b, 1.0);
        let ink = ColorF::rgba(
            palette.on_surface.r,
            palette.on_surface.g,
            palette.on_surface.b,
            1.0,
        );
        let track = kaze_ui::kds_inset_color(&palette);
        let border = kaze_ui::kds_hairline_decorative(&palette);
        let specular = kaze_ui::kds_specular_top(&palette);
        let glyph = match self.osd.kind {
            OsdKind::Brightness => "brightness",
            OsdKind::MicVolume | OsdKind::Microphone => {
                if self.osd.muted {
                    "microphone-off"
                } else {
                    "microphone"
                }
            }
            _ => {
                if self.osd.muted || level <= 0.0 {
                    "volume-off"
                } else if level < 0.5 {
                    "volume-2"
                } else {
                    "volume"
                }
            }
        };
        let pct = format!("{}%", (level.clamp(0.0, 1.5) * 100.0).round() as u32);
        let mut ops = vec![PaintOp::Rect {
            rect: kaze_render::Rect::new(0.0, 0.0, width as f32, height as f32),
            style: RectStyle {
                fill: FillStyle::Solid(surface),
                radii: Radii::uniform(22.0),
                border_color: border,
                border_width: 1.0,
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        }];
        if specular.a > 0.0 {
            ops.push(PaintOp::Rect {
                rect: kaze_render::Rect::new(22.0, 1.0, width as f32 - 44.0, 1.0),
                style: RectStyle {
                    fill: FillStyle::Solid(specular),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
        }
        ops.push(PaintOp::Glyph {
            rect: kaze_render::Rect::new(14.0, 12.0, 20.0, 20.0),
            payload: GlyphPayload {
                name: glyph.to_owned(),
                size: 18.0,
                color: accent,
            },
            transform: Mat3::identity(),
        });
        let bar_x = 44.0;
        let bar_w = 158.0;
        let bar_y = 20.0;
        ops.push(PaintOp::Rect {
            rect: kaze_render::Rect::new(bar_x, bar_y, bar_w, 4.0),
            style: RectStyle {
                fill: FillStyle::Solid(track),
                radii: Radii::uniform(2.0),
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        });
        ops.push(PaintOp::Rect {
            rect: kaze_render::Rect::new(bar_x, bar_y, bar_w * level.clamp(0.0, 1.0), 4.0),
            style: RectStyle {
                fill: FillStyle::Solid(accent),
                radii: Radii::uniform(2.0),
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        });
        ops.push(PaintOp::Text {
            rect: kaze_render::Rect::new(208.0, 0.0, 44.0, height as f32),
            payload: TextPayload {
                text: pct,
                font_family: kaze_ui::TABULAR_FONT_FAMILY.to_owned(),
                font_size: 12.0,
                font_weight: 500,
                italic: false,
                color: ink,
                align: TextAlign::End,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: false,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: false,
            },
            transform: Mat3::identity(),
        });
        Scene::from_paint_scene(PaintScene {
            width,
            height,
            scale: 1.0,
            ops,
        })
    }

    fn render_expanded_island_scene(&self) -> Scene {
        use kaze_render::core::styles::{FillStyle, Mat3, Radii, RectStyle};
        use kaze_render::scene::graph::{
            GlyphPayload, TextAlign, TextBaselineMode, TextPayload, TextWrap,
        };
        use kaze_render::{PaintOp, PaintScene};
        let palette = kaze_ui::Palette::from_theme_style(&self.style);
        let width = 448u32;
        let height = 156u32;
        let geom = self.layout_preset.geometry();
        let radius = geom.panel_radius;
        let surface = ColorF::rgba(
            palette.surface.r,
            palette.surface.g,
            palette.surface.b,
            0.95,
        );
        let card = ColorF::rgba(
            palette.surface_container.r,
            palette.surface_container.g,
            palette.surface_container.b,
            1.0,
        );
        let accent = ColorF::rgba(palette.primary.r, palette.primary.g, palette.primary.b, 1.0);
        let ink = ColorF::rgba(
            palette.on_surface.r,
            palette.on_surface.g,
            palette.on_surface.b,
            1.0,
        );
        let muted = ColorF::rgba(
            palette.on_surface_variant.r,
            palette.on_surface_variant.g,
            palette.on_surface_variant.b,
            1.0,
        );
        let border = kaze_ui::kds_hairline_decorative(&palette);
        let specular = kaze_ui::kds_specular_top(&palette);
        let mut ops = vec![PaintOp::Rect {
            rect: kaze_render::Rect::new(0.0, 0.0, width as f32, height as f32),
            style: RectStyle {
                fill: FillStyle::Solid(surface),
                radii: Radii::uniform(radius),
                border_color: border,
                border_width: 1.0,
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        }];
        if specular.a > 0.0 {
            let inset_x = radius.max(2.0);
            ops.push(PaintOp::Rect {
                rect: kaze_render::Rect::new(inset_x, 1.0, width as f32 - 2.0 * inset_x, 1.0),
                style: RectStyle {
                    fill: FillStyle::Solid(specular),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
        }
        ops.push(PaintOp::Text {
            rect: kaze_render::Rect::new(16.0, 12.0, 120.0, 22.0),
            payload: TextPayload {
                text: self.clock_text.clone(),
                font_family: kaze_ui::TABULAR_FONT_FAMILY.to_owned(),
                font_size: 13.0,
                font_weight: 600,
                italic: false,
                color: ink,
                align: TextAlign::Start,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: false,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: false,
            },
            transform: Mat3::identity(),
        });
        let badge = if let Some((kind, detail)) = &self.island_activity {
            if detail.is_empty() {
                kind.to_ascii_uppercase()
            } else {
                format!("{}: {}", kind.to_ascii_uppercase(), detail)
            }
        } else {
            self.date_text.clone()
        };
        ops.push(PaintOp::Text {
            rect: kaze_render::Rect::new(136.0, 12.0, 260.0, 22.0),
            payload: TextPayload {
                text: badge,
                font_family: kaze_ui::DEFAULT_UI_FONT_FAMILY.to_owned(),
                font_size: 12.0,
                font_weight: 500,
                italic: false,
                color: if self.island_activity.is_some() {
                    accent
                } else {
                    muted
                },
                align: TextAlign::Center,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: true,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: false,
            },
            transform: Mat3::identity(),
        });
        ops.push(PaintOp::Glyph {
            rect: kaze_render::Rect::new(412.0, 13.0, 20.0, 20.0),
            payload: GlyphPayload {
                name: "x".to_owned(),
                size: 14.0,
                color: muted,
            },
            transform: Mat3::identity(),
        });
        ops.push(PaintOp::Rect {
            rect: kaze_render::Rect::new(16.0, 44.0, 40.0, 40.0),
            style: RectStyle {
                fill: FillStyle::Solid(card),
                radii: Radii::uniform(geom.card_radius),
                border_color: border,
                border_width: 1.0,
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        });
        ops.push(PaintOp::Glyph {
            rect: kaze_render::Rect::new(26.0, 54.0, 20.0, 20.0),
            payload: GlyphPayload {
                name: "music".to_owned(),
                size: 18.0,
                color: accent,
            },
            transform: Mat3::identity(),
        });
        let title = if self.media_title.trim().is_empty() {
            "No active media".to_owned()
        } else {
            self.media_title.clone()
        };
        let artist = if self.media_artist.trim().is_empty() {
            format!("Preset: {}", self.layout_preset.as_str())
        } else {
            self.media_artist.clone()
        };
        ops.push(PaintOp::Text {
            rect: kaze_render::Rect::new(68.0, 44.0, 360.0, 22.0),
            payload: TextPayload {
                text: title,
                font_family: kaze_ui::DEFAULT_UI_FONT_FAMILY.to_owned(),
                font_size: 15.0,
                font_weight: 600,
                italic: false,
                color: ink,
                align: TextAlign::Start,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: true,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: false,
            },
            transform: Mat3::identity(),
        });
        ops.push(PaintOp::Text {
            rect: kaze_render::Rect::new(68.0, 66.0, 360.0, 18.0),
            payload: TextPayload {
                text: artist,
                font_family: kaze_ui::DEFAULT_UI_FONT_FAMILY.to_owned(),
                font_size: 12.0,
                font_weight: 500,
                italic: false,
                color: muted,
                align: TextAlign::Start,
                wrap: TextWrap::None,
                max_lines: 1,
                ellipsis: true,
                baseline_mode: TextBaselineMode::CapCentered,
                single_pua_ink_center: false,
            },
            transform: Mat3::identity(),
        });
        let play_icon = if self.media_playing {
            "media-pause"
        } else {
            "media-play"
        };
        for (x, icon_name, is_primary) in [
            (166.0, "media-prev", false),
            (208.0, play_icon, true),
            (250.0, "media-next", false),
        ] {
            ops.push(PaintOp::Rect {
                rect: kaze_render::Rect::new(x, 96.0, 32.0, 32.0),
                style: RectStyle {
                    fill: FillStyle::Solid(if is_primary { accent } else { card }),
                    radii: Radii::uniform(if geom.control_radius > 0.0 { 16.0 } else { 0.0 }),
                    border_color: if is_primary {
                        ColorF::transparent()
                    } else {
                        border
                    },
                    border_width: if is_primary { 0.0 } else { 1.0 },
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
            ops.push(PaintOp::Glyph {
                rect: kaze_render::Rect::new(x + 7.0, 103.0, 18.0, 18.0),
                payload: GlyphPayload {
                    name: icon_name.to_owned(),
                    size: 16.0,
                    color: if is_primary {
                        ColorF::rgba(
                            palette.on_primary.r,
                            palette.on_primary.g,
                            palette.on_primary.b,
                            1.0,
                        )
                    } else {
                        ink
                    },
                },
                transform: Mat3::identity(),
            });
        }
        ops.push(PaintOp::Rect {
            rect: kaze_render::Rect::new(16.0, 140.0, 416.0, 4.0),
            style: RectStyle {
                fill: FillStyle::Solid(kaze_ui::kds_inset_color(&palette)),
                radii: Radii::uniform(2.0),
                ..RectStyle::default()
            },
            transform: Mat3::identity(),
        });
        if self.media_playing {
            ops.push(PaintOp::Rect {
                rect: kaze_render::Rect::new(16.0, 140.0, 180.0, 4.0),
                style: RectStyle {
                    fill: FillStyle::Solid(accent),
                    radii: Radii::uniform(2.0),
                    ..RectStyle::default()
                },
                transform: Mat3::identity(),
            });
        }
        Scene::from_paint_scene(PaintScene {
            width,
            height,
            scale: 1.0,
            ops,
        })
    }
}

pub fn load_desktop_entries(sources: &DesktopSources, language: &str) -> Vec<DesktopEntry> {
    sources.scan(language)
}

fn launcher_panel_for(
    entries: &[DesktopEntry],
    icon_paths: &HashMap<String, String>,
) -> LauncherPanel {
    let mut panel = LauncherPanel::default();
    panel.set_results(
        entries
            .iter()
            .filter(|entry| !entry.no_display)
            .map(|entry| {
                let id = entry.path.to_string_lossy().into_owned();
                let icon_path = icon_paths.get(&id).map(PathBuf::from).unwrap_or_default();
                LauncherResult {
                    id,
                    provider_id: "Applications".into(),
                    title: entry.name.clone(),
                    subtitle: if entry.generic_name.is_empty() {
                        entry.comment.clone()
                    } else {
                        entry.generic_name.clone()
                    },
                    desktop_entry_path: entry.path.clone(),
                    icon_name: entry.icon.clone(),
                    icon_path,
                    category: entry.categories.first().cloned().unwrap_or_default(),
                    ..LauncherResult::default()
                }
            })
            .collect(),
    );
    panel
}

fn hit_index(id: &str, prefix: &str) -> Option<usize> {
    id.strip_prefix(prefix)?.parse().ok()
}

fn scroll_index(offset: usize, delta: f32, max: usize) -> usize {
    offset
        .saturating_add_signed(delta.signum() as isize)
        .min(max)
}

fn session_action(id: &str) -> Option<SessionAction> {
    match id {
        "lock" => Some(SessionAction::Lock),
        "logout" => Some(SessionAction::Logout),
        "suspend" | "lock_and_suspend" => Some(SessionAction::Suspend),
        "hibernate" => Some(SessionAction::Hibernate),
        "reboot" | "reboot_uefi" => Some(SessionAction::Reboot),
        "shutdown" => Some(SessionAction::Shutdown),
        "command" => Some(SessionAction::Command),
        _ => None,
    }
}

fn settings_page(tab: SettingsTab) -> usize {
    match tab {
        SettingsTab::Appearance => 0,
        SettingsTab::Wallpaper => 1,
        SettingsTab::Bar | SettingsTab::Widgets => 2,
        SettingsTab::ControlCenter | SettingsTab::Panels => 3,
        SettingsTab::Dock => 4,
        SettingsTab::Notifications => 6,
        SettingsTab::Launcher => 7,
        SettingsTab::LockScreen | SettingsTab::Idle => 9,
        SettingsTab::Plugins => 10,
        _ => 11,
    }
}

fn resolve_settings_section(raw: &str) -> Option<usize> {
    let key = raw.trim().to_ascii_lowercase();
    if key.is_empty() {
        return None;
    }
    match key.as_str() {
        "appearance" | "theme" | "style" | "presets" => Some(0),
        "wallpaper" | "wallpapers" => Some(1),
        "bars" | "bar" | "widgets" => Some(2),
        "island" | "osd" | "control-center" | "control_center" | "panels" => Some(3),
        "dock" => Some(4),
        "canvas" | "desktop" | "hot-corners" | "corners" => Some(5),
        "notifications" | "notification" => Some(6),
        "launcher" | "clipboard" => Some(7),
        "display" | "displays" | "nightlight" | "screenshot" => Some(8),
        "idle" | "lock" | "lockscreen" | "lock-screen" | "session" | "power" => Some(9),
        "services" | "plugins" | "calendar" | "polkit" | "hooks" => Some(10),
        "system" | "general" | "about" | "security" | "shortcuts" | "keybinds" => Some(11),
        _ => key
            .parse::<usize>()
            .ok()
            .filter(|&index| index < parity_session::SETTINGS_TABS.len()),
    }
}

fn format_uptime_human(secs: i64) -> String {
    let formatted = kaze_core::time::time_format::format_duration(secs);
    if !formatted.starts_with("!!") {
        return formatted;
    }
    let total = secs.max(0) as u64;
    let days = total / 86_400;
    let hours = (total / 3600) % 24;
    let minutes = (total / 60) % 60;
    let mut parts = Vec::new();
    if days > 0 {
        parts.push(if days == 1 {
            "1 day".to_owned()
        } else {
            format!("{days} days")
        });
    }
    if hours > 0 {
        parts.push(if hours == 1 {
            "1 hour".to_owned()
        } else {
            format!("{hours} hours")
        });
    }
    if minutes > 0 {
        parts.push(if minutes == 1 {
            "1 minute".to_owned()
        } else {
            format!("{minutes} minutes")
        });
    }
    if parts.is_empty() {
        "less than a minute".to_owned()
    } else {
        parts.join(", ")
    }
}

fn setting_choices(path: &str) -> &'static [&'static str] {
    match path {
        "kaze.layout_preset" => &["island", "zentui", "swiss", "ghost"],
        "theme.mode" => &["dark", "light", "auto"],
        "theme.shell_mode" => &["follow", "dark", "light", "auto"],
        "theme.source" => &["builtin", "wallpaper", "custom"],
        "theme.builtin" => &[
            "Kanagawa",
            "Catppuccin",
            "Tokyo Night",
            "Nord",
            "Gruvbox",
            "Dracula",
            "Rose Pine",
            "Everforest",
            "Kaze Shell Default",
        ],
        "theme.wallpaper_scheme" => &[
            "tonal-spot",
            "vibrant",
            "expressive",
            "fidelity",
            "content",
            "fruit-salad",
            "rainbow",
            "monochrome",
        ],
        "shell.lang" => &["", "en", "vi"],
        _ => &[],
    }
}

fn settings_slider_range(path: &str) -> Option<(f64, f64, f64)> {
    match path {
        "shell.corner_radius_scale" => Some((0.0, 2.0, 0.05)),
        "shell.animation.speed" => Some((0.25, 3.0, 0.05)),
        "accessibility.ui_scale"
        | "accessibility.font_scale"
        | "bar.default.font_scale"
        | "bars.0.font_scale" => Some((0.5, 3.0, 0.05)),
        _ => None,
    }
}

fn parse_percent_arg(arg: &str, default: u8) -> u8 {
    let cleaned = arg.trim().trim_end_matches('%');
    if let Ok(value) = cleaned.parse::<f32>() {
        if value <= 1.0 && cleaned.contains('.') {
            (value.clamp(0.0, 1.0) * 100.0).round() as u8
        } else {
            value.clamp(0.0, 100.0).round() as u8
        }
    } else {
        default
    }
}

fn json_to_toml(value: &serde_json::Value) -> Option<toml::Value> {
    match value {
        serde_json::Value::Bool(v) => Some(toml::Value::Boolean(*v)),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(toml::Value::Integer(i))
            } else {
                n.as_f64().map(toml::Value::Float)
            }
        }
        serde_json::Value::String(s) => Some(toml::Value::String(s.clone())),
        _ => None,
    }
}

fn copy_to_clipboard(text: &str) -> bool {
    let Ok(mut child) = std::process::Command::new("wl-copy")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    let write_result = child
        .stdin
        .take()
        .map_or(Ok(()), |mut stdin| stdin.write_all(text.as_bytes()));
    if write_result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return false;
    }
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

fn clear_clipboard() -> bool {
    let Ok(mut child) = std::process::Command::new("wl-copy")
        .arg("--clear")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

pub fn read_battery_percentage(root: &Path) -> Option<u8> {
    let entries = fs::read_dir(root).ok()?;
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("BAT"))
        .find_map(|entry| {
            fs::read_to_string(entry.path().join("capacity"))
                .ok()
                .and_then(|value| value.trim().parse::<u8>().ok())
                .filter(|value| *value <= 100)
        })
}

pub fn parse_hyprland_snapshot(
    workspaces_json: &str,
    active_workspace_json: &str,
    active_window_json: &str,
) -> (Vec<Workspace>, String) {
    let active_id = serde_json::from_str::<serde_json::Value>(active_workspace_json)
        .ok()
        .and_then(|value| value.get("id").and_then(serde_json::Value::as_i64))
        .and_then(|id| i32::try_from(id).ok());
    let workspaces = serde_json::from_str::<serde_json::Value>(workspaces_json)
        .ok()
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|value| {
            let id = value
                .get("id")?
                .as_i64()
                .and_then(|id| i32::try_from(id).ok())?;
            Some(Workspace {
                id,
                name: value
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                active: Some(id) == active_id,
            })
        })
        .collect();
    let title = serde_json::from_str::<serde_json::Value>(active_window_json)
        .ok()
        .and_then(|value| {
            value
                .get("title")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default();
    (workspaces, title)
}

fn hyprland_socket() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?)
            .join("hypr")
            .join(std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?)
            .join(".socket.sock"),
    )
}

fn hyprland_request(request: &str) -> Option<String> {
    let socket = UnixStream::connect(hyprland_socket()?).ok()?;
    let timeout = Some(Duration::from_millis(200));
    socket.set_read_timeout(timeout).ok()?;
    socket.set_write_timeout(timeout).ok()?;
    let mut socket = socket;
    socket.write_all(request.as_bytes()).ok()?;
    socket.shutdown(std::net::Shutdown::Write).ok()?;
    let mut response = String::new();
    socket
        .take(1024 * 1024)
        .read_to_string(&mut response)
        .ok()?;
    Some(response)
}

fn hyprland_snapshot() -> (Vec<Workspace>, String) {
    if hyprland_socket().is_none() {
        return (Vec::new(), String::new());
    }
    let Some(workspaces) = hyprland_request("j/workspaces") else {
        return (Vec::new(), String::new());
    };
    let Some(active_workspace) = hyprland_request("j/activeworkspace") else {
        return (Vec::new(), String::new());
    };
    let active_window = hyprland_request("j/activewindow").unwrap_or_default();
    parse_hyprland_snapshot(&workspaces, &active_workspace, &active_window)
}

fn spawn_desktop_entry(entry: &DesktopEntry, action_id: &str) -> std::io::Result<()> {
    let exec = entry
        .actions
        .iter()
        .find(|action| action.id == action_id)
        .map_or(entry.exec.as_str(), |action| action.exec.as_str());
    let args = kaze_system::desktop_entry_launch::prepare_command(
        exec,
        entry.terminal,
        &kaze_system::desktop_entry_launch::ExecContext {
            icon: &entry.icon,
            name: &entry.name,
            path: &entry.path.to_string_lossy(),
            ..Default::default()
        },
        &Default::default(),
    )
    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
    let working_dir = entry
        .working_dir
        .is_dir()
        .then_some(entry.working_dir.as_path());
    kaze_system::process::launch_detached(
        &args,
        &kaze_system::process::LaunchOptions {
            working_dir,
            ..Default::default()
        },
    )
    .map(|_| ())
}

fn apply_system_stats(state: &mut ShellGuiState, stats: &SystemStats) {
    let cpu = stats.cpu_usage_percent.round() as f32;
    let ram = stats.ram_usage_percent.round() as f32;
    if state.cpu_percent != cpu || state.ram_percent != ram {
        state.cpu_percent = cpu;
        state.ram_percent = ram;
        state.dirty = true;
    }
}

fn format_panel_id(panel: &PanelId) -> String {
    match panel {
        PanelId::Launcher => "launcher".to_owned(),
        PanelId::ControlCenter => "control-center".to_owned(),
        PanelId::Notifications => "notifications".to_owned(),
        PanelId::Calendar => "calendar".to_owned(),
        PanelId::Clipboard => "clipboard".to_owned(),
        PanelId::Switcher => "switcher".to_owned(),
        PanelId::Overview => "overview".to_owned(),
        PanelId::Custom(name) => name.clone(),
    }
}

fn hsv_to_colorf(hue: f32, sat: f32, val: f32, alpha: f32) -> ColorF {
    let h = hue.rem_euclid(1.0) * 6.0;
    let s = sat.clamp(0.0, 1.0);
    let v = val.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    ColorF::rgba(r + m, g + m, b + m, alpha.clamp(0.0, 1.0))
}

fn parse_panel_id(name: &str) -> PanelId {
    match name {
        "launcher" | "" => PanelId::Launcher,
        "control-center" | "cc" => PanelId::ControlCenter,
        "notifications" | "notify" => PanelId::Notifications,
        "calendar" => PanelId::Calendar,
        "clipboard" => PanelId::Clipboard,
        "switcher" => PanelId::Switcher,
        "overview" => PanelId::Overview,
        other => PanelId::Custom(other.to_owned()),
    }
}

struct SharedGuiHost {
    gui: Arc<Mutex<ShellGuiState>>,
}

impl UiSurfaceHost for SharedGuiHost {
    fn dispatch_action(&self, action: &str) -> Result<(), String> {
        match self.gui.lock() {
            Ok(mut state) => state.handle_action(action),
            Err(_) => Err("shell GUI state lock poisoned".to_owned()),
        }
    }

    fn status_snapshot(&self) -> Result<crate::application_ui::UiStatusSnapshot, String> {
        let state = self
            .gui
            .lock()
            .map_err(|_| "shell GUI state lock poisoned".to_owned())?;
        let active_panel_id = state.panel_manager.active().map(format_panel_id);
        Ok(crate::application_ui::UiStatusSnapshot {
            bar_visible: state.bar_visible,
            panel_open: active_panel_id.is_some(),
            active_panel_id,
            locked: state.locked || state.lock_confirmed,
            workspace_alerts: state.workspace_alerts.clone(),
        })
    }
}

pub fn run_live_wayland_shell() -> Result<(), String> {
    crate::shell_identity::shell_application_identity();
    SIGNAL_STOP.store(false, Ordering::Release);
    unsafe {
        libc::signal(
            libc::SIGINT,
            handle_termination_signal as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGTERM,
            handle_termination_signal as *const () as libc::sighandler_t,
        );
    }

    let mut presenter = WaylandPresenter::connect()?;
    let (mut monitor_w, mut monitor_h) = presenter
        .outputs()
        .into_iter()
        .find(|output| output.width > 0 && output.height > 0)
        .map(|output| (output.width, output.height))
        .unwrap_or((1920, 1080));

    let mut initial_gui = ShellGuiState::new();
    initial_gui.monitor_w = monitor_w;
    initial_gui.monitor_h = monitor_h;
    let mut live_backends = LiveBackends::new();
    initial_gui.init_from_live_backends(&mut live_backends);
    let mut compositor = LiveCompositor::new();
    initial_gui.sync_from_compositor(&compositor);
    let mut power_services = LivePowerServices::new();
    let mut media_net = LiveMediaNet::new();
    let mut live_features = LiveFeatures::new_headless();
    let _ = live_features.start_dmenu();
    let backends = Rc::new(RefCell::new(BackendServices::new_live()?));
    {
        let services = backends.borrow();
        let wallpaper = Some(
            services
                .config
                .wallpaper()
                .default_wallpaper_path(None)
                .to_owned(),
        )
        .filter(|path| Path::new(path).is_file());
        live_features.reload_calendar(services.config.config());
        let _ = live_features.reload_plugins(services.config.config());
        initial_gui.calendar.events = live_features.calendar_events().to_vec();
        initial_gui.apply_config(services.config.config().clone(), wallpaper);
        initial_gui.sync_notifications_from_backend(&services);
    }
    initial_gui.motion.enable_live(presenter.primary_scale());
    initial_gui.motion.sync_config(
        initial_gui.settings.config.shell.animation.enabled,
        initial_gui.settings.config.shell.animation.speed,
        !initial_gui.settings.config.shell.animation.enabled,
    );
    let gui = Arc::new(Mutex::new(initial_gui));
    let shutdown = Arc::new(AtomicBool::new(false));
    let host: Arc<dyn UiSurfaceHost> = Arc::new(SharedGuiHost {
        gui: Arc::clone(&gui),
    });
    let socket_path =
        resolve_socket_path().unwrap_or_else(|| std::path::PathBuf::from("/tmp/kaze-shell.sock"));
    let ipc = ApplicationIpc::new(
        &socket_path,
        Rc::clone(&backends),
        Some(host),
        Arc::clone(&shutdown),
    )?;
    let mut dbus_to_mgr: HashMap<u32, u32> = HashMap::new();

    let mut active_ids: HashSet<String> = HashSet::new();
    let mut wallpaper_key: Option<(Option<String>, String, u32, u32)> = None;
    let mut session_lock_active = false;
    let mut locked_hint_sent = false;
    let mut pending_sleep_cycle: Option<u64> = None;
    let mut monitor = SystemMonitorService::new(MonitorConfig::default());
    monitor.set_active(true);
    let mut monitor_updated = Instant::now();
    reconcile_surfaces(
        &mut presenter,
        &gui,
        &mut active_ids,
        &mut wallpaper_key,
        &mut session_lock_active,
        &mut locked_hint_sent,
        &mut pending_sleep_cycle,
        &power_services,
        monitor_w,
        monitor_h,
    )?;

    while !shutdown.load(Ordering::Acquire) && !SIGNAL_STOP.load(Ordering::Acquire) {
        let loop_now = Instant::now();
        let mut poll_fds = vec![libc::pollfd {
            fd: presenter.wayland_fd(),
            events: libc::POLLIN,
            revents: 0,
        }];
        let mut ipc_pfds = Vec::new();
        ipc.append_poll_fds(&mut ipc_pfds);
        let ipc_start = poll_fds.len();
        let ipc_count = ipc_pfds.len();
        for pfd in &ipc_pfds {
            poll_fds.push(libc::pollfd {
                fd: pfd.fd,
                events: pfd.events,
                revents: 0,
            });
        }
        let ipc_timeout = ipc.poll_timeout_ms();
        let live_idx = live_backends.wakeup_fd().map(|fd| {
            let index = poll_fds.len();
            poll_fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            index
        });
        let comp_idx = compositor.event_fd().map(|fd| {
            let index = poll_fds.len();
            poll_fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            index
        });
        let power_idx = power_services.wakeup_fd().map(|fd| {
            let index = poll_fds.len();
            poll_fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            index
        });
        let media_idx = media_net.wakeup_fd().map(|fd| {
            let index = poll_fds.len();
            poll_fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            index
        });
        let dmenu_start = poll_fds.len();
        let (dmenu_count, dmenu_timeout) = live_features.append_dmenu_poll_fds(&mut poll_fds);
        let config_watch_fd = backends.borrow().config.watch_fd();
        let config_idx = config_watch_fd.map(|fd| {
            let index = poll_fds.len();
            poll_fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            index
        });
        let pw_plan = live_backends.prepare_pipewire(loop_now);
        let pw_start = poll_fds.len();
        let pw_count = pw_plan.fds.len();
        for pfd in &pw_plan.fds {
            poll_fds.push(libc::pollfd {
                fd: pfd.fd,
                events: pfd.events as i16,
                revents: 0,
            });
        }
        let mut timeout_ms = 5000_i32;
        let mut animating = false;
        if let Ok(state) = gui.lock() {
            animating = state.motion.has_active_animations();
            let osd_rem = state.osd.remaining_ms(loop_now);
            if osd_rem > 0 {
                timeout_ms = timeout_ms.min(osd_rem.min(i32::MAX as u64) as i32);
            }
            if let Some((_, deadline)) = state.hot_corner_armed {
                let rem = deadline.saturating_duration_since(loop_now).as_millis();
                let clamped = rem.max(1).min(i32::MAX as u128) as i32;
                timeout_ms = timeout_ms.min(clamped);
            }
            for item in &state.notifications.items {
                if let Some(deadline) = item.expiry_time {
                    let rem = deadline.saturating_duration_since(loop_now).as_millis();
                    let clamped = rem.max(1).min(i32::MAX as u128) as i32;
                    timeout_ms = timeout_ms.min(clamped);
                }
            }
        }
        if animating {
            if !presenter.has_pending_frame() {
                presenter.request_frame();
            }
            timeout_ms = timeout_ms.min(14);
        }
        if ipc_timeout >= 0 {
            timeout_ms = timeout_ms.min(ipc_timeout);
        }
        if dmenu_timeout >= 0 {
            timeout_ms = timeout_ms.min(dmenu_timeout);
        }
        let pw_timeout = pw_plan.timeout_ms(loop_now);
        if pw_timeout >= 0 {
            timeout_ms = timeout_ms.min(pw_timeout);
        }
        if let Some(deadline) = backends.borrow().config.next_deadline() {
            let ms = deadline
                .saturating_duration_since(loop_now)
                .as_millis()
                .min(i32::MAX as u128) as i32;
            timeout_ms = timeout_ms.min(ms);
        }
        let ready = unsafe {
            libc::poll(
                poll_fds.as_mut_ptr(),
                poll_fds.len() as libc::nfds_t,
                timeout_ms,
            )
        };
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err.to_string());
        }
        if poll_fds[0].revents != 0 {
            presenter.read_and_dispatch()?;
            if presenter.take_lock_finished() {
                session_lock_active = false;
                if locked_hint_sent {
                    power_services.send_command(LivePowerCommand::SetLockedHint(false));
                    locked_hint_sent = false;
                }
                pending_sleep_cycle = None;
                if let Ok(mut state) = gui.lock() {
                    state.locked = false;
                    state.lock_confirmed = false;
                    state.lockscreen.reset_for_lock();
                    state.dirty = true;
                }
            }
            if presenter.is_session_locked() {
                if !locked_hint_sent {
                    power_services.send_command(LivePowerCommand::SetLockedHint(true));
                    locked_hint_sent = true;
                }
                if let Some(cycle_id) = pending_sleep_cycle.take() {
                    power_services.send_command(LivePowerCommand::AckSleepPrepared(cycle_id));
                }
            }
            if presenter.outputs_changed() {
                if let Some((w, h)) = presenter
                    .outputs()
                    .into_iter()
                    .find(|output| output.width > 0 && output.height > 0)
                    .map(|output| (output.width, output.height))
                {
                    monitor_w = w;
                    monitor_h = h;
                    if let Ok(mut state) = gui.lock() {
                        state.monitor_w = w;
                        state.monitor_h = h;
                        state.motion.set_scale(presenter.primary_scale());
                        state.dirty = true;
                    }
                }
            }
            let closed_toplevels = presenter.drain_closed_toplevels();
            if !closed_toplevels.is_empty() {
                if let Ok(mut state) = gui.lock() {
                    for closed_id in closed_toplevels {
                        if closed_id == "kaze-panel" {
                            state.panel_manager.close();
                            state.settings_window_size = None;
                            state.dirty = true;
                        }
                    }
                }
            }
            if let Some(configured_size) = presenter.surface_configured_size("kaze-panel") {
                if let Ok(mut state) = gui.lock() {
                    let is_settings = matches!(
                        state.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "settings"
                    );
                    if is_settings && state.settings_window_size != Some(configured_size) {
                        state.settings_window_size = Some(configured_size);
                        state.dirty = true;
                    }
                }
            }
            let events = presenter.drain_input_events();
            if !events.is_empty() {
                if let Ok(mut state) = gui.lock() {
                    for (surface_id, event) in events {
                        state.handle_input(&surface_id, event);
                    }
                    state.flush_live_backends(
                        &mut live_backends,
                        &mut live_features,
                        &media_net,
                        &power_services,
                    );
                    state.flush_compositor(&mut compositor);
                    if let Ok(mut services) = backends.try_borrow_mut() {
                        state.flush_backend_services(
                            &mut services,
                            Some(&mut dbus_to_mgr),
                            Some(&live_backends),
                        );
                    }
                    if state.request_shutdown {
                        shutdown.store(true, Ordering::Release);
                    }
                }
            }
        }
        if ipc_count > 0 {
            let mut ipc_dispatched = Vec::with_capacity(ipc_count);
            let mut ipc_ready = false;
            for offset in 0..ipc_count {
                let entry = poll_fds[ipc_start + offset];
                if entry.revents != 0 {
                    ipc_ready = true;
                }
                ipc_dispatched.push(kaze_core::core::poll_source::PollFd {
                    fd: entry.fd,
                    events: entry.events,
                    revents: entry.revents,
                });
            }
            if ipc_ready || ipc_timeout == 0 {
                ipc.dispatch_poll(&ipc_dispatched);
                if let Ok(mut state) = gui.lock() {
                    state.flush_live_backends(
                        &mut live_backends,
                        &mut live_features,
                        &media_net,
                        &power_services,
                    );
                    state.flush_compositor(&mut compositor);
                    if let Ok(services) = backends.try_borrow() {
                        state.sync_notifications_from_backend(&services);
                    }
                }
            }
        }
        if let Some(index) = live_idx {
            if poll_fds[index].revents != 0 {
                let events = live_backends.drain_events();
                if let Ok(mut state) = gui.lock() {
                    if let Ok(mut services) = backends.try_borrow_mut() {
                        state.apply_live_events(events, Some(&mut services), &mut dbus_to_mgr);
                    } else {
                        state.apply_live_events(events, None, &mut dbus_to_mgr);
                    }
                }
            }
        }
        if let Some(index) = comp_idx {
            if poll_fds[index].revents != 0 && compositor.dispatch_events() {
                if let Ok(mut state) = gui.lock() {
                    state.sync_from_compositor(&compositor);
                    state.flush_compositor(&mut compositor);
                }
            }
        }
        if let Some(index) = power_idx {
            if poll_fds[index].revents != 0 {
                let events = power_services.drain_events();
                let mut sleep_cycle_to_lock: Option<u64> = None;
                let mut cancel_dmenu_now = false;
                if let Ok(mut state) = gui.lock() {
                    for event in events {
                        match event {
                            LivePowerEvent::PrepareForSleep {
                                cycle_id,
                                sleeping: true,
                            } => {
                                state.locked = true;
                                state.lockscreen.reset_for_lock();
                                if state.dmenu_active {
                                    state.dmenu_active = false;
                                    state.dmenu_finished = None;
                                    cancel_dmenu_now = true;
                                }
                                state.panel_manager.close();
                                state.cancel_polkit_if_inactive();
                                state.dirty = true;
                                sleep_cycle_to_lock = Some(cycle_id);
                            }
                            LivePowerEvent::PrepareForSleep {
                                sleeping: false, ..
                            } => {
                                pending_sleep_cycle = None;
                                state.refresh_clock();
                                state.dirty = true;
                            }
                            LivePowerEvent::BatteryChanged {
                                percent,
                                charging,
                                plugged,
                                ..
                            } => {
                                if percent != state.battery_percent
                                    || charging != state.battery_charging
                                    || plugged != state.battery_plugged
                                {
                                    state.battery_percent = percent;
                                    state.battery_charging = charging;
                                    state.battery_plugged = plugged;
                                    state.dirty = true;
                                }
                            }
                            LivePowerEvent::PowerProfileChanged(profile) => {
                                state.power_profile = profile;
                                state.dirty = true;
                            }
                            LivePowerEvent::BrightnessChanged(percent) => {
                                state.brightness_percent = percent;
                                if let Some(value) = percent {
                                    state.control_center.brightness = f32::from(value) / 100.0;
                                }
                                state.dirty = true;
                            }
                            LivePowerEvent::CaffeineChanged(active) => {
                                state.caffeine_active = active;
                                state.control_center.caffeine = active;
                                state.dirty = true;
                            }
                            LivePowerEvent::SessionLockChanged(locked) => {
                                if locked {
                                    state.locked = true;
                                    state.lockscreen.reset_for_lock();
                                    if state.dmenu_active {
                                        state.dmenu_active = false;
                                        state.dmenu_finished = None;
                                        cancel_dmenu_now = true;
                                    }
                                    state.panel_manager.close();
                                    state.cancel_polkit_if_inactive();
                                    state.dirty = true;
                                } else if state.locked {
                                    state.locked = false;
                                    state.lock_confirmed = false;
                                    state.lockscreen.reset_for_lock();
                                    state.dirty = true;
                                }
                            }
                        }
                    }
                }
                if cancel_dmenu_now {
                    live_features.finish_dmenu(None);
                }
                if let Some(cycle_id) = sleep_cycle_to_lock {
                    pending_sleep_cycle = Some(cycle_id);
                    let _ = reconcile_surfaces(
                        &mut presenter,
                        &gui,
                        &mut active_ids,
                        &mut wallpaper_key,
                        &mut session_lock_active,
                        &mut locked_hint_sent,
                        &mut pending_sleep_cycle,
                        &power_services,
                        monitor_w,
                        monitor_h,
                    );
                }
            }
        }
        if let Some(index) = media_idx {
            if poll_fds[index].revents != 0 {
                let events = media_net.drain_events();
                let mut cancel_dmenu_now = false;
                if let Ok(mut state) = gui.lock() {
                    for event in events {
                        match event {
                            LiveMediaNetEvent::Snapshot(snap)
                            | LiveMediaNetEvent::BluetoothChanged(snap) => {
                                state.wifi_enabled = snap.wifi_enabled;
                                state.control_center.wifi = snap.wifi_enabled;
                                state.control_center.bluetooth = snap.bluetooth_powered;
                                state.bluetooth_powered = snap.bluetooth_powered;
                                state.bluetooth_available = snap.adapter_path.is_some();
                                state.bluetooth_connected_count = snap.bluetooth_connected as u32;
                                state.media_playing = snap.media_playing;
                                state.media_title = snap.media_title;
                                state.media_artist = snap.media_artist;
                                state.network_status = if snap.wifi_enabled {
                                    "Online".to_owned()
                                } else {
                                    String::new()
                                };
                                state.dirty = true;
                            }
                            LiveMediaNetEvent::PolkitRequested {
                                cookie,
                                message,
                                identities,
                            } => {
                                if state.dmenu_active {
                                    state.dmenu_active = false;
                                    state.dmenu_finished = None;
                                    cancel_dmenu_now = true;
                                }
                                state.polkit_cookie = Some(cookie);
                                state.polkit_uids = identities.clone();
                                state.polkit.action_message = message;
                                state.polkit.identities = identities
                                    .into_iter()
                                    .map(|uid| format!("uid:{uid}"))
                                    .collect();
                                state.panel_manager.open(PanelId::Custom("polkit".into()));
                                state.dirty = true;
                            }
                        }
                    }
                }
                if cancel_dmenu_now {
                    live_features.finish_dmenu(None);
                }
            }
        }
        if dmenu_count > 0 {
            let dmenu_ready = poll_fds
                .get(dmenu_start..dmenu_start + dmenu_count)
                .is_some_and(|slice| slice.iter().any(|fd| fd.revents != 0));
            if dmenu_ready || dmenu_timeout == 0 {
                if let Some(prompt) = live_features.dispatch_dmenu_poll(&poll_fds, dmenu_start) {
                    if let Ok(mut state) = gui.lock() {
                        state.dmenu_active = true;
                        state.launcher.prompt_title =
                            (!prompt.prompt.is_empty()).then_some(prompt.prompt);
                        state.launcher.set_results(prompt.items);
                        state.launcher.search("");
                        state.panel_manager.open(PanelId::Launcher);
                        state.cancel_polkit_if_inactive();
                        state.dirty = true;
                    }
                }
            }
        }
        let now = Instant::now();
        if active_ids.contains("kaze-osd") {
            if let Ok(mut state) = gui.lock() {
                if !state.osd.is_active_at(now) {
                    state.dirty = true;
                }
            }
        }
        if active_ids.iter().any(|id| id.starts_with("kaze-toast")) {
            if let Ok(mut state) = gui.lock() {
                if state
                    .notifications
                    .items
                    .iter()
                    .any(|item| item.expiry_time.is_some_and(|deadline| now >= deadline))
                {
                    state.dirty = true;
                }
            }
        }
        let config_watch_fired = config_idx.is_some_and(|index| poll_fds[index].revents != 0);
        let config_due = backends
            .borrow()
            .config
            .next_deadline()
            .is_some_and(|deadline| now >= deadline);
        if config_watch_fired || config_due {
            if let Ok(mut services) = backends.try_borrow_mut() {
                if config_watch_fired {
                    let _ = services.config.check_reload(now);
                }
                if config_due {
                    services.config.dispatch_deadline(now);
                    live_features.reload_calendar(services.config.config());
                    let _ = live_features.reload_plugins(services.config.config());
                    let wallpaper = Some(
                        services
                            .config
                            .wallpaper()
                            .default_wallpaper_path(None)
                            .to_owned(),
                    )
                    .filter(|path| Path::new(path).is_file());
                    if let Ok(mut state) = gui.lock() {
                        state.calendar.events = live_features.calendar_events().to_vec();
                        state.apply_config(services.config.config().clone(), wallpaper);
                    }
                }
            }
        }
        let pw_revents: Vec<PollFd> = poll_fds
            .get(pw_start..pw_start + pw_count)
            .unwrap_or_default()
            .iter()
            .map(|pfd| PollFd {
                fd: pfd.fd,
                events: pfd.events as u16,
                revents: pfd.revents as u16,
            })
            .collect();
        if let Some((volume, muted)) = live_backends.dispatch_pipewire(now, &pw_revents) {
            let (out_dev, in_dev) = live_backends.audio_devices();
            if let Ok(mut state) = gui.lock() {
                state.audio_volume = volume;
                state.audio_muted = muted;
                state.audio_output_device = out_dev;
                state.audio_input_device = in_dev;
                state.control_center.volume = f32::from(volume) / 100.0;
                state.dirty = true;
            }
        }
        if now.duration_since(monitor_updated) >= Duration::from_secs(5) {
            monitor.sample(now, SystemTime::now());
            monitor_updated = now;
            if compositor.event_fd().is_none() {
                compositor.refresh();
            }
            if let Ok(mut state) = gui.lock() {
                apply_system_stats(&mut state, monitor.latest());
                state.refresh_clock();
                if compositor.event_fd().is_none() {
                    state.sync_from_compositor(&compositor);
                }
            }
        }
        let frame_ready = presenter.take_frame_ready();
        if let Ok(mut state) = gui.lock() {
            state.tick_hot_corners(now);
            if state.motion.has_active_animations()
                && (frame_ready || ready == 0 || state.dirty)
                && state.motion.tick(now)
            {
                state.dirty = true;
            }
        }
        let needs_draw = gui.lock().map(|state| state.dirty).unwrap_or(false);
        if needs_draw {
            reconcile_surfaces(
                &mut presenter,
                &gui,
                &mut active_ids,
                &mut wallpaper_key,
                &mut session_lock_active,
                &mut locked_hint_sent,
                &mut pending_sleep_cycle,
                &power_services,
                monitor_w,
                monitor_h,
            )?;
            let still_animating = gui
                .lock()
                .map(|state| state.motion.has_active_animations())
                .unwrap_or(false);
            if still_animating && !presenter.has_pending_frame() {
                presenter.request_frame();
            }
        }
    }

    for id in active_ids {
        presenter.remove_surface(&id);
    }
    let _ = presenter.flush();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn reconcile_surfaces(
    presenter: &mut WaylandPresenter,
    gui: &Arc<Mutex<ShellGuiState>>,
    active_ids: &mut HashSet<String>,
    wallpaper_key: &mut Option<(Option<String>, String, u32, u32)>,
    session_lock_active: &mut bool,
    locked_hint_sent: &mut bool,
    pending_sleep_cycle: &mut Option<u64>,
    power_services: &LivePowerServices,
    monitor_w: u32,
    monitor_h: u32,
) -> Result<(), String> {
    let locked = gui
        .lock()
        .map_err(|_| "shell GUI state lock poisoned".to_owned())?
        .locked;
    if locked && !presenter.supports_session_lock() {
        if let Ok(mut state) = gui.lock() {
            state.locked = false;
            state.lock_confirmed = false;
            state.dirty = true;
        }
    } else if locked && presenter.supports_session_lock() {
        let outputs: Vec<OutputInfo> = presenter.outputs();
        let configured_lock_sizes: HashMap<String, (u32, u32)> = presenter
            .lock_surface_sizes()
            .into_iter()
            .map(|(name, w, h)| (name, (w, h)))
            .collect();
        let scenes: Vec<(String, Scene)> = {
            let mut state = gui
                .lock()
                .map_err(|_| "shell GUI state lock poisoned".to_owned())?;
            state.dirty = false;
            if outputs.is_empty() {
                vec![(
                    String::new(),
                    state.render_lock_scene_for(monitor_w, monitor_h),
                )]
            } else {
                outputs
                    .iter()
                    .map(|output| {
                        let (w, h) = configured_lock_sizes.get(&output.name).copied().unwrap_or((
                            if output.width > 0 {
                                output.width
                            } else {
                                monitor_w
                            },
                            if output.height > 0 {
                                output.height
                            } else {
                                monitor_h
                            },
                        ));
                        (output.name.clone(), state.render_lock_scene_for(w, h))
                    })
                    .collect()
            }
        };
        if !*session_lock_active {
            if presenter.lock_session(&scenes)? {
                *session_lock_active = presenter.has_lock_state();
                let confirmed = presenter.is_session_locked();
                if let Ok(mut state) = gui.lock() {
                    state.lock_confirmed = confirmed;
                }
                if confirmed {
                    if !*locked_hint_sent {
                        power_services.send_command(LivePowerCommand::SetLockedHint(true));
                        *locked_hint_sent = true;
                    }
                    if let Some(cycle_id) = pending_sleep_cycle.take() {
                        power_services.send_command(LivePowerCommand::AckSleepPrepared(cycle_id));
                    }
                }
                return Ok(());
            } else {
                if let Ok(mut state) = gui.lock() {
                    state.locked = false;
                    state.lock_confirmed = false;
                    state.dirty = true;
                }
                return Ok(());
            }
        } else {
            let _ = presenter.ensure_lock_surfaces(|output| {
                gui.lock()
                    .map(|mut state| {
                        state.render_lock_scene_for(
                            output.width.max(monitor_w),
                            output.height.max(monitor_h),
                        )
                    })
                    .unwrap_or_else(|_| Scene::new(monitor_w, monitor_h))
            });
            for (name, scene) in &scenes {
                let _ = presenter.update_lock_scene(name, scene);
            }
            if presenter.is_session_locked() {
                if let Ok(mut state) = gui.lock() {
                    state.lock_confirmed = true;
                }
                if !*locked_hint_sent {
                    power_services.send_command(LivePowerCommand::SetLockedHint(true));
                    *locked_hint_sent = true;
                }
                if let Some(cycle_id) = pending_sleep_cycle.take() {
                    power_services.send_command(LivePowerCommand::AckSleepPrepared(cycle_id));
                }
            }
            return Ok(());
        }
    }
    if !locked && *session_lock_active {
        presenter.unlock_session()?;
        *session_lock_active = false;
        if let Ok(mut state) = gui.lock() {
            state.lock_confirmed = false;
        }
        if *locked_hint_sent {
            power_services.send_command(LivePowerCommand::SetLockedHint(false));
            *locked_hint_sent = false;
        }
    }
    let (desired, current_key) = {
        let mut state = gui
            .lock()
            .map_err(|_| "shell GUI state lock poisoned".to_owned())?;
        let key = (
            state.wallpaper_path.clone(),
            state.wallpaper_panel.fill_mode.clone(),
            monitor_w,
            monitor_h,
        );
        let include_wallpaper =
            wallpaper_key.as_ref() != Some(&key) || state.motion.is_wallpaper_animating();
        (
            state.render_surfaces(monitor_w, monitor_h, include_wallpaper),
            key,
        )
    };
    let mut desired_ids: HashSet<String> =
        desired.iter().map(|(spec, _)| spec.id.clone()).collect();
    desired_ids.insert("kaze-wallpaper".to_owned());
    for stale in active_ids.difference(&desired_ids) {
        presenter.remove_surface(stale);
    }
    for (spec, scene) in desired {
        presenter.upsert_surface(spec, &scene)?;
    }
    *wallpaper_key = Some(current_key);
    *active_ids = desired_ids;
    presenter.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_switch_keeps_relative_targets() -> Result<(), String> {
        for target in ["prev", "next"] {
            let mut state = ShellGuiState::new();
            state.handle_action(&format!("workspace-switch {target}"))?;
            assert_eq!(state.pending_workspace_switch.as_deref(), Some(target));
        }
        Ok(())
    }

    #[test]
    fn panel_close_cancels_active_dmenu() -> Result<(), String> {
        let mut state = ShellGuiState::new();
        state.dmenu_active = true;
        state.handle_action("panel-close")?;
        assert_eq!(state.dmenu_finished, Some(None));
        Ok(())
    }

    #[test]
    fn power_cycle_queues_requested_direction() -> Result<(), String> {
        let mut state = ShellGuiState::new();
        state.handle_action("power-cycle prev")?;
        assert_eq!(
            state.pending_power_commands,
            [LivePowerCommand::CyclePowerProfile(-1)]
        );
        Ok(())
    }

    #[test]
    fn caffeine_toggle_updates_live_state_and_command() -> Result<(), String> {
        let mut state = ShellGuiState::new();
        state.handle_action("caffeine-toggle")?;
        assert!(state.caffeine_active);
        assert_eq!(
            state.pending_power_commands,
            [LivePowerCommand::SetCaffeine(true)]
        );
        Ok(())
    }

    #[test]
    fn theme_mode_toggle_updates_config_and_style() -> Result<(), String> {
        let mut state = ShellGuiState::new();
        state.dark_mode = false;
        state.handle_action("theme-mode-toggle")?;
        assert!(state.dark_mode);
        assert_eq!(
            state.settings.config.theme.mode,
            kaze_config::config_types::ThemeMode::Dark
        );
        assert!(state.dirty);
        Ok(())
    }

    #[test]
    fn nightlight_toggle_updates_state() -> Result<(), String> {
        let mut state = ShellGuiState::new();
        state.handle_action("nightlight-toggle")?;
        assert!(state.nightlight_active);
        Ok(())
    }
}
