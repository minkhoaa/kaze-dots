#![deny(clippy::unwrap_used)]

use kaze_calendar::calendar_types::CalendarEvent;
use kaze_config::{ConfigPaths, ConfigService};
use kaze_core::time::time_format::{format_local_time, format_local_unix_time};
use kaze_ipc::resolve_socket_path;
use kaze_launcher::launcher_provider::LauncherResult;
use kaze_notification::notification::{CloseReason, Notification, NotificationRequest, Origin};
use kaze_pipewire::pipewire_poll_source::PollFd;
use kaze_render::core::styles::ColorF;
use kaze_render::{Color, Scene};
use kaze_scripting::ui::ui_tree::{UiTreeNode, UiTreeValue};
use kaze_shell_bar::auto_hide::{
    effective_auto_hide_delay_ms, resolve_bar_layer, AutoHideController,
};
use kaze_shell_bar::backdrop::{BackdropSurfaceModel, BACKDROP_NAMESPACE};
use kaze_shell_bar::bar::Workspace;
use kaze_shell_bar::bar_layout::ConfiguredBar;
use kaze_shell_bar::corners::{concave_corner_scene, solid_frame_strip_scene, HotCornerEdge};
use kaze_shell_bar::dock::{
    Dock, DockApp, DockAppMeta, DockClickOutcome, DockContextMenuEntry, DockDesktopAction,
    DockDragState, DockState, DockWindowInfo,
};
use kaze_shell_bar::parity_bar::{
    paint_configured_bar_scene_cached_with_accordions, BarMotion, BarPaintResources,
    ParityBarCache, ParityBarHit,
};
use kaze_shell_bar::tooltip::{AnchorRect, Tooltip};
use kaze_shell_bar::tray_menu::{
    MenuToggleKind, MenuToggleState, TrayMenu, TrayMenuItem, TrayMenuView,
};
use kaze_shell_bar::wallpaper::{
    compute_wallpaper_span_params, is_solid_color_spec, resolve_fill_color, wallpaper_scene_status,
    OutputRect, WallpaperFillMode, WallpaperSpanParams,
};
use kaze_shell_bar::wallpaper_scanner::WallpaperShuffleState;
use kaze_shell_bar::widget::{
    BarEvent, BarSnapshot, PluginWidgetSnapshot, TrayItemSnapshot, WindowSnapshot,
    WorkspaceSnapshot,
};
use kaze_shell_bar::widget_action::WidgetAction;
use kaze_shell_bar::widget_factory::{
    build_configured_bar_with_context, PluginWidgetSpec, WidgetFactoryContext,
};
use kaze_shell_bar::widget_gesture::Gesture;
use kaze_shell_bar::widgets_shell::{
    resolve_taskbar_click, taskbar_context_menu_entries, TaskbarClickAction,
};
use kaze_shell_panels::calendar_panel::{CalendarAction, CalendarPanel};
use kaze_shell_panels::clipboard_panel::{
    ClipboardAction, ClipboardEditorState, ClipboardEntry, ClipboardPanel,
};
use kaze_shell_panels::control_center::{
    ControlCenter, ControlCenterAction, ControlCenterTab, QuickToggle,
};
use kaze_shell_panels::launcher_panel::{LauncherAction, LauncherPanel};
use kaze_shell_panels::notification_toast::NotificationToast;
use kaze_shell_panels::osd::{Osd, OsdKind};
use kaze_shell_panels::overview::{
    Overview, OverviewAction, OverviewCaptureOutcome, OverviewWindow, OverviewWorkspace,
};
use kaze_shell_panels::panel_manager::{PanelContext, PanelId, PanelManager};
use kaze_shell_panels::switcher::{Switcher, SwitcherAction, WindowSwitcherShortcutState};
use kaze_shell_panels::wallpaper_panel::{WallpaperEntry, WallpaperPanel, WallpaperPanelAction};
use kaze_shell_panels::wallpaper_scan::scan_directory;
use kaze_shell_panels::{parity_extras as extras, parity_panels as panels};
use kaze_shell_session::desktop_widgets::{DesktopSnapshot, DesktopWidgetKind, DesktopWidgetsHost};
use kaze_shell_session::dialogs::{ConfirmAction, ConfirmDialog};
use kaze_shell_session::lockscreen::{AuthState, LockScreenAction, LockScreenView};
use kaze_shell_session::parity_session::{
    self, Countdown, DialogParity, FileEntry, FilePickerMode, LockscreenParity,
    PendingSettingsReset, PolkitParity, SessionParity, SettingsParity,
};
use kaze_shell_session::plugin_layer::PluginLayer;
use kaze_shell_session::polkit_dialog::{PolkitAction, PolkitDialog};
use kaze_shell_session::session_menu::{SessionAction, SessionMenu};
use kaze_shell_session::settings_window::{SettingsPatch, SettingsTab, SettingsWindow};
use kaze_shell_session::setup_wizard::SetupWizard;
use kaze_shell_wayland::draw_bridge::ui_draw_list_to_scene;
use kaze_shell_wayland::presenter::InputMeta;
use kaze_shell_wayland::{
    Anchor, CursorShape, KeyboardMode, LayerRole, OutputInfo, PopupSpec, ScrollMeta, ScrollSource,
    SurfaceSpec, WaylandPresenter,
};
use kaze_system::brightness_service::{
    BrightnessConfig as SysBrightnessConfig, BrightnessDisplay, BrightnessOutput,
};
use kaze_system::desktop_entry::{DesktopEntry, DesktopSources};
use kaze_system::easyeffects_service::{AudioEffectsProfileKind, EasyEffectsService};
use kaze_system::system_monitor_service::{MonitorConfig, SystemMonitorService};
use kaze_ui::geometry::{Point, Rect};
use kaze_ui::input::{InputEvent, TextEvent};
use kaze_ui::kit_controls::SliderMetrics;
use kaze_ui::kit_controls::{TextEditResult, TextInput, TextKey, TextModifiers};
use kaze_ui::kit_layout::scroll::{
    continuous_scroll_delta, OverlayScrollbar, ScrollState, ScrollbarGeometry,
};
use kaze_ui::{Axis, HitRegion, Palette, ThemeStyle};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::application_ipc::ApplicationIpc;
use crate::application_services::{
    storage::{HistoryKind, StorageAction},
    BackendServices,
};
use crate::application_ui::UiSurfaceHost;
use crate::live_backends::{
    LiveAudioDevice, LiveAudioSnapshot, LiveAudioStream, LiveBackendEvent, LiveBackends,
    LiveTrayCommand, LiveTrayItem,
};
use crate::live_compositor::{LiveCompositor, LiveWindow};
use crate::live_features::LiveFeatures;
use crate::live_media_net::{
    LiveAccessPoint, LiveBluetoothDevice, LiveMediaNet, LiveMediaNetCommand, LiveMediaNetEvent,
    LiveMediaNetSnapshot, LiveModem, LiveVpn,
};
use crate::live_services::{
    LivePeripheralBattery, LivePowerCommand, LivePowerEvent, LivePowerServices,
};
use crate::live_session;
use crate::parity_bridge::{
    self, BarGeometry, ControlCenterMetadata, RenderedPanel, SessionPanelState,
};
use kaze_shell_panels::parity_panels::{
    render_control_center_with_metrics, AudioDevice, AudioMenuTarget, BluetoothPairingKind,
    BluetoothPairingPrompt, ControlCenterMetrics, ControlCenterRenderConfig,
    ControlCenterRenderState, DashboardProcess, HomeShortcutConfig, LauncherContextMenu,
    LauncherProviderOverviewItem, NetworkPasswordPrompt, NotificationMeta, PanelRenderStyle,
    PeripheralBattery, ScreenTimeApp, SidebarMode, SystemDisk, WeatherForecastRow,
};
use kaze_wayland::core_wl::wayland_connection::{ConnectionPurpose, WaylandConnection};
use kaze_wayland::shell_wl::state::ShellWayland;
use kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind;

mod actions;
mod osd;
use osd::OsdContent;
mod bar_dock;
mod bar_dock_input;
mod capture;
mod capture_overlays;
mod hubs;
mod input;
mod optimizer;
mod panel_actions;
mod panel_escape;
mod render;
mod system_helpers;
#[cfg(test)]
mod tests;
mod timer_notifications;
mod tray_menu_input;
mod wayland_loop;

use bar_dock::*;
use capture::*;
use hubs::*;
use system_helpers::*;
use timer_notifications::*;

pub use system_helpers::{load_desktop_entries, parse_hyprland_snapshot, read_battery_percentage};
pub use wayland_loop::{run_live_wayland_shell, run_live_wayland_shell_with_ready};

pub(super) struct ScrubbedSecret(String);

impl ScrubbedSecret {
    pub(super) fn new(secret: String) -> Self {
        Self(secret)
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }

    pub(super) fn into_inner(mut self) -> String {
        let vec = unsafe { self.0.as_mut_vec() };
        for slot in vec.spare_capacity_mut() {
            unsafe {
                std::ptr::write_volatile(slot.as_mut_ptr(), 0);
            }
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        std::mem::take(&mut self.0)
    }
}

impl std::fmt::Debug for ScrubbedSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ScrubbedSecret([REDACTED])")
    }
}

impl Drop for ScrubbedSecret {
    fn drop(&mut self) {
        let vec = unsafe { self.0.as_mut_vec() };
        vec.clear();
        for slot in vec.spare_capacity_mut() {
            unsafe {
                std::ptr::write_volatile(slot.as_mut_ptr(), 0);
            }
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

#[derive(Clone, Debug)]
enum PendingBarOp {
    Create(String),
    Rename { old: String, new: String },
}

#[derive(Clone, Debug)]
enum PendingAudioOp {
    CycleOutput,
    CycleInput,
    SelectOutput(u32),
    SelectInput(u32),
    MoveStreamOutput(u32, u32),
    StreamVolume(u32, f32),
    StreamMuteToggle(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CcAudioMenu {
    Output,
    Input,
    Stream(u32),
}

#[derive(Clone, Debug)]
struct CcNetworkPrompt {
    id: String,
    title: String,
    subtitle: String,
    ap_path: Option<String>,
    is_enterprise: bool,
    username: TextInput,
    password: TextInput,
    revealed: bool,
    error: String,
    focus_identity: bool,
}

#[derive(Clone, Debug)]
struct CcBluetoothPairing {
    id: String,
    device_name: String,
    kind: u8,
    pin: String,
    input: TextInput,
}

fn current_local_ymd() -> (i32, u8, u8) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as libc::time_t);
    let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
    if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
        return (2026, 1, 1);
    }
    (
        tm.tm_year + 1900,
        (tm.tm_mon + 1).clamp(1, 12) as u8,
        tm.tm_mday.clamp(1, 31) as u8,
    )
}

fn cc_local_ymd_of(unix_secs: i64) -> Option<(i32, u8, u8)> {
    let secs = unix_secs as libc::time_t;
    let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
    if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
        return None;
    }
    Some((
        tm.tm_year + 1900,
        (tm.tm_mon + 1).clamp(1, 12) as u8,
        tm.tm_mday.clamp(1, 31) as u8,
    ))
}

fn cc_local_hms_of(unix_secs: i64) -> Option<(i32, i32, i32)> {
    let secs = unix_secs as libc::time_t;
    let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
    if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
        return None;
    }
    Some((tm.tm_hour, tm.tm_min, tm.tm_sec))
}

type LocalYmd = (i32, u8, u8);

fn cc_event_day_range(start: i64, end: i64, all_day: bool) -> Option<(LocalYmd, LocalYmd)> {
    let start_ymd = cc_local_ymd_of(start)?;
    let effective_end = if end > start {
        if all_day || cc_local_hms_of(end) == Some((0, 0, 0)) {
            end.saturating_sub(1)
        } else {
            end
        }
    } else {
        start
    };
    let end_ymd = cc_local_ymd_of(effective_end).unwrap_or(start_ymd);
    Some((start_ymd, end_ymd.max(start_ymd)))
}

fn wallpaper_favorite_from_theme(
    path: &str,
    theme: &kaze_config::config_types::ThemeConfig,
) -> kaze_config::config_types::WallpaperFavorite {
    kaze_config::config_types::WallpaperFavorite {
        path: path.to_owned(),
        configured_path: path.to_owned(),
        theme_mode: Some(theme.mode),
        palette_source: Some(theme.source),
        builtin_palette: theme.builtin_palette.clone(),
        community_palette: theme.community_palette.clone(),
        custom_palette: theme.custom_palette.clone(),
        wallpaper_scheme: theme.wallpaper_scheme.clone(),
    }
}

fn format_rate_bps(bps: f64) -> String {
    if bps >= 1_048_576.0 {
        format!("{:.1} MB/s", bps / 1_048_576.0)
    } else if bps >= 1024.0 {
        format!("{:.0} KB/s", bps / 1024.0)
    } else {
        format!("{:.0} B/s", bps.max(0.0))
    }
}

fn format_duration_short(d: Duration) -> String {
    let secs = d.as_secs();
    let hours = secs / 3600;
    let mins = (secs % 3600) / 60;
    if hours > 0 {
        format!("{hours}h {mins:02}m")
    } else if mins > 0 {
        format!("{mins}m")
    } else {
        format!("{secs}s")
    }
}

fn is_bar_dmenu_exec_command(command: &str) -> bool {
    command.contains("--menu") || command.contains("kaze-record --bar")
}

fn is_same_bar_dmenu_command(a: &str, b: &str) -> bool {
    let ta = a.trim();
    let tb = b.trim();
    if ta == tb {
        return true;
    }
    if ta.contains("kaze-display")
        && ta.contains("--menu")
        && tb.contains("kaze-display")
        && tb.contains("--menu")
    {
        return true;
    }
    if ta.contains("kaze-record")
        && (ta.contains("--bar") || ta.contains("--menu"))
        && tb.contains("kaze-record")
        && (tb.contains("--bar") || tb.contains("--menu"))
    {
        return true;
    }
    if ta.contains("kaze-mirror")
        && ta.contains("--menu")
        && tb.contains("kaze-mirror")
        && tb.contains("--menu")
    {
        return true;
    }
    false
}

fn bar_exec_matches_dmenu_prompt(command: &str, prompt: Option<&str>) -> bool {
    let Some(raw_prompt) = prompt else {
        return false;
    };
    let p = raw_prompt.trim().to_ascii_lowercase();
    if p.is_empty() {
        return false;
    }
    if command.contains("kaze-record") && p.starts_with("record") {
        return true;
    }
    if command.contains("kaze-display")
        && (p.starts_with("display")
            || p.starts_with("layout")
            || p.starts_with("scale")
            || p.starts_with("workspace"))
    {
        return true;
    }
    if command.contains("kaze-mirror") && p.starts_with("mirror") {
        return true;
    }
    if command.contains("kaze-vm") && p.starts_with("vm") {
        return true;
    }
    if command.contains("kaze-style")
        && (p.starts_with("style") || p.starts_with("theme") || p.starts_with("palette"))
    {
        return true;
    }
    if command.contains("kaze-keys") && p.starts_with("key") {
        return true;
    }
    if command.contains("kaze-project") && p.starts_with("project") {
        return true;
    }
    false
}

fn line_edit_event(event: &InputEvent) -> bool {
    matches!(event,InputEvent::KeyPress{key,modifiers:m} if !m.super_key &&
        ((m.control && !m.alt && matches!(key.to_ascii_lowercase().as_str(),"a"|"e"|"b"|"f"|"h"|"d"|"k"|"u"|"w")) ||
        (m.alt && !m.control && matches!(key.to_ascii_lowercase().as_str(),"b"|"f"|"d"))))
}

fn drive_text_input(
    input: &mut TextInput,
    event: &InputEvent,
    now_ms: u64,
    readline_shortcuts: bool,
) -> Option<TextEditResult> {
    let handled = |changed| {
        Some(TextEditResult {
            handled: true,
            changed,
            ..TextEditResult::default()
        })
    };
    match event {
        InputEvent::TextInput(TextEvent::Preedit(text)) => {
            input.set_preedit(text);
            handled(false)
        }
        InputEvent::TextInput(TextEvent::PreeditRange {
            text,
            cursor_begin,
            cursor_end,
        }) => {
            input.set_preedit_with_range(text, *cursor_begin, *cursor_end);
            handled(false)
        }
        InputEvent::TextInput(TextEvent::DeleteSurrounding {
            before_bytes,
            after_bytes,
        }) => {
            let value = input.value().to_owned();
            let caret = input.cursor().min(value.len());
            let mut start = caret.saturating_sub(*before_bytes);
            while start > 0 && !value.is_char_boundary(start) {
                start -= 1;
            }
            let mut end = caret.saturating_add(*after_bytes).min(value.len());
            while end < value.len() && !value.is_char_boundary(end) {
                end += 1;
            }
            if start < end {
                let mut next = value;
                next.replace_range(start..end, "");
                input.set_value(next);
                input.set_selection(start, start);
                handled(true)
            } else {
                handled(false)
            }
        }
        InputEvent::TextInput(TextEvent::Commit(text)) => {
            input.set_preedit("");
            Some(input.handle_key(TextKey::Text(text), TextModifiers::default(), now_ms))
        }
        InputEvent::TextInput(TextEvent::Paste(text)) => {
            input.set_preedit("");
            Some(input.handle_key(TextKey::Paste(text), TextModifiers::default(), now_ms))
        }
        InputEvent::KeyPress { key, modifiers } => {
            let mods = TextModifiers {
                shift: modifiers.shift,
                ctrl: modifiers.control,
                alt: modifiers.alt,
                logo: modifiers.super_key,
            };
            if mods.ctrl
                && !mods.alt
                && !mods.logo
                && !mods.shift
                && matches!(key.as_str(), "u" | "U")
            {
                return if readline_shortcuts {
                    Some(input.handle_key(
                        TextKey::DeleteToLineStart,
                        TextModifiers::default(),
                        now_ms,
                    ))
                } else {
                    handled(input.clear(now_ms))
                };
            }
            if readline_shortcuts && !mods.logo {
                let binding = match (mods.ctrl, mods.alt, key.to_ascii_lowercase().as_str()) {
                    (true, false, "a") => Some((TextKey::Home, false)),
                    (true, false, "e") if !mods.shift => Some((TextKey::End, false)),
                    (true, false, "b") if !mods.shift => Some((TextKey::Left, false)),
                    (true, false, "f") if !mods.shift => Some((TextKey::Right, false)),
                    (true, false, "h") if !mods.shift => Some((TextKey::Backspace, false)),
                    (true, false, "d") if !mods.shift => Some((TextKey::Delete, false)),
                    (true, false, "k") if !mods.shift => Some((TextKey::DeleteToLineEnd, false)),
                    (true, false, "w") => Some((TextKey::Backspace, true)),
                    (false, true, "b") => Some((TextKey::Left, true)),
                    (false, true, "f") => Some((TextKey::Right, true)),
                    (false, true, "d") => Some((TextKey::Delete, true)),
                    _ => None,
                };
                if let Some((action, word)) = binding {
                    return Some(input.handle_key(
                        action,
                        TextModifiers {
                            ctrl: word,
                            shift: mods.shift && mods.alt,
                            ..Default::default()
                        },
                        now_ms,
                    ));
                }
            }
            let tkey = match key.as_str() {
                "BackSpace" | "Backspace" => TextKey::Backspace,
                "Delete" => TextKey::Delete,
                "Left" | "ArrowLeft" => TextKey::Left,
                "Right" | "ArrowRight" => TextKey::Right,
                "Up" | "ArrowUp" => TextKey::Up,
                "Down" | "ArrowDown" => TextKey::Down,
                "Home" => TextKey::Home,
                "End" => TextKey::End,
                "Return" | "Enter" | "KP_Enter" => TextKey::Enter,
                "Escape" => TextKey::Escape,
                "a" | "A" if mods.ctrl => TextKey::SelectAll,
                "c" | "C" if mods.ctrl => TextKey::Copy,
                "x" | "X" if mods.ctrl => TextKey::Cut,
                "z" | "Z" if mods.ctrl => {
                    if mods.shift {
                        TextKey::Redo
                    } else {
                        TextKey::Undo
                    }
                }
                "y" | "Y" if mods.ctrl => TextKey::Redo,
                _ => return None,
            };
            Some(input.handle_key(tkey, mods, now_ms))
        }
        _ => None,
    }
}

fn copy_for_auto_paste<T>(entry: Option<T>, copy_entry: impl FnOnce(T) -> bool) -> bool {
    entry.is_some_and(copy_entry)
}

pub(super) fn resolve_virtual_paste_shortcut(
    mode: kaze_config::config_types::ClipboardAutoPasteMode,
    is_image: bool,
) -> Option<kaze_wayland::shell_wl::virtual_keyboard_service::VirtualPasteShortcut> {
    use kaze_config::config_types::ClipboardAutoPasteMode;
    use kaze_wayland::shell_wl::virtual_keyboard_service::VirtualPasteShortcut;

    match mode {
        ClipboardAutoPasteMode::Off => None,
        ClipboardAutoPasteMode::Auto => Some(if is_image {
            VirtualPasteShortcut::CtrlV
        } else {
            VirtualPasteShortcut::CtrlShiftV
        }),
        ClipboardAutoPasteMode::CtrlV => Some(VirtualPasteShortcut::CtrlV),
        ClipboardAutoPasteMode::CtrlShiftV => Some(VirtualPasteShortcut::CtrlShiftV),
        ClipboardAutoPasteMode::ShiftInsert => Some(VirtualPasteShortcut::ShiftInsert),
    }
}

type ClipboardClassifyCache = (usize, u64, Option<[u8; 4]>, bool, bool, bool);

struct WallpaperSelection {
    connector: Option<String>,
    path: String,
    track_usage: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ClipboardId(Arc<[u8]>);

impl ClipboardId {
    fn resolve(
        &self,
        service: &kaze_wayland::shell_wl::clipboard_service::ClipboardService,
    ) -> Option<usize> {
        service
            .history()
            .iter()
            .position(|entry| Arc::ptr_eq(&self.0, &entry.data))
    }
}

#[derive(Clone, Debug)]
enum PendingClipboardOp {
    Copy(ClipboardId, bool),
    Ipc(
        crate::application_ui::ClipboardRequest,
        std::sync::mpsc::Sender<String>,
    ),
    CopyText(String),
    CopyLauncherText(String),
    CopyImagePng(Vec<u8>),
    RunImageAction(ClipboardId, String),
    TogglePin(ClipboardId),
    Delete(ClipboardId),
    ClearUnpinned,
    ClearAll,
    SetPaused(bool),
}

#[derive(Clone, Debug)]
enum PendingWallpaperFavoriteThemeOp {
    ThemeMode(String, kaze_config::config_types::ThemeMode),
    PaletteSource(String, kaze_config::config_types::PaletteSource),
    PaletteSelection(String, String),
}

fn expand_safe_local_clipboard_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 1024
        || trimmed.contains('\n')
        || trimmed.contains('\r')
        || trimmed.contains('\0')
    {
        return None;
    }
    let path = if let Some(rest) = trimmed.strip_prefix("~/") {
        let home = std::env::var_os("HOME")?;
        PathBuf::from(home).join(rest)
    } else if trimmed.starts_with('/') {
        PathBuf::from(trimmed)
    } else {
        return None;
    };
    let s = path.to_string_lossy();
    if s.starts_with("/mnt/")
        || s.starts_with("/net/")
        || s.starts_with("/media/")
        || (s.starts_with("/run/user/") && s.contains("/gvfs"))
    {
        return None;
    }
    path.exists().then_some(path)
}

type EyedropperOverlayState = (
    kaze_capture::ColorPickerOverlay,
    Vec<(String, u64, u32, u32)>,
    bool,
);
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RegionDragOwner {
    Mouse(u32),
    Touch,
}

pub(super) struct RegionOverlayState {
    pub(super) overlay: kaze_capture::ScreenshotRegionOverlay,
    pub(super) backdrop: Option<kaze_render::core::Texture>,
    pub(super) drag_owner: Option<RegionDragOwner>,
    pub(super) hovered_action: Option<kaze_capture::RegionOverlayAction>,
}
type WallpaperPaletteRx = std::sync::mpsc::Receiver<(
    String,
    ThemeStyle,
    Option<kaze_theme::palette::GeneratedPalette>,
    bool,
)>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingClipboardDelete {
    generation: u64,
    index: usize,
    entry: ClipboardEntry,
    meta: Option<ClipboardItemMeta>,
}

#[derive(PartialEq, Eq)]
enum ClipboardPreviewIdentity {
    Mirrored(ClipboardId, String),
    Text(u64),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ClipboardItemMeta {
    id: ClipboardId,
    mime: String,
    metadata: String,
    image_bytes: Option<Arc<[u8]>>,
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

fn normalize_shell_time_format(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "%H:%M";
    }
    if let Some(inner) = trimmed.strip_prefix("{:").and_then(|s| s.strip_suffix('}')) {
        let inner = inner.trim();
        return if inner.is_empty() { "%H:%M" } else { inner };
    }
    match trimmed {
        "12h" => "%I:%M %p",
        "24h" => "%H:%M",
        other => other,
    }
}

fn format_local_clock_with_format(raw_time: &str, raw_date: &str) -> (String, String) {
    let fmt = normalize_shell_time_format(raw_time);
    let formatted = kaze_core::time::time_format::format_local_time(fmt);
    let clock = if formatted.is_empty() {
        kaze_core::time::time_format::format_local_time("%H:%M")
    } else {
        formatted
    };
    let date_fmt = raw_date.trim();
    let date_out = if date_fmt.is_empty() {
        String::new()
    } else {
        kaze_core::time::time_format::format_local_time(date_fmt)
    };
    let date = if date_out.is_empty() {
        kaze_core::time::time_format::format_local_time("%a %b %d")
    } else {
        date_out
    };
    (clock, date)
}

#[derive(Clone)]
struct ActiveTrayMenu {
    item_id: String,
    menu_path: String,
    anchor_x: i32,
    anchor_y: i32,
    local_anchor_rect: Option<Rect>,
    output: Option<String>,
    serial: Option<u32>,
    from_dock: bool,
    view: TrayMenuView,
}

#[derive(Default)]
struct BarScrollAccum {
    target: Option<(usize, Option<String>)>,
    source: ScrollSource,
    delta: f32,
}

#[derive(Clone, Debug)]
struct ActiveScrollbarDrag {
    thumb_id: String,
    scrollbar: OverlayScrollbar,
    geometry: ScrollbarGeometry,
    max_offset: f32,
}

#[derive(Clone, Copy)]
struct PanelScrollHover {
    position: Point,
    in_view: Point,
}

#[derive(PartialEq, Eq)]
struct CalendarLinkTarget {
    date: (i32, u8, u8),
    source: String,
    id: String,
    start: i64,
    end: i64,
    title: String,
    location: String,
    url: String,
}

impl CalendarLinkTarget {
    fn url(event: &CalendarEvent) -> &str {
        if event.url.trim().is_empty() {
            event.web_url.trim()
        } else {
            event.url.trim()
        }
    }

    fn matches(&self, date: (i32, u8, u8), event: &CalendarEvent) -> bool {
        self.date == date
            && self.source == event.source_id
            && self.id == event.id
            && self.start == event.start
            && self.end == event.end
            && self.title == event.title
            && self.location == event.location
            && self.url == Self::url(event)
    }

