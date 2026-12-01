#![deny(clippy::unwrap_used)]

pub mod anim;
pub mod canvas;
pub mod compositor;
pub mod config;
pub mod crypto;
pub mod dconf_read;
pub mod design;
pub mod desktop;
pub mod extension;
pub mod greeter;
pub mod i18n;
pub mod layout;
pub mod plugin;
pub mod solar;
pub mod state;
pub mod surface;
pub mod text_input;
pub mod theme;
pub mod wallpaper_render;

pub use anim::{
    Presence, PresenceSpring, Spring, SPRING_MAX_DT_SECS, SPRING_POS_EPSILON, SPRING_VEL_EPSILON,
};
pub use canvas::{
    normalize_angle_deg, snap_rotation_15, CanvasLayer, CanvasWidget, CanvasWidgetKind, UndoStack,
    CANVAS_MIN_DIM, CANVAS_UNDO_CAP,
};
pub use config::{
    AccessibilityConfig, AudioConfig, BarConfig, BarInstanceConfig, BarLayerMode,
    BarMonitorOverride, BarPosition, BrightnessConfig, CalendarConfig, CanvasConfig, CaptureConfig,
    ClipboardConfig, Config, ControlCenterConfig, CornersConfig, DisplayConfig, DockConfig,
    DockHideMode, HooksConfig, HotCornerActionConfig, IdleConfig, InputConfig, InputKeybindsConfig,
    IslandConfig, IslandStyle, LauncherConfig, LayoutConfig, LocationConfig, LockscreenConfig,
    NetworkConfig, NotifyConfig, OsdConfig, PrivacyConfig, ScreenTimeConfig, SessionConfig,
    SettingsStore, SwitcherConfig, ThemeConfig, ValidationIssue, ValidationReport,
    ValidationSeverity, WallpaperConfig, WeatherConfig, WidgetInstanceConfig,
};
pub use crypto::{check_network_allowed, EncryptedRecordStore, MasterKey};
pub use dconf_read::read_gnome_text_scaling_factor;
pub use desktop::{
    find_desktop_app_for_class, resolve_icon_path, resolve_icon_path_with_theme, scan_applications,
    system_icon_kind, DesktopAction, DesktopApp,
};
pub use extension::{
    CapturedOutputFrame, DirtyFlags, ImeEvent, IpcResult, KazeExtension, KeyEvent, KeyModifiers,
    MediaSeek, OsdKind, PointerButton, PolkitRequest, ShellAction, ShellContext, SystemEvent,
    WindowGeometry,
};
pub use i18n::{t, I18nKey};
pub use layout::{
    bar_anchored_placement, layout_state_path, load_persisted_preset, save_persisted_preset,
    xdg_state_home, BarEdgeInfo, BarPopoverAlign, HyprGeometrySpec, LayoutPreset,
};
pub use state::{
    monitor_id_for, resolve_keyboard_alias, AppState, AudioDeviceInfo, AudioState, AudioStreamInfo,
    BacklightState, BatteryDeviceDetail, BatteryState, BluetoothDeviceInfo, BluetoothState,
    CalendarEvent, CalendarSourceStatus, CalendarState, ClockTime, CustomActivity, DiskMountInfo,
    DisplayActivity, DisplayStatus, KeyboardState, MediaPlayback, MediaState, MonitorState,
    NetworkKind, NetworkState, NotificationAction, NotificationItem, NotificationUrgency,
    OutputInfo, PowerCapabilities, PowerProfileState, PrivacyState, RecordActivity,
    ScreenTimeAppUsage, ScreenTimeState, SysmonState, ThemeMode, TrayItem, TrayMenuEntry,
    TrayMenuState, TrayMenuToggle, UserAccountState, VpnInfo, WeatherDaily, WeatherHourly,
    WeatherState, WifiApInfo, WorkspaceState,
};
pub use surface::{
    Anchor, Color, CornerPos, CornerRadii, EdgeInsets, FontWeight, HitTarget, IconKind,
    KeyboardMode, Layer, PaintCmd, Rect, SurfaceSpec, TextAlign,
};
pub use text_input::{TextDirection, TextInputOutcome, TextInputState};
pub use theme::{GeneratedTheme, PaletteColors, ResolvedPalette, TerminalColors, ThemePaths};

/// Release unused allocator pages after a large, event-driven teardown.
pub fn trim_glibc_heap() {
    #[cfg(target_env = "gnu")]
    // SAFETY: glibc only releases pages not used by live allocations.
    unsafe {
        libc::malloc_trim(0);
    }
}