    fn new(date: (i32, u8, u8), event: &CalendarEvent) -> Self {
        Self {
            date,
            source: event.source_id.clone(),
            id: event.id.clone(),
            start: event.start,
            end: event.end,
            title: event.title.clone(),
            location: event.location.clone(),
            url: Self::url(event).to_owned(),
        }
    }
}

#[derive(Clone)]
enum PanelItemKey {
    ThemeHub,
    CalendarDay((i32, u8)),
    CalendarLink(Arc<CalendarLinkTarget>),
    Clipboard(u64, usize),
    Wallpaper { path: String, favorite: bool },
    Unavailable,
}

#[derive(Clone)]
struct SetupWizardTouch {
    start: Point,
    last_y: f32,
    scrolling: bool,
}

#[derive(Clone)]
struct PressedTarget {
    panel_item: Option<PanelItemKey>,
    surface_id: String,
    button: u32,
    hit_id: String,
    rect: Rect,
}

enum NotificationSyncOp {
    SetDnd(bool),
    ClearAll,
    ClearHistory,
    RemoveHistory(u32),
    AddLocal(Box<Notification>),
    Dismiss(u32),
    MarkSeen,
}

#[derive(Clone, Debug)]
struct ToastDragState {
    notif_id: u32,
    surface_id: String,
    initial_hit: Option<String>,
    start_pos: Point,
    last_pos: Point,
    last_time: Instant,
    dx: f32,
    velocity_x: f32,
    dragging: bool,
}

pub struct ShellGuiState {
    pub style: ThemeStyle,
    pub bar_visible: bool,
    bar_visibility: HashMap<(String, Option<String>), bool>,
    panel_bar: Option<(String, usize)>,
    tray_bar: Option<(String, usize)>,
    pub dock_visible: bool,
    pub locked: bool,
    pub lock_confirmed: bool,
    lock_owns_dnd: bool,
    lock_supported: bool,
    lock_replies: Vec<std::sync::mpsc::Sender<String>>,
    lock_reply_deadline: Option<Instant>,
    pub lock_auth_generation: u64,
    pub active_workspace: i32,
    pub audio_volume: u8,
    pub audio_muted: bool,
    pub clock_text: String,
    pub date_text: String,
    pub clock_unix_seconds: i64,
    pub clock_utc_offset_secs: i64,
    pub panel_manager: PanelManager,
    pub launcher: LauncherPanel,
    pub control_center: ControlCenter,
    pub notifications: NotificationToast,
    pub calendar: CalendarPanel,
    pub clipboard: ClipboardPanel,
    pub wallpaper_panel: WallpaperPanel,
    pub osd: Osd,
    osd_content: Option<OsdContent>,
    osd_enabled_override: Option<bool>,
    osd_output: Option<String>,
    osd_layout_label: String,
    input_method: kaze_dbus::tray::fcitx_status::FcitxInputMethodTracker,
    media_volumes: HashMap<String, f64>,
    osd_media_player: String,
    brightness_outputs: Vec<BrightnessOutput>,
    pub overview: Overview,
    overview_selection_lost: bool,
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
    per_monitor_wallpapers: HashMap<String, String>,
    wallpaper_next_slide_at: Option<Instant>,
    wallpaper_slide_index: usize,
    cpu_percent: f32,
    ram_percent: f32,
    workspaces: Vec<Workspace>,
    active_window_title: String,
    running_windows: Vec<LiveWindow>,
    compositor_windows_synced: bool,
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
    pub settings_target_bar: Option<String>,
    pub settings_error: Option<String>,
    installed_plugins: Vec<String>,
    configurable_plugins: HashSet<String>,
    workspace_alerts: Vec<String>,
    pending_power_commands: Vec<LivePowerCommand>,
    last_panel_hits: Vec<HitRegion>,
    cc_sidebar_rect: Option<Rect>,
    cc_notification_scroll_max: Option<f32>,
    cc_network_scroll: Option<panels::ControlCenterScrollMetrics>,
    cc_weather_scroll: Option<panels::ControlCenterScrollMetrics>,
    rendered_panel: Option<PanelId>,
    panel_hover: Option<String>,
    panel_scroll_hover: Option<PanelScrollHover>,
    panel_slider: Option<HitRegion>,
    settings_page: Option<(SettingsTab, usize)>,
    settings_subtab: usize,
    settings_scroll: f32,
    settings_sidebar_scroll: f32,
    settings_rail_anchor: Option<(usize, u32)>,
    settings_rendered_size: Option<(u32, u32)>,
    settings_focus: Option<String>,
    settings_advanced: Option<bool>,
    settings_overridden_only: bool,
    clipboard_query: String,
    clipboard_filter: extras::ClipboardFilter,
    clipboard_metrics: extras::ClipboardMetrics,
    clipboard_scroll: f32,
    session_pending_entry: Option<parity_session::SessionEntry>,
    deferred_session_config: Option<kaze_config::config_types::ShellSessionConfig>,
    session_pending_power: Option<kaze_config::config_types::ShellSessionPowerConfig>,
    toast_dismiss: HashMap<String, (u32, Rect)>,
    audio_output_device: Option<String>,
    audio_input_device: Option<String>,
    hostname: String,
    wallpaper_sort_mode: usize,
    wallpaper_flatten: bool,
    wallpaper_state_path: Option<PathBuf>,
    wallpaper_favorites: HashSet<String>,
    wallpaper_favorites_only: bool,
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
    last_bar_exec_anchor: Option<(f32, f32, Instant)>,
    last_bar_exec_command: Option<(String, Instant)>,
    active_dmenu_source_command: Option<String>,
    pending_bar_exec_commands: Vec<String>,
    suppress_bar_exec_dmenu_until: Option<Instant>,
    polkit_cookie: Option<String>,
    polkit_uids: Vec<u32>,
    pending_volume: Option<u8>,
    pending_mute_toggle: bool,
    pending_mic_volume: Option<u8>,
    pending_mic_mute_toggle: bool,
    pending_brightness: Option<u8>,
    pending_launcher_query: Option<String>,
    pending_launcher_cache_clear: bool,
    pending_settings_patches: Vec<SettingsPatch>,
    pending_wallpaper_selections: Vec<WallpaperSelection>,
    pending_wallpaper_favorite_ops: Vec<(String, bool)>,
    pending_wallpaper_favorite_theme_ops: Vec<PendingWallpaperFavoriteThemeOp>,
    pending_accounts_avatar_sync: Option<String>,
    avatar_cache_dir_override: Option<PathBuf>,
    pending_notification_ops: Vec<NotificationSyncOp>,
    managed_notifications: HashSet<u32>,
    pending_workspace_switch: Option<String>,
    pending_focus_window: Option<String>,
    pending_close_window: Option<String>,
    pending_close_windows: Vec<String>,
    pending_workspace_alerts: Vec<String>,
    pending_media_net: Vec<LiveMediaNetCommand>,
    pending_screenshot: Option<String>,
    pending_screenshot_delay_ms: u64,
    password_verifier: fn(&str) -> Result<bool, String>,
    session_executor: fn(SessionAction) -> Result<(), String>,
    session_runner: Box<dyn Fn(SessionAction) -> Result<(), String> + Send + Sync>,
    pub motion: crate::motion::ShellMotion,
    last_panel_spec: Option<SurfaceSpec>,
    last_panel_scene: Option<Scene>,
    last_wallpaper_scenes: HashMap<String, Scene>,
    wallpaper_pending: bool,
    settings_window_size: Option<(u32, u32)>,
    pending_tray_commands: Vec<LiveTrayCommand>,
    active_tray_menu: Option<ActiveTrayMenu>,
    desktop_widgets: DesktopWidgetsHost,
    hot_corner_armed: Option<(HotCornerEdge, Instant)>,
    hot_corner_triggered: Option<HotCornerEdge>,
    setup_wizard: SetupWizard,
    wizard_wallpaper_colors: bool,
    plugin_layer_title: String,
    plugin_layer_tree: Option<UiTreeNode>,
    confirm_dialog: Option<(ConfirmDialog, String)>,
    notification_history: Vec<Notification>,
    notification_unread_count: u32,
    notification_panel_latch: bool,
    screenshots_available: bool,
    lock_keys_available: bool,
    plugin_widget_specs: std::collections::BTreeMap<String, PluginWidgetSpec>,
    plugin_widget_outputs: std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<String, PluginWidgetSnapshot>,
    >,
    hovered_toast_id: Option<u32>,
    toast_hover_hit: Option<(u32, String)>,
    toast_drag: Option<ToastDragState>,
    toast_expanded_ids: HashSet<u32>,
    toast_expanded_groups: HashSet<String>,
    toast_scroll_accum: HashMap<u32, (f32, Instant)>,
    keyboard_layout: String,
    layout_count: usize,
    windows_known: bool,
    native_overview: bool,
    pending_close_overview: bool,
    layout_initialized: bool,
    caps_lock: bool,
    num_lock: bool,
    scroll_lock: bool,
    lock_keys_initialized: bool,
    osd_lock_key: kaze_shell_panels::parity_extras::LockKey,
    osd_privacy_device: kaze_shell_panels::parity_extras::PrivacyDevice,
    media_net_initialized: bool,
    tooltip_candidate: Option<(String, Rect, Instant)>,
    tooltip_hide_deadline: Option<Instant>,
    tooltip_shown: Option<(String, Rect)>,
    tooltip_from_dock: bool,
    tooltip_hover_bar: Option<(String, usize)>,
    tooltip_visible_bar: Option<(String, usize)>,
    cc_scroll: f32,
    cc_sidebar_scroll: f32,
    desktop_entries_mtime: Option<SystemTime>,
    audio_streams: Vec<LiveAudioStream>,
    privacy_mic: bool,
    privacy_camera: bool,
    privacy_screen: bool,
    privacy_mic_apps: Vec<String>,
    privacy_camera_apps: Vec<String>,
    privacy_screen_apps: Vec<String>,
    network_connected: bool,
    network_kind: String,
    network_ssid: String,
    network_signal: u8,
    network_vpn: bool,
    access_points: Vec<LiveAccessPoint>,
    vpns: Vec<LiveVpn>,
    bluetooth_discoverable: bool,
    bluetooth_scanning: bool,
    bluetooth_devices: Vec<LiveBluetoothDevice>,
    media_player: String,
    media_players: Vec<String>,
    media_art_path: Option<String>,
    media_shuffle: bool,
    media_loop: String,
    power_profiles: Vec<String>,
    battery_time_remaining: String,
    battery_details: String,
    cc_notification_period: panels::NotificationPeriod,
    cc_screen_time_range: usize,
    pending_audio_ops: Vec<PendingAudioOp>,
    pending_clipboard_ops: Vec<PendingClipboardOp>,
    pending_usage_record: Option<(String, String)>,
    launcher_copy: Option<(String, String, String)>,
    launcher_section: usize,
    launcher_sort_by_usage: bool,
    clipboard_meta: Vec<ClipboardItemMeta>,
    clipboard_preview_scroll: f32,
    rendered_clipboard_preview: Option<ClipboardPreviewIdentity>,
    clipboard_cursor: usize,
    clipboard_paused: bool,
    owned_clipboard_selection: Option<Option<String>>,
    clipboard_selected_classify: Option<ClipboardClassifyCache>,
    switcher_shortcut: WindowSwitcherShortcutState,
    switcher_scope: String,
    switcher_suppress_ctrl_release: bool,
    window_mru: Vec<String>,
    ui_started_at: Instant,
    tray_meta: Vec<LiveTrayItem>,
    tray_menu_hovered: Option<usize>,
    tray_menu_keyboard_focus: bool,
    tray_menu_scroll: f32,
    toast_hits: HashMap<String, (u32, Vec<HitRegion>)>,
    pending_notif_actions: Vec<(u32, String, String, String)>,
    clipboard_editor: ClipboardEditorState,
    calendar_agenda_scroll: f32,
    calendar_agenda_max: f32,
    rendered_calendar_links: HashMap<usize, Arc<CalendarLinkTarget>>,
    last_date_key: String,
    audio_initialized: bool,
    live_mode: bool,
    polkit_icon_name: String,
    polkit_prompt: String,
    polkit_challenge: String,
    polkit_authenticating: bool,
    polkit_agent_enabled: bool,
    polkit_return_panel: Option<PanelId>,
    pending_bar_ops: Vec<PendingBarOp>,
    pending_export_config: bool,
    pending_lock_password: Option<ScrubbedSecret>,
    lock_started_boottime_secs: Option<u64>,
    lock_grace_revoked: bool,
    lock_last_pointer_pos: Option<Point>,
    pending_suspend_after_lock: bool,
    pending_suspend_action: Option<SessionAction>,
    lock_output_sizes: HashMap<String, (u32, u32)>,
    session_selected_idx: usize,
    session_countdown: Option<(usize, Instant, f64)>,
    settings_overridden_paths: Vec<String>,
    settings_renameable_bars: HashSet<String>,
    settings_expanded_groups: Option<Vec<usize>>,
    pending_settings_clears: Vec<String>,
    pending_toplevel_move: bool,
    color_picker_state: parity_session::ColorPickerState,
    settings_menu_open: bool,
    pending_settings_reset: Option<PendingSettingsReset>,
    clipboard_storage: String,
    notification_storage: String,
    storage_confirm: Option<&'static str>,
    storage_action: Option<StorageAction>,
    storage_error: Option<(HistoryKind, String)>,
    settings_subview: u8,
    settings_search_input: TextInput,
    settings_text_input: Option<(String, TextInput)>,
    settings_scrollbar_drag: parity_session::SettingsScrollbarDrag,
    settings_sidebar_drag: parity_session::SettingsScrollbarDrag,
    setup_palette: String,
    setup_file_dialog_open: bool,
    setup_file_dialog_dir: String,
    setup_file_dialog_entries: Vec<String>,
    setup_file_dialog_selected: Option<usize>,
    setup_file_dialog_grid: bool,
    setup_file_dialog_scroll: f32,
    setup_wizard_body: parity_session::SetupWizardBodyScroll,
    setup_wizard_touch: Option<SetupWizardTouch>,
    pending_eyedropper_capture: bool,
    eyedropper_overlay: Option<EyedropperOverlayState>,
    pending_region_capture: bool,
    pending_region_post_capture: Option<PendingRegionPostCapture>,
    pending_region_geom_tx: Option<std::sync::mpsc::Sender<String>>,
    region_overlay: Option<RegionOverlayState>,
    screen_capture: ScreenCaptureCoordinator,
    last_region_rect: Option<kaze_capture::screenshot_geometry::LogicalRect>,
    pin_overlay: Option<PinOverlayState>,
    pin_trim_pending: bool,
    current_modifiers: kaze_ui::input::Modifiers,
    capture_job_tx: std::sync::mpsc::Sender<CaptureJobResult>,
    capture_job_rx: std::sync::mpsc::Receiver<CaptureJobResult>,
    optimizer: optimizer::OptimizerState,
    keybinds_load_gen: u64,
    vm_hub_load_gen: u64,
    drawn_wallpaper_outputs: HashSet<String>,
    display_status: Option<(String, String)>,
    island_activities: std::collections::BTreeMap<String, String>,
    recording_started_at: Option<Instant>,
    recording_last_secs: Option<u64>,
    focus_timer: FocusTimerState,
    cc_timer_dnd: bool,
    osd_absorbed_active: bool,
    fullscreen_active: bool,
    active_submap: String,
    bar_peek_forced: bool,
    compositor_detected: String,
    compositor_socket_connected: bool,
    last_settings_target: Option<String>,
    layout_preset_index: usize,
    last_panel_monitor: (u32, u32),
    battery_hook_state: kaze_hooks::battery_hook_state::BatteryHookState,
    pending_blocking_session: Option<(kaze_hooks::HookKind, SessionAction)>,
    wallpaper_palette_rx: Option<WallpaperPaletteRx>,
    async_tex_cache: kaze_render::core::async_cache::AsyncTextureCache,
    pending_theme_templates: Option<(Option<kaze_theme::palette::GeneratedPalette>, bool)>,
    theme_initialized: bool,
    setup_wizard_checked: bool,
    pending_mark_setup_complete: bool,
    pending_config_reload: bool,
    pending_dpms: Option<bool>,
    pending_layout_cycle: bool,
    pending_gamma_sync: bool,
    pending_hooks: Vec<(kaze_hooks::HookKind, Vec<(String, String)>)>,
    focused_output: Option<String>,
    output_sizes: HashMap<String, (u32, u32)>,
    nightlight_kelvin: Option<i32>,
    last_config_problem: Option<String>,
    screensaver_inhibited: bool,
    clipboard_preedit: String,
    settings_preedit: String,
    tray_submenu_path: Vec<usize>,
    tray_submenu_hovered: Vec<Option<usize>>,
    tray_submenu_scroll: Vec<f32>,
    use_focus_grab: bool,
    render_telemetry: kaze_shell_wayland::RenderTelemetry,
    switcher_thumbnails: HashMap<String, kaze_render::core::Texture>,
    pending_switcher_capture: bool,
    annotation_overlay: Option<kaze_capture::annotation_overlay::AnnotationOverlay>,
    annotation_touch_capture: bool,
    annotation_preview: Option<kaze_render::core::Texture>,
    annotation_preview_dirty: bool,
    pending_annotation_capture: bool,
    easyeffects: EasyEffectsService,
    monitor_displays: Vec<BrightnessDisplay>,
    pending_monitor_refresh: bool,
    pending_monitor_brightness: Vec<(String, f32)>,
    dirty_surfaces: HashSet<String>,
    dirty_all: bool,
    click_on_release: bool,
    pressed_target: Option<PressedTarget>,
    active_scrollbar: Option<ActiveScrollbarDrag>,
    last_slider_commit_at: Option<Instant>,
    slider_dirty_pending: bool,
    bar_scroll_accum: HashMap<String, BarScrollAccum>,
    primary_bar_output: Option<String>,
    bar_caches: HashMap<String, CachedBarEntry>,
    bar_hover_by_output: HashMap<String, Point>,
    bar_auto_hide_by_output: HashMap<String, AutoHideController>,
    dock_hover_by_output: HashMap<String, Point>,
    dock_auto_hide_by_output: HashMap<String, AutoHideController>,
    last_auto_hide_tick: Option<Instant>,
    dock_drag_press: Option<DockDragPress>,
    dock_context_menu: Option<(String, Vec<DockContextMenuEntry>)>,
    tooltip_output: Option<String>,
    panel_keyboard_relax_at: Option<(PanelId, Instant)>,
    panel_keyboard_relaxed: bool,
    panel_blur_rect: Option<(i32, i32, i32, i32, f32)>,
    dock_blur_rect: Option<(i32, i32, i32, i32, f32)>,
    uptime_cached: String,
    uptime_cached_at: Option<Instant>,
    clipboard_tex_cache: HashMap<u64, kaze_render::core::Texture>,
    clipboard_tex_order: VecDeque<u64>,
    wallpaper_scan_rx: Option<std::sync::mpsc::Receiver<Vec<WallpaperEntry>>>,
    wallpaper_scan_wakeup: Option<Arc<dyn Fn() + Send + Sync>>,
    toast_paused_remaining: HashMap<u32, Duration>,
    toast_outputs: HashMap<u32, String>,
    last_input_serial: Option<u32>,
    all_output_rects: Vec<(String, OutputRect)>,
    pending_minimize_window: Option<String>,
    taskbar_pinned_apps: Vec<String>,
    cc_audio_menu: Option<CcAudioMenu>,
    cc_network_prompt: Option<CcNetworkPrompt>,
    cc_bluetooth_pairing: Option<CcBluetoothPairing>,
    cc_expanded_notifications: HashSet<u32>,
    cc_collapsed_notification_apps: HashSet<String>,
    cc_cal_year: i32,
    cc_cal_month: u8,
    cc_cal_today: Option<u8>,
    cc_cal_selected_day: Option<u8>,
    cc_cal_show_hidden_past: bool,
    cc_weather_forecast_mode: usize,
    cc_weather_refresh_requested: bool,
    cc_weather_location: String,
    cc_weather_glyph: String,
    cc_weather_feels_like: String,
    cc_weather_humidity: String,
    cc_weather_wind: String,
    cc_weather_temp: String,
    cc_weather_desc: String,
    cc_weather_daily: Vec<(String, String, String, String)>,
    cc_weather_hourly: Vec<(String, String, String, String)>,
    cc_screen_time_total: String,
    cc_screen_time_apps: Vec<(String, String, String, f32)>,
    cc_screen_time_bars: Vec<(String, f32)>,
    cc_screen_time_refresh: bool,
    cc_last_focused_app: Option<(String, String)>,
    modems: Vec<LiveModem>,
    bluetooth_scan_started_at: Option<Instant>,
    network_scanning: bool,
    network_scan_started_at: Option<Instant>,
    media_position_us: i64,
    media_seek_preview_us: Option<i64>,
    media_length_us: i64,
    media_track_id: Option<String>,
    media_art_url: Option<String>,
    media_position_synced_at: Option<Instant>,
    media_spectrum: Vec<f32>,
    spectrum_listening: bool,
    battery_health_percent: Option<u8>,
    battery_cycles: Option<u32>,
    charge_threshold_supported: bool,
    charge_threshold_enabled: bool,
    charge_threshold_percent: Option<u8>,
    battery_sysfs_path: Option<String>,
    peripheral_batteries: Vec<LivePeripheralBattery>,
    performance_inhibited: String,
    keyboard_backlight_level: i32,
    keyboard_backlight_max: i32,
    keyboard_backlight_available: bool,
    cpu_history: VecDeque<f32>,
    cpu_cores: Vec<f32>,
    ram_history: VecDeque<f32>,
    gpu_history: VecDeque<f32>,
    gpu_percent: Option<f32>,
    gpu_temp_c: Option<f32>,
    gpu_vram_detail: String,
    cpu_temp_c: Option<f32>,
    cpu_freq_ghz: Option<f32>,
    ram_detail: String,
    swap_percent: Option<f32>,
    load_avg: String,
    net_rx_rate: String,
    net_tx_rate: String,
    net_rx_bps: Option<f64>,
    net_tx_bps: Option<f64>,
    active_workspace_by_output: HashMap<String, i32>,
    sys_disks: Vec<(String, f32, String)>,
    top_processes: Vec<(u32, String, f32, u64)>,
    top_processes_all: Vec<(u32, String, f32, u64)>,
    top_process_starttimes: HashMap<u32, u64>,
    process_sort_ram: bool,
    proc_prev_ticks: HashMap<u32, u64>,
    proc_prev_total_ticks: u64,
    proc_last_sampled_at: Option<Instant>,
    last_sysmon_history_at: Option<Instant>,
    capture_recording_active: bool,
    capture_recording_label: String,
    capture_sharing_active: bool,
    capture_sharing_label: String,
    theme_hub_tab: extras::ThemeHubTab,
    theme_hub_scroll: f32,
    theme_hub_active_style: String,
    theme_hub_palettes: Vec<(String, String, String, [[f32; 3]; 6])>,
    theme_hub_input: TextInput,
    theme_hub_selected: Option<usize>,
    keybinds_items: Vec<(String, String, String)>,
    keybinds_input: TextInput,
    keybinds_group: Option<String>,
    keybinds_selected: Option<usize>,
    keybinds_status: String,
    keybinds_scroll: f32,
    vm_running_count: u32,
    vm_status_detail: String,
    vm_hub_tab: extras::VmHubTab,
    vm_hub_items: Vec<crate::live_features::VmLauncherEntry>,
    vm_hub_kvm_ready: bool,
    vm_hub_cli_available: bool,
    vm_hub_status: String,
    vm_hub_armed_delete: Option<String>,
    vm_hub_snaps_vm: Option<String>,
    vm_hub_snaps_loading: bool,
    vm_hub_snaps: Vec<crate::live_features::VmSnapshotEntry>,
    vm_hub_snaps_gen: u64,
    vm_hub_armed_snap_delete: Option<String>,
    vm_hub_preset: extras::VmSizePreset,
    vm_hub_name_input: TextInput,
    vm_hub_scroll: f32,
    avatar_file_dialog: Option<kaze_shell_session::dialogs::FileDialog>,
    audio_sinks: Vec<LiveAudioDevice>,
    audio_sources: Vec<LiveAudioDevice>,
    cc_screen_time_synced_app: Option<(String, String)>,
    avatar_dialog_filter: TextInput,
    avatar_dialog_selected: Option<usize>,
    avatar_dialog_grid: bool,
    avatar_dialog_scroll: f32,
    cc_keyboard_focused_hit: Option<String>,
    cc_tab_hits_stale: bool,
    clipboard_generation: u64,
    clipboard_revision: Option<u64>,
    clipboard_confirm_delete: Option<PendingClipboardDelete>,
    clipboard_confirm_clear: Option<u64>,
    pending_clipboard_auto_paste: bool,
    toast_reply_state: Option<(u32, TextInput, String)>,
    wallpaper_monitor_menu_open: bool,
    wallpaper_palette_menu_open: bool,
    wallpaper_color_picker_open: bool,
    wallpaper_target_monitor: String,
    wallpaper_subdir: Option<PathBuf>,
    wallpaper_dirs: HashSet<String>,
    wallpaper_shuffle_state: WallpaperShuffleState,
    switcher_grid_row: usize,
    switcher_hits_stale: bool,
    workspace_outputs: HashMap<i32, String>,
    launcher_context_menu_index: Option<usize>,
    launcher_context_scroll: ScrollState,
    launcher_drag_source: Option<usize>,
    launcher_reorder_target: Option<usize>,
    cc_reply_state: Option<(u32, TextInput, String)>,
    launcher_usage: kaze_launcher::usage_tracker::UsageTracker,
    launcher_dmenu_overview: Vec<(String, String, String, String, String)>,
    pending_dmenu_activate: Option<(String, String, bool)>,
    overview_capture: kaze_shell_panels::overview::OverviewLauncherCapture,
    minimized_windows: HashSet<String>,
    lockscreen_widgets_editing: bool,
    focus_grab_transition_grace_until: Option<Instant>,
}

fn theme_style_with_wallpaper(
    config: &kaze_config::config_types::Config,
    wallpaper_path: Option<&str>,
) -> (ThemeStyle, bool) {
    let (mut style, _, dark) =
        LiveFeatures::resolve_theme_style_with_wallpaper(config, wallpaper_path);
    if config.accessibility.font_scale.is_finite() && config.accessibility.font_scale > 0.0 {
        style.typography_scale = config.accessibility.font_scale.clamp(0.5, 2.5);
    }
    (style, dark)
}

impl Default for ShellGuiState {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellGuiState {
    pub fn new() -> Self {
        let clock_unix_seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let clock_utc_offset_secs = local_utc_offset_secs(clock_unix_seconds);
        let (capture_tx, capture_rx) = std::sync::mpsc::channel();
        let config_service = ConfigService::with_watch(ConfigPaths::from_environment(), false).ok();
        let config = config_service
            .as_ref()
            .map(|service| service.config().clone())
            .unwrap_or_default();
        let (clock_text, date_text) =
            format_local_clock_with_format(&config.shell.time_format, &config.shell.date_format);
        static I18N_INIT: std::sync::Once = std::sync::Once::new();
        I18N_INIT.call_once(|| {
            crate::shell_identity::shell_application_identity();
        });
        if let Ok(mut i18n) = kaze_core::i18n::i18n_service::Service::instance().write() {
            i18n.init(&config.shell.lang);
        }
        let hostname = std::fs::read_to_string("/proc/sys/kernel/hostname")
            .unwrap_or_default()
            .trim()
            .to_owned();
        let wallpaper_path = config_service
            .as_ref()
            .map(|service| service.wallpaper().default_wallpaper_path(None).to_owned())
            .filter(|path| is_solid_color_spec(path) || Path::new(path).is_file());
        let sources = DesktopSources::from_environment();
        let desktop_entries_mtime = desktop_dirs_latest_mtime(&sources);
        let effective_lang = if config.shell.lang.trim().is_empty() {
            std::env::var("LANG").unwrap_or_default()
        } else {
            config.shell.lang.clone()
        };
        let desktop_entries = sources.scan(&effective_lang);
        let icon_paths = HashMap::new();
        let mut launcher = launcher_panel_for(&desktop_entries, &icon_paths);
        launcher.columns = launcher_grid_columns(&config);
        let pinned_apps = config.dock.pinned.clone();
        let taskbar_pinned_apps = config
            .widgets
            .get("taskbar")
            .and_then(|w| w.find_setting("pinned"))
            .and_then(|v| v.as_strings())
            .map(|s| s.to_vec())
            .unwrap_or_default();
        let (style, initial_dark) = theme_style_with_wallpaper(&config, None);
        let bar_cfg = config.bars.first();
        let bar_visible = true;
        let bar_height = bar_cfg.map_or(38, |bar| {
            kaze_config::schema::ranges::bar_thickness(bar.thickness) as u32
        });
        let bar_margin_edge = bar_cfg.map_or(0, |bar| bar.margin_edge.max(0));
        let bar_margin_ends = bar_cfg.map_or(0, |bar| bar.margin_ends.value.max(0));
        let bar_bg_opacity = bar_cfg.map_or(0.92, |bar| bar.background_opacity);
        let bar_floating_islands = bar_cfg.is_some_and(|bar| {
            bar.background_opacity < 0.05 || !bar.widget_capsule_groups.is_empty()
        });
        let dock_visible = if config_service.is_some() {
            config.dock.enabled
        } else {
            true
        };
        let initial_overridden_paths = config_service
            .as_ref()
            .map(|service| service.overridden_paths())
            .unwrap_or_default();
        let initial_renameable_bars = config_service
            .as_ref()
            .map(|service| service.override_only_bars())
            .unwrap_or_default();
        let initial_polkit_enabled = config.shell.polkit_agent;
        let setup_palette = config.theme.builtin_palette.clone();
        let color_picker_state = parity_session::ColorPickerState {
            theme: parity_session::control_theme_from_config(&config),
            ..parity_session::ColorPickerState::default()
        };
        let mut wallpaper_panel = WallpaperPanel::new();
        wallpaper_panel.fill_mode = config.wallpaper.fill_mode.as_str().to_owned();
        let wallpaper_favorites: HashSet<String> = config_service
            .as_ref()
            .map(|service| {
                service
                    .wallpaper()
                    .favorites
                    .iter()
                    .map(|fav| fav.path.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut wallpaper_shuffle_state = WallpaperShuffleState::default();
        wallpaper_shuffle_state.favorites = wallpaper_favorites.clone();
        let mut state = Self {
            style,
            bar_visible,
            bar_visibility: HashMap::new(),
            panel_bar: None,
            tray_bar: None,
            dock_visible,
            locked: false,
            lock_confirmed: false,
            lock_owns_dnd: false,
            lock_supported: false,
            lock_replies: Vec::new(),
            lock_reply_deadline: None,
            lock_auth_generation: 0,
            active_workspace: 0,
            audio_volume: 0,
            audio_muted: false,
            clock_text,
            date_text,
            clock_unix_seconds,
            clock_utc_offset_secs,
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
            wallpaper_panel,
            osd: Osd::new(OsdKind::Volume, 0.5, Duration::ZERO),
            osd_content: None,
            osd_enabled_override: None,
            osd_output: None,
            osd_layout_label: String::new(),
            input_method: Default::default(),
            media_volumes: HashMap::new(),
            osd_media_player: String::new(),
            brightness_outputs: Vec::new(),
            overview_selection_lost: false,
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
            per_monitor_wallpapers: config_service
                .as_ref()
                .map(|service| {
                    service
                        .wallpaper()
                        .monitor_paths
                        .clone()
                        .into_iter()
                        .collect()
                })
                .unwrap_or_default(),
            wallpaper_next_slide_at: None,
            wallpaper_slide_index: 0,
            cpu_percent: 0.0,
            ram_percent: 0.0,
            workspaces: Vec::new(),
            active_window_title: String::new(),
            running_windows: Vec::new(),
            compositor_windows_synced: false,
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
            dark_mode: initial_dark,
            theme_initialized: false,
            settings_target_widget: None,
            settings_target_bar: None,
            settings_error: None,
            installed_plugins: Vec::new(),
            configurable_plugins: HashSet::new(),
            workspace_alerts: Vec::new(),
            pending_power_commands: Vec::new(),
            last_panel_hits: Vec::new(),
            cc_sidebar_rect: None,
            cc_notification_scroll_max: None,
            cc_network_scroll: None,
            cc_weather_scroll: None,
            rendered_panel: None,
            panel_hover: None,
            panel_scroll_hover: None,
            panel_slider: None,
            settings_page: None,
            settings_subtab: 0,
            settings_scroll: 0.0,
            settings_sidebar_scroll: 0.0,
            settings_rail_anchor: None,
            settings_rendered_size: None,
            settings_focus: None,
            settings_advanced: None,
            settings_overridden_only: false,
            clipboard_query: String::new(),
            clipboard_filter: extras::ClipboardFilter::All,
            clipboard_metrics: extras::ClipboardMetrics::default(),
            clipboard_scroll: 0.0,
            session_pending_entry: None,
            deferred_session_config: None,
            session_pending_power: None,
            toast_dismiss: HashMap::new(),
            audio_output_device: None,
            audio_input_device: None,
            hostname,
            wallpaper_sort_mode: 0,
            wallpaper_flatten: false,
            wallpaper_state_path: None,
            wallpaper_favorites,
            wallpaper_favorites_only: false,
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
            last_bar_exec_anchor: None,
            last_bar_exec_command: None,
            active_dmenu_source_command: None,
            pending_bar_exec_commands: Vec::new(),
            suppress_bar_exec_dmenu_until: None,
            polkit_cookie: None,
            polkit_uids: Vec::new(),
            pending_volume: None,
            pending_mute_toggle: false,
            pending_mic_volume: None,
            pending_mic_mute_toggle: false,
            pending_brightness: None,
            pending_launcher_query: None,
            pending_launcher_cache_clear: false,
            pending_settings_patches: Vec::new(),
            pending_wallpaper_selections: Vec::new(),
            pending_wallpaper_favorite_ops: Vec::new(),
            pending_wallpaper_favorite_theme_ops: Vec::new(),
            pending_accounts_avatar_sync: None,
            avatar_cache_dir_override: None,
            pending_notification_ops: Vec::new(),
            managed_notifications: HashSet::new(),
            pending_workspace_switch: None,
            pending_focus_window: None,
            pending_close_window: None,
            pending_close_windows: Vec::new(),
            pending_workspace_alerts: Vec::new(),
            pending_media_net: Vec::new(),
            pending_screenshot: None,
            pending_screenshot_delay_ms: 0,
            password_verifier: live_session::verify_user_password,
            session_executor: live_session::run_session_action,
            session_runner: Box::new(live_session::run_session_action),
            motion: crate::motion::ShellMotion::new(),
            last_panel_spec: None,
            last_panel_scene: None,
            last_wallpaper_scenes: HashMap::new(),
            wallpaper_pending: false,
            settings_window_size: None,
            pending_tray_commands: Vec::new(),
            active_tray_menu: None,
            desktop_widgets: DesktopWidgetsHost::default(),
            hot_corner_armed: None,
            hot_corner_triggered: None,
            setup_wizard: SetupWizard::default(),
            wizard_wallpaper_colors: false,
            plugin_layer_title: String::new(),
            plugin_layer_tree: None,
            confirm_dialog: None,
            notification_history: Vec::new(),
            notification_unread_count: 0,
            notification_panel_latch: false,
            screenshots_available: true,
            lock_keys_available: true,
            plugin_widget_specs: std::collections::BTreeMap::new(),
            plugin_widget_outputs: std::collections::BTreeMap::new(),
            hovered_toast_id: None,
            toast_hover_hit: None,
            toast_drag: None,
            toast_expanded_ids: HashSet::new(),
            toast_expanded_groups: HashSet::new(),
            toast_scroll_accum: HashMap::new(),
            keyboard_layout: String::new(),
            layout_count: 0,
            windows_known: false,
            native_overview: false,
            pending_close_overview: false,
            layout_initialized: false,
            caps_lock: false,
            num_lock: false,
            scroll_lock: false,
            lock_keys_initialized: false,
            osd_lock_key: kaze_shell_panels::parity_extras::LockKey::Caps,
            osd_privacy_device: kaze_shell_panels::parity_extras::PrivacyDevice::Microphone,
            media_net_initialized: false,
            tooltip_candidate: None,
            tooltip_hide_deadline: None,
            tooltip_shown: None,
            tooltip_from_dock: false,
            tooltip_hover_bar: None,
            tooltip_visible_bar: None,
            cc_scroll: 0.0,
            cc_sidebar_scroll: 0.0,
            desktop_entries_mtime,
            audio_streams: Vec::new(),
            privacy_mic: false,
            privacy_camera: false,
            privacy_screen: false,
            privacy_mic_apps: Vec::new(),
            privacy_camera_apps: Vec::new(),
            privacy_screen_apps: Vec::new(),
            network_connected: false,
            network_kind: String::new(),
            network_ssid: String::new(),
            network_signal: 0,
            network_vpn: false,
            access_points: Vec::new(),
            vpns: Vec::new(),
            bluetooth_discoverable: false,
            bluetooth_scanning: false,
            bluetooth_devices: Vec::new(),
            media_player: String::new(),
            media_players: Vec::new(),
            media_art_path: None,
            media_shuffle: false,
            media_loop: String::new(),
            power_profiles: Vec::new(),
            battery_time_remaining: String::new(),
            battery_details: String::new(),
            cc_notification_period: panels::NotificationPeriod::All,
            cc_screen_time_range: 0,
            pending_audio_ops: Vec::new(),
            pending_clipboard_ops: Vec::new(),
            pending_usage_record: None,
            launcher_copy: None,
            launcher_section: 0,
            launcher_sort_by_usage: false,
            clipboard_meta: Vec::new(),
            clipboard_preview_scroll: 0.0,
            rendered_clipboard_preview: None,
            clipboard_cursor: 0,
            clipboard_paused: false,
            owned_clipboard_selection: None,
            clipboard_selected_classify: None,
            switcher_shortcut: WindowSwitcherShortcutState::default(),
            switcher_scope: String::new(),
            switcher_suppress_ctrl_release: false,
            window_mru: Vec::new(),
            ui_started_at: Instant::now(),
            tray_meta: Vec::new(),
            tray_menu_hovered: None,
            tray_menu_keyboard_focus: false,
            tray_menu_scroll: 0.0,
            toast_hits: HashMap::new(),
            pending_notif_actions: Vec::new(),
            clipboard_editor: ClipboardEditorState::default(),
            calendar_agenda_scroll: 0.0,
            calendar_agenda_max: 0.0,
            rendered_calendar_links: HashMap::new(),
            last_date_key: format_local_time("%Y-%m-%d"),
            audio_initialized: false,
            live_mode: false,
            polkit_icon_name: String::new(),
            polkit_prompt: "Password:".to_owned(),
            polkit_challenge: String::new(),
            polkit_authenticating: false,
            polkit_agent_enabled: initial_polkit_enabled,
            polkit_return_panel: None,
            pending_bar_ops: Vec::new(),
            pending_export_config: false,
            pending_lock_password: None,
            lock_started_boottime_secs: None,
            lock_grace_revoked: false,
            lock_last_pointer_pos: None,
            pending_suspend_after_lock: false,
            pending_suspend_action: None,
            lock_output_sizes: HashMap::new(),
            session_selected_idx: 0,
            session_countdown: None,
            settings_overridden_paths: initial_overridden_paths,
            settings_renameable_bars: initial_renameable_bars,
            settings_expanded_groups: None,
            pending_settings_clears: Vec::new(),
            pending_toplevel_move: false,
            color_picker_state,
            settings_menu_open: false,
            pending_settings_reset: None,
            clipboard_storage: "Unavailable".into(),
            notification_storage: "Unavailable".into(),
            storage_confirm: None,
            storage_action: None,
            storage_error: None,
            settings_subview: 0,
            settings_search_input: TextInput::new(""),
            settings_text_input: None,
            settings_scrollbar_drag: parity_session::SettingsScrollbarDrag::default(),
            settings_sidebar_drag: parity_session::SettingsScrollbarDrag::default(),
            setup_palette,
            setup_file_dialog_open: false,
            setup_file_dialog_dir: String::new(),
            setup_file_dialog_entries: Vec::new(),
            setup_file_dialog_selected: None,
            setup_file_dialog_grid: true,
            setup_file_dialog_scroll: 0.0,
            setup_wizard_body: parity_session::SetupWizardBodyScroll::default(),
            setup_wizard_touch: None,
            pending_eyedropper_capture: false,
            eyedropper_overlay: None,
            pending_region_capture: false,
            pending_region_post_capture: None,
            pending_region_geom_tx: None,
            region_overlay: None,
            screen_capture: ScreenCaptureCoordinator::new(),
            last_region_rect: None,
            pin_overlay: None,
            pin_trim_pending: false,
            current_modifiers: kaze_ui::input::Modifiers::default(),
            capture_job_tx: capture_tx,
            capture_job_rx: capture_rx,
            optimizer: optimizer::OptimizerState::new(),
            keybinds_load_gen: 0,
            vm_hub_load_gen: 0,
            drawn_wallpaper_outputs: HashSet::new(),
            display_status: None,
            island_activities: std::collections::BTreeMap::new(),
            recording_started_at: None,
            recording_last_secs: None,
            focus_timer: FocusTimerState::Idle,
            cc_timer_dnd: true,
            osd_absorbed_active: false,
            fullscreen_active: false,
            active_submap: String::new(),
            bar_peek_forced: false,
            compositor_detected: String::new(),
            compositor_socket_connected: false,
            last_settings_target: None,
            layout_preset_index: 0,
            last_panel_monitor: (1920, 1080),
            battery_hook_state: kaze_hooks::battery_hook_state::BatteryHookState::new(),
            pending_blocking_session: None,
            wallpaper_palette_rx: None,
            async_tex_cache: kaze_render::core::async_cache::AsyncTextureCache::new(),
            pending_theme_templates: None,
            setup_wizard_checked: false,
            pending_mark_setup_complete: false,
            pending_config_reload: false,
            pending_dpms: None,
            pending_layout_cycle: false,
            pending_gamma_sync: true,
            pending_hooks: Vec::new(),
            focused_output: None,
            output_sizes: HashMap::new(),
            nightlight_kelvin: None,
            last_config_problem: None,
            screensaver_inhibited: false,
            clipboard_preedit: String::new(),
            settings_preedit: String::new(),
            tray_submenu_path: Vec::new(),
            tray_submenu_hovered: Vec::new(),
            tray_submenu_scroll: Vec::new(),
            use_focus_grab: false,
            render_telemetry: kaze_shell_wayland::RenderTelemetry::default(),
            switcher_thumbnails: HashMap::new(),
            pending_switcher_capture: false,
            annotation_overlay: None,
            annotation_touch_capture: false,
            annotation_preview: None,
            annotation_preview_dirty: false,
            pending_annotation_capture: false,
            easyeffects: EasyEffectsService::new(),
            monitor_displays: Vec::new(),
            pending_monitor_refresh: false,
            pending_monitor_brightness: Vec::new(),
            dirty_surfaces: HashSet::new(),
            dirty_all: true,
            click_on_release: false,
            pressed_target: None,
            active_scrollbar: None,
            last_slider_commit_at: None,
            slider_dirty_pending: false,
            bar_scroll_accum: HashMap::new(),
            primary_bar_output: None,
            bar_caches: HashMap::new(),
            bar_hover_by_output: HashMap::new(),
            bar_auto_hide_by_output: HashMap::new(),
            dock_hover_by_output: HashMap::new(),
            dock_auto_hide_by_output: HashMap::new(),
            last_auto_hide_tick: None,
            dock_drag_press: None,
            dock_context_menu: None,
            tooltip_output: None,
            panel_keyboard_relax_at: None,
            panel_keyboard_relaxed: false,
            panel_blur_rect: None,
            dock_blur_rect: None,
            uptime_cached: String::new(),
            uptime_cached_at: None,
            clipboard_tex_cache: HashMap::new(),
            clipboard_tex_order: VecDeque::new(),
            wallpaper_scan_rx: None,
            wallpaper_scan_wakeup: None,
            toast_paused_remaining: HashMap::new(),
            toast_outputs: HashMap::new(),
            last_input_serial: None,
            all_output_rects: Vec::new(),
            pending_minimize_window: None,
            taskbar_pinned_apps,
            cc_audio_menu: None,
            cc_network_prompt: None,
            cc_bluetooth_pairing: None,
            cc_expanded_notifications: HashSet::new(),
            cc_collapsed_notification_apps: HashSet::new(),
            cc_cal_year: current_local_ymd().0,
            cc_cal_month: current_local_ymd().1,
            cc_cal_today: Some(current_local_ymd().2),
            cc_cal_selected_day: None,
            cc_cal_show_hidden_past: false,
            cc_weather_forecast_mode: 0,
            cc_weather_refresh_requested: false,
            cc_weather_location: String::new(),
            cc_weather_glyph: String::new(),
            cc_weather_feels_like: String::new(),
            cc_weather_humidity: String::new(),
            cc_weather_wind: String::new(),
            cc_weather_temp: String::new(),
            cc_weather_desc: String::new(),
            cc_weather_daily: Vec::new(),
            cc_weather_hourly: Vec::new(),
            cc_screen_time_total: String::new(),
            cc_screen_time_apps: Vec::new(),
            cc_screen_time_bars: Vec::new(),
            cc_screen_time_refresh: false,
            cc_last_focused_app: None,
            modems: Vec::new(),
            bluetooth_scan_started_at: None,
            network_scanning: false,
            network_scan_started_at: None,
            media_position_us: 0,
            media_seek_preview_us: None,
            media_length_us: 0,
            media_track_id: None,
            media_art_url: None,
            media_position_synced_at: None,
            media_spectrum: Vec::new(),
            spectrum_listening: false,
            battery_health_percent: None,
            battery_cycles: None,
            charge_threshold_supported: false,
            charge_threshold_enabled: false,
            charge_threshold_percent: None,
            battery_sysfs_path: None,
            peripheral_batteries: Vec::new(),
            performance_inhibited: String::new(),
            keyboard_backlight_level: 0,
            keyboard_backlight_max: 0,
            keyboard_backlight_available: false,
            cpu_history: VecDeque::new(),
            cpu_cores: Vec::new(),
            ram_history: VecDeque::new(),
            gpu_history: VecDeque::new(),
            gpu_percent: None,
            gpu_temp_c: None,
            gpu_vram_detail: String::new(),
            cpu_temp_c: None,
            cpu_freq_ghz: None,
            ram_detail: String::new(),
            swap_percent: None,
            load_avg: String::new(),
            net_rx_rate: String::new(),
            net_tx_rate: String::new(),
            net_rx_bps: None,
            net_tx_bps: None,
            active_workspace_by_output: HashMap::new(),
            sys_disks: Vec::new(),
            top_processes: Vec::new(),
            top_processes_all: Vec::new(),
            top_process_starttimes: HashMap::new(),
            process_sort_ram: false,
            proc_prev_ticks: HashMap::new(),
            proc_prev_total_ticks: 0,
            proc_last_sampled_at: None,
            last_sysmon_history_at: None,
            capture_recording_active: false,
            capture_recording_label: "Idle".to_owned(),
            capture_sharing_active: false,
            capture_sharing_label: "Idle".to_owned(),
            theme_hub_tab: extras::ThemeHubTab::Styles,
            theme_hub_scroll: 0.0,
            theme_hub_active_style: "dynamic-island".to_owned(),
            theme_hub_palettes: Vec::new(),
            theme_hub_input: TextInput::new(""),
            theme_hub_selected: None,
            keybinds_items: Vec::new(),
            keybinds_input: TextInput::new(""),
            keybinds_group: None,
            keybinds_selected: None,
            keybinds_status: String::new(),
            keybinds_scroll: 0.0,
            vm_running_count: 0,
            vm_status_detail: String::new(),
            vm_hub_tab: extras::VmHubTab::Instances,
            vm_hub_items: Vec::new(),
            vm_hub_kvm_ready: Path::new("/dev/kvm").exists(),
            vm_hub_cli_available: false,
            vm_hub_status: String::new(),
            vm_hub_armed_delete: None,
            vm_hub_snaps_vm: None,
            vm_hub_snaps_loading: false,
            vm_hub_snaps: Vec::new(),
            vm_hub_snaps_gen: 0,
            vm_hub_armed_snap_delete: None,
            vm_hub_preset: extras::VmSizePreset::Balanced,
            vm_hub_name_input: TextInput::new(""),
            vm_hub_scroll: 0.0,
            avatar_file_dialog: None,
            audio_sinks: Vec::new(),
            audio_sources: Vec::new(),
            cc_screen_time_synced_app: None,
            avatar_dialog_filter: TextInput::new(""),
            avatar_dialog_selected: None,
            avatar_dialog_grid: true,
            avatar_dialog_scroll: 0.0,
            cc_keyboard_focused_hit: None,
            cc_tab_hits_stale: false,
            clipboard_generation: 0,
            clipboard_revision: None,
            clipboard_confirm_delete: None,
            clipboard_confirm_clear: None,
            pending_clipboard_auto_paste: false,
            toast_reply_state: None,
            wallpaper_monitor_menu_open: false,
            wallpaper_palette_menu_open: false,
            wallpaper_color_picker_open: false,
            wallpaper_target_monitor: "ALL".to_owned(),
            wallpaper_subdir: None,
            wallpaper_dirs: HashSet::new(),
            wallpaper_shuffle_state,
            switcher_grid_row: 0,
            switcher_hits_stale: false,
            workspace_outputs: HashMap::new(),
            launcher_context_menu_index: None,
            launcher_context_scroll: ScrollState::default(),
            launcher_drag_source: None,
            launcher_reorder_target: None,
            cc_reply_state: None,
            launcher_usage: kaze_launcher::usage_tracker::UsageTracker::load(
                std::env::var_os("XDG_STATE_HOME")
                    .map(PathBuf::from)
                    .or_else(|| {
                        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state"))
                    })
                    .map(|p| p.join("kaze-shell"))
                    .unwrap_or_default(),
            ),
            launcher_dmenu_overview: Vec::new(),
            pending_dmenu_activate: None,
            overview_capture: kaze_shell_panels::overview::OverviewLauncherCapture::default(),
            minimized_windows: HashSet::new(),
            lockscreen_widgets_editing: false,
            focus_grab_transition_grace_until: None,
        };
        state.sync_desktop_widgets_from_config();
        state.refresh_live_data();
        state
    }

    pub fn set_password_verifier(&mut self, verifier: fn(&str) -> Result<bool, String>) {
        self.password_verifier = verifier;
    }

    pub fn set_session_runner(&mut self, runner: fn(SessionAction) -> Result<(), String>) {
        self.session_executor = runner;
        self.configure_session_runner(self.settings.config.shell.session.power.clone());
    }

    fn configure_session_runner(
        &mut self,
        power: kaze_config::config_types::ShellSessionPowerConfig,
    ) {
        let execute = self.session_executor;
        self.session_runner = Box::new(move |action| {
            execute(live_session::resolve_session_action(action, None, &power))
        });
    }

    pub fn init_from_live_backends(&mut self, backends: &mut LiveBackends) {
        let snap = backends.audio_snapshot();
        self.audio_sinks = snap.sinks;
        self.audio_sources = snap.sources;
        self.audio_streams = snap.streams;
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
        self.resolve_needed_icons(backends);
        self.mark_all_dirty();
    }

    fn resolve_needed_icons(&mut self, backends: &mut LiveBackends) {
        let mut needed: Vec<(String, String)> = Vec::new();
        for pinned in &self.pinned_apps {
            if let Some(entry) = self
                .desktop_entries
                .iter()
                .find(|e| e.id == *pinned || e.name == *pinned)
            {
                let key = entry.path.to_string_lossy().into_owned();
                if !entry.icon.is_empty() && !self.icon_paths.contains_key(&key) {
                    needed.push((key, entry.icon.clone()));
                }
            }
        }
        for win in &self.running_windows {
            if let Some(entry) = self.desktop_entries.iter().find(|e| {
                e.id.eq_ignore_ascii_case(&win.app_id)
                    || e.name.eq_ignore_ascii_case(&win.app_id)
                    || (!e.startup_wm_class.is_empty()
                        && e.startup_wm_class.eq_ignore_ascii_case(&win.app_id))
            }) {
                let key = entry.path.to_string_lossy().into_owned();
                if !entry.icon.is_empty() && !self.icon_paths.contains_key(&key) {
                    needed.push((key, entry.icon.clone()));
                }
                if !win.app_id.is_empty()
                    && !entry.icon.is_empty()
                    && !self.icon_paths.contains_key(&win.app_id)
                {
                    needed.push((win.app_id.clone(), entry.icon.clone()));
                }
            } else if !win.app_id.is_empty() && !self.icon_paths.contains_key(&win.app_id) {
                needed.push((win.app_id.clone(), win.app_id.clone()));
            }
        }
        for app_id in &self.taskbar_pinned_apps {
            if !app_id.is_empty() && !self.icon_paths.contains_key(app_id) {
                if let Some(entry) = self.desktop_entries.iter().find(|e| {
                    e.id.eq_ignore_ascii_case(app_id)
                        || e.name.eq_ignore_ascii_case(app_id)
                        || (!e.startup_wm_class.is_empty()
                            && e.startup_wm_class.eq_ignore_ascii_case(app_id))
                }) {
                    if !entry.icon.is_empty() {
                        needed.push((app_id.clone(), entry.icon.clone()));
                    }
                } else {
                    needed.push((app_id.clone(), app_id.clone()));
                }
            }
        }
        for item in &self.tray_meta {
            if !item.icon_name.is_empty() && !self.icon_paths.contains_key(&item.icon_name) {
                needed.push((item.icon_name.clone(), item.icon_name.clone()));
            }
        }
        for item in self
            .notifications
            .items
            .iter()
            .chain(self.notification_history.iter())
        {
            if let Some(icon) = item.data.icon.as_deref() {
                if !icon.is_empty()
                    && !Path::new(icon).is_file()
                    && !self.icon_paths.contains_key(icon)
                {
                    needed.push((icon.to_owned(), icon.to_owned()));
                }
            }
        }
        if self.panel_manager.active() == Some(&PanelId::Launcher) {
            for res in self.launcher.results().iter().take(48) {
                if !self.icon_paths.contains_key(&res.id) {
                    if let Some(entry) = self
                        .desktop_entries
                        .iter()
                        .find(|e| e.path == Path::new(&res.id))
                    {
                        if !entry.icon.is_empty() {
                            needed.push((res.id.clone(), entry.icon.clone()));
                        }
                    }
                }
            }
        }
        if needed.is_empty() {
            return;
        }
        let mut changed = false;
        for (key, icon) in needed {
            if let Some(path) = backends.resolve_app_icon(&icon) {
                self.icon_paths.insert(key, path);
                changed = true;
            }
        }
        if changed {
            self.launcher.apply_icon_paths(&self.icon_paths);
            self.mark_dock_dirty();
            if self.panel_manager.active() == Some(&PanelId::Launcher) {
                self.mark_panel_dirty();
            }
        }
    }

    fn motion_elapsed_ms(&self) -> u64 {
        self.ui_started_at.elapsed().as_millis() as u64
    }

    fn mark_dirty(&mut self, id: &str) {
        self.dirty_surfaces.insert(id.to_owned());
        self.dirty = true;
    }

    fn mark_all_dirty(&mut self) {
        self.dirty_all = true;
        self.dirty = true;
    }

    fn mark_bar_dirty(&mut self) {
        self.mark_dirty("kaze-bar");
        for out in self.output_sizes.keys().cloned().collect::<Vec<_>>() {
            self.mark_dirty(&format!("kaze-bar:{out}"));
        }
    }

    fn mark_dock_dirty(&mut self) {
        self.mark_dirty("kaze-dock");
        for out in self.output_sizes.keys().cloned().collect::<Vec<_>>() {
            self.mark_dirty(&format!("kaze-dock:{out}"));
        }
    }

    fn mark_panel_dirty(&mut self) {
        self.motion.invalidate_panel_cache();
        self.mark_dirty("kaze-panel");
        self.mark_dirty("kaze-panel-shield");
        for out in self.output_sizes.keys().cloned().collect::<Vec<_>>() {
            self.mark_dirty(&format!("kaze-eyedropper:{out}"));
            self.mark_dirty(&format!("kaze-region-capture:{out}"));
        }
    }

    fn mark_tray_dirty(&mut self) {
        self.mark_dirty("kaze-tray-menu");
        self.mark_dirty("kaze-tray-menu-closing");
        self.mark_dirty("kaze-tray-shield");
        for i in 1..=8 {
            self.mark_dirty(&format!("kaze-tray-submenu-{i}"));
        }
    }

    fn mark_wallpaper_dirty(&mut self) {
        self.mark_dirty("kaze-wallpaper");
        self.mark_dirty("kaze-backdrop");
        for out in self.output_sizes.keys().cloned().collect::<Vec<_>>() {
            self.mark_dirty(&format!("kaze-wallpaper:{out}"));
            self.mark_dirty(&format!("kaze-backdrop:{out}"));
        }
    }

    fn mark_osd_dirty(&mut self) {
        self.mark_dirty("kaze-osd");
        for out in self.output_sizes.keys().cloned().collect::<Vec<_>>() {
            self.mark_dirty(&format!("kaze-osd:{out}"));
        }
    }

    fn mark_toast_dirty(&mut self) {
        self.mark_dirty("kaze-toast");
    }

    fn mark_tooltip_dirty(&mut self) {
        self.mark_dirty("kaze-tooltip");
    }

    fn mark_lock_dirty(&mut self) {
        self.mark_dirty("kaze-lockscreen");
        for out in self.output_sizes.keys().cloned().collect::<Vec<_>>() {
            self.mark_dirty(&format!("kaze-lockscreen:{out}"));
        }
        for out in self.lock_output_sizes.keys().cloned().collect::<Vec<_>>() {
            self.mark_dirty(&format!("kaze-lockscreen:{out}"));
        }
    }

    fn mark_desktop_widgets_dirty(&mut self) {
        self.mark_dirty("kaze-desktop-widgets");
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
        let mut services = services;
        for event in events {
            match event {
                LiveBackendEvent::NotificationAdded {
                    id,
                    reply,
                    app_name,
                    summary,
                    body,
                    icon,
                    icon_is_app_icon,
                    image,
                    image_bytes,
                    actions,
                    urgency,
                    transient,
                    resident,
                    category,
                    desktop_entry,
                    sender,
                    timeout_ms,
                } => {
                    let Some(services) = services.as_deref_mut() else {
                        self.push_notification(id, app_name, summary, body);
                        self.mark_toast_dirty();
                        if self.panel_manager.active() == Some(&PanelId::Notifications) {
                            self.mark_panel_dirty();
                        }
                        continue;
                    };
                    let replaces_id = if reply.is_some() {
                        id
                    } else {
                        dbus_to_mgr.get(&id).copied().unwrap_or(0)
                    };
                    let flat_actions: Vec<String> = actions
                        .into_iter()
                        .flat_map(|(key, label)| [key, label])
                        .collect();
                    let urgency = match urgency {
                        0 => kaze_notification::Urgency::Low,
                        2 => kaze_notification::Urgency::Critical,
                        _ => kaze_notification::Urgency::Normal,
                    };
                    let image_data = image
                            .map(|img| {
                                kaze_notification::notification_image::NotificationImageData {
                                    width: img.width as i32,
                                    height: img.height as i32,
                                    row_stride: (img.width * 4) as i32,
                                    has_alpha: true,
                                    bits_per_sample: 8,
                                    channels: 4,
                                    data: img.rgba.as_ref().clone(),
                                    image_file: None,
                                }
                            })
                            .or_else(|| {
                                image_bytes.as_deref().and_then(|bytes| {
                                    kaze_notification::notification_image::NotificationImageData::decode(bytes, 96)
                                })
                            });
                    let mgr_id = services.notifications.add_or_replace(
                        NotificationRequest {
                            replaces_id,
                            origin: Origin::External,
                            app_name,
                            icon: (!icon.is_empty()).then_some(icon),
                            icon_is_app_icon,
                            image_data,
                            category: (!category.is_empty()).then_some(category),
                            desktop_entry: (!desktop_entry.is_empty()).then_some(desktop_entry),
                            sender,
                            summary,
                            body,
                            actions: flat_actions,
                            urgency,
                            transient,
                            resident,
                            timeout: timeout_ms,
                            persist_in_history: true,
                            ..NotificationRequest::default()
                        },
                        now,
                        wall_ms,
                    );
                    if let Some(reply) = reply {
                        dbus_to_mgr.insert(mgr_id, mgr_id);
                        reply.resolve(mgr_id);
                    } else {
                        dbus_to_mgr.insert(id, mgr_id);
                    }
                    manager_mutated = true;
                }
                LiveBackendEvent::NotificationClosed(id) => {
                    let Some(services) = services.as_deref_mut() else {
                        self.notifications.dismiss(id);
                        self.mark_toast_dirty();
                        if self.panel_manager.active() == Some(&PanelId::Notifications) {
                            self.mark_panel_dirty();
                        }
                        continue;
                    };
                    if let Some(mgr_id) = dbus_to_mgr.remove(&id) {
                        let _ = services
                            .notifications
                            .close(mgr_id, CloseReason::ClosedByCall);
                        manager_mutated = true;
                    }
                }
                LiveBackendEvent::ScreenSaverInhibited(inhibited) => {
                    self.screensaver_inhibited = inhibited;
                    self.mark_bar_dirty();
                    if self.panel_manager.active() == Some(&PanelId::ControlCenter) {
                        self.mark_panel_dirty();
                    }
                }
                LiveBackendEvent::AudioChanged { volume, muted } => {
                    self.audio_volume = volume;
                    self.audio_muted = muted;
                    self.control_center.volume = f32::from(volume) / 100.0;
                    self.mark_bar_dirty();
                    if self.panel_manager.active() == Some(&PanelId::ControlCenter) {
                        self.mark_panel_dirty();
                    }
                }
                LiveBackendEvent::TrayChanged(items) => {
                    self.tray_items = items;
                    self.reconcile_tray_menu_with_items();
                    self.mark_bar_dirty();
                }
                LiveBackendEvent::TrayItemsChanged(items, method) => {
                    if self.input_method.update_label(method.as_deref()).is_some() {
                        self.show_osd(OsdKind::KeyboardLayout, 1.0, false);
                    }
                    self.tray_items = items.iter().map(|i| i.id.clone()).collect();
                    self.tray_meta = items;
                    self.reconcile_tray_menu_with_items();
                    self.mark_bar_dirty();
                }
                LiveBackendEvent::SecretServiceChanged => {}
                LiveBackendEvent::TrayMenuLoaded {
                    item_id,
                    menu_path,
                    anchor_x,
                    anchor_y,
                    local_anchor_rect,
                    serial,
                    items,
                } => {
                    self.apply_tray_menu_loaded(
                        item_id,
                        menu_path,
                        anchor_x,
                        anchor_y,
                        local_anchor_rect,
                        serial,
                        items,
                    );
                }
                LiveBackendEvent::TraySubmenuRefreshed {
                    item_id,
                    menu_path,
                    parent_menu_item_id,
                    items,
                } => {
                    self.apply_tray_submenu_refresh(
                        &item_id,
                        &menu_path,
                        parent_menu_item_id,
                        items,
                    );
                }
            }
        }
        if let Some(services) = services.filter(|_| manager_mutated) {
            self.sync_notifications_from_backend(services);
            self.sync_notification_unread_from_backend(services);
        }
        true
    }

    pub fn flush_backend_services(
        &mut self,
        services: &mut BackendServices,
        dbus_to_mgr: Option<&mut HashMap<u32, u32>>,
        live_backends: Option<&LiveBackends>,
    ) {
        let favorite_ops = std::mem::take(&mut self.pending_wallpaper_favorite_ops);
        if !favorite_ops.is_empty() {
            let active_target = self
                .wallpaper_target_path()
                .map(|p| {
                    kaze_config::expand_config_path(p)
                        .to_string_lossy()
                        .into_owned()
                })
                .unwrap_or_default();
            for (path, added) in favorite_ops {
                let res = if added {
                    let norm = kaze_config::expand_config_path(&path)
                        .to_string_lossy()
                        .into_owned();
                    let preset = (!active_target.is_empty() && norm == active_target).then(|| {
                        wallpaper_favorite_from_theme(&path, &services.config.config().theme)
                    });
                    services
                        .config
                        .add_wallpaper_favorite(&path, preset.as_ref())
                } else {
                    services.config.remove_wallpaper_favorite(&path)
                };
                if let Err(err) = res {
                    eprintln!("[kaze-shell] failed to persist wallpaper favorite '{path}': {err}");
                }
            }
            self.sync_wallpaper_favorites(services.config.wallpaper());
            self.settings_overridden_paths = services.config.overridden_paths();
        }
        let favorite_theme_ops = std::mem::take(&mut self.pending_wallpaper_favorite_theme_ops);
        if !favorite_theme_ops.is_empty() {
            for op in favorite_theme_ops {
                let res = match op {
                    PendingWallpaperFavoriteThemeOp::ThemeMode(path, mode) => services
                        .config
                        .set_wallpaper_favorite_theme_mode(&path, mode),
                    PendingWallpaperFavoriteThemeOp::PaletteSource(path, source) => services
                        .config
                        .set_wallpaper_favorite_palette_source(&path, Some(source)),
                    PendingWallpaperFavoriteThemeOp::PaletteSelection(path, selection) => services
                        .config
                        .set_wallpaper_favorite_palette_selection(&path, &selection),
                };
                if let Err(err) = res {
                    eprintln!("[kaze-shell] failed to update wallpaper favorite theme: {err}");
                }
            }
            self.sync_wallpaper_favorites(services.config.wallpaper());
            self.settings_overridden_paths = services.config.overridden_paths();
        }
        if let Some(icon_path) = self.pending_accounts_avatar_sync.take() {
            if let Some(backends) = live_backends {
                backends.set_account_avatar(icon_path);
            }
        }
        for selection in std::mem::take(&mut self.pending_wallpaper_selections) {
            self.commit_wallpaper_selection(&mut services.config, selection);
        }
        self.flush_launcher_usage();
        let bar_ops = std::mem::take(&mut self.pending_bar_ops);
        let patches = std::mem::take(&mut self.pending_settings_patches);
        let clears = std::mem::take(&mut self.pending_settings_clears);
        if !bar_ops.is_empty() || !patches.is_empty() || !clears.is_empty() {
            let before_config = services.config.config().clone();
            let clearing_wallpaper = clears
                .iter()
                .any(|p| p == "wallpaper" || p.starts_with("wallpaper."));
            let mut applied = false;
            let mut mutation_error: Option<String> = None;
            for op in bar_ops {
                match op {
                    PendingBarOp::Create(name) => {
                        let cand = services
                            .config
                            .override_context()
                            .create_bar_override(&name);
                        match services.config.commit_override_candidate(cand) {
                            Ok(changed) => {
                                if changed {
                                    applied = true;
                                }
                                self.settings_target_bar = Some(name);
                            }
                            Err(err) => {
                                mutation_error = Some(format!("New bar failed: {err}"));
                                self.settings_target_bar = None;
                            }
                        }
                    }
                    PendingBarOp::Rename { old, new } => {
                        let cand = services
                            .config
                            .override_context()
                            .rename_bar_override(&old, &new);
                        match services.config.commit_override_candidate(cand) {
                            Ok(changed) => {
                                if changed {
                                    applied = true;
                                }
                                self.settings_target_bar = Some(new);
                            }
                            Err(err) => {
                                mutation_error = Some(format!("Rename bar failed: {err}"));
                                self.settings_target_bar = Some(old);
                            }
                        }
                    }
                }
            }
            if !clears.is_empty() {
                let paths: Vec<Vec<_>> = clears
                    .iter()
                    .map(|path| path.split('.').collect())
                    .collect();
                let paths: Vec<_> = paths.iter().map(Vec::as_slice).collect();
                match services.config.clear_overrides(&paths) {
                    Ok(changed) => applied |= changed,
                    Err(err) => {
                        eprintln!("[kaze-shell] failed to clear settings: {err}");
                        mutation_error = Some(format!("Reset failed: {err}"));
                        self.push_transient_notification(
                            9952,
                            "Settings".into(),
                            "Reset failed".into(),
                            err.to_string(),
                            Duration::from_secs(6),
                        );
                    }
                }
            }
            for patch in patches {
                let segments: Vec<&str> = patch
                    .path
                    .split('.')
                    .filter(|segment| !segment.is_empty())
                    .collect();
                if segments.is_empty() {
                    continue;
                }
                match json_to_toml(&patch.value) {
                    Some(value) => match services.config.set_override(&segments, value) {
                        Ok(changed) => {
                            if changed {
                                applied = true;
                            }
                        }
                        Err(err) => {
                            eprintln!(
                                "[kaze-shell] failed to persist setting override '{}': {err}",
                                patch.path
                            );
                            mutation_error = Some(format!("{}: {err}", patch.path));
                        }
                    },
                    None => {
                        eprintln!(
                            "[kaze-shell] skipped unsupported setting override value for '{}'",
                            patch.path
                        );
                        mutation_error = Some(format!("{}: unsupported value", patch.path));
                    }
                }
            }
            self.settings_overridden_paths = services.config.overridden_paths();
            self.settings_renameable_bars = services.config.override_only_bars();
            if let Some(err_msg) = mutation_error {
                self.settings_error = Some(err_msg);
                self.settings.config = services.config.config().clone();
                self.mark_panel_dirty();
            } else {
                self.settings_error = None;
            }
            if applied {
                let current = services.config.config().clone();
                if current.notification.enable_daemon != before_config.notification.enable_daemon {
                    if let Some(live) = live_backends {
                        live.set_notification_daemon(current.notification.enable_daemon);
                    }
                }
                if current.brightness != before_config.brightness
                    || current.location != before_config.location
                {
                    self.pending_monitor_refresh = true;
                }
                if current.storage != before_config.storage
                    || current.shell.clipboard_enabled != before_config.shell.clipboard_enabled
                    || current.shell.clipboard_keep_from_closed_apps
                        != before_config.shell.clipboard_keep_from_closed_apps
                    || current.shell.clipboard_history_max_entries
                        != before_config.shell.clipboard_history_max_entries
                    || current.shell.clipboard_text_archive
                        != before_config.shell.clipboard_text_archive
                    || current.shell.clipboard_text_archive_path
                        != before_config.shell.clipboard_text_archive_path
                    || current.calendar != before_config.calendar
                    || current.weather != before_config.weather
                    || current.location != before_config.location
                    || current.plugins != before_config.plugins
                    || current.idle != before_config.idle
                    || current.hooks != before_config.hooks
                    || current.system.monitor != before_config.system.monitor
                    || current.shell.launcher != before_config.shell.launcher
                    || current.notification.keep_dismissed_in_history
                        != before_config.notification.keep_dismissed_in_history
                    || current.notification.filters != before_config.notification.filters
                    || current.notification.history_retention_hours
                        != before_config.notification.history_retention_hours
                {
                    self.pending_config_reload = true;
                }
                let wallpaper = Some(
                    services
                        .config
                        .wallpaper()
                        .default_wallpaper_path(None)
                        .to_owned(),
                )
                .filter(|path| is_solid_color_spec(path) || Path::new(path).is_file());
                if clearing_wallpaper
                    && wallpaper.is_none()
                    && !services.config.wallpaper().has_configured_wallpaper()
                {
                    self.wallpaper_path = None;
                    self.wallpaper_pending = true;
                }
                self.sync_wallpaper_favorites(services.config.wallpaper());
                self.settings.config = before_config;
                self.apply_config(current, wallpaper);
            }
        }
        if self.pending_export_config {
            self.pending_export_config = false;
            let manifests = kaze_config::config_credentials::CredentialManifests::default();
            match services.config.build_effective_config(
                kaze_config::config_credentials::CredentialExportMode::Omit,
                &manifests,
            ) {
                Ok(toml_text) => {
                    if !self.export_config_text_with_home(std::env::var_os("HOME"), &toml_text) {
                        self.settings_error = Some("Failed to write exported config file".into());
                        self.mark_panel_dirty();
                    }
                }
                Err(err) => {
                    self.settings_error = Some(format!("Config export failed: {err}"));
                    self.mark_panel_dirty();
                }
            }
        }
        if self.pending_mark_setup_complete {
            self.pending_mark_setup_complete = false;
            let _ = services.config.mark_setup_wizard_completed();
            mark_setup_complete();
        }
        let problem_text = services.config.problem().map(|p| p.to_string());
        if problem_text != self.last_config_problem {
            self.last_config_problem = problem_text.clone();
            if let Some(summary) = problem_text {
                self.push_notification(
                    9950,
                    "Kaze Shell Config".to_owned(),
                    "Configuration error (kept previous valid config)".to_owned(),
                    summary,
                );
            } else {
                self.remove_notification_from_history(9950);
            }
        }
        if self.sync_notifications_from_config(services) {
            self.sync_notifications_from_backend(services);
        }
        let pending_actions = std::mem::take(&mut self.pending_notif_actions);
        if !self.locked {
            for (id, action, text, token) in pending_actions {
                if action == "inline-reply" {
                    services
                        .notifications
                        .invoke_reply(id, &text, &token, false);
                } else {
                    services
                        .notifications
                        .invoke_action(id, &action, &token, false);
                }
            }
        }
        let ops = std::mem::take(&mut self.pending_notification_ops);
        if !ops.is_empty() {
            for op in ops {
                match op {
                    NotificationSyncOp::SetDnd(enabled) => {
                        services.notifications.set_dnd(enabled);
                    }
                    NotificationSyncOp::ClearHistory => services.notifications.clear_history(),
                    NotificationSyncOp::AddLocal(notification) => {
                        if !services
                            .notifications
                            .all()
                            .iter()
                            .any(|item| item.id == notification.id)
                        {
                            services.notifications.add_local(*notification);
                        }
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
                    }
                    NotificationSyncOp::Dismiss(id) | NotificationSyncOp::RemoveHistory(id) => {
                        if matches!(op, NotificationSyncOp::RemoveHistory(_)) {
                            services.notifications.remove_history(id);
                        }
                        let _ = services.notifications.close(id, CloseReason::Dismissed);
                    }
                    NotificationSyncOp::MarkSeen => {
                        services.notifications.mark_seen();
                    }
                }
            }
            self.sync_notifications_from_backend(services);
            self.sync_notification_unread_from_backend(services);
        }
        if let (Some(map), Some(live)) = (dbus_to_mgr, live_backends) {
            Self::forward_notification_events(services, map, live);
        } else if self.live_mode && services.notification_history_changed() {
            let _ = services.sync_encrypted_notification_history();
            self.load_notification_snapshot(services.notifications.history());
            self.sync_notification_unread_from_backend(services);
        }
    }

    pub(super) fn trim_idle_state(&mut self) {
        self.pin_trim_pending = false;
        self.last_panel_scene = None;
        self.last_panel_spec = None;
        self.panel_scroll_hover = None;
        self.last_panel_hits.clear();
        self.last_panel_hits.shrink_to_fit();
        self.last_wallpaper_scenes.clear();
        self.clipboard_tex_cache.clear();
        self.clipboard_tex_cache.shrink_to_fit();
        self.clipboard_tex_order.clear();
        self.clipboard_tex_order.shrink_to_fit();
        self.async_tex_cache.clear();
        self.switcher_thumbnails.clear();
        self.switcher_thumbnails.shrink_to_fit();
        self.notification_history.shrink_to_fit();
        self.notifications.items.shrink_to_fit();
        self.cc_expanded_notifications.shrink_to_fit();
        self.toast_paused_remaining.shrink_to_fit();
        self.toast_expanded_ids.shrink_to_fit();
        self.toast_expanded_groups.shrink_to_fit();
        self.toast_scroll_accum.clear();
        self.toast_scroll_accum.shrink_to_fit();
        self.clipboard.entries.shrink_to_fit();
        self.clipboard_meta.shrink_to_fit();
    }

    fn has_pending_backend_work(&self) -> bool {
        self.pending_usage_record.is_some()
            || !self.pending_wallpaper_selections.is_empty()
            || !self.pending_wallpaper_favorite_ops.is_empty()
            || !self.pending_wallpaper_favorite_theme_ops.is_empty()
            || self.pending_accounts_avatar_sync.is_some()
            || !self.pending_settings_patches.is_empty()
            || !self.pending_settings_clears.is_empty()
            || self.pending_mark_setup_complete
            || !self.pending_notification_ops.is_empty()
            || !self.pending_notif_actions.is_empty()
    }

    pub fn apply_lock_keys_state(&mut self, next: kaze_system::lock_keys_service::LockKeysState) {
        let caps_changed = self.caps_lock != next.caps_lock;
        let num_changed = self.num_lock != next.num_lock;
        let scroll_changed = self.scroll_lock != next.scroll_lock;
        let was_initialized = self.lock_keys_initialized;
        self.lock_keys_initialized = true;
        if !caps_changed && !num_changed && !scroll_changed {
            return;
        }
        self.caps_lock = next.caps_lock;
        self.lockscreen.caps_lock = next.caps_lock;
        self.num_lock = next.num_lock;
        self.scroll_lock = next.scroll_lock;
        self.mark_bar_dirty();
        if self.locked {
            self.mark_lock_dirty();
        }
        if was_initialized {
            let (key, enabled) = if caps_changed {
                (
                    kaze_shell_panels::parity_extras::LockKey::Caps,
                    next.caps_lock,
                )
            } else if num_changed {
                (
                    kaze_shell_panels::parity_extras::LockKey::Num,
                    next.num_lock,
                )
            } else {
                (
                    kaze_shell_panels::parity_extras::LockKey::Scroll,
                    next.scroll_lock,
                )
            };
            self.osd_lock_key = key;
            self.show_osd(OsdKind::LockKeys, f32::from(u8::from(enabled)), !enabled);
        }
    }

    fn apply_audio_snapshot(&mut self, snap: LiveAudioSnapshot) {
        let prev_vol = self.audio_volume;
        let prev_muted = self.audio_muted;
        let prev_privacy_mic = self.privacy_mic;
        let prev_privacy_cam = self.privacy_camera;
        let prev_privacy_screen = self.privacy_screen;
        let mic_changed = self.control_center.mic_muted != snap.mic_muted
            || self.control_center.mic_volume != f32::from(snap.mic_volume) / 100.0;
        let output_changed = self.audio_output_device != snap.output_device;
        let input_changed = self.audio_input_device != snap.input_device;
        let initialized = self.audio_initialized;
        self.audio_initialized = true;
        self.audio_volume = snap.volume;
        self.audio_muted = snap.muted;
        self.audio_output_device = snap.output_device;
        self.audio_input_device = snap.input_device;
        self.audio_sinks = snap.sinks;
        self.audio_sources = snap.sources;
        self.audio_streams = snap.streams;
        self.privacy_mic = snap.privacy_mic;
        self.privacy_camera = snap.privacy_camera;
        self.privacy_screen = snap.privacy_screen;
        self.control_center.volume = f32::from(snap.volume) / 100.0;
        self.control_center.audio_muted = snap.muted;
        self.control_center.mic_volume = f32::from(snap.mic_volume) / 100.0;
        self.control_center.mic_muted = snap.mic_muted;
        let feedback = initialized && self.panel_manager.active() != Some(&PanelId::ControlCenter);
        if feedback && (output_changed || input_changed) {
            let (kind, icon, name, level, muted) = if output_changed {
                (
                    OsdKind::Volume,
                    "volume",
                    &self.audio_output_device,
                    self.control_center.volume,
                    snap.muted,
                )
            } else {
                (
                    OsdKind::MicVolume,
                    "microphone",
                    &self.audio_input_device,
                    self.control_center.mic_volume,
                    snap.mic_muted,
                )
            };
            let content = name.as_ref().map(|name| OsdContent {
                icon: icon.into(),
                text: name.clone(),
                inactive: muted,
                progress: None,
            });
            self.show_osd_content(kind, level, muted, content);
        } else if feedback && mic_changed {
            self.show_osd(
                OsdKind::MicVolume,
                self.control_center.mic_volume,
                snap.mic_muted,
            );
        } else if feedback && (prev_vol != snap.volume || prev_muted != snap.muted) {
            self.show_osd(OsdKind::Volume, f32::from(snap.volume) / 100.0, snap.muted);
        } else if initialized {
            let privacy_change = if prev_privacy_screen != snap.privacy_screen {
                Some((
                    kaze_shell_panels::parity_extras::PrivacyDevice::Screen,
                    snap.privacy_screen,
                ))
            } else if prev_privacy_cam != snap.privacy_camera {
                Some((
                    kaze_shell_panels::parity_extras::PrivacyDevice::Camera,
                    snap.privacy_camera,
                ))
            } else if prev_privacy_mic != snap.privacy_mic {
                Some((
                    kaze_shell_panels::parity_extras::PrivacyDevice::Microphone,
                    snap.privacy_mic,
                ))
            } else {
                None
            };
            if let Some((device, active)) = privacy_change {
                self.osd_privacy_device = device;
                self.show_osd(OsdKind::Privacy, f32::from(u8::from(active)), !active);
            }
        }
        self.mark_bar_dirty();
        if self.panel_manager.active() == Some(&PanelId::ControlCenter) {
            self.mark_panel_dirty();
        }
    }

    fn media_seek_drag_active(&self) -> bool {
        self.panel_slider
            .as_ref()
            .is_some_and(|hit| hit.id == "slider:media-seek")
    }

    fn apply_media_net_snapshot(&mut self, snap: LiveMediaNetSnapshot) {
        if self.media_seek_drag_active() {
            let same_track = match (&self.media_track_id, &snap.media_track_id) {
                (Some(previous), Some(next)) => previous == next,
                (None, None) => {
                    self.media_title == snap.media_title && self.media_artist == snap.media_artist
                }
                _ => false,
            };
            if !same_track
                || self.media_player != snap.media_player
                || self.media_length_us != snap.media_length_us
                || snap.media_length_us <= 0
            {
                self.panel_slider = None;
                self.media_seek_preview_us = None;
            }
        }
        let prev_wifi = self.wifi_enabled;
        let prev_bt = self.bluetooth_powered;
        let prev_title = self.media_title.clone();
        let prev_playing = self.media_playing;
        let initialized = self.media_net_initialized;
        self.media_net_initialized = true;
        self.wifi_enabled = snap.wifi_enabled;
        self.control_center.wifi = snap.wifi_enabled;
        self.network_connected = snap.network_connected;
        self.network_kind = snap.network_kind;
        self.network_ssid = snap.network_ssid;
        self.network_signal = snap.network_signal;
        self.network_vpn = snap.network_vpn;
        self.network_status = snap.network_details;
        self.access_points = snap.access_points;
        self.vpns = snap.vpns;
        self.modems = snap.modems;
        self.network_scanning = false;
        self.network_scan_started_at = None;
        self.control_center.bluetooth = snap.bluetooth_powered;
        self.bluetooth_powered = snap.bluetooth_powered;
        self.bluetooth_discoverable = snap.bluetooth_discoverable;
        if snap.bluetooth_scanning && !self.bluetooth_scanning {
            self.bluetooth_scan_started_at = Some(Instant::now());
        } else if !snap.bluetooth_scanning {
            self.bluetooth_scan_started_at = None;
        }
        self.bluetooth_scanning = snap.bluetooth_scanning;
        self.bluetooth_available = snap.adapter_path.is_some();
        self.bluetooth_connected_count = snap.bluetooth_connected as u32;
        self.bluetooth_devices = snap.bluetooth_devices;
        self.media_playing = snap.media_playing;
        self.media_title = snap.media_title;
        self.media_artist = snap.media_artist;
        self.media_player = snap.media_player;
        self.media_track_id = snap.media_track_id;
        self.media_players = snap.media_players;
        self.media_volumes
            .retain(|name, _| self.media_players.contains(name));
        if snap.media_art_path.is_some() {
            self.media_art_path = snap.media_art_path;
        } else if snap.media_art_url.is_none() {
            self.media_art_path = None;
        }
        self.media_art_url = snap.media_art_url;
        self.media_shuffle = snap.media_shuffle;
        self.media_loop = snap.media_loop;
        self.media_position_us = snap.media_position_us;
        self.media_length_us = snap.media_length_us;
        self.media_position_synced_at = Some(Instant::now());
        if initialized {
            if prev_wifi != self.wifi_enabled {
                self.show_osd(
                    OsdKind::Wifi,
                    f32::from(u8::from(self.wifi_enabled)),
                    !self.wifi_enabled,
                );
            } else if prev_bt != self.bluetooth_powered {
                self.show_osd(
                    OsdKind::Bluetooth,
                    f32::from(u8::from(self.bluetooth_powered)),
                    !self.bluetooth_powered,
                );
            } else if !self.media_title.is_empty()
                && (prev_title != self.media_title || prev_playing != self.media_playing)
            {
                self.show_osd(
                    OsdKind::Media,
                    f32::from(u8::from(self.media_playing)),
                    !self.media_playing,
                );
            }
        }
        for (name, identity, volume) in snap.media_volumes {
            let previous = self.media_volumes.entry(name.clone()).or_insert(volume);
            if (volume - *previous).abs() > 0.003 {
                *previous = volume;
                self.osd_media_player = if identity.is_empty() { name } else { identity };
                self.show_osd(OsdKind::MediaVolume, volume as f32, false);
            }
        }
        self.mark_bar_dirty();
        if self.panel_manager.active() == Some(&PanelId::ControlCenter) {
            self.mark_panel_dirty();
        }
        if self.locked {
            self.mark_lock_dirty();
        }
    }

    fn trigger_theme_templates(
        &mut self,
        generated: Option<kaze_theme::palette::GeneratedPalette>,
        dark: bool,
    ) {
        if !self.live_mode {
            return;
        }
        self.pending_theme_templates = Some((generated, dark));
    }

    fn on_cc_tab_entered(&mut self, tab: ControlCenterTab) {
        if tab != ControlCenterTab::System {
            self.proc_prev_ticks.clear();
            self.proc_prev_total_ticks = 0;
            self.proc_last_sampled_at = None;
            self.last_sysmon_history_at = None;
        }
        match tab {
            ControlCenterTab::Audio => {
                self.easyeffects.refresh_profiles();
                self.easyeffects.refresh_active_effects_profiles();
            }
            ControlCenterTab::Monitor => {
                self.pending_monitor_refresh = true;
            }
            ControlCenterTab::System => {
                self.proc_last_sampled_at = None;
                self.sample_top_processes();
            }
            ControlCenterTab::Capture => {
                self.refresh_capture_status();
            }
            ControlCenterTab::Notifications => {
                self.notification_unread_count = 0;
                self.pending_notification_ops
                    .push(NotificationSyncOp::MarkSeen);
                self.mark_bar_dirty();
            }
            _ => {}
        }
    }

    fn sort_top_processes(&self, rows: &mut [(u32, String, f32, u64)]) {
        if self.process_sort_ram {
            rows.sort_by(|a, b| {
                b.3.cmp(&a.3)
                    .then_with(|| b.2.total_cmp(&a.2))
                    .then_with(|| a.0.cmp(&b.0))
            });
        } else {
            rows.sort_by(|a, b| {
                b.2.total_cmp(&a.2)
                    .then_with(|| b.3.cmp(&a.3))
                    .then_with(|| a.0.cmp(&b.0))
            });
        }
    }

    fn sample_top_processes(&mut self) {
        let now = Instant::now();
        if !self.top_processes.is_empty()
            && self
                .proc_last_sampled_at
                .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(200))
        {
            return;
        }
        let total_ticks = read_proc_total_cpu_ticks();
        let delta_total = if self.proc_prev_total_ticks > 0 {
            total_ticks.saturating_sub(self.proc_prev_total_ticks)
        } else {
            0
        };
        if !self.top_processes.is_empty() && self.proc_prev_total_ticks > 0 && delta_total == 0 {
            return;
        }
        let page_kb = (unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64) / 1024;
        let mut next_ticks = HashMap::new();
        self.top_process_starttimes.clear();
        let mut rows: Vec<(u32, String, f32, u64)> = Vec::new();
        if let Ok(entries) = fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let Some(pid) = entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.parse::<u32>().ok())
                else {
                    continue;
                };
                let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
                    continue;
                };
                let Some((name, proc_ticks, rss_pages)) = parse_proc_stat_line(&stat) else {
                    continue;
                };
                let Some(starttime) = crate::live_features::proc_stat_starttime(&stat) else {
                    continue;
                };
                self.top_process_starttimes.insert(pid, starttime);
                let cpu_pct = if delta_total > 0 {
                    if let Some(&prev) = self.proc_prev_ticks.get(&pid) {
                        ((proc_ticks.saturating_sub(prev) as f64 / delta_total as f64) * 100.0)
                            .clamp(0.0, 100.0) as f32
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                let ram_mb = rss_pages.saturating_mul(page_kb) / 1024;
                next_ticks.insert(pid, proc_ticks);
                rows.push((pid, name, cpu_pct, ram_mb));
            }
        }
        self.proc_prev_ticks = next_ticks;
        self.proc_prev_total_ticks = total_ticks;
        self.proc_last_sampled_at = Some(now);
        self.sort_top_processes(&mut rows);
        self.top_processes_all = rows;
        self.top_processes = self.top_processes_all.iter().take(5).cloned().collect();
    }

    fn refresh_capture_status(&mut self) {
        let mut recording = false;
        if let Ok(entries) = fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if !name.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                if let Ok(comm) = fs::read_to_string(entry.path().join("comm")) {
                    let trimmed = comm.trim();
                    if matches!(
                        trimmed,
                        "wf-recorder" | "gpu-screen-recorder" | "wl-screenrec"
                    ) {
                        recording = true;
                        break;
                    }
                }
            }
        }
        self.capture_recording_active = recording;
        self.capture_recording_label = if recording {
            "Recording".to_owned()
        } else {
            "Idle".to_owned()
        };

        let mut sharing = false;
        let mut share_label = "Idle".to_owned();
        if let Some(rdir) = std::env::var_os("XDG_RUNTIME_DIR") {
            let state_path = PathBuf::from(rdir)
                .join("kaze-dots")
                .join("display-state.json");
            if let Ok(raw) = fs::read_to_string(state_path) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    let mode = val.get("mode").and_then(|v| v.as_str()).unwrap_or("");
                    let vmon = val
                        .get("virtual_monitor")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if mode == "present" {
                        sharing = true;
                        share_label = "Presenting".to_owned();
                    } else if mode == "virtual-share" || vmon == "kaze-share" {
                        sharing = true;
                        share_label = "Virtual Share".to_owned();
                    } else if mode == "mirror" {
                        sharing = true;
                        share_label = "Mirroring".to_owned();
                    }
                }
            }
        }
        self.capture_sharing_active = sharing;
        self.capture_sharing_label = share_label;
    }

    pub(super) fn push_clipboard_text_entry(&mut self, text: String) {
        if !self.settings.config.shell.clipboard_enabled {
            return;
        }
        let meta = ClipboardItemMeta {
            id: ClipboardId(Arc::from(text.as_bytes())),
            mime: "text/plain".to_owned(),
            metadata: format!("{} chars", text.len()),
            image_bytes: None,
        };
        while self.clipboard_meta.len() < self.clipboard.entries.len() {
            self.clipboard_meta.push(ClipboardItemMeta::default());
        }
        if let Some(index) = self
            .clipboard
            .entries
            .iter()
            .enumerate()
            .position(|(i, entry)| {
                entry.text == text && self.clipboard_meta[i].image_bytes.is_none()
            })
        {
            if self.clipboard.entries[index].pinned {
                return;
            }
            self.clipboard.entries.remove(index);
            self.clipboard_meta.remove(index);
        }
        let target = self.clipboard.entries.partition_point(|entry| entry.pinned);
        self.clipboard.entries.insert(
            target,
            ClipboardEntry {
                text,
                pinned: false,
            },
        );
        self.clipboard_meta.insert(target, meta);
        self.clipboard_history_changed();
    }

    fn dispatch_text_edit(&mut self, result: TextEditResult) -> bool {
        if let Some(text) = result.clipboard {
            self.enqueue_copy_text(text);
        }
        result.changed
    }

    fn enqueue_copy_text(&mut self, text: String) {
        self.pending_clipboard_ops
            .push(PendingClipboardOp::CopyText(text));
    }

    fn apply_background_job(&mut self, job: CaptureJobResult) {
        match job {
            CaptureJobResult::OcrDone(Ok(text)) => {
                let preview = sanitize_short_text(&text, 120);
                self.enqueue_copy_text(text.clone());
                if !self.clipboard_paused {
                    self.push_clipboard_text_entry(text);
                }
                self.push_transient_notification(
                    9962,
                    "Kaze Capture".to_owned(),
                    "OCR text copied".to_owned(),
                    preview,
                    Duration::from_secs(4),
                );
            }
            CaptureJobResult::OcrDone(Err((summary, body))) => {
                self.push_transient_notification(
                    9962,
                    "Kaze Capture".to_owned(),
                    summary,
                    body,
                    Duration::from_secs(4),
                );
            }
            CaptureJobResult::QrDone(Ok(text)) => {
                let preview = sanitize_short_text(&text, 120);
                self.enqueue_copy_text(text.clone());
                if !self.clipboard_paused {
                    self.push_clipboard_text_entry(text);
                }
                self.push_transient_notification(
                    9963,
                    "Kaze Capture".to_owned(),
                    "QR code copied".to_owned(),
                    preview,
                    Duration::from_secs(4),
                );
            }
            CaptureJobResult::QrDone(Err((summary, body))) => {
                self.push_transient_notification(
                    9963,
                    "Kaze Capture".to_owned(),
                    summary,
                    body,
                    Duration::from_secs(4),
                );
            }
            CaptureJobResult::PinPngCopied(png) => {
                if self.live_mode {
                    self.owned_clipboard_selection = Some(None);
                }
                self.pending_clipboard_ops
                    .push(PendingClipboardOp::CopyImagePng(png.clone()));
                if self.live_mode {
                    spawn_detached_wl_copy_png(png);
                }
                self.push_transient_notification(
                    9964,
                    "Kaze Pin".to_owned(),
                    "Pinned image copied".to_owned(),
                    "Copied PNG to clipboard.".to_owned(),
                    Duration::from_secs(3),
                );
            }
            CaptureJobResult::PinSaved(Ok(path)) => {
                self.push_transient_notification(
                    9966,
                    "Kaze Pin".to_owned(),
                    "Pinned image saved".to_owned(),
                    path,
                    Duration::from_secs(4),
                );
            }
            CaptureJobResult::PinSaved(Err(err)) => {
                self.push_transient_notification(
                    9966,
                    "Kaze Pin".to_owned(),
                    "Failed to save pinned image".to_owned(),
                    err,
                    Duration::from_secs(4),
                );
            }
            CaptureJobResult::AnnotationSaved(Ok(path)) => {
                self.push_transient_notification(
                    9960,
                    "Kaze Capture".to_owned(),
                    "Annotated screenshot saved".to_owned(),
                    path,
                    Duration::from_secs(4),
                );
            }
            CaptureJobResult::AnnotationSaved(Err(err)) => {
                self.push_transient_notification(
                    9960,
                    "Kaze Capture".to_owned(),
                    "Failed to save screenshot".to_owned(),
                    err,
                    Duration::from_secs(4),
                );
            }
            CaptureJobResult::RegionSaved(Ok(path)) => {
                self.push_transient_notification(
                    9961,
                    "Kaze Shell".to_owned(),
                    "Screenshot saved".to_owned(),
                    path,
                    Duration::from_secs(4),
                );
            }
            CaptureJobResult::RegionSaved(Err(err)) => {
                self.push_transient_notification(
                    9961,
                    "Kaze Shell".to_owned(),
                    "Failed to save screenshot".to_owned(),
                    err,
                    Duration::from_secs(4),
                );
            }
            CaptureJobResult::KeybindsLoaded { generation, items } => {
                if generation != self.keybinds_load_gen {
                    return;
                }
                if !matches!(self.panel_manager.active(), Some(PanelId::Custom(name)) if name == "keybinds")
                {
                    return;
                }
                self.keybinds_items = items;
                self.sync_keybinds_selection();
                self.mark_panel_dirty();
            }
            CaptureJobResult::VmHubLoaded {
                generation,
                cli_available,
                kvm_ready,
                items,
            } => {
                if generation != self.vm_hub_load_gen {
                    return;
                }
                self.apply_vm_hub_snapshot(cli_available, kvm_ready, items);
            }
            CaptureJobResult::VmSnapshotsLoaded {
                generation,
                vm_name,
                result,
            } => {
                if generation != self.vm_hub_snaps_gen
                    || self.vm_hub_snaps_vm.as_deref() != Some(vm_name.as_str())
                {
                    return;
                }
                self.vm_hub_snaps_loading = false;
                match result {
                    Ok(snaps) => {
                        self.vm_hub_snaps = snaps;
                        if self.vm_hub_status.starts_with("Loading snapshots") {
                            self.vm_hub_status.clear();
                        }
                    }
                    Err(err) => {
                        self.vm_hub_snaps.clear();
                        self.vm_hub_status = err;
                    }
                }
                let max = self.vm_hub_max_scroll();
                self.vm_hub_scroll = self.vm_hub_scroll.clamp(0.0, max);
                self.mark_panel_dirty();
            }
            CaptureJobResult::VmSnapshotOpDone {
                generation,
                vm_name,
                action,
                tag,
                result,
            } => {
                if generation != self.vm_hub_snaps_gen
                    || self.vm_hub_snaps_vm.as_deref() != Some(vm_name.as_str())
                {
                    return;
                }
                self.vm_hub_snaps_loading = false;
                self.vm_hub_armed_snap_delete = None;
                match result {
                    Ok(snaps) => {
                        self.vm_hub_snaps = snaps;
                        self.vm_hub_status = match action.as_str() {
                            "save" => format!("Saved snapshot {tag}"),
                            "restore" => format!("Restored snapshot {tag}"),
                            "rm" => format!("Deleted snapshot {tag}"),
                            _ => format!("Snapshot {tag} updated"),
                        };
                    }
                    Err(err) => {
                        self.vm_hub_status = err;
                    }
                }
                let max = self.vm_hub_max_scroll();
                self.vm_hub_scroll = self.vm_hub_scroll.clamp(0.0, max);
                self.mark_panel_dirty();
            }
            CaptureJobResult::ScreenCaptureReady {
                generation,
                payload,
            } => {
                self.apply_screen_capture_result(generation, payload);
            }
        }
    }

    fn clear_clipboard_mirror(&mut self) {
        self.invalidate_clipboard_mutations();
        self.clipboard_history_changed();
        self.clipboard.entries.clear();
        self.clipboard_meta.clear();
        self.clipboard.selected = 0;
        self.clipboard_tex_cache.clear();
        self.clipboard_tex_order.clear();
        self.mark_panel_dirty();
    }

    fn cancel_panel_item_press(&mut self) {
        if self
            .pressed_target
            .take_if(|target| target.panel_item.is_some())
            .is_some()
        {
            self.motion.notify_panel_press(false);
            self.mark_panel_dirty();
        }
    }

    fn reset_clipboard_scroll(&mut self) {
        self.clipboard_scroll = 0.0;
        self.motion.reset_clipboard_scroll();
    }

    fn clipboard_history_changed(&mut self) {
        if self.panel_manager.active() == Some(&PanelId::Clipboard) {
            self.cancel_panel_item_press();
        }
        self.clipboard_generation = self.clipboard_generation.saturating_add(1);
        self.clipboard_confirm_delete = None;
        self.clipboard_confirm_clear = None;
        self.clipboard_selected_classify = None;
        self.mark_panel_dirty();
    }

    fn pending_delete_matches(&self, index: usize) -> bool {
        self.clipboard_confirm_delete
            .as_ref()
            .is_some_and(|pending| {
                pending.generation == self.clipboard_generation
                    && pending.index == index
                    && self.clipboard.entries.get(index) == Some(&pending.entry)
                    && self.clipboard_meta.get(index) == pending.meta.as_ref()
            })
    }

    fn clipboard_preview_identity(&self, index: usize) -> Option<ClipboardPreviewIdentity> {
        use std::hash::{DefaultHasher, Hash, Hasher};

        let entry = self.clipboard.entries.get(index)?;
        let meta = self.clipboard_meta.get(index);
        if let Some(meta) = meta.filter(|meta| !meta.id.0.is_empty()) {
            return Some(ClipboardPreviewIdentity::Mirrored(
                meta.id.clone(),
                meta.mime.clone(),
            ));
        }
        let mut hasher = DefaultHasher::new();
        entry.text.hash(&mut hasher);
        meta.map(|meta| &meta.mime).hash(&mut hasher);
        Some(ClipboardPreviewIdentity::Text(hasher.finish()))
    }

    fn clipboard_id(&self, index: usize) -> ClipboardId {
        self.clipboard_meta
            .get(index)
            .map(|m| m.id.clone())
            .unwrap_or_default()
    }

    fn take_clipboard_ops(&mut self, revision: u64) -> Vec<PendingClipboardOp> {
        if self.clipboard_revision != Some(revision) {
            self.pending_clipboard_ops.retain(|op| {
                !matches!(
                    op,
                    PendingClipboardOp::ClearUnpinned | PendingClipboardOp::ClearAll
                )
            });
        }
        std::mem::take(&mut self.pending_clipboard_ops)
    }

    fn invalidate_clipboard_mutations(&mut self) {
        self.pending_clipboard_ops.retain(|op| {
            !matches!(
                op,
                PendingClipboardOp::Delete(_)
                    | PendingClipboardOp::ClearUnpinned
                    | PendingClipboardOp::ClearAll
                    | PendingClipboardOp::TogglePin(_)
            )
        });
    }

    pub(super) fn sync_notification_storage_status(&mut self, services: &BackendServices) {
        let next = services.notification_status();
        if next.starts_with("Ready")
            && matches!(self.storage_error, Some((HistoryKind::Notifications, _)))
        {
            self.storage_error = None;
        }
        let status = match &self.storage_error {
            Some((HistoryKind::Notifications, error)) => format!("Error: {error}"),
            _ => next,
        };
        if self.notification_storage != status {
            self.notification_storage = status;
            self.mark_panel_dirty();
        }
    }

    fn sync_clipboard_storage_status(
        &mut self,
        clipboard: Option<&kaze_wayland::shell_wl::clipboard_service::ClipboardService>,
    ) {
        use kaze_wayland::shell_wl::clipboard_service::ClipboardPersistenceState;
        if clipboard
            .is_some_and(|service| service.persistence_state() == ClipboardPersistenceState::Ready)
            && matches!(self.storage_error, Some((HistoryKind::Clipboard, _)))
        {
            self.storage_error = None;
        }
        let status = match &self.storage_error {
            Some((HistoryKind::Clipboard, error)) => format!("Error: {error}"),
            _ => match clipboard {
                Some(service) if !service.history_retention() => {
                    "Disabled - clipboard history retention is off".into()
                }
                Some(service) => {
                    crate::application_services::storage::diagnostic(service.persistence_state())
                        .into()
                }
                None => "Unavailable - clipboard service inactive".into(),
            },
        };
        if self.clipboard_storage != status {
            self.clipboard_storage = status;
            self.mark_panel_dirty();
        }
    }

    pub(super) fn sync_storage_status(
        &mut self,
        services: &BackendServices,
        clipboard: Option<&kaze_wayland::shell_wl::clipboard_service::ClipboardService>,
    ) {
        self.sync_notification_storage_status(services);
        self.sync_clipboard_storage_status(clipboard);
    }

    pub(super) fn apply_storage_action(
        &mut self,
        services: &mut BackendServices,
        mut clipboard: Option<&mut kaze_wayland::shell_wl::clipboard_service::ClipboardService>,
    ) {
        let Some(action) = self.storage_action.take() else {
            return;
        };
        let kind = match action {
            StorageAction::Retry(kind) | StorageAction::Reset(kind) => kind,
        };
        if matches!(self.storage_error, Some((existing, _)) if existing == kind) {
            self.storage_error = None;
        }
        match services.storage_action(action, clipboard.as_deref_mut()) {
            Ok(()) => match kind {
                HistoryKind::Notifications => {
                    self.sync_notifications_from_backend(services);
                }
                HistoryKind::Clipboard => {
                    if let Some(service) = clipboard.as_deref() {
                        self.sync_clipboard_from_wayland(service);
                    }
                }
            },
            Err(error) => {
                self.storage_error = Some((kind, error.to_string()));
            }
        }
        self.sync_storage_status(services, clipboard.as_deref());
        self.mark_panel_dirty();
    }

    fn sync_clipboard_from_wayland(
        &mut self,
        service: &kaze_wayland::shell_wl::clipboard_service::ClipboardService,
    ) {
        self.sync_clipboard_storage_status(Some(service));
        let revision = service.change_serial();
        if let Some((provider, id, text)) = self.launcher_copy.take() {
            if self.clipboard_revision != Some(revision)
                && service.owned_clipboard_text().flatten().as_deref() == Some(&text)
            {
                self.queue_launcher_usage(&provider, &id);
            }
        }
        if !service.history_retention() {
            self.clipboard_revision = Some(revision);
            self.clear_clipboard_mirror();
            return;
        }
        let history = service.history();
        let mut entries = Vec::with_capacity(history.len());
        let mut meta = Vec::with_capacity(history.len());
        for entry in history {
            let is_image = entry.is_image();
            let text = if is_image {
                format!(
                    "[Image {} ({} KB)]",
                    entry.mime_type,
                    (entry.data.len() / 1024).max(1)
                )
            } else {
                String::from_utf8_lossy(&entry.data).into_owned()
            };
            entries.push(ClipboardEntry {
                text,
                pinned: entry.pinned,
            });
            meta.push(ClipboardItemMeta {
                id: ClipboardId(Arc::clone(&entry.data)),
                mime: entry.mime_type.clone(),
                metadata: if is_image {
                    format!("{} bytes", entry.data.len())
                } else {
                    format!("{} chars", entry.data.len())
                },
                image_bytes: is_image.then(|| Arc::clone(&entry.data)),
            });
        }
        if self.clipboard_revision == Some(revision)
            && self.clipboard.entries == entries
            && self.clipboard_meta == meta
        {
            return;
        }
        let selected = self.clipboard_id(self.clipboard.selected);
        self.clipboard_revision = Some(revision);
        self.clipboard_history_changed();
        self.clipboard.entries = entries;
        self.clipboard_meta = meta;
        self.clipboard.selected = selected.resolve(service).unwrap_or_else(|| {
            self.clipboard
                .selected
                .min(self.clipboard.entries.len().saturating_sub(1))
        });
        self.clipboard_tex_cache.clear();
        self.clipboard_tex_order.clear();
        if self.panel_manager.active() == Some(&PanelId::Clipboard) {
            self.mark_panel_dirty();
        } else {
            self.dirty = true;
        }
    }

    pub(super) fn switcher_scope_predicates(&self) -> (bool, bool) {
        let sw_cfg = &self.settings.config.shell.window_switcher;
        match self.switcher_scope.as_str() {
            "all" => (true, false),
            "output" => (false, false),
            "workspace" => (true, true),
            "current" => (false, true),
            _ => (sw_cfg.show_all_outputs, sw_cfg.current_workspace_only),
        }
    }

    pub(super) fn switcher_scope_label(&self) -> &'static str {
        match self.switcher_scope_predicates() {
            (true, false) => "All",
            (false, false) => "Output",
            (true, true) => "Workspace",
            (false, true) => "Current",
        }
    }

    pub(super) fn switcher_current_mod_bits(&self) -> u32 {
        (u32::from(self.current_modifiers.control) << 1)
            | (u32::from(self.current_modifiers.alt) << 2)
            | (u32::from(self.current_modifiers.super_key) << 3)
    }

    pub(super) fn switcher_handle_modifier_release(&mut self, released_bit: u32) -> bool {
        if released_bit == 0 {
            return false;
        }
        if released_bit == 2 && self.switcher_suppress_ctrl_release {
            self.switcher_suppress_ctrl_release = false;
            return false;
        }
        let current_bits = self.switcher_current_mod_bits() & !released_bit;
        if self.switcher_shortcut.modifiers() != 0 {
            if self.switcher_shortcut.modifiers() & released_bit == 0 {
                return false;
            }
            if !self
                .switcher_shortcut
                .note_release(released_bit, current_bits)
            {
                return false;
            }
            self.switcher_shortcut.begin_release_check();
            return self.switcher_shortcut.complete_release_check(current_bits);
        }
        if self
            .switcher_shortcut
            .note_release(released_bit, current_bits)
        {
            self.switcher_shortcut.begin_release_check();
            return self.switcher_shortcut.complete_release_check(current_bits);
        }
        false
    }

    pub(super) fn window_output_name(&self, win: &LiveWindow) -> Option<&str> {
        self.workspaces
            .iter()
            .find(|w| w.name == win.workspace || w.id.to_string() == win.workspace)
            .and_then(|w| self.workspace_outputs.get(&w.id))
            .map(String::as_str)
    }

    fn switcher_card_hit(id: &str) -> bool {
        id.starts_with("window:") || id.starts_with("close:")
    }

    fn invalidate_switcher_cards(&mut self) {
        if self.rendered_panel.as_ref() != Some(&PanelId::Switcher) {
            return;
        }
        self.switcher_hits_stale = true;
        self.motion.invalidate_panel_cache();
        if self
            .pressed_target
            .take_if(|target| {
                target.surface_id == "kaze-panel" && Self::switcher_card_hit(&target.hit_id)
            })
            .is_some()
        {
            self.motion.notify_panel_press(false);
        }
    }

    fn set_switcher_windows(&mut self, windows: Vec<(String, String)>) {
        if self.rendered_panel.as_ref() == Some(&PanelId::Switcher)
            && self
                .switcher
                .windows
                .iter()
                .map(|(id, _)| id)
                .ne(windows.iter().map(|(id, _)| id))
        {
            self.invalidate_switcher_cards();
        }
        self.switcher.set_windows(windows);
    }

    fn rebuild_switcher_windows(&mut self) {
        let prev_selected = self.switcher.selected;
        let prev_selected_id = self
            .switcher
            .windows
            .get(prev_selected)
            .map(|(id, _)| id.clone());
        if !self.running_windows.is_empty() {
            self.compositor_windows_synced = true;
        }
        if self.running_windows.is_empty() {
            if self.compositor_windows_synced {
                self.set_switcher_windows(Vec::new());
                self.switcher.selected = 0;
                self.switcher_grid_row = 0;
            }
            return;
        }
        let sw_cfg = &self.settings.config.shell.window_switcher;
        let (all_outputs, current_workspace_only) = self.switcher_scope_predicates();
        let active_ws_id = self.active_workspace;
        let active_ws_id_str = active_ws_id.to_string();
        let focused_out = self.focused_output.clone();
        let active_ws_keys: HashSet<String> = self
            .workspaces
            .iter()
            .filter(|w| {
                w.active
                    && (all_outputs
                        || focused_out.as_deref().is_none_or(|fo| {
                            self.workspace_outputs.get(&w.id).is_none_or(|wo| wo == fo)
                        }))
            })
            .flat_map(|w| [w.name.clone(), w.id.to_string()])
            .collect();
        let fallback_active_name = self
            .workspaces
            .iter()
            .find(|w| w.active)
            .map(|w| w.name.clone())
            .unwrap_or_else(|| active_ws_id_str.clone());
        let mut filtered: Vec<&LiveWindow> = self
            .running_windows
            .iter()
            .filter(|w| {
                let out_ok = all_outputs
                    || focused_out
                        .as_deref()
                        .is_none_or(|fo| self.window_output_name(w).is_none_or(|wo| wo == fo));
                let ws_ok = !current_workspace_only
                    || if !active_ws_keys.is_empty() {
                        active_ws_keys.contains(&w.workspace)
                    } else {
                        w.workspace == fallback_active_name || w.workspace == active_ws_id_str
                    };
                out_ok && ws_ok
            })
            .collect();
        if sw_cfg.mru {
            filtered.sort_by_key(|w| {
                self.window_mru
                    .iter()
                    .position(|id| id == &w.id)
                    .unwrap_or(usize::MAX)
            });
        }
        let ordered: Vec<(String, String)> = filtered
            .into_iter()
            .map(|w| (w.id.clone(), w.title.clone()))
            .collect();
        let len = ordered.len();
        let preserved = prev_selected_id
            .and_then(|target_id| ordered.iter().position(|(id, _)| id == &target_id));
        self.set_switcher_windows(ordered);
        self.switcher.selected =
            preserved.unwrap_or_else(|| prev_selected.min(len.saturating_sub(1)));
        self.switcher_grid_row = 0;
    }

    pub(super) fn close_switcher_window_at(&mut self, index: usize) -> bool {
        if index >= self.switcher.windows.len() {
            return false;
        }
        self.invalidate_switcher_cards();
        let (id, _) = self.switcher.windows.remove(index);
        self.pending_close_window = Some(id);
        if self.switcher.windows.is_empty() {
            self.switcher.selected = 0;
            self.switcher_grid_row = 0;
            self.panel_manager.close();
        } else {
            if index < self.switcher.selected {
                self.switcher.selected -= 1;
            }
            self.switcher.selected = self.switcher.selected.min(self.switcher.windows.len() - 1);
        }
        self.dirty = true;
        self.mark_panel_dirty();
        true
    }

    pub(super) fn toggle_switcher_scope(&mut self) {
        self.switcher_scope = if self.switcher_scope == "workspace" {
            "all".to_owned()
        } else {
            "workspace".to_owned()
        };
        self.rebuild_switcher_windows();
        self.switcher.selected = 0;
        self.switcher_grid_row = 0;
        self.dirty = true;
        self.mark_panel_dirty();
    }

    pub(super) fn calendar_month_event_indices(&self) -> Vec<(usize, u8, u8)> {
        let year = self.calendar.year;
        let month = self.calendar.month;
        let shown_month = format!("{year:04}-{month:02}");
        self.calendar
            .events
            .iter()
            .enumerate()
            .filter_map(|(idx, event)| {
                let start = format_local_unix_time(event.start, "%Y-%m-%d");
                let end = format_local_unix_time(
                    event.end.saturating_sub(1).max(event.start),
                    "%Y-%m-%d",
                );
                let start_month = start.get(..7)?;
                let end_month = end.get(..7)?;
                if shown_month.as_str() < start_month || shown_month.as_str() > end_month {
                    return None;
                }
                let day_start: u8 = if shown_month == start_month {
                    start.get(8..)?.parse().ok()?
                } else {
                    1
                };
                let day_end: u8 = if shown_month == end_month {
                    end.get(8..)?.parse().ok()?
                } else {
                    31
                };
                Some((idx, day_start, day_end))
            })
            .collect()
    }

    fn replace_workspace_snapshot(&mut self, workspaces: Vec<Workspace>, windows: Vec<LiveWindow>) {
        let previous = (self.panel_manager.active() == Some(&PanelId::Overview))
            .then(|| self.overview_workspaces_for(self.overview_capture.query()));
        self.workspaces = workspaces;
        self.running_windows = windows;
        let Some(previous) = previous else {
            return;
        };
        let current = self.overview_workspaces_for(self.overview_capture.query());
        let selected = previous.get(self.overview.selected);
        let focused = self.overview_capture.focused_window;
        let next = selected.and_then(|old| current.iter().position(|ws| ws.id == old.id));
        let window = focused.and_then(|i| {
            let id = &selected?.windows.get(i)?.id;
            current.get(next?)?.windows.iter().position(|w| &w.id == id)
        });
        self.overview.selected =
            next.unwrap_or_else(|| self.overview.selected.min(current.len().saturating_sub(1)));
        self.overview_capture.focused_window = window;
        self.overview_selection_lost |=
            (selected.is_some() && next.is_none()) || (focused.is_some() && window.is_none());
        self.mark_panel_dirty();
    }

    pub fn sync_from_compositor(&mut self, compositor: &LiveCompositor) {
        self.compositor_detected = compositor.detected_name().to_owned();
        self.compositor_socket_connected = compositor.is_socket_connected();
        let workspaces = compositor.workspaces().to_vec();
        let output_map_changed = &self.workspace_outputs != compositor.workspace_outputs();
        self.workspace_outputs = compositor.workspace_outputs().clone();
        if self.native_overview != compositor.overview()
            || self.windows_known != compositor.windows_known()
            || (compositor.active_layout().is_some()
                && self.layout_count != compositor.layout_count())
        {
            self.native_overview = compositor.overview();
            if compositor.active_layout().is_some() {
                self.layout_count = compositor.layout_count();
            }
            self.windows_known = compositor.windows_known();
            self.mark_bar_dirty();
            self.mark_dirty("kaze-overview-capture");
        }
        let alerts = compositor
            .alerts()
            .tokens()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let title = compositor.active_window_title().to_owned();
        let windows = compositor.windows().to_vec();
        let next_minimized: HashSet<String> = windows
            .iter()
            .filter(|w| compositor.is_window_minimized(&w.id))
            .map(|w| w.id.clone())
            .collect();
        if next_minimized != self.minimized_windows {
            self.minimized_windows = next_minimized;
            self.mark_bar_dirty();
            self.mark_dock_dirty();
        }
        let focused_changed = if let Some(out) = compositor.focused_output() {
            if self.focused_output.as_deref() != Some(out) {
                self.focused_output = Some(out.to_owned());
                true
            } else {
                false
            }
        } else {
            false
        };
        if focused_changed {
            if self.osd.is_active_at(Instant::now()) || self.motion.has_osd_animations() {
                self.mark_osd_dirty();
            }
            if !self.notifications.items.is_empty() || self.motion.has_toast_animations() {
                self.mark_toast_dirty();
            }
            if !self.active_submap.is_empty() {
                self.mark_dirty("kaze-submap");
            }
        }
        let next_fullscreen = compositor.fullscreen_active();
        if self.fullscreen_active != next_fullscreen {
            self.fullscreen_active = next_fullscreen;
            if self.osd_absorbed_active && next_fullscreen {
                self.osd_absorbed_active = false;
                self.mark_bar_dirty();
                if self.osd.is_active_at(Instant::now()) {
                    self.mark_osd_dirty();
                }
            }
        }
        let raw_submap = compositor.active_submap().trim();
        let next_submap = if raw_submap.is_empty()
            || raw_submap.eq_ignore_ascii_case("reset")
            || raw_submap.eq_ignore_ascii_case("default")
        {
            ""
        } else {
            raw_submap
        };
        if self.active_submap != next_submap {
            self.active_submap = next_submap.to_owned();
            self.mark_dirty("kaze-submap");
        }
        if let Some(layout) = compositor.active_layout() {
            let was_initialized = self.layout_initialized;
            self.layout_initialized = true;
            if self.keyboard_layout != layout {
                self.keyboard_layout = layout.to_owned();
                if was_initialized && !self.input_method.available() && !layout.is_empty() {
                    self.show_osd(OsdKind::KeyboardLayout, 1.0, false);
                }
                self.mark_bar_dirty();
                if self.locked {
                    self.mark_lock_dirty();
                }
            }
        }
        if focused_changed
            || output_map_changed
            || workspaces != self.workspaces
            || title != self.active_window_title
            || windows != self.running_windows
            || alerts != self.workspace_alerts
        {
            self.workspace_alerts = alerts;
            let mut next_active_by_output: HashMap<String, i32> = HashMap::new();
            for ws in workspaces.iter().filter(|w| w.active) {
                let out_key = self
                    .workspace_outputs
                    .get(&ws.id)
                    .cloned()
                    .or_else(|| self.focused_output.clone())
                    .unwrap_or_else(|| "__primary__".to_owned());
                next_active_by_output.insert(out_key, ws.id);
            }
            let mut changed_outputs = Vec::new();
            if !self.active_workspace_by_output.is_empty() {
                for (out_key, ws_id) in &next_active_by_output {
                    if self.active_workspace_by_output.get(out_key) != Some(ws_id) {
                        changed_outputs.push(out_key.clone());
                    }
                }
            }
            if !next_active_by_output.is_empty() {
                self.active_workspace_by_output = next_active_by_output;
            }
            if let Some(ws) = workspaces
                .iter()
                .filter(|w| w.active)
                .max_by_key(|ws| self.workspace_outputs.get(&ws.id) == self.focused_output.as_ref())
            {
                self.active_workspace = ws.id;
                self.motion.notify_workspace(ws.id);
            }
            if !changed_outputs.is_empty() {
                self.trigger_bar_workspace_peek_for_outputs(&changed_outputs);
            }
            if let Some(focused) = windows.iter().find(|w| w.focused) {
                self.window_mru.retain(|id| id != &focused.id);
                self.window_mru.insert(0, focused.id.clone());
                self.cc_last_focused_app = Some((focused.app_id.clone(), focused.title.clone()));
            } else {
                self.cc_last_focused_app = None;
            }
            self.window_mru
                .retain(|id| windows.iter().any(|w| &w.id == id));
            self.replace_workspace_snapshot(workspaces, windows);
            self.active_window_title = title;
            self.compositor_windows_synced = true;
            self.rebuild_switcher_windows();
            self.mark_bar_dirty();
            self.mark_dock_dirty();
            if matches!(
                self.panel_manager.active(),
                Some(&PanelId::Switcher | &PanelId::Launcher)
            ) {
                self.mark_panel_dirty();
            }
        }
    }

    fn overview_capture_enabled(&self) -> bool {
        let shell = &self.settings.config.shell;
        !self.locked
            && self.native_overview
            && !self.motion.has_panel_animations()
            && self.panel_manager.active().is_none()
            && self.active_tray_menu.is_none()
            && match self.compositor_detected.as_str() {
                "niri" => shell.niri_overview_type_to_launch_enabled,
                "umbriel" => shell.umbriel_overview_type_to_launch_enabled,
                _ => false,
            }
    }

    fn app_launched(&mut self) {
        let shell = &self.settings.config.shell;
        self.pending_close_overview = self.native_overview
            && match self.compositor_detected.as_str() {
                "niri" => shell.niri_overview_close_on_launch_enabled,
                "umbriel" => shell.umbriel_overview_close_on_launch_enabled,
                _ => false,
            };
    }

    pub fn flush_compositor(&mut self, compositor: &mut LiveCompositor) {
        if self.locked {
            self.pending_workspace_switch = None;
            self.pending_focus_window = None;
            self.pending_minimize_window = None;
            self.pending_close_window = None;
            self.pending_close_windows.clear();
        } else {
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
            if let Some(window_id) = self.pending_minimize_window.take() {
                let _ = compositor.minimize_window(&window_id);
                compositor.refresh();
                self.sync_from_compositor(compositor);
            }
            let mut closed_any = false;
            if let Some(window_id) = self.pending_close_window.take() {
                let _ = compositor.close_window(&window_id);
                closed_any = true;
            }
            for window_id in std::mem::take(&mut self.pending_close_windows) {
                let _ = compositor.close_window(&window_id);
                closed_any = true;
            }
            if closed_any {
                compositor.refresh();
                self.sync_from_compositor(compositor);
            }
        }
        if std::mem::take(&mut self.pending_close_overview) && !self.locked && self.native_overview
        {
            let _ = compositor.close_overview();
        }
        if self.pending_layout_cycle {
            self.pending_layout_cycle = false;
            let _ = compositor.cycle_keyboard_layout();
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

    fn sync_spectrum(&mut self, backends: &mut LiveBackends) {
        let want_spectrum = (self.panel_manager.active() == Some(&PanelId::ControlCenter)
            && self.control_center.active_tab == ControlCenterTab::Media
            && self.media_playing
            && self
                .settings
                .config
                .control_center
                .media_tab
                .show_visualizer)
            || self.bar_has_audio_visualizer();
        if !self.locked && want_spectrum && !self.spectrum_listening {
            backends.set_spectrum_listening(true);
            self.spectrum_listening = true;
        } else if (self.locked || !want_spectrum) && self.spectrum_listening {
            backends.set_spectrum_listening(false);
            self.spectrum_listening = false;
            self.media_spectrum.clear();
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
        for op in std::mem::take(&mut self.pending_audio_ops) {
            match op {
                PendingAudioOp::CycleOutput => {
                    if let Ok(label) = backends.cycle_output_device() {
                        self.audio_output_device = label;
                        self.mark_bar_dirty();
                        if self.panel_manager.active().is_some() {
                            self.mark_panel_dirty();
                        }
                    }
                }
                PendingAudioOp::CycleInput => {
                    if let Ok(label) = backends.cycle_input_device() {
                        self.audio_input_device = label;
                        self.mark_bar_dirty();
                        if self.panel_manager.active().is_some() {
                            self.mark_panel_dirty();
                        }
                    }
                }
                PendingAudioOp::SelectOutput(id) => {
                    if backends.set_output_device(id).is_ok() {
                        let snap = backends.audio_snapshot();
                        self.apply_audio_snapshot(snap);
                    }
                }
                PendingAudioOp::SelectInput(id) => {
                    if backends.set_input_device(id).is_ok() {
                        let snap = backends.audio_snapshot();
                        self.apply_audio_snapshot(snap);
                    }
                }
                PendingAudioOp::MoveStreamOutput(stream_id, sink_id) => {
                    if backends
                        .move_program_output(stream_id, Some(sink_id))
                        .is_ok()
                    {
                        let snap = backends.audio_snapshot();
                        self.apply_audio_snapshot(snap);
                    }
                }
                PendingAudioOp::StreamVolume(id, vol) => {
                    if backends.set_stream_volume(id, vol).is_ok() {
                        if let Some(stream) = self.audio_streams.iter_mut().find(|s| s.id == id) {
                            stream.volume = vol;
                        }
                        if self.panel_manager.active().is_some() {
                            self.mark_panel_dirty();
                        }
                    }
                }
                PendingAudioOp::StreamMuteToggle(id) => {
                    if let Ok(muted) = backends.toggle_stream_mute(id) {
                        if let Some(stream) = self.audio_streams.iter_mut().find(|s| s.id == id) {
                            stream.muted = muted;
                        }
                        if self.panel_manager.active().is_some() {
                            self.mark_panel_dirty();
                        }
                    }
                }
            }
        }
        if let Some(percent) = self.pending_volume.take() {
            let max_vol = if self.settings.config.audio.enable_overdrive {
                150
            } else {
                100
            };
            if let Ok(actual) = backends.set_volume_with_max(percent, max_vol) {
                self.audio_volume = actual;
                self.control_center.volume = f32::from(actual) / 100.0;
                self.mark_bar_dirty();
                if self.panel_manager.active().is_some() {
                    self.mark_panel_dirty();
                }
            }
        }
        if self.pending_mute_toggle {
            self.pending_mute_toggle = false;
            if let Ok(muted) = backends.toggle_mute() {
                self.audio_muted = muted;
                self.mark_bar_dirty();
                if self.panel_manager.active().is_some() {
                    self.mark_panel_dirty();
                }
            }
        }
        if let Some(percent) = self.pending_mic_volume.take() {
            if let Ok(actual) = backends.set_mic_volume(percent) {
                self.control_center.mic_volume = f32::from(actual) / 100.0;
                self.mark_bar_dirty();
                if self.panel_manager.active().is_some() {
                    self.mark_panel_dirty();
                }
            }
        }
        if self.pending_mic_mute_toggle {
            self.pending_mic_mute_toggle = false;
            if let Ok(muted) = backends.toggle_mic_mute() {
                self.control_center.mic_muted = muted;
                self.mark_bar_dirty();
                if self.panel_manager.active().is_some() {
                    self.mark_panel_dirty();
                }
            }
        }
        for cmd in std::mem::take(&mut self.pending_tray_commands) {
            backends.send_tray_command(cmd);
        }
        if let Some(percent) = self.pending_brightness.take() {
            let min_b = min_brightness_percent(&self.settings.config.brightness);
            let clamped = percent.clamp(min_b, 100);
            power_services.send_command(LivePowerCommand::SetBrightness(clamped));
            self.brightness_percent = Some(clamped);
            self.control_center.brightness = f32::from(clamped) / 100.0;
            self.mark_bar_dirty();
            self.mark_osd_dirty();
            if self.panel_manager.active().is_some() {
                self.mark_panel_dirty();
            }
        }
        self.flush_launcher_usage();
        if let Some((provider, id, track)) = self.pending_dmenu_activate.take() {
            if !self.locked && features.activate_dmenu_result(&provider, &id) && track {
                self.queue_launcher_usage(&provider, &id);
                self.flush_launcher_usage();
            }
        }
        if self.pending_clipboard_ops.is_empty() {
            self.launcher_copy = None;
        }
        self.launcher_dmenu_overview = features.dmenu_provider_overview();
        if std::mem::take(&mut self.pending_launcher_cache_clear) {
            features.clear_launcher_session_cache();
        }
        if let Some(query) = self.pending_launcher_query.take() {
            if self.dmenu_active {
                let items = features.query_dmenu(&query);
                self.launcher.set_results(items);
            } else {
                let extras = if query.is_empty() && self.launcher_section != 2 {
                    Vec::new()
                } else {
                    let mut combined = backends.search_launcher_extras_with_config(
                        &query,
                        &self.settings.config.shell.launcher,
                    );
                    let win_pairs: Vec<(String, String)> = self
                        .running_windows
                        .iter()
                        .map(|w| (w.id.clone(), w.title.clone()))
                        .collect();
                    let wallpapers: Vec<PathBuf> = self
                        .wallpaper_panel
                        .items
                        .iter()
                        .map(|w| PathBuf::from(&w.path))
                        .collect();
                    let clip_entries: Vec<(usize, String, bool)> = self
                        .clipboard
                        .entries
                        .iter()
                        .enumerate()
                        .filter(|(idx, _)| {
                            self.clipboard_meta
                                .get(*idx)
                                .is_none_or(|m| !m.mime.starts_with("image/"))
                        })
                        .map(|(idx, e)| (idx, e.text.clone(), e.pinned))
                        .collect();
                    combined.extend(features.search_providers_with_config(
                        &query,
                        &win_pairs,
                        &wallpapers,
                        &clip_entries,
                        &self.settings.config.shell.launcher,
                    ));
                    combined
                };
                self.launcher.set_extra_results(extras);
            }
            self.mark_panel_dirty();
        }
        if let Some(selection) = self.dmenu_finished.take() {
            features.finish_dmenu(selection.as_deref());
            self.dmenu_active = false;
            if selection.is_some() {
                if let Some((ax, ay, _)) = self.last_bar_exec_anchor {
                    self.last_bar_exec_anchor = Some((ax, ay, Instant::now()));
                }
                if let Some((cmd, _)) = self.last_bar_exec_command.take() {
                    self.last_bar_exec_command = Some((cmd, Instant::now()));
                }
            } else {
                self.active_dmenu_source_command = None;
                if self.pending_bar_exec_commands.is_empty() {
                    self.last_bar_exec_anchor = None;
                    self.last_bar_exec_command = None;
                }
            }
            self.sync_launcher_from_config();
            self.mark_panel_dirty();
        }
        if self.locked {
            self.pending_bar_exec_commands.clear();
        } else {
            for cmd in std::mem::take(&mut self.pending_bar_exec_commands) {
                let _ = crate::live_features::spawn_detached_shell_command(&cmd);
            }
        }
        if let Some((generated, dark)) = self.pending_theme_templates.take() {
            features.sync_theme(&self.settings.config, self.wallpaper_path.as_deref());
            if let Some(palette) = generated {
                features.apply_theme_templates_service(
                    &self.settings.config,
                    &palette,
                    dark,
                    self.wallpaper_path.as_deref(),
                );
            } else {
                LiveFeatures::sync_color_scheme_async(&self.settings.config, dark);
            }
        }
        for cmd in std::mem::take(&mut self.pending_media_net) {
            media_net.send_command(cmd);
        }
        if let Some(url) = self.media_art_url.clone() {
            if self.media_art_path.is_none() {
                features.request_media_art_download(&url);
            }
        }
        if self.cc_weather_refresh_requested {
            self.cc_weather_refresh_requested = false;
            features.reload_weather(&self.settings.config, true);
            features.request_weather_refresh();
        }
        if !self.settings.config.shell.screen_time_enabled {
            self.cc_screen_time_synced_app = None;
            self.cc_screen_time_refresh = false;
            if self.cc_screen_time_total != "Disabled"
                || !self.cc_screen_time_apps.is_empty()
                || !self.cc_screen_time_bars.is_empty()
            {
                self.cc_screen_time_total = "Disabled".to_owned();
                self.cc_screen_time_apps.clear();
                self.cc_screen_time_bars.clear();
            }
        } else {
            if self.cc_screen_time_synced_app != self.cc_last_focused_app {
                self.cc_screen_time_synced_app = self.cc_last_focused_app.clone();
                features.ensure_screen_time_loaded(self.desktop_entries.clone());
                let app_id = self.cc_last_focused_app.as_ref().map(|(a, _)| a.as_str());
                let title = self.cc_last_focused_app.as_ref().map(|(_, t)| t.as_str());
                features.screen_time.on_focus_change(
                    app_id,
                    title,
                    Instant::now(),
                    SystemTime::now(),
                );
            }
            if self.cc_screen_time_refresh
                || (self.panel_manager.active() == Some(&PanelId::ControlCenter)
                    && self.control_center.active_tab == ControlCenterTab::ScreenTime)
            {
                self.cc_screen_time_refresh = false;
                features.ensure_screen_time_loaded(self.desktop_entries.clone());
                features.screen_time.tick(Instant::now(), SystemTime::now());
                let range_days = match self.cc_screen_time_range {
                    1 => 7,
                    2 => 30,
                    _ => 1,
                };
                let snap = features.screen_time.snapshot(range_days);
                self.cc_screen_time_total = format_duration_short(snap.total);
                let max_app = snap.apps.first().map_or(1, |a| a.total.as_secs().max(1));
                self.cc_screen_time_apps = snap
                    .apps
                    .iter()
                    .take(12)
                    .map(|app| {
                        let frac = (app.total.as_secs() as f32 / max_app as f32).clamp(0.02, 1.0);
                        (
                            app.app_key.clone(),
                            app.display_name.clone(),
                            format_duration_short(app.total),
                            frac,
                        )
                    })
                    .collect();
                let max_bucket = snap
                    .buckets
                    .iter()
                    .map(|d| d.as_secs())
                    .max()
                    .unwrap_or(1)
                    .max(1);
                self.cc_screen_time_bars = snap
                    .bucket_labels
                    .iter()
                    .zip(snap.buckets.iter())
                    .map(|(lbl, dur)| (lbl.clone(), dur.as_secs() as f32 / max_bucket as f32))
                    .collect();
            }
        }
        self.resolve_needed_icons(backends);
        if let Some(mode) = self.pending_screenshot.take() {
            let delay_ms = std::mem::take(&mut self.pending_screenshot_delay_ms);
            if !self.locked {
                let cfg_snap = self.settings.config.clone();
                let tx = self.capture_job_tx.clone();
                let wakeup = self.wallpaper_scan_wakeup.clone();
                let _ = std::thread::Builder::new()
                    .name("kaze-screenshot".to_owned())
                    .spawn(move || {
                        if delay_ms > 0 {
                            std::thread::sleep(Duration::from_millis(delay_ms));
                        }
                        let res = LiveFeatures::take_screenshot_with_config(&cfg_snap, &mode).map(
                            |path| {
                                if path.as_os_str().is_empty() {
                                    "Copied screenshot to clipboard.".to_owned()
                                } else {
                                    path.display().to_string()
                                }
                            },
                        );
                        let _ = tx.send(CaptureJobResult::RegionSaved(res));
                        if let Some(wake) = wakeup {
                            wake();
                        }
                    });
            }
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

    pub fn lock_output_is_interactive(&self, output_name: &str) -> bool {
        let selected = &self.settings.config.lockscreen.monitors;
        if selected.is_empty() || output_name.is_empty() {
            return true;
        }
        let known_outputs: Vec<&str> = self
            .output_sizes
            .keys()
            .map(String::as_str)
            .chain(self.lock_output_sizes.keys().map(String::as_str))
            .chain(std::iter::once(output_name))
            .collect();
        let any_present = known_outputs.iter().any(|candidate| {
            let ident = Self::output_identity(candidate);
            selected
                .iter()
                .any(|matcher| kaze_config::config_types::output_matches_selector(matcher, &ident))
        });
        if !any_present {
            return true;
        }
        let ident = Self::output_identity(output_name);
        selected
            .iter()
            .any(|matcher| kaze_config::config_types::output_matches_selector(matcher, &ident))
    }

    pub fn lock_wallpaper_path_for_output(&self, output_name: Option<&str>) -> Option<String> {
        let dedicated = self.settings.config.lockscreen.wallpaper.trim();
        if !dedicated.is_empty() {
            return Some(
                kaze_config::expand_config_path(dedicated)
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        if !self.settings.config.wallpaper.enabled {
            return None;
        }
        if let Some(name) = output_name.filter(|name| !name.is_empty()) {
            if let Some(path) = self.per_monitor_wallpapers.get(name) {
                if !path.is_empty() {
                    return Some(path.clone());
                }
            }
        }
        self.wallpaper_path.clone()
    }

    pub fn render_lock_scene_for(&mut self, width: u32, height: u32) -> Scene {
        self.render_lock_scene_for_output(None, width, height)
    }

    pub fn render_lock_scene_for_output(
        &mut self,
        output_name: Option<&str>,
        width: u32,
        height: u32,
    ) -> Scene {
        let monitor_w = width.max(640);
        let monitor_h = height.max(480);
        self.sync_lockscreen_status();
        let interactive = output_name.is_none_or(|name| self.lock_output_is_interactive(name));
        let mut state = self.lock_parity_state(monitor_w, monitor_h);
        state.blackout = !interactive;
        let wallpaper = if interactive {
            self.lock_wallpaper_path_for_output(output_name)
                .as_deref()
                .and_then(|path| {
                    if self.live_mode {
                        kaze_render::load_scaled_image_texture(path, monitor_w, monitor_h)
                    } else {
                        kaze_render::load_scaled_image_texture_sync(path, monitor_w, monitor_h)
                    }
                })
        } else {
            None
        };
        let avatar = if interactive {
            if self.live_mode {
                kaze_render::load_scaled_image_texture(
                    &self.settings.config.shell.avatar_path,
                    128,
                    128,
                )
            } else {
                kaze_render::load_scaled_image_texture_sync(
                    &self.settings.config.shell.avatar_path,
                    128,
                    128,
                )
            }
        } else {
            None
        };
        state.wallpaper = wallpaper.as_ref();
        state.avatar = avatar.as_ref();
        let mut scene = parity_bridge::render_lockscreen_scene_parity(&self.style, &state);
        self.motion
            .apply_lock_transition(monitor_w, monitor_h, &mut scene);
        scene
    }

    fn lock_parity_state(&self, width: u32, height: u32) -> LockscreenParity<'_> {
        let error_msg = self.lockscreen.error_text();
        let pam_error = if self.lockscreen.auth_state == AuthState::Failed {
            Some(if error_msg.is_empty() {
                "Authentication failed"
            } else {
                error_msg
            })
        } else {
            None
        };
        LockscreenParity {
            width,
            height,
            username: &self.lockscreen.user_name,
            clock: &self.lockscreen.clock,
            date: &self.lockscreen.date,
            password_chars: self.lockscreen.password_mask().chars().count(),
            password_plain: Some(self.lockscreen.password_text()),
            password_revealed: self.lockscreen.password_revealed,
            authenticating: self.lockscreen.authenticating
                || self.lockscreen.auth_state == AuthState::Authenticating,
            caps_lock: self.lockscreen.caps_lock,
            pam_error,
            fingerprint_status: (!self.lockscreen.fingerprint_status.is_empty())
                .then_some(self.lockscreen.fingerprint_status.as_str()),
            fingerprint_error: self.lockscreen.fingerprint_error,
            media_title: (!self.lockscreen.media_summary.is_empty())
                .then_some(self.lockscreen.media_summary.as_str()),
            media_playing: self.media_playing,
            keyboard_layout: (!self.keyboard_layout.is_empty())
                .then_some(self.keyboard_layout.as_str()),
            blurred_desktop: self.settings.config.lockscreen.blurred_desktop,
            theme: parity_session::control_theme_from_config(&self.settings.config),
            ..LockscreenParity::default()
        }
    }

    fn revoke_lock_grace(&mut self) {
        self.lock_grace_revoked = true;
        self.lock_started_boottime_secs = None;
    }

    fn resolve_lock_requests(&mut self, message: &str) {
        self.lock_reply_deadline = None;
        for reply in self.lock_replies.drain(..) {
            let _ = reply.send(message.into());
        }
    }

    fn begin_lock(&mut self, from_suspend: bool) -> bool {
        if !self.settings.config.lockscreen.enabled {
            return false;
        }
        let was_locked = self.locked;
        self.locked = true;
        if from_suspend {
            self.revoke_lock_grace();
        } else if !was_locked {
            self.lock_grace_revoked = false;
            self.lock_started_boottime_secs = Some(live_session::clock_boottime_secs());
        }
        if !was_locked || from_suspend {
            self.lock_auth_generation = self.lock_auth_generation.wrapping_add(1);
            self.lockscreen.reset_for_lock();
            self.lock_last_pointer_pos = None;
            drop(self.pending_lock_password.take());
        }
        let had_dmenu = self.dmenu_active || self.dmenu_finished.is_some();
        self.hot_corner_armed = None;
        self.hot_corner_triggered = None;
        self.dock_drag_press = None;
        self.pending_bar_exec_commands.clear();
        self.pending_dmenu_activate = None;
        self.launcher_copy = None;
        self.pending_launcher_query = None;
        self.pending_screenshot = None;
        self.pending_screenshot_delay_ms = 0;
        self.pending_toplevel_move = false;
        self.pending_eyedropper_capture = false;
        self.pending_region_capture = false;
        self.pending_region_post_capture = None;
        self.pending_annotation_capture = false;
        self.pending_switcher_capture = false;
        self.pending_clipboard_auto_paste = false;
        self.pending_blocking_session = None;
        self.pending_workspace_switch = None;
        self.pending_focus_window = None;
        self.pending_minimize_window = None;
        self.pending_close_window = None;
        self.pending_close_windows.clear();
        self.pending_notif_actions.clear();
        self.pending_tray_commands
            .retain(|cmd| matches!(cmd, LiveTrayCommand::CloseMenu { .. }));
        self.desktop_widgets.set_edit_mode(false);
        self.lockscreen_widgets_editing = false;
        self.toast_reply_state = None;
        self.hovered_toast_id = None;
        self.toast_hover_hit = None;
        self.toast_drag = None;
        self.toast_expanded_ids.clear();
        self.toast_expanded_groups.clear();
        self.toast_scroll_accum.clear();
        self.toast_paused_remaining.clear();
        self.pressed_target = None;
        self.panel_slider = None;
        self.active_scrollbar = None;
        self.panel_hover = None;
        self.panel_scroll_hover = None;
        self.slider_dirty_pending = false;
        self.settings_focus = None;
        self.settings_preedit.clear();
        self.clipboard_preedit.clear();
        self.color_picker_state.focused_field = None;
        self.color_picker_state.dragging = None;
        self.vm_hub_armed_delete = None;
        self.vm_hub_armed_snap_delete = None;
        self.panel_keyboard_relax_at = None;
        self.panel_keyboard_relaxed = false;
        self.focus_grab_transition_grace_until = None;
        self.switcher_shortcut.reset();
        self.bar_hover_by_output.clear();
        self.dock_hover_by_output.clear();
        self.bar_scroll_accum.clear();
        if let Some(pin) = self.pin_overlay.as_mut() {
            pin.drag_grab = None;
            pin.pending_drag_pos = None;
            pin.hovered = false;
            pin.hover_btn = None;
        }
        self.clear_tooltip();
        self.tooltip_from_dock = false;
        self.tooltip_output = None;
        self.close_active_panel_with_cleanup();
        if had_dmenu {
            self.dmenu_finished = Some(None);
        }
        self.plugin_layer_title.clear();
        self.dmenu_active = false;
        self.last_bar_exec_command = None;
        self.last_bar_exec_anchor = None;
        self.suppress_bar_exec_dmenu_until = None;
        self.close_tray_menu();
        self.cancel_polkit_if_inactive();
        self.mark_all_dirty();
        true
    }

    fn finish_unlock_cleanup(&mut self) {
        self.locked = false;
        self.lock_confirmed = false;
        self.lock_started_boottime_secs = None;
        self.lock_last_pointer_pos = None;
        self.pending_suspend_after_lock = false;
        self.pending_suspend_action = None;
        self.lockscreen_widgets_editing = false;
        drop(self.pending_lock_password.take());
        self.lock_auth_generation = self.lock_auth_generation.wrapping_add(1);
        self.lockscreen.reset_for_lock();
        self.mark_all_dirty();
    }

    fn run_session_action(&mut self, sa: SessionAction) -> Result<(), String> {
        self.dispatch_session_action(sa, None)
    }

    fn dispatch_session_action(
        &mut self,
        sa: SessionAction,
        command: Option<&str>,
    ) -> Result<(), String> {
        let resolved = live_session::resolve_session_action(
            sa.clone(),
            command,
            &self.settings.config.shell.session.power,
        );
        self.dispatch_resolved_session_action(sa, resolved)
    }

    fn dispatch_resolved_session_action(
        &mut self,
        original: SessionAction,
        sa: SessionAction,
    ) -> Result<(), String> {
        let hook = match original {
            SessionAction::Logout => Some(kaze_hooks::HookKind::LoggingOut),
            SessionAction::Reboot | SessionAction::RebootUefi => {
                Some(kaze_hooks::HookKind::Rebooting)
            }
            SessionAction::Shutdown => Some(kaze_hooks::HookKind::ShuttingDown),
            _ => None,
        };
        if self.live_mode {
            if let Some(kind) = hook {
                self.pending_blocking_session = Some((kind, sa));
                self.dirty = true;
                return Ok(());
            }
        }
        (self.session_executor)(sa)
    }

    fn execute_session_entry(&mut self, action: &str, command: Option<&str>) {
        let armed_power = self.session_pending_power.take();
        self.cancel_session_countdown();
        let command = command.map(str::trim).filter(|cmd| !cmd.is_empty());
        match action {
            "lock" if command.is_none() => {
                self.begin_lock(false);
            }
            "lock_and_suspend" if command.is_none() => {
                let suspend = armed_power.as_ref().map(|power| {
                    live_session::resolve_session_action(SessionAction::Suspend, None, power)
                });
                if self.live_mode {
                    if self.begin_lock(true) {
                        self.pending_suspend_after_lock = true;
                        self.pending_suspend_action = suspend;
                    }
                } else {
                    self.close_panel_and_sync();
                    if let Some(resolved) = suspend {
                        let _ =
                            self.dispatch_resolved_session_action(SessionAction::Suspend, resolved);
                    } else {
                        let _ = self.run_session_action(SessionAction::Suspend);
                    }
                }
            }
            "command" if command.is_none() => self.close_panel_and_sync(),
            other => {
                if let Some(sa) = session_action(other) {
                    self.close_panel_and_sync();
                    if let Some(power) = armed_power {
                        let resolved =
                            live_session::resolve_session_action(sa.clone(), command, &power);
                        let _ = self.dispatch_resolved_session_action(sa, resolved);
                    } else {
                        let _ = self.dispatch_session_action(sa, command);
                    }
                }
            }
        }
        self.dirty = true;
    }

    fn session_countdown_matches(&self, session: &SessionParity) -> bool {
        self.session_countdown.is_some_and(|(index, _, _)| {
            index == self.session_selected_idx
                && session
                    .entries
                    .get(index)
                    .is_some_and(|entry| self.session_pending_entry.as_ref() == Some(entry))
        })
    }

    fn cancel_session_countdown(&mut self) {
        self.session_countdown = None;
        self.session_pending_entry = None;
        self.session_pending_power = None;
        if let Some(config) = self.deferred_session_config.take() {
            self.settings.config.shell.session = config;
        }
        self.session_menu.cancel_confirmation();
    }

    fn tick_session_countdown(&mut self, now: Instant) -> bool {
        if self.locked {
            self.cancel_session_countdown();
            return false;
        }
        let Some((_, deadline, _)) = self.session_countdown else {
            return false;
        };
        let session = SessionParity::from_config(&self.settings.config);
        if !matches!(self.panel_manager.active(), Some(PanelId::Custom(name)) if name == "session")
            || !self.session_countdown_matches(&session)
        {
            self.cancel_session_countdown();
            self.mark_panel_dirty();
            return false;
        }
        if now >= deadline {
            let Some(entry) = self.session_pending_entry.take() else {
                return false;
            };
            self.execute_session_entry(&entry.action, entry.command.as_deref());
            return true;
        }
        self.dirty = true;
        true
    }

    fn clear_tooltip(&mut self) {
        self.tooltip_hover_bar = None;
        self.tooltip_candidate = None;
        self.tooltip_hide_deadline = None;
        if self.tooltip_shown.take().is_some() {
            self.mark_tooltip_dirty();
        }
    }

    fn update_tooltip_candidate(&mut self, target: Option<(String, Rect)>, from_dock: bool) {
        if self.locked {
            self.clear_tooltip();
            return;
        }
        match target {
            Some((text, rect)) if !text.is_empty() => {
                self.tooltip_from_dock = from_dock;
                if from_dock {
                    self.tooltip_hover_bar = None;
                }
                self.tooltip_hide_deadline = None;
                if let Some((shown_text, shown_rect)) = &self.tooltip_shown {
                    if shown_text != &text || *shown_rect != rect {
                        self.tooltip_shown = Some((text.clone(), rect));
                        self.mark_tooltip_dirty();
                    }
                    self.tooltip_candidate = Some((text, rect, Instant::now()));
                } else if self
                    .tooltip_candidate
                    .as_ref()
                    .is_none_or(|(cand, cand_rect, _)| cand != &text || *cand_rect != rect)
                {
                    self.tooltip_candidate =
                        Some((text, rect, Instant::now() + Duration::from_millis(500)));
                }
            }
            _ => {
                if self.tooltip_shown.is_some() {
                    self.tooltip_candidate = None;
                    if self.tooltip_hide_deadline.is_none() {
                        self.tooltip_hide_deadline =
                            Some(Instant::now() + Duration::from_millis(140));
                    }
                } else {
                    self.clear_tooltip();
                }
            }
        }
    }

    fn tick_tooltip(&mut self, now: Instant) -> bool {
        if self.locked {
            self.clear_tooltip();
            return false;
        }
        if let Some(hide_at) = self.tooltip_hide_deadline {
            if now >= hide_at {
                self.clear_tooltip();
                return true;
            }
        }
        if self.tooltip_shown.is_some() {
            return false;
        }
        if let Some((text, rect, deadline)) = &self.tooltip_candidate {
            if now >= *deadline {
                self.tooltip_hide_deadline = None;
                self.tooltip_shown = Some((text.clone(), *rect));
                self.mark_tooltip_dirty();
                return true;
            }
        }
        false
    }

    fn needs_system_monitor(&self) -> bool {
        if self.panel_manager.active() == Some(&PanelId::ControlCenter)
            && self.control_center.active_tab == ControlCenterTab::System
        {
            return true;
        }
        if !self.settings.config.system.monitor.enabled {
            return false;
        }
        if self.settings.config.desktop_widgets.enabled
            && self
                .settings
                .config
                .desktop_widgets
                .widgets
                .iter()
                .any(|w| {
                    w.enabled
                        && matches!(
                            DesktopWidgetKind::from_name(&w.r#type),
                            Some(DesktopWidgetKind::SystemMonitor)
                        )
                })
        {
            return true;
        }
        self.settings
            .config
            .bars
            .iter()
            .filter(|bar| bar.enabled)
            .any(|bar| {
                bar.start_widgets
                    .iter()
                    .chain(bar.center_widgets.iter())
                    .chain(bar.end_widgets.iter())
                    .any(|w| {
                        matches!(
                            w.as_str(),
                            "system-monitor"
                                | "cpu"
                                | "ram"
                                | "memory"
                                | "temperature"
                                | "network-speed"
                                | "gpu"
                                | "disk"
                        )
                    })
            })
    }

    fn launcher_result(&self, id: &str) -> Option<&LauncherResult> {
        let results = self.launcher.results();
        results
            .get(self.launcher.selected())
            .filter(|item| item.id == id)
            .or_else(|| results.iter().find(|item| item.id == id))
    }

    fn launcher_tracks_usage(&self, provider: &str) -> bool {
        use kaze_launcher::launcher_provider::LauncherProvider;
        let config = &self.settings.config.shell.launcher;
        config.track_usage
            && match provider {
                "Applications" => kaze_launcher::app_provider::AppProvider::default().track_usage(),
                "Panels" => kaze_launcher::panel_provider::PanelProvider::default().track_usage(),
                "Wallpaper" => {
                    kaze_launcher::wallpaper_provider::WallpaperProvider::default().track_usage()
                }
                "emoji" | "Emoji" => true,
                _ => provider
                    .strip_prefix("dmenu.")
                    .and_then(|id| config.dmenu.entries.iter().find(|entry| entry.id == id))
                    .is_some_and(|entry| LiveFeatures::dmenu_provider(entry).track_usage()),
            }
    }

    fn queue_launcher_usage(&mut self, provider: &str, id: &str) {
        if !id.is_empty() && self.launcher_tracks_usage(provider) {
            self.pending_usage_record = Some((provider.to_owned(), id.to_owned()));
        }
    }

    fn flush_launcher_usage(&mut self) {
        if let Some((provider, id)) = self.pending_usage_record.take() {
            if self.launcher_tracks_usage(&provider) {
                if let Err(error) = self.launcher_usage.record(&provider, &id) {
                    eprintln!("[kaze-shell] failed to save launcher usage: {error}");
                }
            }
        }
    }

    fn copy_launcher_result(&mut self, provider: &str, id: &str, text: &str) {
        self.launcher_copy = (!text.is_empty() && self.launcher_tracks_usage(provider))
            .then(|| (provider.to_owned(), id.to_owned(), text.to_owned()));
        if crate::live_features::launcher_provider_supports_auto_paste(provider) {
            self.pending_clipboard_ops
                .push(PendingClipboardOp::CopyLauncherText(text.to_owned()));
        } else {
            self.enqueue_copy_text(text.to_owned());
        }
    }

    pub(super) fn should_pause_wallpaper_automation(&self) -> bool {
        self.locked
            || (self
                .settings
                .config
                .wallpaper
                .automation
                .pause_on_fullscreen
                && self.fullscreen_active)
    }

    pub(super) fn load_persisted_wallpaper_browser_state(&mut self, path: Option<PathBuf>) {
        self.wallpaper_state_path = path;
        if let Some(ref p) = self.wallpaper_state_path {
            let (sort, flatten) = crate::live_features::load_wallpaper_browser_state(p);
            self.wallpaper_sort_mode = sort;
            self.wallpaper_flatten = flatten;
        }
    }

    pub(super) fn persist_wallpaper_browser_state(&self) {
        if let Some(ref path) = self.wallpaper_state_path {
            crate::live_features::save_wallpaper_browser_state(
                path,
                self.wallpaper_sort_mode,
                self.wallpaper_flatten,
            );
        }
    }

    pub(super) fn sort_wallpaper_items(&mut self) {
        let mtime = |path: &str| {
            fs::metadata(path)
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH)
        };
        match self.wallpaper_sort_mode % 5 {
            0 => self
                .wallpaper_panel
                .items
                .sort_by_cached_key(|a| a.name.to_lowercase()),
            1 => self
                .wallpaper_panel
                .items
                .sort_by_cached_key(|a| std::cmp::Reverse(a.name.to_lowercase())),
            2 => self
                .wallpaper_panel
                .items
                .sort_by_cached_key(|a| std::cmp::Reverse(mtime(&a.path))),
            3 => self
                .wallpaper_panel
                .items
                .sort_by_cached_key(|a| mtime(&a.path)),
            _ => {
                let mut seed = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(1_u64, |d| u64::from(d.subsec_nanos()));
                let len = self.wallpaper_panel.items.len();
                for i in (1..len).rev() {
                    seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    let j = (seed as usize) % (i + 1);
                    self.wallpaper_panel.items.swap(i, j);
                }
            }
        }
    }

    pub(super) fn apply_avatar_selection(&mut self, raw_path: &str) -> Result<String, String> {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            return Err("Avatar path is empty".to_owned());
        }
        let expanded_path = kaze_config::expand_config_path(trimmed);
        let prepared = crate::live_features::prepare_avatar_for_accounts(
            &expanded_path,
            self.avatar_cache_dir_override.as_deref(),
        )?;
        let expanded = expanded_path.to_string_lossy().into_owned();
        self.pending_accounts_avatar_sync = Some(prepared.to_string_lossy().into_owned());
        self.settings.config.shell.avatar_path = expanded.clone();
        self.pending_settings_patches.push(SettingsPatch {
            path: "shell.avatar_path".to_owned(),
            value: serde_json::Value::String(expanded.clone()),
        });
        self.persist_settings_patches();
        self.dirty = true;
        Ok(expanded)
    }

    fn sync_launcher_from_config(&mut self) {
        let lcfg = &self.settings.config.shell.launcher;
        if !lcfg.track_usage {
            self.pending_usage_record = None;
            self.launcher_copy = None;
        }
        let mut next = launcher_panel_for(&self.desktop_entries, &self.icon_paths);
        next.columns = launcher_grid_columns(&self.settings.config);
        next.ignore_mouse = lcfg.ignore_mouse;
        next.sort_by_usage = lcfg.sort_by_usage;
        next.default_view = match lcfg.default_view {
            kaze_config::config_types::LauncherDefaultView::Recent => "recent",
            kaze_config::config_types::LauncherDefaultView::Pinned => "pinned",
            kaze_config::config_types::LauncherDefaultView::All => "all",
            kaze_config::config_types::LauncherDefaultView::Categories => "categories",
        }
        .to_owned();
        let app_provider = kaze_launcher::app_provider::AppProvider {
            entries: self.desktop_entries.clone(),
            pinned: lcfg.pinned.iter().cloned().collect(),
            hidden: std::collections::HashSet::new(),
            show_app_actions: lcfg.show_app_actions,
        };
        if !app_provider.entries.is_empty() {
            let tracker = lcfg.track_usage.then_some(&self.launcher_usage);
            next.query_with_app_provider(&app_provider, tracker, lcfg.sort_by_usage);
            if !lcfg.pinned.is_empty() {
                let mut ordered = next.results().to_vec();
                ordered.sort_by_key(|res| {
                    if res.pinned {
                        let pin_key = self
                            .desktop_entries
                            .iter()
                            .find(|e| {
                                e.path == res.desktop_entry_path || e.path == Path::new(&res.id)
                            })
                            .map_or_else(|| res.id.clone(), |e| e.id.clone());
                        let pos = lcfg
                            .pinned
                            .iter()
                            .position(|p| p == &pin_key || p == &res.id)
                            .unwrap_or(usize::MAX);
                        (0usize, pos)
                    } else {
                        (1usize, 0usize)
                    }
                });
                next.set_results(ordered);
            }
            next.apply_icon_paths(&self.icon_paths);
        }
        self.launcher_sort_by_usage = lcfg.sort_by_usage;
        self.launcher = next;
    }

    fn refresh_desktop_entries_if_changed(&mut self) {
        let sources = DesktopSources::from_environment();
        let latest = desktop_dirs_latest_mtime(&sources);
        if latest.is_some() && latest != self.desktop_entries_mtime {
            self.desktop_entries_mtime = latest;
            self.desktop_entries = sources.scan(&std::env::var("LANG").unwrap_or_default());
            self.sync_launcher_from_config();
        }
    }

    fn close_panel_and_sync(&mut self) {
        self.clear_panel_press();
        let prev = self.panel_manager.active().cloned();
        self.panel_manager.close();
        self.sync_panel_lifecycle(prev.as_ref());
    }

    fn open_panel_and_sync(&mut self, panel: PanelId) {
        let prev = self.panel_manager.active().cloned();
        self.panel_manager.open(panel);
        self.sync_panel_lifecycle(prev.as_ref());
    }

    fn open_panel_with_context_and_sync(&mut self, panel: PanelId, context: PanelContext) {
        let prev = self.panel_manager.active().cloned();
        self.panel_manager.open_with_context(panel, context);
        self.sync_panel_lifecycle(prev.as_ref());
    }

    fn fresh_bar_exec_anchor(&self) -> Option<(f32, f32)> {
        self.last_bar_exec_anchor
            .filter(|(_, _, at)| at.elapsed() <= Duration::from_millis(2500))
            .map(|(x, y, _)| (x, y))
    }

    fn take_fresh_bar_exec_anchor(&mut self) -> Option<(f32, f32)> {
        self.last_bar_exec_anchor
            .take()
            .filter(|(_, _, at)| at.elapsed() <= Duration::from_millis(2500))
            .map(|(x, y, _)| (x, y))
    }

    fn fresh_bar_exec_command(&self) -> Option<String> {
        self.last_bar_exec_command
            .as_ref()
            .filter(|(_, at)| at.elapsed() <= Duration::from_millis(2500))
            .map(|(cmd, _)| cmd.clone())
    }

    fn sync_panel_lifecycle(&mut self, prev: Option<&PanelId>) {
        let curr = self.panel_manager.active().cloned();
        if prev == curr.as_ref() {
            return;
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "avatar-picker") {
            self.avatar_dialog_filter = TextInput::new("");
        }
        self.cc_tab_hits_stale = curr == Some(PanelId::ControlCenter);
        self.cancel_panel_item_press();
        self.rendered_calendar_links.clear();
        self.overview_selection_lost = false;
        self.cc_notification_scroll_max = None;
        self.cc_network_scroll = None;
        self.cc_weather_scroll = None;
        self.panel_scroll_hover = None;
        if curr.is_some() {
            self.cancel_pending_screen_capture();
        }
        if curr.is_none() || self.panel_manager.context().anchor_x.is_none() {
            self.panel_bar = None;
        }
        if curr.is_some() && self.active_tray_menu.is_some() {
            self.close_tray_menu();
        }
        self.clear_tooltip();
        self.panel_slider = None;
        self.media_seek_preview_us = None;
        self.active_scrollbar = None;
        self.panel_keyboard_relaxed = false;
        if prev.is_some() && curr.is_some() {
            self.focus_grab_transition_grace_until =
                Some(Instant::now() + Duration::from_millis(250));
        }
        self.panel_keyboard_relax_at = match curr.as_ref() {
            Some(id)
                if self.use_focus_grab
                    && panel_uses_focus_grab(id)
                    && relaxed_keyboard_mode(id).is_some() =>
            {
                Some((id.clone(), Instant::now() + Duration::from_millis(100)))
            }
            _ => None,
        };
        if prev == Some(&PanelId::Launcher) && curr != Some(PanelId::Launcher) {
            if self.dmenu_active && self.dmenu_finished.is_none() {
                self.dmenu_finished = Some(None);
            }
            self.active_dmenu_source_command = None;
            self.launcher.reset();
            self.launcher_section = 0;
            self.set_launcher_context_menu(None);
            self.launcher_drag_source = None;
            self.launcher_reorder_target = None;
            self.pending_launcher_query = None;
            self.pending_launcher_cache_clear = true;
        }
        if prev == Some(&PanelId::Clipboard) && curr != Some(PanelId::Clipboard) {
            self.clipboard_query.clear();
            self.clipboard_filter = extras::ClipboardFilter::All;
            self.clipboard_preedit.clear();
            self.clipboard_editor.reset();
            self.reset_clipboard_scroll();
            self.clipboard_preview_scroll = 0.0;
            self.rendered_clipboard_preview = None;
            self.clipboard_cursor = 0;
            self.clipboard.selected = 0;
            self.clipboard_confirm_delete = None;
            self.clipboard_confirm_clear = None;
            self.clipboard_selected_classify = None;
        }
        if prev == Some(&PanelId::Overview) && curr != Some(PanelId::Overview) {
            self.overview_capture.reset();
        }
        if prev == Some(&PanelId::ControlCenter) && curr != Some(PanelId::ControlCenter) {
            self.cc_scroll = 0.0;
            self.cc_sidebar_scroll = 0.0;
            self.control_center.active_tab = ControlCenterTab::Home;
            self.control_center.focused_hit = None;
            self.cc_keyboard_focused_hit = None;
            self.cc_audio_menu = None;
            self.cancel_pending_network_and_bluetooth_prompts();
            self.cc_reply_state = None;
            self.proc_prev_ticks.clear();
            self.proc_prev_total_ticks = 0;
        }
        if prev == Some(&PanelId::Notifications) && curr != Some(PanelId::Notifications) {
            self.cancel_pending_network_and_bluetooth_prompts();
            self.cc_reply_state = None;
        }
        if !matches!(curr, Some(PanelId::ControlCenter | PanelId::Notifications))
            && self.notification_panel_latch
        {
            self.notification_panel_latch = false;
            self.mark_bar_dirty();
        }
        if curr == Some(PanelId::Notifications) && prev != Some(&PanelId::Notifications) {
            self.notification_unread_count = 0;
            self.pending_notification_ops
                .push(NotificationSyncOp::MarkSeen);
            self.mark_bar_dirty();
        }
        if prev == Some(&PanelId::Switcher) && curr != Some(PanelId::Switcher) {
            self.switcher_shortcut.reset();
            self.switcher_scope.clear();
            self.switcher_suppress_ctrl_release = false;
            self.switcher_thumbnails.clear();
            self.pending_switcher_capture = false;
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "theme-hub")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "theme-hub")
        {
            self.theme_hub_scroll = 0.0;
            self.theme_hub_palettes.clear();
            self.theme_hub_input.set_value("");
            self.theme_hub_input.set_preedit("");
            self.theme_hub_selected = None;
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "keybinds")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "keybinds")
        {
            self.keybinds_load_gen = self.keybinds_load_gen.wrapping_add(1);
            self.keybinds_scroll = 0.0;
            self.keybinds_input.set_value("");
            self.keybinds_input.set_preedit("");
            self.keybinds_group = None;
            self.keybinds_selected = None;
            self.keybinds_status.clear();
            self.keybinds_items.clear();
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "vm") && !self.vm_hub_open() {
            self.clear_vm_hub();
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "annotate")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "annotate")
        {
            self.annotation_overlay = None;
            self.annotation_touch_capture = false;
            self.annotation_preview = None;
            self.annotation_preview_dirty = false;
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "setup-wizard")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "setup-wizard")
        {
            self.setup_file_dialog_open = false;
            self.reset_setup_wizard_body();
            self.pending_mark_setup_complete = true;
            mark_setup_complete();
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "eyedropper")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "eyedropper")
        {
            self.eyedropper_overlay = None;
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "region-capture")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "region-capture")
        {
            self.region_overlay = None;
            self.pending_region_geom_tx = None;
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "session") {
            self.cancel_session_countdown();
            self.session_keyboard_selected = false;
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "polkit")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "polkit")
        {
            if let Some(cookie) = self.polkit_cookie.take() {
                self.pending_media_net
                    .push(LiveMediaNetCommand::CancelPolkit { cookie });
            }
            self.polkit_authenticating = false;
            self.polkit.set_password("");
            self.polkit_return_panel = None;
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "settings")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "settings")
        {
            self.pending_settings_reset = None;
            self.storage_confirm = None;
            self.settings_menu_open = false;
            self.settings_rail_anchor = None;
            self.settings_rendered_size = None;
            self.avatar_file_dialog = None;
            self.optimizer.disarm_confirmations();
            if self.active_settings_page_index() == parity_session::SETTINGS_VM_TAB {
                self.clear_vm_hub();
                self.settings_page = None;
                self.settings_sidebar_scroll = 0.0;
            }
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "color-picker") {
            self.color_picker_state.focused_field = None;
            self.color_picker_state.dragging = None;
        }
        if curr == Some(PanelId::ControlCenter) {
            self.refresh_uptime_cache(true);
            let (y, m, d) = current_local_ymd();
            self.cc_cal_year = y;
            self.cc_cal_month = m;
            self.cc_cal_today = Some(d);
            self.cc_cal_selected_day = None;
            self.cc_screen_time_refresh = true;
            self.cc_weather_refresh_requested = true;
        }
        if curr == Some(PanelId::Launcher) {
            self.refresh_desktop_entries_if_changed();
            self.launcher.columns = launcher_grid_columns(&self.settings.config);
            self.launcher.default_view = match self.settings.config.shell.launcher.default_view {
                kaze_config::config_types::LauncherDefaultView::Recent => "recent",
                kaze_config::config_types::LauncherDefaultView::Pinned => "pinned",
                kaze_config::config_types::LauncherDefaultView::All => "all",
                kaze_config::config_types::LauncherDefaultView::Categories => "categories",
            }
            .to_owned();
            self.set_launcher_context_menu(None);
            self.launcher_section = match self.settings.config.shell.launcher.default_view {
                kaze_config::config_types::LauncherDefaultView::Categories => 1,
                _ => 0,
            };
        }
        if curr == Some(PanelId::Overview) {
            self.overview_capture.reset();
            self.overview_capture.enabled = false;
            let now_ms = self.motion_elapsed_ms();
            self.overview_capture.search_input.focus(true, now_ms);
        }
        if curr == Some(PanelId::Switcher) {
            self.switcher_suppress_ctrl_release = false;
            self.rebuild_switcher_windows();
            self.switcher_shortcut.begin_release_check();
            self.pending_switcher_capture = true;
        }
        self.mark_panel_dirty();
    }

    fn refresh_uptime_cache(&mut self, force: bool) {
        let stale = self
            .uptime_cached_at
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(60));
        if force || stale || self.uptime_cached.is_empty() {
            let secs = std::fs::read_to_string("/proc/uptime")
                .ok()
                .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok());
            self.uptime_cached = secs
                .map(|v| format_uptime_human(v as i64))
                .unwrap_or_default();
            self.uptime_cached_at = Some(Instant::now());
        }
    }

    fn desired_cursor_shape(&self, focus_surface: Option<&str>) -> CursorShape {
        if self.panel_slider.is_some() || self.active_scrollbar.is_some() {
            return CursorShape::Grabbing;
        }
        match focus_surface {
            Some(id) if id == "kaze-bar" || id.starts_with("kaze-bar:") => {
                let (output, index) = self.bar_input_target(id);
                let key = bar_cache_key(output.as_deref().unwrap_or("__primary__"), index);
                if self.bar_hover_by_output.get(&key).is_some_and(|&pos| {
                    self.bar_caches
                        .get(&key)
                        .and_then(|entry| entry.hit_at(pos))
                        .is_some()
                }) {
                    CursorShape::Pointer
                } else {
                    CursorShape::Default
                }
            }
            Some(id) if id == "kaze-dock" || id.starts_with("kaze-dock:") => {
                let out_key = id.strip_prefix("kaze-dock:").unwrap_or("__primary__");
                let hover_pos = self.dock_hover_by_output.get(out_key).copied();
                if let Some(pos) = hover_pos {
                    let mut dock = self.build_dock_for_output(Some(out_key));
                    dock.set_hover(pos);
                    if dock.hovered_title().is_some() {
                        CursorShape::Pointer
                    } else {
                        CursorShape::Default
                    }
                } else {
                    CursorShape::Default
                }
            }
            Some(id) if id == "kaze-tray-menu" || id.starts_with("kaze-tray-submenu-") => {
                CursorShape::Pointer
            }
            Some(id) if id == "kaze-lockscreen" || id.starts_with("kaze-lockscreen:") => {
                CursorShape::Text
            }
            Some(id)
                if id.starts_with("kaze-region-capture:") || id.starts_with("kaze-eyedropper:") =>
            {
                CursorShape::Crosshair
            }
            Some("kaze-panel") => {
                let active = self.panel_manager.active();
                if matches!(
                    active,
                    Some(PanelId::Custom(name)) if name == "region-capture" || name == "eyedropper"
                ) {
                    return CursorShape::Crosshair;
                }
                match self.panel_hover.as_deref() {
                    Some("header-drag") => CursorShape::Grab,
                    Some("canvas") => CursorShape::Crosshair,
                    Some(id)
                        if matches!(id, "search" | "input" | "filter" | "password" | "hex")
                            || id.starts_with("text:") =>
                    {
                        CursorShape::Text
                    }
                    Some(_) => CursorShape::Pointer,
                    None if matches!(active, Some(PanelId::Custom(name)) if name == "annotate") => {
                        CursorShape::Crosshair
                    }
                    None => CursorShape::Default,
                }
            }
            _ => CursorShape::Default,
        }
    }

    pub(super) fn effective_theme_mode_dark(&self) -> bool {
        if self.settings.config.theme.shell_mode
            == kaze_config::config_types::ShellThemeMode::Follow
        {
            self.dark_mode
        } else {
            LiveFeatures::resolve_app_theme_dark(&self.settings.config)
        }
    }

    pub(super) fn sync_wallpaper_favorites(
        &mut self,
        wallpaper: &kaze_config::config_overrides::WallpaperState,
    ) {
        self.per_monitor_wallpapers = wallpaper.monitor_paths.clone().into_iter().collect();
        self.wallpaper_favorites = wallpaper
            .favorites
            .iter()
            .map(|fav| fav.path.clone())
            .collect();
        self.wallpaper_shuffle_state.favorites = self.wallpaper_favorites.clone();
    }

    fn apply_config(
        &mut self,
        mut config: kaze_config::config_types::Config,
        wallpaper_path: Option<String>,
    ) {
        if self.panel_scroll_hover.take().is_some() {
            self.panel_hover = None;
        }
        if config.osd.enabled != self.settings.config.osd.enabled {
            self.osd_enabled_override = None;
            if !config.osd.enabled {
                self.hide_osd();
            }
        }
        if !config.shell.clipboard_enabled {
            self.clear_clipboard_mirror();
        }
        self.configure_session_runner(config.shell.session.power.clone());
        if self.session_countdown.is_some() {
            self.deferred_session_config = Some(std::mem::replace(
                &mut config.shell.session,
                self.settings.config.shell.session.clone(),
            ));
        }
        let bar_cfg = config.bars.first();
        if config.wallpaper != self.settings.config.wallpaper {
            self.wallpaper_pending = true;
            if self.theme_initialized
                && (config.wallpaper.directory != self.settings.config.wallpaper.directory
                    || config.wallpaper.automation.recursive
                        != self.settings.config.wallpaper.automation.recursive)
            {
                self.wallpaper_panel.items.clear();
            }
        }
        let prev_wallpaper = self.wallpaper_path.clone();
        if wallpaper_path.is_some() {
            self.wallpaper_path = wallpaper_path;
        }
        let prev_dark = self.dark_mode;
        let prev_app_dark = LiveFeatures::resolve_app_theme_dark(&self.settings.config);
        let app_dark = LiveFeatures::resolve_app_theme_dark(&config);
        let (next_style, generated, resolved_dark) =
            LiveFeatures::resolve_theme_style_with_wallpaper(
                &config,
                self.wallpaper_path.as_deref(),
            );
        let theme_changed = self.settings.config.theme != config.theme
            || self.settings.config.accessibility.high_contrast
                != config.accessibility.high_contrast
            || app_dark != prev_app_dark
            || resolved_dark != prev_dark
            || (config.theme.source == kaze_config::config_types::PaletteSource::Wallpaper
                && self.wallpaper_path != prev_wallpaper);
        self.style = next_style;
        self.dark_mode = resolved_dark;
        let was_theme_initialized = self.theme_initialized;
        self.theme_initialized = true;
        if was_theme_initialized && theme_changed {
            self.trigger_theme_templates(generated, app_dark);
            if self.live_mode && app_dark != prev_app_dark {
                self.pending_hooks.push((
                    kaze_hooks::HookKind::ThemeModeChanged,
                    vec![(
                        "KAZE_SHELL_THEME_MODE".to_owned(),
                        if app_dark { "dark" } else { "light" }.to_owned(),
                    )],
                ));
            }
            self.pending_hooks
                .push((kaze_hooks::HookKind::ColorsChanged, Vec::new()));
        }
        self.wallpaper_panel.fill_mode = config.wallpaper.fill_mode.as_str().to_owned();
        self.nightlight_active = config.nightlight.enabled;
        self.nightlight_forced = config.nightlight.force;
        self.control_center.night_light = self.nightlight_active || self.nightlight_forced;
        self.pending_gamma_sync = true;
        self.wallpaper_next_slide_at = if config.wallpaper.enabled
            && config.wallpaper.automation.enabled
            && config.wallpaper.automation.interval_seconds > 0
        {
            Some(
                Instant::now()
                    + Duration::from_secs(
                        config.wallpaper.automation.interval_seconds.max(5) as u64
                    ),
            )
        } else {
            None
        };
        self.bar_auto_hide_by_output.clear();
        self.bar_hover_by_output.clear();
        self.bar_height = bar_cfg.map_or(38, |bar| {
            kaze_config::schema::ranges::bar_thickness(bar.thickness) as u32
        });
        self.bar_margin_edge = bar_cfg.map_or(0, |bar| bar.margin_edge.max(0));
        self.bar_margin_ends = bar_cfg.map_or(0, |bar| bar.margin_ends.value.max(0));
        self.bar_bg_opacity = bar_cfg.map_or(0.92, |bar| bar.background_opacity);
        self.bar_floating_islands = bar_cfg.is_some_and(|bar| {
            bar.background_opacity < 0.05 || !bar.widget_capsule_groups.is_empty()
        });
        self.dock_visible = config.dock.enabled;
        self.pinned_apps = config.dock.pinned.clone();
        self.taskbar_pinned_apps = config
            .widgets
            .get("taskbar")
            .and_then(|w| w.find_setting("pinned"))
            .and_then(|v| v.as_strings())
            .map(|s| s.to_vec())
            .unwrap_or_default();
        self.motion.sync_config(
            config.shell.animation.enabled,
            config.shell.animation.speed,
            !config.shell.animation.enabled,
        );
        self.motion.invalidate_panel_cache();
        let bar_changed = |(_, idx): &(String, usize)| {
            self.settings.config.bars.get(*idx) != config.bars.get(*idx)
        };
        if self.tooltip_visible_bar.as_ref().is_some_and(bar_changed) {
            self.tooltip_visible_bar = None;
        }
        if self.tooltip_hover_bar.as_ref().is_some_and(bar_changed) {
            self.clear_tooltip();
        }
        self.bar_caches.clear();
        self.motion.retain_bar_groups(|_| false);
        self.wizard_wallpaper_colors =
            config.theme.source == kaze_config::config_types::PaletteSource::Wallpaper;
        if config.shell.polkit_agent != self.polkit_agent_enabled {
            self.polkit_agent_enabled = config.shell.polkit_agent;
            self.pending_media_net
                .push(LiveMediaNetCommand::SetPolkitEnabled(
                    config.shell.polkit_agent,
                ));
        }
        self.launcher.columns = launcher_grid_columns(&config);
        let min_b = min_brightness_percent(&config.brightness);
        self.pending_power_commands
            .push(LivePowerCommand::SetMinBrightness(min_b));
        self.pending_power_commands
            .push(LivePowerCommand::SetLockBeforeSuspend(
                config.lockscreen.enabled && config.lockscreen.lock_before_suspend,
            ));
        let screen_time_changed =
            config.shell.screen_time_enabled != self.settings.config.shell.screen_time_enabled;
        let time_format_changed = config.shell.time_format
            != self.settings.config.shell.time_format
            || config.shell.date_format != self.settings.config.shell.date_format;
        let lang_changed = config.shell.lang != self.settings.config.shell.lang;
        self.settings.config = config;
        if lang_changed {
            if let Ok(mut i18n) = kaze_core::i18n::i18n_service::Service::instance().write() {
                i18n.init(&self.settings.config.shell.lang);
            }
            let sources = DesktopSources::from_environment();
            let effective_lang = if self.settings.config.shell.lang.trim().is_empty() {
                std::env::var("LANG").unwrap_or_default()
            } else {
                self.settings.config.shell.lang.clone()
            };
            self.desktop_entries = sources.scan(&effective_lang);
            self.desktop_entries_mtime = desktop_dirs_latest_mtime(&sources);
        }
        if !self.settings.config.shell.screen_time_enabled {
            self.cc_screen_time_synced_app = None;
            self.cc_screen_time_total = "Disabled".to_owned();
            self.cc_screen_time_apps.clear();
            self.cc_screen_time_bars.clear();
        } else if screen_time_changed {
            self.cc_screen_time_refresh = true;
        }
        if time_format_changed {
            self.refresh_clock();
        }
        self.color_picker_state.theme =
            parity_session::control_theme_from_config(&self.settings.config);
        if theme_changed && !self.theme_hub_palettes.is_empty() {
            self.populate_theme_hub();
        }
        self.sync_launcher_from_config();
        self.sync_desktop_widgets_from_config();
        self.mark_all_dirty();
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
        if self.locked {
            self.hot_corner_armed = None;
            self.hot_corner_triggered = None;
            return;
        }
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
        if self.locked {
            self.hot_corner_armed = None;
            self.hot_corner_triggered = None;
            return;
        }
        if let Some((edge, deadline)) = self.hot_corner_armed {
            if now >= deadline {
                self.trigger_hot_corner(edge);
            }
        }
    }

    fn reload_from_disk(&mut self) {
        if let Ok(service) = ConfigService::with_watch(ConfigPaths::from_environment(), false) {
            let wallpaper = Some(service.wallpaper().default_wallpaper_path(None).to_owned())
                .filter(|path| is_solid_color_spec(path) || Path::new(path).is_file());
            self.sync_wallpaper_favorites(service.wallpaper());
            self.apply_config(service.config().clone(), wallpaper);
        }
    }

    fn persist_settings_patches(&mut self) {
        let patches = self.settings.drain_patches();
        self.pending_settings_patches.extend(patches);
    }

    fn osd_kind_absorbable(kind: OsdKind) -> bool {
        matches!(
            kind,
            OsdKind::Volume
                | OsdKind::Microphone
                | OsdKind::MicVolume
                | OsdKind::Brightness
                | OsdKind::KeyboardBacklight
        )
    }

    fn bar_visible_for_osd(&self, output_name: Option<&str>) -> bool {
        if self.locked || self.fullscreen_active {
            return false;
        }
        let (w, h) = output_name
            .and_then(|name| self.output_sizes.get(name).copied())
            .unwrap_or((self.monitor_w, self.monitor_h));
        self.matching_bars_for_output(output_name, w, h)
            .into_iter()
            .any(|(idx, cfg)| {
                let key = bar_cache_key(output_name.unwrap_or("__primary__"), idx);
                self.bar_target(&key, output_name, &cfg)
            })
    }

    fn should_absorb_osd(&self, output_name: Option<&str>) -> bool {
        self.osd_content.is_none()
            && self.settings.config.island.effective_absorb_osd()
            && Self::osd_kind_absorbable(self.osd.kind)
            && self.bar_visible_for_osd(output_name)
    }

    fn absorbed_osd_snapshot(
        &self,
        output: Option<&str>,
    ) -> Option<kaze_shell_bar::widget::AbsorbedOsdSnapshot> {
        if !self.osd_absorbed_active
            || !self.osd.is_active_at(Instant::now())
            || !self.osd_enabled_for_output(output, output.is_none())
            || !self.should_absorb_osd(output)
        {
            return None;
        }
        let pct = (self.osd.value * 100.0).round().clamp(0.0, 150.0) as u32;
        let muted = self.osd.muted;
        let (kind, icon, label) = match self.osd.kind {
            OsdKind::Volume => (
                "volume",
                if muted || pct == 0 {
                    "volume-off"
                } else {
                    "volume-high"
                },
                if muted {
                    "Muted".to_owned()
                } else {
                    format!("Vol {pct}%")
                },
            ),
            OsdKind::Microphone | OsdKind::MicVolume => (
                "mic",
                if muted || pct == 0 {
                    "microphone-off"
                } else {
                    "microphone"
                },
                if muted {
                    "Mic Muted".to_owned()
                } else {
                    format!("Mic {pct}%")
                },
            ),
            OsdKind::Brightness => ("brightness", "sun", format!("Bri {pct}%")),
            OsdKind::KeyboardBacklight => ("keyboard", "keyboard", format!("Kbd {pct}%")),
            _ => return None,
        };
        Some(kaze_shell_bar::widget::AbsorbedOsdSnapshot {
            kind: kind.to_owned(),
            icon: icon.to_owned(),
            label,
            value: self.osd.value.clamp(0.0, 1.0),
            muted,
        })
    }

    fn enqueue_hook(&mut self, kind: kaze_hooks::HookKind, mut pairs: Vec<(String, String)>) {
        let depth = kaze_ipc::IpcService::current_hook_depth();
        if depth >= 3 {
            return;
        }
        pairs.push(("KAZE_HOOK_DEPTH".to_owned(), (depth + 1).to_string()));
        self.pending_hooks.push((kind, pairs));
    }

    fn lock_dnd_enabled(&self) -> bool {
        let lock = &self.settings.config.lockscreen;
        lock.auto_dnd || lock.dnd
    }

    fn sync_lock_dnd(
        &mut self,
        locked: bool,
        manager: &mut kaze_notification::NotificationManager,
    ) {
        let enable = locked && self.lock_dnd_enabled();
        if enable {
            if manager.dnd() || self.notifications.dnd {
                return;
            }
        } else if !self.lock_owns_dnd {
            return;
        }
        manager.set_dnd(enable);
        self.set_dnd_state(enable, false);
        self.lock_owns_dnd = enable;
    }

    fn set_dnd_state(&mut self, enabled: bool, sync_backend: bool) {
        self.lock_owns_dnd = false;
        let changed = self.notifications.dnd != enabled;
        self.notifications.dnd = enabled;
        self.control_center.dnd = enabled;
        if sync_backend {
            self.pending_notification_ops
                .push(NotificationSyncOp::SetDnd(enabled));
        }
        if changed {
            self.enqueue_hook(
                kaze_hooks::HookKind::OnDndChange,
                vec![(
                    "KAZE_HOOK_DND".to_owned(),
                    if enabled { "on" } else { "off" }.to_owned(),
                )],
            );
            self.show_osd(OsdKind::Dnd, f32::from(u8::from(enabled)), !enabled);
            self.mark_bar_dirty();
        }
    }

    fn apply_layout_preset(&mut self, preset: &str, persist: bool, fire_hook: bool) -> bool {
        let index = match preset {
            "island" => 0,
            "zentui" => 1,
            "swiss" => 2,
            "ghost" => 3,
            _ => return false,
        };
        self.layout_preset_index = index;
        self.bar_visible = true;
        self.bar_peek_forced = false;
        self.bar_visibility.clear();
        self.panel_bar = None;
        self.tray_bar = None;
        if let Some(bar) = self.settings.config.bars.first_mut() {
            bar.enabled = true;
            match index {
                0 => {
                    bar.position = "top".to_owned();
                    bar.thickness = 38;
                    bar.margin_edge = 6;
                    bar.margin_ends.value = 12;
                    bar.auto_hide = false;
                    bar.smart_auto_hide = false;
                    bar.reserve_space = true;
                }
                1 => {
                    bar.position = "left".to_owned();
                    bar.thickness = 42;
                    bar.margin_edge = 0;
                    bar.margin_ends.value = 0;
                    bar.auto_hide = false;
                    bar.smart_auto_hide = false;
                    bar.reserve_space = true;
                }
                2 => {
                    bar.position = "top".to_owned();
                    bar.thickness = 36;
                    bar.margin_edge = 0;
                    bar.margin_ends.value = 0;
                    bar.auto_hide = false;
                    bar.smart_auto_hide = false;
                    bar.reserve_space = true;
                }
                _ => {
                    bar.position = "top".to_owned();
                    bar.thickness = 36;
                    bar.margin_edge = 6;
                    bar.margin_ends.value = 12;
                    bar.auto_hide = true;
                    bar.smart_auto_hide = false;
                    bar.reserve_space = false;
                }
            }
            self.bar_height = kaze_config::schema::ranges::bar_thickness(bar.thickness) as u32;
            self.bar_margin_edge = bar.margin_edge;
            self.bar_margin_ends = bar.margin_ends.value.clamp(0, 64);
        }
        self.bar_auto_hide_by_output.clear();
        self.mark_bar_dirty();
        if persist {
            save_layout_state_preset(preset);
        }
        if fire_hook {
            self.enqueue_hook(
                kaze_hooks::HookKind::OnLayoutChange,
                vec![("KAZE_HOOK_LAYOUT".to_owned(), preset.to_owned())],
            );
        }
        true
    }

    fn show_osd(&mut self, kind: OsdKind, value: f32, muted: bool) {
        self.show_osd_content(kind, value, muted, None);
    }

    fn show_osd_content(
        &mut self,
        kind: OsdKind,
        value: f32,
        muted: bool,
        content: Option<OsdContent>,
    ) {
        let osd_cfg = &self.settings.config.osd;
        if !self.osd_enabled() {
            return;
        }
        let kind_enabled = match kind {
            OsdKind::Media if content.is_some() => osd_cfg.kinds.custom,
            OsdKind::Volume => osd_cfg.kinds.volume && osd_cfg.kinds.volume_output,
            OsdKind::Microphone | OsdKind::MicVolume => {
                osd_cfg.kinds.volume && osd_cfg.kinds.volume_input
            }
            OsdKind::Brightness => osd_cfg.kinds.brightness,
            OsdKind::KeyboardBacklight => osd_cfg.kinds.keyboard_backlight,
            OsdKind::CapsLock | OsdKind::LockKeys => osd_cfg.kinds.lock_keys,
            OsdKind::KeyboardLayout => osd_cfg.kinds.keyboard_layout,
            OsdKind::Media => osd_cfg.kinds.media,
            OsdKind::MediaVolume => osd_cfg.kinds.media_volume,
            OsdKind::Privacy => osd_cfg.kinds.privacy,
            OsdKind::PowerProfile => osd_cfg.kinds.power_profile,
            OsdKind::Wifi => osd_cfg.kinds.wifi,
            OsdKind::Bluetooth => osd_cfg.kinds.bluetooth,
            OsdKind::Caffeine => osd_cfg.kinds.caffeine,
            OsdKind::NightLight => osd_cfg.kinds.nightlight,
            OsdKind::Dnd => osd_cfg.kinds.dnd,
        };
        if !kind_enabled {
            return;
        }
        let delay = osd_cfg.hide_delay_ms.clamp(300, 10_000) as u64;
        if !osd_cfg.follow_focused_output {
            self.osd_output = None;
        } else if !self.osd.visible(Instant::now()) || self.osd_output.is_none() {
            self.osd_output = self.connected_focus().map(str::to_owned);
        }
        if kind == OsdKind::KeyboardLayout {
            self.osd_layout_label = self.keyboard_osd_label();
        }
        self.osd_content = content;
        self.osd.value = value.clamp(0.0, 1.5);
        let binary = matches!(
            kind,
            OsdKind::CapsLock
                | OsdKind::LockKeys
                | OsdKind::Privacy
                | OsdKind::Wifi
                | OsdKind::Bluetooth
                | OsdKind::Caffeine
                | OsdKind::NightLight
                | OsdKind::Dnd
        );
        if self.osd.kind != kind || binary {
            self.motion.snap_osd_level(self.osd.value);
        }
        self.osd.kind = kind;
        self.osd.set_muted(muted);
        self.osd.show_for_ms(delay);
        let absorbed = if self.output_sizes.is_empty() {
            self.should_absorb_osd(None)
        } else {
            self.output_sizes.keys().any(|name| {
                self.osd_enabled_for_output(Some(name), true) && self.should_absorb_osd(Some(name))
            })
        };
        if absorbed || self.osd_absorbed_active {
            self.mark_bar_dirty();
        }
        self.osd_absorbed_active = absorbed;
        self.mark_osd_dirty();
    }

    fn wallpaper_for_output(&self, output_name: Option<&str>) -> Option<&str> {
        output_name
            .filter(|n| !n.is_empty())
            .and_then(|n| self.per_monitor_wallpapers.get(n).map(String::as_str))
            .or(self.wallpaper_path.as_deref())
    }

    fn advance_wallpaper_slideshow(&mut self) {
        self.populate_wallpapers_if_needed();
        let candidates: Vec<String> = self
            .wallpaper_panel
            .items
            .iter()
            .filter(|item| !self.wallpaper_dirs.contains(&item.path))
            .map(|item| item.path.clone())
            .collect();
        if !candidates.is_empty() {
            let chosen = match self.settings.config.wallpaper.automation.order {
                kaze_config::config_types::WallpaperAutomationOrder::Random => {
                    let seed = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0.5_f32, |d| (d.subsec_nanos() % 10_000) as f32 / 10_000.0);
                    let cur = self.wallpaper_path.as_deref().unwrap_or("");
                    self.wallpaper_shuffle_state
                        .pick("ALL", "automation", &candidates, cur, seed)
                }
                kaze_config::config_types::WallpaperAutomationOrder::Alphabetical => {
                    let cur_idx = self
                        .wallpaper_path
                        .as_deref()
                        .and_then(|cur| candidates.iter().position(|p| p == cur))
                        .unwrap_or(self.wallpaper_slide_index);
                    let next_idx = (cur_idx + 1) % candidates.len();
                    self.wallpaper_slide_index = next_idx;
                    candidates[next_idx].clone()
                }
            };
            if !chosen.is_empty() {
                self.queue_wallpaper_selection(None, &chosen, false);
            }
        }
        let secs = self.settings.config.wallpaper.automation.interval_seconds;
        self.wallpaper_next_slide_at =
            if self.settings.config.wallpaper.automation.enabled && secs > 0 {
                Some(Instant::now() + Duration::from_secs(secs.max(5) as u64))
            } else {
                None
            };
    }

    fn wallpaper_scan_dirs(&self) -> Vec<PathBuf> {
        if let Some(sub) = &self.wallpaper_subdir {
            return vec![sub.clone()];
        }
        let mut dirs = Vec::new();
        let wp = &self.settings.config.wallpaper;
        if wp.per_monitor_directories {
            let target = self.wallpaper_target_monitor.as_str();
            for ov in &wp.monitor_overrides {
                let matches = target == "ALL" || ov.r#match.eq_ignore_ascii_case(target);
                if matches {
                    for opt in [&ov.directory, &ov.directory_light, &ov.directory_dark] {
                        if let Some(raw) = opt.as_deref() {
                            let trimmed = raw.trim();
                            if !trimmed.is_empty() {
                                dirs.push(PathBuf::from(trimmed));
                            }
                        }
                    }
                }
            }
        }
        for raw in [&wp.directory, &wp.directory_light, &wp.directory_dark] {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                dirs.push(PathBuf::from(trimmed));
            }
        }
        if let Some(current) = &self.wallpaper_path {
            if !is_solid_color_spec(current) {
                if let Some(parent) = Path::new(current).parent() {
                    dirs.push(parent.to_path_buf());
                }
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            let h = PathBuf::from(home);
            dirs.push(h.join("Pictures/Wallpapers"));
            dirs.push(h.join("Pictures"));
        }
        dirs
    }

    fn apply_scanned_wallpapers(&mut self, mut entries: Vec<WallpaperEntry>) {
        let mut seen: HashSet<String> = entries.iter().map(|e| e.path.clone()).collect();
        if self.wallpaper_subdir.is_none() {
            if let Some(current) = &self.wallpaper_path {
                if !is_solid_color_spec(current) && seen.insert(current.clone()) {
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
        }
        self.wallpaper_dirs.clear();
        for item in &mut entries {
            if Path::new(&item.path).is_dir() {
                self.wallpaper_dirs.insert(item.path.clone());
                item.active = false;
            } else {
                item.active = self.wallpaper_path.as_deref() == Some(item.path.as_str());
            }
        }
        entries.sort_by(|a, b| {
            self.wallpaper_dirs
                .contains(&b.path)
                .cmp(&self.wallpaper_dirs.contains(&a.path))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        self.wallpaper_panel.set_items(entries);
        if self.wallpaper_sort_mode != 0 {
            self.sort_wallpaper_items();
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "wallpaper"
        ) {
            self.mark_panel_dirty();
        }
    }

    fn populate_wallpapers_sync(&mut self) {
        let dirs = self.wallpaper_scan_dirs();
        let current = self.wallpaper_path.clone();
        let flatten = self.wallpaper_flatten || self.settings.config.wallpaper.automation.recursive;
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        for dir in dirs {
            for found in scan_directory(&dir, flatten) {
                if seen.insert(found.path.clone()) {
                    let active =
                        !found.directory && current.as_deref() == Some(found.path.as_str());
                    entries.push(WallpaperEntry {
                        path: found.path,
                        name: found.name,
                        active,
                    });
                }
            }
        }
        self.apply_scanned_wallpapers(entries);
    }

    fn populate_wallpapers_if_needed(&mut self) {
        if !self.wallpaper_panel.items.is_empty() {
            return;
        }
        let dirs = self.wallpaper_scan_dirs();
        let current = self.wallpaper_path.clone();
        let flatten = self.wallpaper_flatten || self.settings.config.wallpaper.automation.recursive;
        if self.live_mode {
            if self.wallpaper_scan_rx.is_some() {
                return;
            }
            let (tx, rx) = std::sync::mpsc::channel();
            let wakeup = self.wallpaper_scan_wakeup.clone();
            self.wallpaper_scan_rx = Some(rx);
            std::thread::spawn(move || {
                let mut seen = HashSet::new();
                let mut entries = Vec::new();
                for dir in dirs {
                    for found in scan_directory(&dir, flatten) {
                        if seen.insert(found.path.clone()) {
                            let active =
                                !found.directory && current.as_deref() == Some(found.path.as_str());
                            entries.push(WallpaperEntry {
                                path: found.path,
                                name: found.name,
                                active,
                            });
                        }
                    }
                }
                let _ = tx.send(entries);
                if let Some(wake) = wakeup {
                    wake();
                }
            });
            return;
        }
        self.populate_wallpapers_sync();
    }

    fn trigger_wallpaper_theme_extraction(&mut self, path: &str) {
        if self.live_mode {
            let cfg = self.settings.config.clone();
            let wp = path.to_owned();
            let (tx, rx) = std::sync::mpsc::channel();
            let wakeup = self.wallpaper_scan_wakeup.clone();
            self.wallpaper_palette_rx = Some(rx);
            std::thread::spawn(move || {
                let (style, generated, dark) =
                    LiveFeatures::resolve_theme_style_with_wallpaper(&cfg, Some(&wp));
                let _ = tx.send((wp, style, generated, dark));
                if let Some(wake) = wakeup {
                    wake();
                }
            });
        } else {
            let (style, generated, dark) =
                LiveFeatures::resolve_theme_style_with_wallpaper(&self.settings.config, Some(path));
            let app_dark = LiveFeatures::resolve_app_theme_dark(&self.settings.config);
            self.style = style;
            self.dark_mode = dark;
            self.trigger_theme_templates(generated, app_dark);
        }
    }

    pub(super) fn wallpaper_filtered_indices(&self) -> Vec<usize> {
        let query = self.wallpaper_panel.query.to_lowercase();
        self.wallpaper_panel
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let fav_ok = !self.wallpaper_favorites_only
                    || (!self.wallpaper_dirs.contains(&item.path)
                        && self.wallpaper_favorites.contains(&item.path));
                let query_ok = query.is_empty()
                    || item.name.to_lowercase().contains(&query)
                    || item.path.to_lowercase().contains(&query);
                (fav_ok && query_ok).then_some(index)
            })
            .collect()
    }

    fn wallpaper_grid_viewport(&self) -> Option<Rect> {
        (self.rendered_panel.as_ref() == self.panel_manager.active())
            .then(|| {
                self.last_panel_hits
                    .iter()
                    .find(|hit| hit.id == "wallpaper-grid")
            })
            .flatten()
            .map(|hit| hit.rect)
    }

    fn wallpaper_reveal_selected_row(&mut self) {
        let config = &self.settings.config;
        let complete_rows = self.wallpaper_grid_viewport().and_then(|viewport| {
            let style = parity_bridge::extra_style(parity_bridge::detached_panel_style(config));
            extras::WallpaperState::complete_caption_rows(
                &style,
                config.shell.panel.wallpaper_show_names,
                viewport.height,
            )
        });
        if let Some(rows) = complete_rows {
            self.wallpaper_panel.sync_scroll_to_selection_in_rows(rows);
        } else {
            self.wallpaper_panel.sync_scroll_to_selection();
        }
    }

    pub(super) fn clamp_wallpaper_selection(&mut self) {
        let count = self.wallpaper_filtered_indices().len();
        if count == 0 {
            self.wallpaper_panel.selected = 0;
            self.wallpaper_panel.scroll_offset = 0;
        } else {
            self.wallpaper_panel.selected = self.wallpaper_panel.selected.min(count - 1);
            self.wallpaper_reveal_selected_row();
        }
    }

    fn wallpaper_connectors(&self) -> Vec<String> {
        let mut outputs: Vec<_> = self
            .all_output_rects
            .iter()
            .map(|(name, _)| name)
            .chain(self.output_sizes.keys())
            .filter(|name| !name.is_empty() && name.as_str() != "__primary__")
            .cloned()
            .collect();
        outputs.sort();
        outputs.dedup();
        outputs
    }

    fn wallpaper_target_path(&self) -> Option<&str> {
        self.wallpaper_for_output(
            (self.wallpaper_target_monitor != "ALL").then_some(&self.wallpaper_target_monitor),
        )
    }

    fn apply_selected_wallpaper(&mut self, path: &str) {
        let target = &self.wallpaper_target_monitor;
        let connector = (!target.is_empty() && target != "ALL").then(|| target.clone());
        self.queue_wallpaper_selection(connector, path, false);
    }

    fn queue_wallpaper_selection(
        &mut self,
        connector: Option<String>,
        path: &str,
        track_usage: bool,
    ) {
        if let Some(output) = connector.as_ref() {
            self.per_monitor_wallpapers
                .insert(output.clone(), path.to_owned());
        } else {
            self.wallpaper_path = Some(path.to_owned());
            for output in self.wallpaper_connectors() {
                self.per_monitor_wallpapers.insert(output, path.to_owned());
            }
        }
        self.wallpaper_panel.set_active(path);
        self.mark_wallpaper_dirty();
        self.pending_wallpaper_selections.push(WallpaperSelection {
            connector,
            path: path.to_owned(),
            track_usage,
        });
        self.mark_panel_dirty();
    }

    fn commit_wallpaper_selection(
        &mut self,
        service: &mut ConfigService,
        selection: WallpaperSelection,
    ) {
        let WallpaperSelection {
            connector,
            path,
            track_usage,
        } = selection;
        let preset = service.wallpaper().wallpaper_favorite(&path).cloned();
        let result = service.apply_wallpaper_selection(
            connector.as_deref(),
            &path,
            preset.as_ref(),
            &self.wallpaper_connectors(),
        );
        let wallpaper = service.wallpaper();
        self.sync_wallpaper_favorites(wallpaper);
        self.wallpaper_path =
            (!wallpaper.default_path.is_empty()).then(|| wallpaper.default_path.clone());
        let active = self.wallpaper_target_path().unwrap_or_default().to_owned();
        self.wallpaper_panel.set_active(&active);
        self.mark_wallpaper_dirty();
        self.mark_panel_dirty();
        if let Err(err) = result {
            self.push_transient_notification(
                9951,
                "Wallpaper".into(),
                "Could not save wallpaper".into(),
                err.to_string(),
                Duration::from_secs(5),
            );
            return;
        }
        self.settings_overridden_paths = service.overridden_paths();
        if self.settings.config.theme != service.config().theme {
            self.apply_config(service.config().clone(), self.wallpaper_path.clone());
        }
        if self.settings.config.theme.source == kaze_config::config_types::PaletteSource::Wallpaper
        {
            self.trigger_wallpaper_theme_extraction(&path);
        }
        if track_usage {
            self.queue_launcher_usage("Wallpaper", &format!("wallpaper:{path}"));
        }
        self.pending_hooks.push((
            kaze_hooks::HookKind::WallpaperChanged,
            vec![("KAZE_SHELL_WALLPAPER_PATH".to_owned(), path)],
        ));
    }

    fn finalize_panel_open_anchor(
        &mut self,
        id: &PanelId,
        prev_active: Option<&PanelId>,
        prev_anchor: (Option<f32>, Option<f32>),
        anchor: Option<(f32, f32)>,
    ) {
        if prev_active == Some(id) {
            self.motion.invalidate_panel_cache();
            self.motion
                .retrigger_panel_open_from_anchor(prev_anchor, anchor);
        }
    }

    fn open_or_toggle_panel(
        &mut self,
        toggle: bool,
        target: &str,
        page: Option<&str>,
        anchor: Option<(f32, f32)>,
    ) {
        if self.locked {
            return;
        }
        if self.active_tray_menu.is_some() {
            self.close_tray_menu();
        }
        let prev_active = self.panel_manager.active().cloned();
        let prev_anchor = (
            self.panel_manager.context().anchor_x,
            self.panel_manager.context().anchor_y,
        );
        let id = parse_panel_id(target);
        if matches!(&id, PanelId::Custom(name) if name == "vm") {
            let create = page.is_some_and(|p| p.eq_ignore_ascii_case("create"));
            let same_view =
                page.is_none() || create == (self.vm_hub_tab == extras::VmHubTab::Create);
            if toggle && same_view && self.vm_settings_visible() {
                self.close_active_panel_with_cleanup();
                return;
            }
            self.panel_manager.open(PanelId::Custom("settings".into()));
            self.select_settings_page(parity_session::SETTINGS_VM_TAB);
            if create {
                self.vm_hub_tab = extras::VmHubTab::Create;
            }
            self.mark_panel_dirty();
            return;
        }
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
                self.set_control_center_active_tab(tab);
                self.on_cc_tab_entered(tab);
                self.finalize_panel_open_anchor(
                    &PanelId::ControlCenter,
                    prev_active.as_ref(),
                    prev_anchor,
                    anchor,
                );
            }
            return;
        }
        if id == PanelId::Launcher {
            let opened = if toggle {
                self.panel_manager
                    .toggle_with_context(PanelId::Launcher, context)
            } else {
                self.panel_manager
                    .open_with_context(PanelId::Launcher, context);
                true
            };
            if opened {
                self.refresh_desktop_entries_if_changed();
                self.launcher.columns = launcher_grid_columns(&self.settings.config);
                self.launcher.default_view = match self.settings.config.shell.launcher.default_view
                {
                    kaze_config::config_types::LauncherDefaultView::Recent => "recent",
                    kaze_config::config_types::LauncherDefaultView::Pinned => "pinned",
                    kaze_config::config_types::LauncherDefaultView::All => "all",
                    kaze_config::config_types::LauncherDefaultView::Categories => "categories",
                }
                .to_owned();
                self.launcher_section = match self.settings.config.shell.launcher.default_view {
                    kaze_config::config_types::LauncherDefaultView::Categories => 1,
                    _ => 0,
                };
                if let Some(prefix) = page.filter(|p| !p.is_empty()) {
                    self.launcher.search(prefix);
                    self.update_launcher_extras();
                }
                self.finalize_panel_open_anchor(
                    &PanelId::Launcher,
                    prev_active.as_ref(),
                    prev_anchor,
                    anchor,
                );
            }
            return;
        }
        if matches!(&id, PanelId::Custom(name) if name == "wallpaper") {
            self.populate_wallpapers_if_needed();
        }
        let opened = if toggle {
            self.panel_manager.toggle_with_context(id.clone(), context)
        } else {
            self.panel_manager.open_with_context(id.clone(), context);
            true
        };
        if opened {
            match &id {
                PanelId::Custom(name) if name == "theme-hub" => {
                    if let Some(p) = page {
                        if p.eq_ignore_ascii_case("palettes") || p.eq_ignore_ascii_case("themes") {
                            self.theme_hub_tab = extras::ThemeHubTab::Palettes;
                        } else if p.eq_ignore_ascii_case("styles") {
                            self.theme_hub_tab = extras::ThemeHubTab::Styles;
                        }
                    }
                    self.theme_hub_scroll = 0.0;
                    self.theme_hub_input.set_value("");
                    self.theme_hub_input.set_preedit("");
                    self.theme_hub_input.focus(true, self.motion_elapsed_ms());
                    self.theme_hub_selected = Some(0);
                    self.populate_theme_hub();
                }
                PanelId::Custom(name) if name == "keybinds" => {
                    self.keybinds_scroll = 0.0;
                    self.keybinds_input.set_value("");
                    self.keybinds_input.set_preedit("");
                    self.keybinds_group = None;
                    self.keybinds_selected = None;
                    self.keybinds_status.clear();
                    self.populate_keybinds();
                }
                _ => {}
            }
            self.finalize_panel_open_anchor(&id, prev_active.as_ref(), prev_anchor, anchor);
        }
    }

    fn cancel_pending_network_and_bluetooth_prompts(&mut self) {
        if let Some(prompt) = self.cc_network_prompt.take() {
            if !prompt.id.is_empty() {
                self.pending_media_net
                    .push(LiveMediaNetCommand::RespondNetworkSecret {
                        id: prompt.id,
                        username: String::new(),
                        password: None,
                    });
            }
        }
        if let Some(pair) = self.cc_bluetooth_pairing.take() {
            self.pending_media_net
                .push(LiveMediaNetCommand::RespondBluetoothPairing {
                    id: pair.id,
                    accepted: false,
                    response: String::new(),
                });
        }
    }

    fn begin_polkit_attempt(&mut self) {
        self.polkit.set_password("");
        self.polkit.echo = false;
        self.polkit_challenge.clear();
        self.polkit_prompt = "Password:".into();
        if !self.live_mode {
            return;
        }
        let Some(cookie) = self.polkit_cookie.clone() else {
            return;
        };
        let Some(index) = self
            .polkit
            .identities
            .iter()
            .position(|id| Some(id.as_str()) == self.polkit.selected_identity())
        else {
            return;
        };
        if let Some(&uid) = self.polkit_uids.get(index) {
            self.polkit_authenticating = true;
            self.pending_media_net
                .push(LiveMediaNetCommand::BeginPolkit { cookie, uid });
        }
    }

    fn refresh_polkit_prompt(&mut self) {
        self.polkit_prompt.clone_from(&self.polkit_challenge);
        if self.polkit.echo {
            self.polkit_prompt.push(' ');
            self.polkit_prompt.push_str(&self.polkit.password_mask());
        }
    }

    pub(super) fn dismiss_polkit_and_restore(&mut self) {
        if let Some(cookie) = self.polkit_cookie.take() {
            self.pending_media_net
                .push(LiveMediaNetCommand::CancelPolkit { cookie });
        }
        self.polkit_authenticating = false;
        self.polkit.set_password("");
        if let Some(prev_panel) = self.polkit_return_panel.take().filter(|_| !self.locked) {
            self.open_panel_and_sync(prev_panel);
        } else {
            self.close_panel_and_sync();
        }
        self.dirty = true;
        self.mark_panel_dirty();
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
            self.polkit_authenticating = false;
            self.polkit_return_panel = None;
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
        let max_vol = if self.settings.config.audio.enable_overdrive {
            150
        } else {
            100
        };
        let clamped = percent.min(max_vol);
        self.audio_volume = clamped;
        self.control_center.volume = f32::from(clamped) / 100.0;
        self.pending_volume = Some(clamped);
        if self.panel_manager.active() != Some(&PanelId::ControlCenter) {
            self.show_osd(
                OsdKind::Volume,
                f32::from(clamped) / 100.0,
                self.audio_muted,
            );
        }
    }

    fn toggle_mute_live(&mut self) {
        self.audio_muted = !self.audio_muted;
        self.control_center.audio_muted = self.audio_muted;
        self.pending_mute_toggle = true;
        if self.panel_manager.active() != Some(&PanelId::ControlCenter) {
            self.show_osd(
                OsdKind::Volume,
                f32::from(self.audio_volume) / 100.0,
                self.audio_muted,
            );
        }
    }

    fn set_brightness_live(&mut self, percent: u8) {
        let min_b = min_brightness_percent(&self.settings.config.brightness);
        let clamped = percent.clamp(min_b, 100);
        self.brightness_percent = Some(clamped);
        self.control_center.brightness = f32::from(clamped) / 100.0;
        self.pending_brightness = Some(clamped);
        if self.panel_manager.active() != Some(&PanelId::ControlCenter) {
            self.show_osd(OsdKind::Brightness, f32::from(clamped) / 100.0, false);
        }
    }

    fn update_launcher_extras(&mut self) {
        let query = self.launcher.query().to_owned();
        if self.dmenu_active {
            self.pending_launcher_query = Some(query);
        } else if query.is_empty() && self.launcher_section != 2 {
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
            self.mark_bar_dirty();
            self.mark_desktop_widgets_dirty();
            if self.locked {
                self.mark_lock_dirty();
            }
            if matches!(
                self.panel_manager.active(),
                Some(PanelId::ControlCenter | PanelId::Calendar)
            ) {
                self.mark_panel_dirty();
            }
        }
        changed
    }

    pub fn sync_notification_unread_from_backend(&mut self, services: &BackendServices) {
        let unread = services
            .notifications
            .history()
            .entries
            .iter()
            .filter(|entry| !entry.seen)
            .count() as u32;
        if unread != self.notification_unread_count {
            self.notification_unread_count = unread;
            self.mark_bar_dirty();
        }
    }

    pub fn apply_privacy_captures(&mut self, captures: (Vec<String>, Vec<String>, Vec<String>)) {
        let (mic, cam, screen) = captures;
        if self.privacy_mic_apps != mic
            || self.privacy_camera_apps != cam
            || self.privacy_screen_apps != screen
        {
            self.privacy_mic_apps = mic;
            self.privacy_camera_apps = cam;
            self.privacy_screen_apps = screen;
            self.mark_bar_dirty();
        }
    }

    pub fn sync_plugin_widgets(&mut self, features: &LiveFeatures) {
        self.configurable_plugins = features.configurable_plugins().map(str::to_owned).collect();
        self.installed_plugins = features.installed_plugin_ids(&self.settings.config);
        self.installed_plugins.sort();
        self.installed_plugins.dedup();
        let specs = features.plugin_widget_specs(&self.settings.config);
        let mut outputs = std::collections::BTreeMap::new();
        if !specs.is_empty() {
            for (out, rect) in &self.all_output_rects {
                for (idx, base) in self.settings.config.bars.iter().enumerate() {
                    let bar = ConfigService::resolve_bar_for_output(
                        base,
                        &Self::output_identity(out),
                        rect.width as i32,
                        rect.height as i32,
                    );
                    if !bar.enabled {
                        continue;
                    }
                    let widgets =
                        features.plugin_widget_outputs(&self.settings.config, &bar, out, &specs);
                    if !widgets.is_empty() {
                        outputs.insert(bar_cache_key(out, idx), widgets);
                    }
                }
            }
        }
        if self.plugin_widget_specs != specs || self.plugin_widget_outputs != outputs {
            self.plugin_widget_specs = specs;
            self.plugin_widget_outputs = outputs;
            self.mark_bar_dirty();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_tray_menu_loaded(
        &mut self,
        item_id: String,
        menu_path: String,
        anchor_x: i32,
        anchor_y: i32,
        local_anchor_rect: Option<(i32, i32, i32, i32)>,
        serial: Option<u32>,
        items: Vec<TrayMenuItem>,
    ) {
        if self.locked {
            return;
        }
        let same_open_menu = serial.is_none()
            && self
                .active_tray_menu
                .as_ref()
                .is_some_and(|open| open.item_id == item_id && open.menu_path == menu_path);
        if same_open_menu {
            let old_ids = self.tray_selection_ids();
            if let Some(open) = self.active_tray_menu.as_mut() {
                open.view.items = items;
            }
            self.reconcile_tray_submenu_stack_by_ids(&old_ids);
            self.mark_tray_dirty();
            return;
        }
        if self.panel_manager.active().is_some() {
            self.close_panel_and_sync();
        }
        self.dock_context_menu = None;
        self.tray_menu_hovered = None;
        self.tray_menu_keyboard_focus = false;
        self.tray_menu_scroll = 0.0;
        self.tray_submenu_path.clear();
        self.tray_submenu_hovered.clear();
        self.tray_submenu_scroll.clear();
        let output = self
            .tray_bar
            .as_ref()
            .map(|(out, _)| out.clone())
            .filter(|out| out != "__primary__")
            .or_else(|| self.tooltip_output.clone())
            .or_else(|| self.focused_output.clone())
            .or_else(|| Some(self.default_output_name()));
        self.active_tray_menu = Some(ActiveTrayMenu {
            item_id,
            menu_path,
            anchor_x,
            anchor_y,
            local_anchor_rect: local_anchor_rect.map(|(x, y, w, h)| Rect {
                x: x as f32,
                y: y as f32,
                width: w as f32,
                height: h as f32,
            }),
            output,
            serial,
            from_dock: false,
            view: TrayMenuView { items },
        });
        self.mark_tray_dirty();
    }

    fn apply_tray_submenu_refresh(
        &mut self,
        item_id: &str,
        menu_path: &str,
        parent_menu_item_id: i32,
        children: Vec<TrayMenuItem>,
    ) {
        if self.locked {
            return;
        }
        let matches_open = self
            .active_tray_menu
            .as_ref()
            .is_some_and(|open| open.item_id == item_id && open.menu_path == menu_path);
        if !matches_open {
            return;
        }
        let old_ids = self.tray_selection_ids();
        let updated = self.active_tray_menu.as_mut().is_some_and(|open| {
            replace_tray_submenu_children(&mut open.view.items, parent_menu_item_id, children)
        });
        if updated {
            self.reconcile_tray_submenu_stack_by_ids(&old_ids);
            self.mark_tray_dirty();
        }
    }

    fn tray_selection_ids(&self) -> Vec<(Option<i32>, Option<i32>)> {
        let Some(open) = self.active_tray_menu.as_ref() else {
            return Vec::new();
        };
        let mut level = &open.view.items[..];
        let mut ids = Vec::new();
        for depth in 0..=self.tray_submenu_path.len() {
            let hover = if depth == 0 {
                self.tray_menu_hovered
            } else {
                self.tray_submenu_hovered.get(depth - 1).copied().flatten()
            };
            let child = self.tray_submenu_path.get(depth).copied();
            let id = |idx| level.iter().filter_map(tray_entry_id).nth(idx);
            ids.push((child.and_then(id), hover.and_then(id)));
            let Some(next) = child.and_then(|idx| TrayMenu::children_at(level, idx)) else {
                break;
            };
            level = next;
        }
        ids
    }

    fn reconcile_tray_submenu_stack_by_ids(&mut self, ids: &[(Option<i32>, Option<i32>)]) {
        let Some(open) = self.active_tray_menu.as_ref() else {
            return;
        };
        let mut level = &open.view.items[..];
        self.tray_submenu_path.clear();
        self.tray_submenu_hovered.clear();
        for (depth, &(child, hover)) in ids.iter().enumerate() {
            let position = |id| {
                level
                    .iter()
                    .filter_map(tray_entry_id)
                    .position(|other| other == id)
            };
            let hovered = hover.and_then(position);
            if depth == 0 {
                self.tray_menu_hovered = hovered;
            } else {
                self.tray_submenu_hovered.push(hovered);
            }
            let Some(idx) = child.and_then(position) else {
                break;
            };
            let Some(next) =
                TrayMenu::children_at(level, idx).filter(|children| !children.is_empty())
            else {
                break;
            };
            self.tray_submenu_path.push(idx);
            level = next;
        }
        self.tray_submenu_scroll
            .resize(self.tray_submenu_path.len(), 0.);
        self.reveal_tray_keyboard_focus();
    }

    pub(super) fn has_pending_live_backends(&self) -> bool {
        self.pending_screenshot.is_some()
            || self.pending_theme_templates.is_some()
            || !self.pending_media_net.is_empty()
            || !self.pending_power_commands.is_empty()
            || !self.pending_audio_ops.is_empty()
    }

    pub(super) fn drain_optimizer_events(&mut self) -> bool {
        let changed = self.optimizer.drain(&self.wallpaper_scan_wakeup);
        if changed
            && matches!(
                self.panel_manager.active(),
                Some(PanelId::Custom(name)) if name == "settings"
            )
        {
            self.mark_panel_dirty();
        }
        changed
    }

    pub fn refresh_clock(&mut self) -> bool {
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let utc_offset = local_utc_offset_secs(now_unix);
        let second_changed =
            now_unix != self.clock_unix_seconds || utc_offset != self.clock_utc_offset_secs;
        self.clock_unix_seconds = now_unix;
        self.clock_utc_offset_secs = utc_offset;
        let (clock, date) = format_local_clock_with_format(
            &self.settings.config.shell.time_format,
            &self.settings.config.shell.date_format,
        );
        let date_key = format_local_time("%Y-%m-%d");
        let mut changed = false;
        if date_key != self.last_date_key {
            self.last_date_key = date_key;
            if let (Ok(y), Ok(m), Ok(d)) = (
                format_local_time("%Y").parse::<i32>(),
                format_local_time("%m").parse::<u8>(),
                format_local_time("%d").parse::<u8>(),
            ) {
                self.calendar.year = y;
                self.calendar.month = m;
                self.calendar.selected_day = d;
            }
            changed = true;
        }
        if clock != self.clock_text || date != self.date_text {
            self.clock_text = clock;
            self.date_text = date;
            changed = true;
        }
        if changed {
            self.mark_bar_dirty();
            self.mark_desktop_widgets_dirty();
            if self.locked {
                self.mark_lock_dirty();
            }
            if matches!(
                self.panel_manager.active(),
                Some(PanelId::ControlCenter | PanelId::Calendar)
            ) {
                self.mark_panel_dirty();
            }
        } else if second_changed
            && (self.bar_wants_second_ticks() || self.bar_media_progress_active())
        {
            self.mark_bar_dirty();
            changed = true;
        }
        changed
    }
}

fn tray_entry_id(item: &TrayMenuItem) -> Option<i32> {
    match item {
        TrayMenuItem::Entry { id, .. } | TrayMenuItem::ToggleEntry { id, .. } => Some(*id),
        TrayMenuItem::Separator => None,
    }
}

fn replace_tray_submenu_children(
    items: &mut [TrayMenuItem],
    parent_id: i32,
    next_children: Vec<TrayMenuItem>,
) -> bool {
    for item in items.iter_mut() {
        match item {
            TrayMenuItem::Entry { id, children, .. }
            | TrayMenuItem::ToggleEntry { id, children, .. } => {
                if *id == parent_id {
                    *children = next_children;
                    return true;
                }
                if replace_tray_submenu_children(children, parent_id, next_children.clone()) {
                    return true;
                }
            }
            TrayMenuItem::Separator => {}
        }
    }
    false
}

#[cfg(test)]
mod p0_lockscreen_hardening_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static SESSION_RUNNER_CALLS: AtomicUsize = AtomicUsize::new(0);

    fn spy_session_runner(_action: SessionAction) -> Result<(), String> {
        SESSION_RUNNER_CALLS.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    #[test]
    fn begin_lock_clears_transient_overlays_menus_drags_replies_edits_and_countdowns() {
        let mut state = ShellGuiState::new();
        let now = Instant::now();
        let initial_gen = state.lock_auth_generation;

        state.panel_manager.open(PanelId::Launcher);
        state.hot_corner_armed = Some((HotCornerEdge::TopLeft, now + Duration::from_secs(1)));
        state.hot_corner_triggered = Some(HotCornerEdge::TopRight);
        state.dock_drag_press = Some(DockDragPress {
            surface_id: "kaze-dock".to_owned(),
            output_key: "__primary__".to_owned(),
            app_index: 0,
            start_pos: Point { x: 10.0, y: 10.0 },
            hold_deadline: now + Duration::from_millis(200),
            active: None,
        });
        state
            .pending_bar_exec_commands
            .push("kaze-display --menu".to_owned());
        state.dock_context_menu = Some((
            "app.desktop".to_owned(),
            vec![DockContextMenuEntry {
                id: kaze_shell_bar::dock::DockMenuEntryId::CloseWindow("win-1".to_owned()),
                label: "Close".to_owned(),
                icon: None,
                enabled: true,
            }],
        ));
        state.active_tray_menu = Some(ActiveTrayMenu {
            item_id: "__tray_drawer__".to_owned(),
            menu_path: String::new(),
            anchor_x: 10,
            anchor_y: 10,
            local_anchor_rect: None,
            output: None,
            serial: None,
            from_dock: false,
            view: TrayMenuView { items: Vec::new() },
        });
        state.launcher_context_menu_index = Some(1);
        state.launcher_drag_source = Some(0);
        state.launcher_reorder_target = Some(2);
        state.plugin_layer_title = "Plugin".to_owned();
        state.plugin_layer_tree = Some(UiTreeNode {
            kind: "column".to_owned(),
            key: "root".to_owned(),
            props: std::collections::BTreeMap::new(),
            children: Vec::new(),
        });
        state.confirm_dialog = Some((ConfirmDialog::new("Confirm", "Run"), "act".to_owned()));
        state.desktop_widgets.set_edit_mode(true);
        state.lockscreen_widgets_editing = true;
        state.dmenu_active = false;
        state.dmenu_finished = Some(Some("picked-item".to_owned()));
        state.pending_dmenu_activate = Some(("dmenu.test".to_owned(), "item-1".to_owned(), false));
        state.active_dmenu_source_command = Some("kaze-keys --menu".to_owned());
        state.pending_blocking_session =
            Some((kaze_hooks::HookKind::ShuttingDown, SessionAction::Shutdown));
        state.pending_screenshot = Some("fullscreen".to_owned());
        state.pending_screenshot_delay_ms = 2000;
        state.pending_region_post_capture = Some(PendingRegionPostCapture {
            rect: kaze_capture::screenshot_geometry::LogicalRect {
                x: 0,
                y: 0,
                width: 100,
                height: 100,
            },
            confirm: kaze_capture::ConfirmAction::Default,
            focused_output: None,
            show_cursor: false,
        });
        state.pending_switcher_capture = true;
        state.pending_clipboard_auto_paste = true;
        state.pending_workspace_switch = Some("2".to_owned());
        state.pending_focus_window = Some("win-1".to_owned());
        state.pending_minimize_window = Some("win-1".to_owned());
        state.pending_close_window = Some("win-1".to_owned());
        state.pending_close_windows.push("win-2".to_owned());
        state
            .pending_notif_actions
            .push((7, "default".to_owned(), String::new(), String::new()));
        state.pending_tray_commands.push(LiveTrayCommand::Activate {
            id: ":1.5".to_owned(),
            x: 10,
            y: 10,
        });
        state.settings_focus = Some("search".to_owned());
        state.settings_preedit = "pre".to_owned();
        state.clipboard_preedit = "clip".to_owned();
        state.panel_hover = Some("btn".to_owned());
        state.slider_dirty_pending = true;
        state.vm_hub_armed_delete = Some("vm-1".to_owned());
        state.vm_hub_armed_snap_delete = Some("snap-1".to_owned());
        state.toast_reply_state = Some((7, TextInput::new("draft"), "inline-reply".to_owned()));
        state.cc_reply_state = Some((8, TextInput::new("cc draft"), "inline-reply".to_owned()));
        state.hovered_toast_id = Some(7);
        state
            .toast_paused_remaining
            .insert(7, Duration::from_secs(3));
        let tip_rect = Rect {
            x: 0.0,
            y: 0.0,
            width: 40.0,
            height: 20.0,
        };
        state.tooltip_shown = Some(("Tip".to_owned(), tip_rect));
        state.tooltip_candidate = Some(("Tip".to_owned(), tip_rect, now));
        state.settings_scrollbar_drag.active_id = Some("settings-scrollbar".to_owned());
        state.settings_sidebar_drag.active_id = Some("sidebar-scrollbar".to_owned());
        state.settings_menu_open = true;
        state.settings_text_input = Some(("theme.mode".to_owned(), TextInput::new("dark")));
        state.wallpaper_monitor_menu_open = true;
        state.wallpaper_palette_menu_open = true;
        state.wallpaper_color_picker_open = true;
        state.push_clipboard_text_entry("entry".to_owned());
        state.request_clipboard_delete(0, false);
        assert!(state.clipboard_confirm_delete.is_some());
        state.clipboard_confirm_clear = Some(state.clipboard_generation);
        state.session_countdown = Some((0, now + Duration::from_secs(5), 5.0));
        state.session_pending_entry = SessionParity::from_config(&state.settings.config)
            .entries
            .first()
            .cloned();
        state.pending_lock_password = Some(ScrubbedSecret::new("stale-secret".to_owned()));

        assert!(state.begin_lock(false));
        assert!(state.locked);
        assert_eq!(state.lock_auth_generation, initial_gen.wrapping_add(1));
        assert!(state.panel_manager.active().is_none());
        assert!(state.hot_corner_armed.is_none());
        assert!(state.hot_corner_triggered.is_none());
        assert!(state.dock_drag_press.is_none());
        assert!(state.pending_bar_exec_commands.is_empty());
        assert!(state.pending_blocking_session.is_none());
        assert!(state.pending_screenshot.is_none());
        assert_eq!(state.pending_screenshot_delay_ms, 0);
        assert!(state.pending_region_post_capture.is_none());
        assert!(!state.pending_switcher_capture);
        assert!(!state.pending_clipboard_auto_paste);
        assert!(state.pending_workspace_switch.is_none());
        assert!(state.pending_focus_window.is_none());
        assert!(state.pending_minimize_window.is_none());
        assert!(state.pending_close_window.is_none());
        assert!(state.pending_close_windows.is_empty());
        assert!(state.pending_notif_actions.is_empty());
        assert!(state
            .pending_tray_commands
            .iter()
            .all(|cmd| matches!(cmd, LiveTrayCommand::CloseMenu { .. })));
        assert!(state.settings_focus.is_none());
        assert!(state.settings_preedit.is_empty());
        assert!(state.clipboard_preedit.is_empty());
        assert!(state.panel_hover.is_none());
        assert!(!state.slider_dirty_pending);
        assert!(state.vm_hub_armed_delete.is_none());
        assert!(state.vm_hub_armed_snap_delete.is_none());
        assert!(state.dock_context_menu.is_none());
        assert!(state.active_tray_menu.is_none());
        assert!(state.launcher_context_menu_index.is_none());
        assert!(state.launcher_drag_source.is_none());
        assert!(state.launcher_reorder_target.is_none());
        assert!(state.plugin_layer_title.is_empty());
        assert!(state.plugin_layer_tree.is_none());
        assert!(state.confirm_dialog.is_none());
        assert!(!state.desktop_widgets.is_editing());
        assert!(!state.lockscreen_widgets_editing);
        assert!(!state.dmenu_active);
        assert_eq!(state.dmenu_finished, Some(None));
        assert!(state.pending_dmenu_activate.is_none());
        assert!(state.active_dmenu_source_command.is_none());
        assert!(state.toast_reply_state.is_none());
        assert!(state.cc_reply_state.is_none());
        assert!(state.hovered_toast_id.is_none());
        assert!(state.toast_paused_remaining.is_empty());
        assert!(state.tooltip_shown.is_none());
        assert!(state.tooltip_candidate.is_none());
        assert!(state.settings_scrollbar_drag.active_id.is_none());
        assert!(state.settings_sidebar_drag.active_id.is_none());
        assert!(!state.settings_menu_open);
        assert!(state.settings_text_input.is_none());
        assert!(!state.wallpaper_monitor_menu_open);
        assert!(!state.wallpaper_palette_menu_open);
        assert!(!state.wallpaper_color_picker_open);
        assert!(state.clipboard_confirm_delete.is_none());
        assert!(state.clipboard_confirm_clear.is_none());
        assert!(state.session_countdown.is_none());
        assert!(state.session_pending_entry.is_none());
        assert!(state.pending_lock_password.is_none());
        assert!(state.dirty);
        assert!(state.dirty_all);
    }

    #[test]
    fn duplicate_begin_lock_preserves_expired_or_revoked_grace_and_suspend_revokes_permanently() {
        let mut state = ShellGuiState::new();
        state.settings.config.lockscreen.enabled = true;
        state.settings.config.lockscreen.grace_period_seconds = 30;

        assert!(state.begin_lock(false));
        let gen_after_lock = state.lock_auth_generation;
        state.lock_started_boottime_secs = Some(1);
        state.lockscreen.set_password("partial");

        assert!(state.begin_lock(false));
        assert_eq!(state.lock_started_boottime_secs, Some(1));
        assert!(!state.lock_grace_revoked);
        assert_eq!(state.lock_auth_generation, gen_after_lock);
        assert_eq!(state.lockscreen.password_text(), "partial");

        assert!(state.begin_lock(true));
        assert!(state.lock_grace_revoked);
        assert!(state.lock_started_boottime_secs.is_none());
        assert_eq!(state.lock_auth_generation, gen_after_lock.wrapping_add(1));
        assert!(state.lockscreen.password_text().is_empty());

        assert!(state.begin_lock(false));
        assert!(state.lock_grace_revoked);
        assert!(state.lock_started_boottime_secs.is_none());
    }

    #[test]
    fn locked_tooltip_and_panel_open_noop_and_mark_lock_dirty_covers_lock_outputs() {
        let mut state = ShellGuiState::new();
        assert!(state.begin_lock(false));
        let now = Instant::now();
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            width: 30.0,
            height: 20.0,
        };
        state.update_tooltip_candidate(Some(("Tip".to_owned(), rect)), false);
        assert!(state.tooltip_candidate.is_none());
        state.tooltip_candidate = Some(("Tip".to_owned(), rect, now - Duration::from_secs(1)));
        assert!(!state.tick_tooltip(now));
        assert!(state.tooltip_shown.is_none());
        assert!(state.tooltip_candidate.is_none());

        state.open_or_toggle_panel(false, "launcher", None, None);
        assert!(state.panel_manager.active().is_none());

        state.dirty_surfaces.clear();
        state
            .lock_output_sizes
            .insert("HDMI-A-1".to_owned(), (1920, 1080));
        state.mark_lock_dirty();
        assert!(state.dirty_surfaces.contains("kaze-lockscreen:HDMI-A-1"));
    }

    #[test]
    fn hot_corners_and_session_countdown_noop_while_locked() {
        let mut state = ShellGuiState::new();
        state.set_session_runner(spy_session_runner);
        state.settings.config.hot_corners.enabled = true;
        state.settings.config.hot_corners.top_left.action = "launcher".to_owned();
        state.settings.config.hot_corners.top_right.action = "command".to_owned();
        let marker = std::env::temp_dir().join(format!(
            "kaze-p0-locked-hot-corner-{}.marker",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&marker);
        state.settings.config.hot_corners.top_right.command =
            format!("touch '{}'", marker.display());

        assert!(state.begin_lock(false));
        state.dirty = false;

        let now = Instant::now();
        state.hot_corner_armed = Some((HotCornerEdge::TopLeft, now - Duration::from_secs(1)));
        state.tick_hot_corners(now);
        assert!(state.hot_corner_armed.is_none());
        assert!(state.hot_corner_triggered.is_none());
        assert!(state.panel_manager.active().is_none());
        assert!(!state.dirty);

        state.trigger_hot_corner(HotCornerEdge::TopLeft);
        assert!(state.hot_corner_triggered.is_none());
        assert!(state.panel_manager.active().is_none());

        state.trigger_hot_corner(HotCornerEdge::TopRight);
        assert!(state.hot_corner_triggered.is_none());
        assert!(!marker.exists());

        let calls_before = SESSION_RUNNER_CALLS.load(Ordering::SeqCst);
        state.session_countdown = Some((0, now - Duration::from_secs(1), 5.0));
        state.session_pending_entry = SessionParity::from_config(&state.settings.config)
            .entries
            .first()
            .cloned();
        assert!(!state.tick_session_countdown(now));
        assert!(state.session_countdown.is_none());
        assert!(state.session_pending_entry.is_none());
        assert_eq!(SESSION_RUNNER_CALLS.load(Ordering::SeqCst), calls_before);
        let _ = std::fs::remove_file(&marker);
    }
}
