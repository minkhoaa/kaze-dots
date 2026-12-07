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
use kaze_shell_bar::auto_hide::{
    effective_auto_hide_delay_ms, resolve_bar_layer, AutoHideController,
};
use kaze_shell_bar::backdrop::{BackdropSurfaceModel, BACKDROP_NAMESPACE};
use kaze_shell_bar::bar::Workspace;
use kaze_shell_bar::bar_layout::ConfiguredBar;
use kaze_shell_bar::corners::{concave_corner_scene, HotCornerEdge};
use kaze_shell_bar::dock::{
    Dock, DockApp, DockAppMeta, DockClickOutcome, DockContextMenuEntry, DockDesktopAction,
    DockDragState, DockState, DockWindowInfo,
};
use kaze_shell_bar::parity_bar::{
    paint_configured_bar_scene_cached, BarMotion, BarPaintResources, ParityBarCache, ParityBarHit,
};
use kaze_shell_bar::tooltip::{AnchorRect, Tooltip};
use kaze_shell_bar::tray_menu::{
    MenuToggleKind, MenuToggleState, TrayMenu, TrayMenuItem, TrayMenuView,
};
use kaze_shell_bar::wallpaper::{
    compute_wallpaper_span_params, is_solid_color_spec, resolve_fill_color, wallpaper_scene_status,
    wallpaper_transition_duration_ms, OutputRect, WallpaperFillMode, WallpaperSpanParams,
};
use kaze_shell_bar::wallpaper_scanner::WallpaperShuffleState;
use kaze_shell_bar::widget::{
    BarEvent, BarSnapshot, TrayItemSnapshot, WindowSnapshot, WorkspaceSnapshot,
};
use kaze_shell_bar::widget_action::WidgetAction;
use kaze_shell_bar::widget_factory::build_configured_bar;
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
    self, Countdown, DialogParity, FileEntry, FilePickerMode, LockscreenParity, PolkitParity,
    SessionParity, SettingsParity,
};
use kaze_shell_session::plugin_layer::PluginLayer;
use kaze_shell_session::polkit_dialog::{PolkitAction, PolkitDialog};
use kaze_shell_session::session_menu::{SessionAction, SessionMenu};
use kaze_shell_session::settings_window::{SettingsPatch, SettingsTab, SettingsWindow};
use kaze_shell_session::setup_wizard::SetupWizard;
use kaze_shell_wayland::draw_bridge::ui_draw_list_to_scene;
use kaze_shell_wayland::{
    Anchor, CursorShape, KeyboardMode, LayerRole, OutputInfo, PopupSpec, ScrollMeta, ScrollSource,
    SurfaceSpec, WaylandPresenter,
};
use kaze_system::brightness_service::{
    BrightnessConfig as SysBrightnessConfig, BrightnessDisplay, BrightnessOutput,
};
use kaze_system::day_night_schedule::LocationConfig;
use kaze_system::desktop_entry::{DesktopEntry, DesktopSources};
use kaze_system::easyeffects_service::{AudioEffectsProfileKind, EasyEffectsService};
use kaze_system::system_monitor_service::{MonitorConfig, SystemMonitorService};
use kaze_ui::geometry::{Point, Rect};
use kaze_ui::input::{InputEvent, TextEvent};
use kaze_ui::kit_controls::SliderMetrics;
use kaze_ui::kit_controls::{TextInput, TextKey, TextModifiers};
use kaze_ui::kit_layout::scroll::{continuous_scroll_delta, OverlayScrollbar, ScrollbarGeometry};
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
use crate::application_services::BackendServices;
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
    render_control_center as render_control_center_raw, AudioDevice, AudioMenuTarget,
    BluetoothPairingKind, BluetoothPairingPrompt, ControlCenterRenderConfig,
    ControlCenterRenderState, DashboardProcess, HomeShortcutConfig, LauncherContextMenu,
    LauncherProviderOverviewItem, NetworkPasswordPrompt, NotificationMeta, PanelRenderStyle,
    PeripheralBattery, ScreenTimeApp, SidebarMode, SystemDisk, WeatherForecastRow,
};
use kaze_wayland::core_wl::wayland_connection::{ConnectionPurpose, WaylandConnection};
use kaze_wayland::shell_wl::state::ShellWayland;
use kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind;

mod actions;
mod input;
mod panel_actions;
mod render;
#[cfg(test)]
mod tests;
mod wayland_loop;

pub use wayland_loop::run_live_wayland_shell;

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

fn drive_text_input(input: &mut TextInput, event: &InputEvent, now_ms: u64) -> Option<bool> {
    match event {
        InputEvent::TextInput(TextEvent::Preedit(text)) => {
            input.set_preedit(text);
            Some(true)
        }
        InputEvent::TextInput(TextEvent::Commit(text)) => {
            input.set_preedit("");
            let res = input.handle_key(TextKey::Text(text), TextModifiers::default(), now_ms);
            Some(res.changed || res.handled)
        }
        InputEvent::KeyPress { key, modifiers } => {
            let mods = TextModifiers {
                shift: modifiers.shift,
                ctrl: modifiers.control,
                alt: modifiers.alt,
                logo: modifiers.super_key,
            };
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
                other if !mods.ctrl && !mods.alt && !mods.logo && other.chars().count() == 1 => {
                    TextKey::Text(other)
                }
                "space" => TextKey::Text(" "),
                _ => return None,
            };
            let res = input.handle_key(tkey, mods, now_ms);
            Some(res.handled || res.changed)
        }
        _ => None,
    }
}

type ClipboardClassifyCache = (usize, u64, Option<[u8; 4]>, bool, bool, bool);

#[derive(Clone, Debug)]
enum PendingClipboardOp {
    CopyIndex(usize),
    CopyIndexAndPaste(usize),
    CopyText(String),
    CopyImagePng(Vec<u8>),
    TogglePin(usize),
    Delete(usize),
    ClearUnpinned,
    ClearAll,
    SetPaused(bool),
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

enum CaptureJobResult {
    OcrDone(Result<String, (String, String)>),
    QrDone(Result<String, (String, String)>),
    PinPngCopied(Vec<u8>),
    PinSaved(Result<String, String>),
    KeybindsLoaded {
        generation: u64,
        items: Vec<(String, String, String)>,
    },
    VmHubLoaded {
        generation: u64,
        cli_available: bool,
        kvm_ready: bool,
        items: Vec<crate::live_features::VmLauncherEntry>,
    },
    VmSnapshotsLoaded {
        generation: u64,
        vm_name: String,
        result: Result<Vec<crate::live_features::VmSnapshotEntry>, String>,
    },
    VmSnapshotOpDone {
        generation: u64,
        vm_name: String,
        action: String,
        tag: String,
        result: Result<Vec<crate::live_features::VmSnapshotEntry>, String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PinButton {
    Copy,
    Save,
    Ocr,
    Close,
}

#[derive(Clone)]
struct PinOverlayState {
    texture: kaze_render::core::Texture,
    orig_w: u32,
    orig_h: u32,
    x: i32,
    y: i32,
    scale: f32,
    opacity: f32,
    show_border: bool,
    hovered: bool,
    hover_btn: Option<PinButton>,
    drag_grab: Option<(f32, f32)>,
    pending_drag_pos: Option<Point>,
}

fn hex_encode_bytes(data: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(data.len() * 2);
    for &b in data {
        out.push(HEX[usize::from(b >> 4)] as char);
        out.push(HEX[usize::from(b & 0xf)] as char);
    }
    out
}

fn hex_decode_bytes(hex: &str) -> Option<Vec<u8>> {
    let bytes = hex.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.as_chunks::<2>().0 {
        out.push((val(chunk[0])? << 4) | val(chunk[1])?);
    }
    Some(out)
}

type EyedropperOverlayState = (
    kaze_capture::ColorPickerOverlay,
    Vec<(String, u64, u32, u32)>,
    bool,
);
type RegionOverlayState = (
    kaze_capture::ScreenshotRegionOverlay,
    Option<kaze_capture::ScreencopyImage>,
    (i32, i32, u32, u32),
);
type WallpaperPaletteRx = std::sync::mpsc::Receiver<(
    String,
    ThemeStyle,
    Option<kaze_theme::palette::GeneratedPalette>,
    bool,
)>;

#[derive(Clone, Debug, Default)]
struct ClipboardItemMeta {
    mime: String,
    metadata: String,
    image_bytes: Option<Arc<[u8]>>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct PersistedClipboardItem {
    text: String,
    pinned: bool,
    #[serde(default)]
    mime: String,
    #[serde(default)]
    image_hex: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PersistedNotificationItem {
    id: u32,
    app_name: String,
    summary: String,
    body: String,
    urgency: u8,
    received_wall_ms: i64,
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

#[derive(Clone, Debug)]
struct ActiveScrollbarDrag {
    thumb_id: String,
    scrollbar: OverlayScrollbar,
    geometry: ScrollbarGeometry,
    max_offset: f32,
}

#[derive(Clone, Debug)]
struct PressedTarget {
    surface_id: String,
    button: u32,
    hit_id: String,
    rect: Rect,
}

struct CachedBarEntry {
    config: kaze_config::config_types::BarConfig,
    widget_configs: std::collections::BTreeMap<String, kaze_config::config_types::WidgetConfig>,
    size: (u32, u32),
    bar: ConfiguredBar,
    layout_cache: Option<ParityBarCache>,
    hits: Vec<ParityBarHit>,
    hovered: Option<(usize, Option<String>)>,
    has_marquee_overflow: bool,
}

fn scene_has_marquee_overflow(scene: &Scene) -> bool {
    scene.paint_scene.as_ref().is_some_and(|ps| {
        ps.ops.windows(2).any(|pair| {
            matches!(
                pair,
                [
                    kaze_render::PaintOp::PushClip { rect: clip, .. },
                    kaze_render::PaintOp::Text { rect: tr, .. },
                ] if tr.width > clip.width + 0.5
            ) || matches!(
                pair,
                [
                    kaze_render::PaintOp::PushClip { rect: clip, .. },
                    kaze_render::PaintOp::Image { rect: ir, .. },
                ] if ir.height > clip.height + 0.5
            )
        })
    })
}

fn render_cached_bar_entry(
    entry: &mut CachedBarEntry,
    snapshot: &BarSnapshot,
    style: &ThemeStyle,
    motion: BarMotion,
    tray_meta: &[LiveTrayItem],
    icon_paths: &HashMap<String, String>,
    live_mode: bool,
) -> (Scene, Vec<ParityBarHit>) {
    let mut palette = kaze_ui::Palette::from_theme_style(style);
    palette.outline_variant = style.outline;
    let load_tex = |path: &Path, size: u32| -> Option<kaze_render::core::Texture> {
        let path_str = path.to_str()?;
        if live_mode {
            kaze_render::load_scaled_image_texture(path_str, size, size)
        } else {
            kaze_render::load_scaled_image_texture_sync(path_str, size, size)
        }
    };
    let icon_lookup = |name: &str, size: u32| -> Option<kaze_render::core::Texture> {
        if let Some(id) = name.strip_prefix("tray-pixmap:") {
            if let Some(item) = tray_meta.iter().find(|t| t.id == id) {
                let pix = if item.attention {
                    item.attention_icon_rgba
                        .as_ref()
                        .or(item.icon_rgba.as_ref())
                } else {
                    item.icon_rgba.as_ref()
                };
                if let Some((w, h, rgba)) = pix {
                    return kaze_render::core::Texture::new(*w, *h, rgba.as_ref().clone());
                }
            }
        }
        if let Some(item) = tray_meta
            .iter()
            .find(|t| t.icon_name == name || t.id == name)
        {
            if !item.icon_theme_path.is_empty() {
                let base = Path::new(&item.icon_theme_path);
                let sz = size.to_string();
                let candidates = [
                    base.join(format!("{name}.png")),
                    base.join(format!("{name}.svg")),
                    base.join(format!("{sz}x{sz}/apps/{name}.png")),
                    base.join(format!("{sz}x{sz}/status/{name}.png")),
                    base.join(format!("hicolor/{sz}x{sz}/apps/{name}.png")),
                    base.join(format!("hicolor/{sz}x{sz}/status/{name}.png")),
                    base.join(format!("hicolor/scalable/apps/{name}.svg")),
                    base.join(format!("hicolor/scalable/status/{name}.svg")),
                ];
                for candidate in candidates {
                    if candidate.is_file() {
                        if let Some(tex) = load_tex(&candidate, size) {
                            return Some(tex);
                        }
                    }
                }
            }
            let pix = if item.attention {
                item.attention_icon_rgba
                    .as_ref()
                    .or(item.icon_rgba.as_ref())
            } else {
                item.icon_rgba.as_ref()
            };
            if let Some((w, h, rgba)) = pix {
                return kaze_render::core::Texture::new(*w, *h, rgba.as_ref().clone());
            }
        }
        let path = snapshot
            .app_icon_paths
            .get(name)
            .map(String::as_str)
            .or_else(|| icon_paths.get(name).map(String::as_str))
            .or_else(|| Path::new(name).is_file().then_some(name))?;
        load_tex(Path::new(path), size)
    };
    let resources = BarPaintResources {
        palette: &palette,
        font_family: "",
        icon: Some(&icon_lookup),
    };
    let (scene, hits, _) = paint_configured_bar_scene_cached(
        &mut entry.layout_cache,
        &entry.config,
        entry.size,
        &entry.bar.start,
        &entry.bar.center,
        &entry.bar.end,
        snapshot,
        style,
        entry.hovered.as_ref(),
        &entry.widget_configs,
        &resources,
        motion,
    );
    entry.hits = hits.clone();
    entry.has_marquee_overflow = scene_has_marquee_overflow(&scene);
    (scene, hits)
}

#[derive(Clone, Debug)]
struct DockDragPress {
    surface_id: String,
    output_key: String,
    app_index: usize,
    start_pos: Point,
    hold_deadline: Instant,
    active: Option<DockDragState>,
}

enum NotificationSyncOp {
    SetDnd(bool),
    ClearAll,
    Dismiss(u32),
}

pub struct ShellGuiState {
    pub style: ThemeStyle,
    pub bar_visible: bool,
    hidden_bar_outputs: HashSet<String>,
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
    per_monitor_wallpapers: HashMap<String, String>,
    wallpaper_next_slide_at: Option<Instant>,
    wallpaper_slide_index: usize,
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
    pending_wallpaper_writes: Vec<(Option<String>, String)>,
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
    hovered_toast_id: Option<u32>,
    keyboard_layout: String,
    caps_lock: bool,
    tooltip_candidate: Option<(String, Rect, Instant)>,
    tooltip_hide_deadline: Option<Instant>,
    tooltip_shown: Option<(String, Rect)>,
    tooltip_from_dock: bool,
    cc_scroll: f32,
    cc_sidebar_scroll: f32,
    desktop_entries_mtime: Option<SystemTime>,
    audio_streams: Vec<LiveAudioStream>,
    privacy_mic: bool,
    privacy_camera: bool,
    privacy_screen: bool,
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
    launcher_section: usize,
    launcher_sort_by_usage: bool,
    clipboard_meta: Vec<ClipboardItemMeta>,
    clipboard_preview_scroll: f32,
    clipboard_cursor: usize,
    clipboard_paused: bool,
    clipboard_selected_classify: Option<ClipboardClassifyCache>,
    switcher_shortcut: WindowSwitcherShortcutState,
    switcher_scope: String,
    window_mru: Vec<String>,
    ui_started_at: Instant,
    tray_meta: Vec<LiveTrayItem>,
    tray_menu_hovered: Option<usize>,
    tray_menu_scroll: f32,
    toast_hits: HashMap<String, (u32, Vec<HitRegion>)>,
    pending_notif_actions: Vec<(u32, String, String, String)>,
    clipboard_editor: ClipboardEditorState,
    calendar_agenda_scroll: f32,
    last_date_key: String,
    audio_initialized: bool,
    live_mode: bool,
    polkit_icon_name: String,
    polkit_prompt: String,
    polkit_authenticating: bool,
    polkit_agent_enabled: bool,
    pending_lock_password: Option<String>,
    lock_started_boottime_secs: Option<u64>,
    lock_grace_revoked: bool,
    lock_last_pointer_pos: Option<Point>,
    pending_suspend_after_lock: bool,
    lock_output_sizes: HashMap<String, (u32, u32)>,
    session_selected_idx: usize,
    session_countdown: Option<(usize, Instant, f64)>,
    settings_overridden_paths: Vec<String>,
    settings_expanded_groups: Option<Vec<usize>>,
    pending_settings_clears: Vec<String>,
    pending_toplevel_move: bool,
    color_picker_state: parity_session::ColorPickerState,
    settings_menu_open: bool,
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
    setup_file_dialog_scroll: f32,
    pending_eyedropper_capture: bool,
    eyedropper_overlay: Option<EyedropperOverlayState>,
    pending_region_capture: bool,
    pending_region_geom_tx: Option<std::sync::mpsc::Sender<String>>,
    region_overlay: Option<RegionOverlayState>,
    last_region_rect: Option<kaze_capture::screenshot_geometry::LogicalRect>,
    pin_overlay: Option<PinOverlayState>,
    pin_trim_pending: bool,
    current_modifiers: kaze_ui::input::Modifiers,
    capture_job_tx: std::sync::mpsc::Sender<CaptureJobResult>,
    capture_job_rx: std::sync::mpsc::Receiver<CaptureJobResult>,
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
    pending_save_encrypted_notifications: bool,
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
    bar_scroll_accum: HashMap<String, f32>,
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
    media_length_us: i64,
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
    sys_disks: Vec<(String, f32, String)>,
    top_processes: Vec<(u32, String, f32, u64)>,
    process_sort_ram: bool,
    proc_prev_ticks: HashMap<u32, u64>,
    proc_prev_total_ticks: u64,
    capture_recording_active: bool,
    capture_recording_label: String,
    capture_sharing_active: bool,
    capture_sharing_label: String,
    theme_hub_tab: extras::ThemeHubTab,
    theme_hub_scroll: f32,
    theme_hub_active_style: String,
    theme_hub_palettes: Vec<(String, String, String, [[f32; 3]; 6])>,
    keybinds_items: Vec<(String, String, String)>,
    keybinds_input: TextInput,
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
    avatar_dialog_query: String,
    avatar_dialog_selected: Option<usize>,
    avatar_dialog_scroll: f32,
    cc_keyboard_focused_hit: Option<String>,
    clipboard_confirm_delete: Option<usize>,
    clipboard_confirm_clear: bool,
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
    workspace_outputs: HashMap<i32, String>,
    launcher_context_menu_index: Option<usize>,
    launcher_drag_source: Option<usize>,
    launcher_reorder_target: Option<usize>,
    cc_reply_state: Option<(u32, TextInput, String)>,
    launcher_usage: kaze_launcher::usage_tracker::UsageTracker,
    launcher_dmenu_overview: Vec<(String, String, String, String, String)>,
    pending_dmenu_activate: Option<(String, String)>,
    overview_capture: kaze_shell_panels::overview::OverviewLauncherCapture,
    minimized_windows: HashSet<String>,
    lockscreen_widgets_editing: bool,
    focus_grab_transition_grace_until: Option<Instant>,
}

fn theme_style_from_config(config: &kaze_config::config_types::Config) -> ThemeStyle {
    LiveFeatures::resolve_theme_style(config)
}

fn theme_style_with_wallpaper(
    config: &kaze_config::config_types::Config,
    wallpaper_path: Option<&str>,
) -> (ThemeStyle, bool) {
    let (style, _, dark) = LiveFeatures::resolve_theme_style_with_wallpaper(config, wallpaper_path);
    (style, dark)
}

impl Default for ShellGuiState {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellGuiState {
    pub fn new() -> Self {
        let (clock_text, date_text) = format_local_clock();
        let (capture_tx, capture_rx) = std::sync::mpsc::channel();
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
            .filter(|path| is_solid_color_spec(path) || Path::new(path).is_file());
        let sources = DesktopSources::from_environment();
        let desktop_entries_mtime = desktop_dirs_latest_mtime(&sources);
        let desktop_entries = sources.scan(&std::env::var("LANG").unwrap_or_default());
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
        let initial_overridden_paths = config_service
            .as_ref()
            .map(|service| service.overridden_paths())
            .unwrap_or_default();
        let initial_polkit_enabled = config.shell.polkit_agent;
        let setup_palette = config.theme.builtin_palette.clone();
        let mut state = Self {
            style,
            bar_visible,
            hidden_bar_outputs: HashSet::new(),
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
            per_monitor_wallpapers: HashMap::new(),
            wallpaper_next_slide_at: None,
            wallpaper_slide_index: 0,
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
            theme_initialized: false,
            settings_target_widget: None,
            workspace_alerts: Vec::new(),
            pending_power_commands: Vec::new(),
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
            pending_wallpaper_writes: Vec::new(),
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
            hovered_toast_id: None,
            keyboard_layout: String::new(),
            caps_lock: false,
            tooltip_candidate: None,
            tooltip_hide_deadline: None,
            tooltip_shown: None,
            tooltip_from_dock: false,
            cc_scroll: 0.0,
            cc_sidebar_scroll: 0.0,
            desktop_entries_mtime,
            audio_streams: Vec::new(),
            privacy_mic: false,
            privacy_camera: false,
            privacy_screen: false,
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
            launcher_section: 0,
            launcher_sort_by_usage: false,
            clipboard_meta: Vec::new(),
            clipboard_preview_scroll: 0.0,
            clipboard_cursor: 0,
            clipboard_paused: false,
            clipboard_selected_classify: None,
            switcher_shortcut: WindowSwitcherShortcutState::default(),
            switcher_scope: "all".to_owned(),
            window_mru: Vec::new(),
            ui_started_at: Instant::now(),
            tray_meta: Vec::new(),
            tray_menu_hovered: None,
            tray_menu_scroll: 0.0,
            toast_hits: HashMap::new(),
            pending_notif_actions: Vec::new(),
            clipboard_editor: ClipboardEditorState::default(),
            calendar_agenda_scroll: 0.0,
            last_date_key: format_local_time("%Y-%m-%d"),
            audio_initialized: false,
            live_mode: false,
            polkit_icon_name: String::new(),
            polkit_prompt: "Password:".to_owned(),
            polkit_authenticating: false,
            polkit_agent_enabled: initial_polkit_enabled,
            pending_lock_password: None,
            lock_started_boottime_secs: None,
            lock_grace_revoked: false,
            lock_last_pointer_pos: None,
            pending_suspend_after_lock: false,
            lock_output_sizes: HashMap::new(),
            session_selected_idx: 0,
            session_countdown: None,
            settings_overridden_paths: initial_overridden_paths,
            settings_expanded_groups: None,
            pending_settings_clears: Vec::new(),
            pending_toplevel_move: false,
            color_picker_state: parity_session::ColorPickerState::default(),
            settings_menu_open: false,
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
            setup_file_dialog_scroll: 0.0,
            pending_eyedropper_capture: false,
            eyedropper_overlay: None,
            pending_region_capture: false,
            pending_region_geom_tx: None,
            region_overlay: None,
            last_region_rect: None,
            pin_overlay: None,
            pin_trim_pending: false,
            current_modifiers: kaze_ui::input::Modifiers::default(),
            capture_job_tx: capture_tx,
            capture_job_rx: capture_rx,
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
            pending_save_encrypted_notifications: false,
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
            media_length_us: 0,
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
            sys_disks: Vec::new(),
            top_processes: Vec::new(),
            process_sort_ram: false,
            proc_prev_ticks: HashMap::new(),
            proc_prev_total_ticks: 0,
            capture_recording_active: false,
            capture_recording_label: "Idle".to_owned(),
            capture_sharing_active: false,
            capture_sharing_label: "Idle".to_owned(),
            theme_hub_tab: extras::ThemeHubTab::Styles,
            theme_hub_scroll: 0.0,
            theme_hub_active_style: "dynamic-island".to_owned(),
            theme_hub_palettes: Vec::new(),
            keybinds_items: Vec::new(),
            keybinds_input: TextInput::new(""),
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
            avatar_dialog_query: String::new(),
            avatar_dialog_selected: None,
            avatar_dialog_scroll: 0.0,
            cc_keyboard_focused_hit: None,
            clipboard_confirm_delete: None,
            clipboard_confirm_clear: false,
            pending_clipboard_auto_paste: false,
            toast_reply_state: None,
            wallpaper_monitor_menu_open: false,
            wallpaper_palette_menu_open: false,
            wallpaper_color_picker_open: false,
            wallpaper_target_monitor: "ALL".to_owned(),
            wallpaper_subdir: None,
            wallpaper_dirs: HashSet::new(),
            wallpaper_shuffle_state: WallpaperShuffleState::default(),
            switcher_grid_row: 0,
            workspace_outputs: HashMap::new(),
            launcher_context_menu_index: None,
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
        state.load_persisted_clipboard();
        state.sync_desktop_widgets_from_config();
        state.refresh_live_data();
        state
    }

    pub fn set_password_verifier(&mut self, verifier: fn(&str) -> Result<bool, String>) {
        self.password_verifier = verifier;
    }

    pub fn set_session_runner(&mut self, runner: fn(SessionAction) -> Result<(), String>) {
        self.session_runner = runner;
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
            let scroll = self.launcher.scroll_offset;
            let px_scroll = self.launcher.pixel_scroll;
            let items: Vec<LauncherResult> = self
                .desktop_entries
                .iter()
                .filter(|entry| !entry.no_display)
                .map(|entry| {
                    let id = entry.path.to_string_lossy().into_owned();
                    let icon_path = self
                        .icon_paths
                        .get(&id)
                        .map(PathBuf::from)
                        .unwrap_or_default();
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
                .collect();
            self.launcher.set_results(items);
            self.launcher.scroll_offset = scroll;
            self.launcher.pixel_scroll = px_scroll;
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
        for i in 1..=10 {
            self.mark_dirty(&format!("kaze-toast-{i}"));
        }
        for out in self.output_sizes.keys().cloned().collect::<Vec<_>>() {
            self.mark_dirty(&format!("kaze-toast:{out}"));
            for i in 1..=10 {
                self.mark_dirty(&format!("kaze-toast-{i}:{out}"));
            }
        }
    }

    fn mark_tooltip_dirty(&mut self) {
        self.mark_dirty("kaze-tooltip");
    }

    fn mark_lock_dirty(&mut self) {
        self.mark_dirty("kaze-lockscreen");
        for out in self.output_sizes.keys().cloned().collect::<Vec<_>>() {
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
        if let Some(services) = services {
            for event in events {
                match event {
                    LiveBackendEvent::NotificationAdded {
                        id,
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
                        resident: _,
                        category,
                        desktop_entry,
                        sender,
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
                        self.mark_bar_dirty();
                    }
                    LiveBackendEvent::TrayItemsChanged(items) => {
                        self.tray_items = items.iter().map(|i| i.id.clone()).collect();
                        self.tray_meta = items;
                        self.mark_bar_dirty();
                    }
                    LiveBackendEvent::TrayMenuLoaded {
                        item_id,
                        menu_path,
                        anchor_x,
                        anchor_y,
                        local_anchor_rect,
                        serial,
                        items,
                    } => {
                        if self.locked {
                            continue;
                        }
                        if self.panel_manager.active().is_some() {
                            self.close_panel_and_sync();
                        }
                        self.dock_context_menu = None;
                        self.tray_menu_hovered = None;
                        self.tray_menu_scroll = 0.0;
                        self.tray_submenu_path.clear();
                        self.tray_submenu_hovered.clear();
                        self.tray_submenu_scroll.clear();
                        let output = self
                            .tooltip_output
                            .clone()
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
                        self.mark_toast_dirty();
                        if self.panel_manager.active() == Some(&PanelId::Notifications) {
                            self.mark_panel_dirty();
                        }
                    }
                    LiveBackendEvent::NotificationClosed(id) => {
                        self.notifications.dismiss(id);
                        self.mark_toast_dirty();
                        if self.panel_manager.active() == Some(&PanelId::Notifications) {
                            self.mark_panel_dirty();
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
                        self.mark_bar_dirty();
                    }
                    LiveBackendEvent::TrayItemsChanged(items) => {
                        self.tray_items = items.iter().map(|i| i.id.clone()).collect();
                        self.tray_meta = items;
                        self.mark_bar_dirty();
                    }
                    LiveBackendEvent::TrayMenuLoaded {
                        item_id,
                        menu_path,
                        anchor_x,
                        anchor_y,
                        local_anchor_rect,
                        serial,
                        items,
                    } => {
                        if self.locked {
                            continue;
                        }
                        if self.panel_manager.active().is_some() {
                            self.close_panel_and_sync();
                        }
                        self.dock_context_menu = None;
                        self.tray_menu_hovered = None;
                        self.tray_menu_scroll = 0.0;
                        self.tray_submenu_path.clear();
                        self.tray_submenu_hovered.clear();
                        self.tray_submenu_scroll.clear();
                        let output = self
                            .tooltip_output
                            .clone()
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
                }
            }
        }
        true
    }

    fn sync_notifications_from_config(&self, services: &mut BackendServices) {
        let rules = self
            .settings
            .config
            .notification
            .filters
            .iter()
            .map(|f| kaze_notification::notification_filter::FilterRule {
                name: f.name.clone(),
                enabled: f.enabled,
                match_token: f.r#match.clone(),
                match_content: f.match_content.clone(),
                show_toast: f.show_toast,
                save_history: f.save_history,
                play_sound: f.play_sound,
                bypass_dnd: f.bypass_dnd,
                allow_permanent: f.allow_permanent,
                override_duration: f.override_duration,
                allowed_urgencies: f
                    .allowed_urgencies
                    .iter()
                    .filter_map(|u| match u.to_ascii_lowercase().as_str() {
                        "low" => Some(kaze_notification::Urgency::Low),
                        "normal" => Some(kaze_notification::Urgency::Normal),
                        "critical" => Some(kaze_notification::Urgency::Critical),
                        _ => None,
                    })
                    .collect(),
            })
            .collect();
        services.notifications.set_filters(rules);
    }

    pub fn sync_notifications_from_backend(&mut self, services: &BackendServices) {
        let items: Vec<Notification> = services.notifications.all().iter().cloned().collect();
        let now = Instant::now();
        for item in &items {
            if let Some(existing) = self
                .notification_history
                .iter_mut()
                .find(|entry| entry.id == item.id)
            {
                *existing = item.clone();
            } else {
                self.notification_history.push(item.clone());
            }
        }
        self.prune_notification_history();
        self.notifications.items = items
            .into_iter()
            .filter(|item| {
                Some(item.id) == self.hovered_toast_id
                    || self.toast_paused_remaining.contains_key(&item.id)
                    || item.expiry_time.is_none_or(|deadline| deadline > now)
            })
            .collect();
        if self.last_config_problem.is_some()
            && !self.notifications.items.iter().any(|item| item.id == 9950)
        {
            if let Some(problem_notif) = self
                .notification_history
                .iter()
                .find(|item| item.id == 9950 && item.expiry_time.is_none_or(|d| d > now))
                .cloned()
            {
                self.notifications.items.push(problem_notif);
            }
        }
        self.notifications.dnd = services.notifications.dnd();
        self.control_center.dnd = self.notifications.dnd;
        self.mark_toast_dirty();
        self.mark_bar_dirty();
        if self.panel_manager.active() == Some(&PanelId::Notifications)
            || self.panel_manager.active() == Some(&PanelId::ControlCenter)
        {
            self.mark_panel_dirty();
        }
    }

    pub fn flush_backend_services(
        &mut self,
        services: &mut BackendServices,
        dbus_to_mgr: Option<&mut HashMap<u32, u32>>,
        live_backends: Option<&LiveBackends>,
    ) {
        let wallpaper_writes = std::mem::take(&mut self.pending_wallpaper_writes);
        for (connector, wp_path) in wallpaper_writes {
            let _ = services
                .config
                .set_wallpaper_path(connector.as_deref(), &wp_path);
        }
        let patches = std::mem::take(&mut self.pending_settings_patches);
        let clears = std::mem::take(&mut self.pending_settings_clears);
        if !patches.is_empty() || !clears.is_empty() {
            let mut applied = false;
            for path in clears {
                let segments: Vec<&str> = path
                    .split('.')
                    .filter(|segment| !segment.is_empty())
                    .collect();
                if !segments.is_empty() && services.config.clear_override(&segments).is_ok() {
                    applied = true;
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
                if let Some(value) = json_to_toml(&patch.value) {
                    if services.config.set_override(&segments, value).is_ok() {
                        applied = true;
                    }
                }
            }
            self.settings_overridden_paths = services.config.overridden_paths();
            if applied {
                let wallpaper = Some(
                    services
                        .config
                        .wallpaper()
                        .default_wallpaper_path(None)
                        .to_owned(),
                )
                .filter(|path| is_solid_color_spec(path) || Path::new(path).is_file());
                self.apply_config(services.config.config().clone(), wallpaper);
            }
        }
        if self.pending_mark_setup_complete {
            self.pending_mark_setup_complete = false;
            let _ = services.config.mark_setup_wizard_completed();
            mark_setup_complete();
        }
        if self.pending_config_reload {
            self.pending_config_reload = false;
            services.reconfigure_storage_key_provider();
            let wallpaper = Some(
                services
                    .config
                    .wallpaper()
                    .default_wallpaper_path(None)
                    .to_owned(),
            )
            .filter(|path| is_solid_color_spec(path) || Path::new(path).is_file());
            self.settings_overridden_paths = services.config.overridden_paths();
            self.apply_config(services.config.config().clone(), wallpaper);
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
                self.dismiss_notification(9950);
            }
        }
        self.sync_notifications_from_config(services);
        let pending_actions = std::mem::take(&mut self.pending_notif_actions);
        if !pending_actions.is_empty() {
            if let (Some(map), Some(live)) = (dbus_to_mgr.as_deref(), live_backends) {
                for (mgr_id, action_key, reply_text, token) in pending_actions {
                    if let Some((&dbus_id, _)) = map.iter().find(|(_, &m)| m == mgr_id) {
                        live.invoke_notification_action_full(
                            dbus_id, action_key, reply_text, token,
                        );
                    }
                }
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
        if std::mem::take(&mut self.pending_save_encrypted_notifications) {
            let _ = services.save_encrypted_notification_history();
        }
    }

    fn has_pending_backend_work(&self) -> bool {
        self.pending_save_encrypted_notifications
            || !self.pending_wallpaper_writes.is_empty()
            || !self.pending_settings_patches.is_empty()
            || !self.pending_settings_clears.is_empty()
            || self.pending_mark_setup_complete
            || self.pending_config_reload
            || !self.pending_notification_ops.is_empty()
            || !self.pending_notif_actions.is_empty()
    }

    fn apply_audio_snapshot(&mut self, snap: LiveAudioSnapshot) {
        let prev_vol = self.audio_volume;
        let prev_muted = self.audio_muted;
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
        if initialized
            && (prev_vol != snap.volume || prev_muted != snap.muted)
            && self.panel_manager.active() != Some(&PanelId::ControlCenter)
        {
            self.show_osd(OsdKind::Volume, f32::from(snap.volume) / 100.0, snap.muted);
        }
        self.mark_bar_dirty();
        if self.panel_manager.active() == Some(&PanelId::ControlCenter) {
            self.mark_panel_dirty();
        }
    }

    fn apply_media_net_snapshot(&mut self, snap: LiveMediaNetSnapshot) {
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
        self.media_players = snap.media_players;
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
        self.mark_bar_dirty();
        if self.panel_manager.active() == Some(&PanelId::ControlCenter) {
            self.mark_panel_dirty();
        }
        if self.locked {
            self.mark_lock_dirty();
        }
    }

    fn load_persisted_clipboard(&mut self) {
        let Some(path) = clipboard_store_path() else {
            return;
        };
        let Ok(raw) = fs::read_to_string(path) else {
            return;
        };
        if let Ok(items) = serde_json::from_str::<Vec<PersistedClipboardItem>>(&raw) {
            let mut entries = Vec::with_capacity(items.len());
            let mut meta = Vec::with_capacity(items.len());
            for item in items {
                let image_bytes = item
                    .image_hex
                    .as_deref()
                    .and_then(hex_decode_bytes)
                    .map(Arc::<[u8]>::from);
                let metadata = if let Some(ref b) = image_bytes {
                    format!("{} bytes", b.len())
                } else {
                    format!("{} chars", item.text.len())
                };
                entries.push(ClipboardEntry {
                    text: item.text,
                    pinned: item.pinned,
                });
                meta.push(ClipboardItemMeta {
                    mime: if item.mime.is_empty() {
                        "text/plain".to_owned()
                    } else {
                        item.mime
                    },
                    metadata,
                    image_bytes,
                });
            }
            self.clipboard.entries = entries;
            self.clipboard_meta = meta;
        }
    }

    fn save_persisted_clipboard(&self) {
        if self.live_mode {
            return;
        }
        let Some(path) = clipboard_store_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let max_entries = usize::try_from(
            self.settings
                .config
                .shell
                .clipboard_history_max_entries
                .max(1),
        )
        .unwrap_or(100);
        let items: Vec<PersistedClipboardItem> = self
            .clipboard
            .entries
            .iter()
            .enumerate()
            .take(max_entries)
            .map(|(i, entry)| {
                let meta = self.clipboard_meta.get(i);
                PersistedClipboardItem {
                    text: entry.text.clone(),
                    pinned: entry.pinned,
                    mime: meta.map_or_else(|| "text/plain".to_owned(), |m| m.mime.clone()),
                    image_hex: meta
                        .and_then(|m| m.image_bytes.as_deref())
                        .filter(|b| b.len() <= 4 * 1024 * 1024)
                        .map(hex_encode_bytes),
                }
            })
            .collect();
        if let Ok(json) = serde_json::to_string(&items) {
            let _ = fs::write(path, json);
        }
    }

    fn prune_notification_history(&mut self) {
        let retention_hours = self.settings.config.notification.history_retention_hours;
        if retention_hours > 0 {
            let now_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64);
            let max_age_ms = i64::from(retention_hours).saturating_mul(3_600_000);
            self.notification_history.retain(|item| {
                item.received_wall_ms <= 0
                    || now_ms.saturating_sub(item.received_wall_ms) <= max_age_ms
            });
        }
        if self.notification_history.len() > 100 {
            let excess = self.notification_history.len() - 100;
            self.notification_history.drain(..excess);
        }
    }

    fn load_notification_snapshot(
        &mut self,
        snapshot: &kaze_notification::notification_history_store::HistorySnapshot,
    ) {
        self.notification_history = snapshot
            .entries
            .iter()
            .map(|entry| entry.notification.clone())
            .collect();
        self.prune_notification_history();
    }

    fn save_persisted_notifications(&mut self) {
        if self.live_mode {
            self.pending_save_encrypted_notifications = true;
            return;
        }
        let Some(path) = notification_history_store_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let items: Vec<PersistedNotificationItem> = self
            .notification_history
            .iter()
            .map(|item| {
                let urgency = match item.data.urgency {
                    kaze_notification::Urgency::Low => 0,
                    kaze_notification::Urgency::Critical => 2,
                    kaze_notification::Urgency::Normal => 1,
                };
                PersistedNotificationItem {
                    id: item.id,
                    app_name: item.data.app_name.clone(),
                    summary: item.data.summary.clone(),
                    body: item.data.body.clone(),
                    urgency,
                    received_wall_ms: item.received_wall_ms,
                }
            })
            .collect();
        if let Ok(json) = serde_json::to_string(&items) {
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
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
                self.sample_top_processes();
            }
            ControlCenterTab::Capture => {
                self.refresh_capture_status();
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
        let total_ticks = read_proc_total_cpu_ticks();
        let delta_total = if self.proc_prev_total_ticks > 0 {
            total_ticks.saturating_sub(self.proc_prev_total_ticks)
        } else {
            0
        };
        let page_kb = (unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64) / 1024;
        let mut next_ticks = HashMap::new();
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
        self.sort_top_processes(&mut rows);
        rows.truncate(5);
        self.top_processes = rows;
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

    fn populate_theme_hub(&mut self) {
        let cfg_home = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
        if let Some(ref cfg) = cfg_home {
            if let Ok(raw) = fs::read_to_string(cfg.join("kaze").join("style")) {
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    self.theme_hub_active_style = trimmed.to_owned();
                }
            }
        }
        let dark = self.settings.config.theme.mode != kaze_config::config_types::ThemeMode::Light;
        let to_rgb = |c: kaze_theme::color::RgbaColor| [c.r, c.g, c.b];
        let mut palettes: Vec<(String, String, String, [[f32; 3]; 6])> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for builtin in kaze_theme::builtin_palettes::builtin_palettes() {
            let fixed = if dark {
                &builtin.dark.palette
            } else {
                &builtin.light.palette
            };
            let swatches = [
                to_rgb(fixed.surface),
                to_rgb(fixed.surface_container),
                to_rgb(fixed.primary),
                to_rgb(fixed.secondary),
                to_rgb(fixed.tertiary),
                to_rgb(fixed.error),
            ];
            seen.insert(builtin.name.to_ascii_lowercase());
            palettes.push((
                builtin.name.to_owned(),
                builtin.name.to_owned(),
                "Built-in".to_owned(),
                swatches,
            ));
        }
        if let Some(ref cfg) = cfg_home {
            let dir = cfg.join("kaze-shell").join("palettes");
            if let Ok(entries) = fs::read_dir(dir) {
                let mut files: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
                    .collect();
                files.sort();
                for path in files {
                    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if seen.contains(&stem.to_ascii_lowercase()) {
                        continue;
                    }
                    let Ok(raw) = fs::read_to_string(&path) else {
                        continue;
                    };
                    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
                        continue;
                    };
                    let mode_obj = val
                        .get(if dark { "dark" } else { "light" })
                        .or_else(|| val.get("dark"))
                        .unwrap_or(&val);
                    let swatches = [
                        json_hex_rgb(mode_obj, &["surface", "mSurface"], [0.12, 0.12, 0.16]),
                        json_hex_rgb(
                            mode_obj,
                            &["surface_container", "mSurfaceVariant"],
                            [0.18, 0.18, 0.24],
                        ),
                        json_hex_rgb(mode_obj, &["primary", "mPrimary"], [0.5, 0.62, 0.85]),
                        json_hex_rgb(mode_obj, &["secondary", "mSecondary"], [0.58, 0.5, 0.72]),
                        json_hex_rgb(mode_obj, &["tertiary", "mTertiary"], [0.46, 0.58, 0.42]),
                        json_hex_rgb(mode_obj, &["error", "mError"], [0.85, 0.35, 0.38]),
                    ];
                    seen.insert(stem.to_ascii_lowercase());
                    palettes.push((
                        stem.to_owned(),
                        stem.to_owned(),
                        "Custom".to_owned(),
                        swatches,
                    ));
                }
            }
        }
        let live_pal = kaze_ui::Palette::from_theme_style(&self.style);
        let role_rgb = |role: kaze_ui::ColorRole| {
            let c = kaze_ui::kit_controls::ControlPalette(&live_pal).color(role);
            [c.r, c.g, c.b]
        };
        let active_swatches = [
            role_rgb(kaze_ui::ColorRole::Surface),
            role_rgb(kaze_ui::ColorRole::SurfaceContainer),
            role_rgb(kaze_ui::ColorRole::Primary),
            role_rgb(kaze_ui::ColorRole::Secondary),
            role_rgb(kaze_ui::ColorRole::Tertiary),
            role_rgb(kaze_ui::ColorRole::Error),
        ];
        palettes.push((
            "wallpaper".to_owned(),
            "Wallpaper M3".to_owned(),
            "Material 3".to_owned(),
            active_swatches,
        ));
        self.theme_hub_palettes = palettes;
    }

    fn enqueue_copy_text(&mut self, text: String) {
        if self.live_mode {
            spawn_detached_wl_copy_text(text.clone());
        }
        self.pending_clipboard_ops
            .push(PendingClipboardOp::CopyText(text));
    }

    fn apply_vm_hub_snapshot(
        &mut self,
        cli_ok: bool,
        kvm_ready: bool,
        items: Vec<crate::live_features::VmLauncherEntry>,
    ) {
        self.vm_hub_kvm_ready = kvm_ready;
        self.vm_hub_cli_available = cli_ok;
        let mut running_names: Vec<String> = items
            .iter()
            .filter(|v| v.state == "running")
            .map(|v| v.name.clone())
            .collect();
        running_names.sort();
        self.vm_running_count = running_names.len() as u32;
        self.vm_status_detail = running_names.join(",");
        self.vm_hub_items = items;
        if self.vm_hub_snaps_vm.as_deref().is_some_and(|name| {
            !self
                .vm_hub_items
                .iter()
                .any(|v| v.name == name && v.state != "running")
        }) {
            self.reset_vm_hub_snapshots();
        }
        let max = self.vm_hub_max_scroll();
        self.vm_hub_scroll = self.vm_hub_scroll.clamp(0.0, max);
        if self.vm_hub_status == "Refreshing..." {
            self.vm_hub_status.clear();
        }
        self.mark_bar_dirty();
        if matches!(self.panel_manager.active(), Some(PanelId::Custom(name)) if name == "vm") {
            self.mark_panel_dirty();
        }
    }

    fn apply_background_job(&mut self, job: CaptureJobResult) {
        match job {
            CaptureJobResult::OcrDone(Ok(text)) => {
                let preview = sanitize_short_text(&text, 120);
                self.enqueue_copy_text(text.clone());
                if !self.clipboard_paused {
                    self.clipboard.entries.insert(
                        0,
                        ClipboardEntry {
                            text,
                            pinned: false,
                        },
                    );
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
                    self.clipboard.entries.insert(
                        0,
                        ClipboardEntry {
                            text,
                            pinned: false,
                        },
                    );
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
            CaptureJobResult::KeybindsLoaded { generation, items } => {
                if generation != self.keybinds_load_gen {
                    return;
                }
                if !matches!(self.panel_manager.active(), Some(PanelId::Custom(name)) if name == "keybinds")
                {
                    return;
                }
                self.keybinds_items = items;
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
        }
    }

    fn populate_keybinds(&mut self) {
        self.keybinds_load_gen = self.keybinds_load_gen.wrapping_add(1);
        let generation = self.keybinds_load_gen;
        if !self.live_mode {
            let items = load_keybinds_items();
            if !items.is_empty() {
                self.keybinds_items = items;
            }
            return;
        }
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-keybinds-load".to_owned())
            .spawn(move || {
                let items = load_keybinds_items();
                let _ = tx.send(CaptureJobResult::KeybindsLoaded { generation, items });
                if let Some(cb) = wakeup {
                    cb();
                }
            });
    }

    fn populate_vm_hub(&mut self) {
        self.vm_hub_load_gen = self.vm_hub_load_gen.wrapping_add(1);
        let generation = self.vm_hub_load_gen;
        if !self.live_mode {
            let kvm_ready = Path::new("/dev/kvm").exists();
            let (cli_ok, items) = crate::live_features::query_kaze_vm_list();
            self.apply_vm_hub_snapshot(cli_ok, kvm_ready, items);
            return;
        }
        if self.vm_hub_status.is_empty() {
            self.vm_hub_status = "Refreshing...".to_owned();
        }
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-vm-list".to_owned())
            .spawn(move || {
                let kvm_ready = Path::new("/dev/kvm").exists();
                let (cli_available, items) = crate::live_features::query_kaze_vm_list();
                let _ = tx.send(CaptureJobResult::VmHubLoaded {
                    generation,
                    cli_available,
                    kvm_ready,
                    items,
                });
                if let Some(cb) = wakeup {
                    cb();
                }
            });
    }

    fn reset_vm_hub_snapshots(&mut self) {
        self.vm_hub_snaps_gen = self.vm_hub_snaps_gen.wrapping_add(1);
        self.vm_hub_snaps_vm = None;
        self.vm_hub_snaps_loading = false;
        self.vm_hub_snaps.clear();
        self.vm_hub_armed_snap_delete = None;
    }

    fn spawn_vm_snapshots_load(&mut self, vm_name: String) {
        self.vm_hub_snaps_gen = self.vm_hub_snaps_gen.wrapping_add(1);
        let generation = self.vm_hub_snaps_gen;
        self.vm_hub_snaps_vm = Some(vm_name.clone());
        self.vm_hub_snaps_loading = true;
        self.vm_hub_snaps.clear();
        self.vm_hub_armed_snap_delete = None;
        self.vm_hub_status = format!("Loading snapshots for {vm_name}...");
        if cfg!(test) {
            return;
        }
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-vm-snaps".to_owned())
            .spawn(move || {
                let result = crate::live_features::query_kaze_vm_snapshots(&vm_name);
                let _ = tx.send(CaptureJobResult::VmSnapshotsLoaded {
                    generation,
                    vm_name,
                    result,
                });
                if let Some(cb) = wakeup {
                    cb();
                }
            });
    }

    fn spawn_vm_snapshot_op(&mut self, action: &'static str, vm_name: String, tag: String) {
        self.vm_hub_snaps_gen = self.vm_hub_snaps_gen.wrapping_add(1);
        let generation = self.vm_hub_snaps_gen;
        self.vm_hub_snaps_vm = Some(vm_name.clone());
        self.vm_hub_snaps_loading = true;
        self.vm_hub_armed_snap_delete = None;
        self.vm_hub_status = match action {
            "save" => format!("Saving snapshot {tag}..."),
            "restore" => format!("Restoring snapshot {tag}..."),
            "rm" => format!("Deleting snapshot {tag}..."),
            _ => format!("Updating snapshot {tag}..."),
        };
        if cfg!(test) {
            return;
        }
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-vm-snap-op".to_owned())
            .spawn(move || {
                let result = crate::live_features::run_kaze_vm_snapshot_op(action, &vm_name, &tag)
                    .and_then(|()| crate::live_features::query_kaze_vm_snapshots(&vm_name));
                let _ = tx.send(CaptureJobResult::VmSnapshotOpDone {
                    generation,
                    vm_name,
                    action: action.to_owned(),
                    tag,
                    result,
                });
                if let Some(cb) = wakeup {
                    cb();
                }
            });
    }

    fn vm_hub_max_scroll(&self) -> f32 {
        let scale = self.settings.config.accessibility.ui_scale.max(1.0);
        let px = |n: f32| n * scale;
        let panel_h = px(580.0).min(640.0);
        let pad = px(14.0);
        let gap = px(8.0);
        let toolbar = px(32.0);
        let sub_h = px(20.0);
        let footer_h = px(20.0);
        let body_top = pad + toolbar + px(4.0) + sub_h + gap;
        let body_bottom = panel_h - pad - footer_h - px(6.0);
        match self.vm_hub_tab {
            extras::VmHubTab::Instances => {
                let body_h = (body_bottom - body_top).max(1.0);
                let expanded = self.vm_hub_snaps_vm.as_deref().and_then(|vm_name| {
                    self.vm_hub_items
                        .iter()
                        .any(|item| item.state != "running" && item.name == vm_name)
                        .then_some((self.vm_hub_snaps_loading, self.vm_hub_snaps.len()))
                });
                let extent =
                    extras::vm_hub_instances_extent(self.vm_hub_items.len(), expanded, scale);
                (extent - body_h).max(0.0)
            }
            extras::VmHubTab::Create => {
                let search_h = px(38.0);
                let preset_h = px(32.0);
                let grid_y = body_top + search_h + gap + preset_h + gap;
                let body_h = (body_bottom - grid_y).max(1.0);
                let card_h = px(124.0);
                let col_gap = px(12.0);
                let rows = extras::DEFAULT_VM_DISTROS.len().div_ceil(2);
                let extent = rows as f32 * card_h + rows.saturating_sub(1) as f32 * col_gap;
                (extent - body_h).max(0.0)
            }
        }
    }

    fn theme_hub_max_scroll(&self) -> f32 {
        let scale = self.settings.config.accessibility.ui_scale.max(1.0);
        let px = |n: f32| n * scale;
        let panel_h = px(600.0).min(640.0);
        let pad = px(14.0);
        let gap = px(8.0);
        let toolbar = px(32.0);
        let sub_h = px(20.0);
        let footer_h = px(20.0);
        let body_h =
            (panel_h - 2.0 * pad - toolbar - px(4.0) - sub_h - gap - footer_h - px(6.0)).max(1.0);
        let extent = match self.theme_hub_tab {
            extras::ThemeHubTab::Styles => {
                let rows = 11usize.div_ceil(2);
                let card_h = px(152.0);
                let col_gap = px(12.0);
                rows as f32 * card_h + rows.saturating_sub(1) as f32 * col_gap
            }
            extras::ThemeHubTab::Palettes => {
                let rows = self.theme_hub_palettes.len().div_ceil(2);
                let card_h = px(82.0);
                let row_gap = px(10.0);
                rows as f32 * card_h + rows.saturating_sub(1) as f32 * row_gap
            }
        };
        (extent - body_h).max(0.0)
    }

    fn keybinds_max_scroll(&self) -> f32 {
        let scale = self.settings.config.accessibility.ui_scale.max(1.0);
        let px = |n: f32| n * scale;
        let panel_h = px(620.0).min(640.0);
        let pad = px(14.0);
        let gap = px(8.0);
        let toolbar = px(32.0);
        let search_h = px(38.0);
        let footer_h = px(20.0);
        let body_h =
            (panel_h - 2.0 * pad - toolbar - gap - search_h - gap - footer_h - px(6.0)).max(1.0);
        let needle = self.keybinds_input.value().trim().to_ascii_lowercase();
        let mut groups: Vec<(&str, usize)> = Vec::new();
        for (group, chord, desc) in &self.keybinds_items {
            if !needle.is_empty()
                && !group.to_ascii_lowercase().contains(&needle)
                && !chord.to_ascii_lowercase().contains(&needle)
                && !desc.to_ascii_lowercase().contains(&needle)
            {
                continue;
            }
            if let Some((_, count)) = groups.iter_mut().find(|(g, _)| *g == group.as_str()) {
                *count += 1;
            } else {
                groups.push((group.as_str(), 1));
            }
        }
        if groups.is_empty() {
            return 0.0;
        }
        let col_gap = px(12.0);
        let card_pad = px(10.0);
        let head_h = px(22.0);
        let row_h = px(26.0);
        let row_gap = px(4.0);
        let mut col_heights = [0.0_f32; 2];
        for (_, count) in groups {
            let h = 2.0 * card_pad
                + head_h
                + px(6.0)
                + count as f32 * row_h
                + count.saturating_sub(1) as f32 * row_gap;
            let col = usize::from(col_heights[1] < col_heights[0]);
            col_heights[col] += h + col_gap;
        }
        let extent = (col_heights[0].max(col_heights[1]) - col_gap).max(0.0);
        (extent - body_h).max(0.0)
    }

    fn sync_clipboard_from_wayland(
        &mut self,
        service: &kaze_wayland::shell_wl::clipboard_service::ClipboardService,
    ) {
        let history = service.history();
        if history.is_empty() && !self.clipboard.entries.is_empty() {
            return;
        }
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
                mime: entry.mime_type.clone(),
                metadata: if is_image {
                    format!("{} bytes", entry.data.len())
                } else {
                    format!("{} chars", entry.data.len())
                },
                image_bytes: is_image.then(|| Arc::clone(&entry.data)),
            });
        }
        self.clipboard.entries = entries;
        self.clipboard_meta = meta;
        self.clipboard.selected = self
            .clipboard
            .selected
            .min(self.clipboard.entries.len().saturating_sub(1));
        self.clipboard_tex_cache.clear();
        self.clipboard_tex_order.clear();
        self.save_persisted_clipboard();
        if self.panel_manager.active() == Some(&PanelId::Clipboard) {
            self.mark_panel_dirty();
        } else {
            self.dirty = true;
        }
    }

    fn rebuild_switcher_windows(&mut self) {
        if self.running_windows.is_empty() {
            return;
        }
        let sw_cfg = &self.settings.config.shell.window_switcher;
        let active_ws_id = self.active_workspace;
        let active_ws_name = self
            .workspaces
            .iter()
            .find(|w| w.active)
            .map(|w| w.name.clone())
            .unwrap_or_else(|| active_ws_id.to_string());
        let active_ws_id_str = active_ws_id.to_string();
        let focused_out = self.focused_output.clone();
        let ws_output_for = |win: &LiveWindow| -> Option<&str> {
            self.workspaces
                .iter()
                .find(|w| w.name == win.workspace || w.id.to_string() == win.workspace)
                .and_then(|w| self.workspace_outputs.get(&w.id))
                .map(String::as_str)
        };
        let mut filtered: Vec<&LiveWindow> = self
            .running_windows
            .iter()
            .filter(|w| match self.switcher_scope.as_str() {
                "workspace" | "current" => {
                    w.workspace == active_ws_name || w.workspace == active_ws_id_str
                }
                "output" => focused_out
                    .as_deref()
                    .is_none_or(|fo| ws_output_for(w).is_none_or(|wo| wo == fo)),
                _ => {
                    let ws_ok = !sw_cfg.current_workspace_only
                        || w.workspace == active_ws_name
                        || w.workspace == active_ws_id_str;
                    let out_ok = sw_cfg.show_all_outputs
                        || focused_out
                            .as_deref()
                            .is_none_or(|fo| ws_output_for(w).is_none_or(|wo| wo == fo));
                    ws_ok && out_ok
                }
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
        let prev_selected = self.switcher.selected;
        let ordered: Vec<(String, String)> = filtered
            .into_iter()
            .map(|w| (w.id.clone(), w.title.clone()))
            .collect();
        let len = ordered.len();
        self.switcher.set_windows(ordered);
        self.switcher.selected = prev_selected.min(len.saturating_sub(1));
        self.switcher_grid_row = 0;
    }

    pub fn sync_from_compositor(&mut self, compositor: &LiveCompositor) {
        self.compositor_detected = compositor.detected_name().to_owned();
        self.compositor_socket_connected = compositor.is_socket_connected();
        let workspaces = compositor.workspaces().to_vec();
        self.workspace_outputs = compositor.workspace_outputs().clone();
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
            if self.keyboard_layout != layout {
                self.keyboard_layout = layout.to_owned();
                self.mark_bar_dirty();
                if self.locked {
                    self.mark_lock_dirty();
                }
            }
        }
        if workspaces != self.workspaces
            || title != self.active_window_title
            || windows != self.running_windows
            || alerts != self.workspace_alerts
        {
            self.workspace_alerts = alerts;
            if let Some(ws) = workspaces.iter().find(|w| w.active) {
                let ws_changed = ws.id != self.active_workspace;
                self.active_workspace = ws.id;
                self.motion.notify_workspace(ws.id);
                if ws_changed {
                    self.trigger_bar_workspace_peek();
                }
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
            self.workspaces = workspaces;
            self.active_window_title = title;
            self.running_windows = windows;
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
        if let Some(window_id) = self.pending_minimize_window.take() {
            let _ = compositor.minimize_window(&window_id);
            compositor.refresh();
            self.sync_from_compositor(compositor);
        }
        if let Some(window_id) = self.pending_close_window.take() {
            let _ = compositor.close_window(&window_id);
            compositor.refresh();
            self.sync_from_compositor(compositor);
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
        for dbus_id in std::mem::take(&mut self.pending_dbus_notif_closes) {
            backends.close_notification(dbus_id);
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
        if let Some((provider_id, item_id)) = self.pending_dmenu_activate.take() {
            let _ = features.activate_dmenu_result(&provider_id, &item_id);
        }
        if let Some((provider, id)) = self.pending_usage_record.take() {
            let _ = self.launcher_usage.record(&provider, &id);
            features.record_usage(&provider, &id);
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
                    let mut combined = backends.search_launcher_extras(&query);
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
                    combined.extend(features.search_providers(
                        &query,
                        &win_pairs,
                        &wallpapers,
                        &clip_entries,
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
        for cmd in std::mem::take(&mut self.pending_bar_exec_commands) {
            let _ = crate::live_features::spawn_detached_shell_command(&cmd);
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
        let want_spectrum = (self.panel_manager.active() == Some(&PanelId::ControlCenter)
            && self.control_center.active_tab == ControlCenterTab::Media
            && self.media_playing
            && self
                .settings
                .config
                .control_center
                .media_tab
                .show_visualizer)
            || self.settings.config.bars.iter().any(|b| {
                b.enabled
                    && b.start_widgets
                        .iter()
                        .chain(b.center_widgets.iter())
                        .chain(b.end_widgets.iter())
                        .any(|w| matches!(w.as_str(), "audio-visualizer" | "audio_visualizer"))
            });
        if want_spectrum && !self.spectrum_listening {
            backends.set_spectrum_listening(true);
            self.spectrum_listening = true;
        } else if !want_spectrum && self.spectrum_listening {
            backends.set_spectrum_listening(false);
            self.spectrum_listening = false;
            self.media_spectrum.clear();
        }
        if self.cc_weather_refresh_requested {
            self.cc_weather_refresh_requested = false;
            features.reload_weather(&self.settings.config, true);
            features.request_weather_refresh();
        }
        if self.cc_screen_time_synced_app != self.cc_last_focused_app {
            self.cc_screen_time_synced_app = self.cc_last_focused_app.clone();
            features.ensure_screen_time_loaded(self.desktop_entries.clone());
            let app_id = self.cc_last_focused_app.as_ref().map(|(a, _)| a.as_str());
            let title = self.cc_last_focused_app.as_ref().map(|(_, t)| t.as_str());
            features
                .screen_time
                .on_focus_change(app_id, title, Instant::now(), SystemTime::now());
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
        self.resolve_needed_icons(backends);
        if let Some(mode) = self.pending_screenshot.take() {
            let cfg_snap = self.settings.config.clone();
            std::thread::spawn(move || {
                let _ = LiveFeatures::take_screenshot_with_config(&cfg_snap, &mode);
            });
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
        let wallpaper = self.wallpaper_path.as_deref().and_then(|path| {
            if self.live_mode {
                kaze_render::load_scaled_image_texture(path, monitor_w, monitor_h)
            } else {
                kaze_render::load_scaled_image_texture_sync(path, monitor_w, monitor_h)
            }
        });
        let avatar = if self.live_mode {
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
        };
        let mut state = self.lock_parity_state(monitor_w, monitor_h);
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
            ..LockscreenParity::default()
        }
    }

    fn begin_lock(&mut self, from_suspend: bool) -> bool {
        if !self.settings.config.lockscreen.enabled {
            return false;
        }
        self.locked = true;
        self.lockscreen.reset_for_lock();
        self.lock_started_boottime_secs = Some(live_session::clock_boottime_secs());
        self.lock_grace_revoked = from_suspend;
        self.lock_last_pointer_pos = None;
        self.pending_lock_password = None;
        self.close_panel_and_sync();
        if self.active_tray_menu.is_some() {
            self.close_tray_menu();
        }
        self.cancel_polkit_if_inactive();
        self.dirty = true;
        true
    }

    fn run_session_action(&mut self, sa: SessionAction) -> Result<(), String> {
        let hook = match sa {
            SessionAction::Logout => Some(kaze_hooks::HookKind::LoggingOut),
            SessionAction::Reboot => Some(kaze_hooks::HookKind::Rebooting),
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
        (self.session_runner)(sa)
    }

    fn execute_session_entry(&mut self, action: &str, command: Option<&str>) {
        self.session_countdown = None;
        self.session_pending_entry = None;
        self.session_menu.cancel_confirmation();
        match action {
            "lock" => {
                self.begin_lock(false);
            }
            "lock_and_suspend" => {
                if self.live_mode {
                    if self.begin_lock(true) {
                        self.pending_suspend_after_lock = true;
                    } else {
                        self.close_panel_and_sync();
                        let _ = self.run_session_action(SessionAction::Suspend);
                    }
                } else {
                    self.close_panel_and_sync();
                    let _ = self.run_session_action(SessionAction::Suspend);
                }
            }
            "reboot_uefi" => {
                self.close_panel_and_sync();
                let _ = live_session::run_reboot_uefi();
            }
            "command" => {
                self.close_panel_and_sync();
                if let Some(cmd) = command.filter(|c| !c.trim().is_empty()) {
                    let _ = crate::live_features::spawn_detached_shell_command(cmd);
                }
            }
            other => {
                if let Some(sa) = session_action(other) {
                    self.close_panel_and_sync();
                    let _ = self.run_session_action(sa);
                }
            }
        }
        self.dirty = true;
    }

    fn tick_session_countdown(&mut self, now: Instant) -> bool {
        let Some((idx, deadline, _)) = self.session_countdown else {
            return false;
        };
        if now >= deadline {
            let session = SessionParity::from_config(&self.settings.config);
            self.session_countdown = None;
            self.session_pending_entry = None;
            self.session_menu.cancel_confirmation();
            if let Some(entry) = session.entries.get(idx) {
                let action = entry.action.clone();
                let cmd = entry.command.clone();
                self.execute_session_entry(&action, cmd.as_deref());
            }
            return true;
        }
        self.dirty = true;
        true
    }

    fn push_transient_notification(
        &mut self,
        id: u32,
        app_name: String,
        summary: String,
        body: String,
        ttl: Duration,
    ) {
        self.notifications.items.retain(|item| item.id != id);
        let now = Instant::now();
        let item = Notification {
            id,
            data: NotificationRequest {
                app_name,
                summary,
                body,
                ..NotificationRequest::default()
            },
            expiry_time: Some(now + ttl),
            ..Notification::default()
        };
        self.notifications.push(item);
        if let Some(pushed) = self.notifications.items.last().cloned() {
            self.notification_history.retain(|entry| entry.id != id);
            self.notification_history.push(pushed);
            self.prune_notification_history();
            self.save_persisted_notifications();
        }
        self.mark_toast_dirty();
    }

    fn push_notification(&mut self, id: u32, app_name: String, summary: String, body: String) {
        self.notifications.items.retain(|item| item.id != id);
        let item = Notification {
            id,
            data: NotificationRequest {
                app_name,
                summary,
                body,
                ..NotificationRequest::default()
            },
            ..Notification::default()
        };
        self.notifications.push(item);
        if let Some(pushed) = self.notifications.items.last().cloned() {
            self.notification_history.retain(|entry| entry.id != id);
            self.notification_history.push(pushed);
            self.prune_notification_history();
            self.save_persisted_notifications();
        }
    }

    fn expire_notifications(&mut self, now: Instant) -> Vec<u32> {
        let hovered = self.hovered_toast_id;
        let mut expired = Vec::new();
        self.notifications.items.retain(|item| {
            if Some(item.id) == hovered || self.toast_paused_remaining.contains_key(&item.id) {
                return true;
            }
            let keep = item.expiry_time.is_none_or(|deadline| deadline > now);
            if !keep {
                expired.push(item.id);
            }
            keep
        });
        let active_ids: HashSet<u32> = self.notifications.items.iter().map(|i| i.id).collect();
        self.toast_paused_remaining
            .retain(|id, _| active_ids.contains(id));
        if !expired.is_empty() {
            self.mark_toast_dirty();
        }
        expired
    }

    fn clear_tooltip(&mut self) {
        self.tooltip_candidate = None;
        self.tooltip_hide_deadline = None;
        if self.tooltip_shown.take().is_some() {
            self.mark_tooltip_dirty();
        }
    }

    fn update_tooltip_candidate(&mut self, target: Option<(String, Rect)>, from_dock: bool) {
        match target {
            Some((text, rect)) if !text.is_empty() => {
                self.tooltip_from_dock = from_dock;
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
                        Some((text, rect, Instant::now() + Duration::from_millis(180)));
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

    fn sync_launcher_from_config(&mut self) {
        let lcfg = &self.settings.config.shell.launcher;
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
        if curr.is_some() && self.active_tray_menu.is_some() {
            self.close_tray_menu();
        }
        self.clear_tooltip();
        self.panel_slider = None;
        self.active_scrollbar = None;
        self.panel_keyboard_relaxed = false;
        if prev.is_some() && curr.is_some() {
            self.focus_grab_transition_grace_until =
                Some(Instant::now() + Duration::from_millis(250));
        }
        self.panel_keyboard_relax_at = match curr.as_ref() {
            Some(id)
                if self.use_focus_grab
                    && panel_keyboard_mode(id) == KeyboardMode::OnDemand
                    && !matches!(id, PanelId::Custom(name) if name == "settings") =>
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
            self.launcher_context_menu_index = None;
            self.launcher_drag_source = None;
            self.launcher_reorder_target = None;
            self.pending_launcher_query = None;
            self.pending_launcher_cache_clear = true;
        }
        if prev == Some(&PanelId::Clipboard) && curr != Some(PanelId::Clipboard) {
            self.clipboard_query.clear();
            self.clipboard_preedit.clear();
            self.clipboard_editor.reset();
            self.clipboard_scroll = 0.0;
            self.clipboard_preview_scroll = 0.0;
            self.clipboard_cursor = 0;
            self.clipboard.selected = 0;
            self.clipboard_confirm_delete = None;
            self.clipboard_confirm_clear = false;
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
            self.cc_audio_menu = None;
            self.cc_network_prompt = None;
            self.cc_bluetooth_pairing = None;
            self.cc_reply_state = None;
            self.proc_prev_ticks.clear();
            self.proc_prev_total_ticks = 0;
        }
        if prev == Some(&PanelId::Switcher) && curr != Some(PanelId::Switcher) {
            self.switcher_shortcut.reset();
            self.switcher_scope = "all".to_owned();
            self.switcher_thumbnails.clear();
            self.pending_switcher_capture = false;
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "theme-hub")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "theme-hub")
        {
            self.theme_hub_scroll = 0.0;
            self.theme_hub_palettes.clear();
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "keybinds")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "keybinds")
        {
            self.keybinds_load_gen = self.keybinds_load_gen.wrapping_add(1);
            self.keybinds_scroll = 0.0;
            self.keybinds_input.set_value("");
            self.keybinds_input.set_preedit("");
            self.keybinds_items.clear();
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "vm")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "vm")
        {
            self.vm_hub_load_gen = self.vm_hub_load_gen.wrapping_add(1);
            self.reset_vm_hub_snapshots();
            self.vm_hub_scroll = 0.0;
            self.vm_hub_status.clear();
            self.vm_hub_armed_delete = None;
            self.vm_hub_name_input.set_value("");
            self.vm_hub_name_input.set_preedit("");
            self.vm_hub_items.clear();
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "annotate")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "annotate")
        {
            self.annotation_overlay = None;
            self.annotation_preview = None;
            self.annotation_preview_dirty = false;
        }
        if matches!(prev, Some(PanelId::Custom(name)) if name == "setup-wizard")
            && !matches!(curr, Some(PanelId::Custom(ref name)) if name == "setup-wizard")
        {
            self.setup_file_dialog_open = false;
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
            self.session_countdown = None;
            self.session_pending_entry = None;
            self.session_menu.cancel_confirmation();
            self.session_keyboard_selected = false;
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
            self.launcher_context_menu_index = None;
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
                let out_key = id.strip_prefix("kaze-bar:").unwrap_or("__primary__");
                let hover_pos = self.bar_hover_by_output.get(out_key).copied();
                if let Some(pos) = hover_pos {
                    let is_hit = self.tooltip_candidate.is_some()
                        || self
                            .bar_caches
                            .get(out_key)
                            .or_else(|| self.bar_caches.get("__primary__"))
                            .is_some_and(|entry| {
                                entry.hits.iter().any(|hit| {
                                    pos.x >= hit.rect.x
                                        && pos.x <= hit.rect.x + hit.rect.width
                                        && pos.y >= hit.rect.y
                                        && pos.y <= hit.rect.y + hit.rect.height
                                })
                            });
                    if is_hit {
                        CursorShape::Pointer
                    } else {
                        CursorShape::Default
                    }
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
            Some("kaze-panel") => match self.panel_hover.as_deref() {
                Some("header-drag") => CursorShape::Grab,
                Some("canvas") => CursorShape::Crosshair,
                Some(id)
                    if matches!(id, "search" | "input" | "filter" | "password" | "hex")
                        || id.starts_with("text:") =>
                {
                    CursorShape::Text
                }
                Some(_) => CursorShape::Pointer,
                None => CursorShape::Default,
            },
            _ => CursorShape::Default,
        }
    }

    fn apply_config(
        &mut self,
        config: kaze_config::config_types::Config,
        wallpaper_path: Option<String>,
    ) {
        let bar_cfg = config.bars.first();
        if wallpaper_path.is_some() {
            self.wallpaper_path = wallpaper_path;
        }
        let prev_dark = self.dark_mode;
        let (next_style, resolved_dark) =
            theme_style_with_wallpaper(&config, self.wallpaper_path.as_deref());
        self.style = next_style;
        self.dark_mode = resolved_dark;
        let was_theme_initialized = self.theme_initialized;
        self.theme_initialized = true;
        if self.live_mode && was_theme_initialized && resolved_dark != prev_dark {
            LiveFeatures::sync_color_scheme_async(&config, resolved_dark);
            self.pending_hooks.push((
                kaze_hooks::HookKind::ThemeModeChanged,
                vec![(
                    "KAZE_SHELL_THEME_MODE".to_owned(),
                    if resolved_dark { "dark" } else { "light" }.to_owned(),
                )],
            ));
        }
        if was_theme_initialized {
            self.pending_hooks
                .push((kaze_hooks::HookKind::ColorsChanged, Vec::new()));
        }
        self.nightlight_active = config.nightlight.enabled;
        self.nightlight_forced = config.nightlight.force;
        self.control_center.night_light = self.nightlight_active || self.nightlight_forced;
        self.pending_gamma_sync = true;
        self.wallpaper_next_slide_at = if config.wallpaper.automation.enabled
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
        self.motion
            .set_wallpaper_transition_duration_ms(wallpaper_transition_duration_ms(
                &config.wallpaper,
                config.shell.animation.speed,
            ));
        self.motion.invalidate_panel_cache();
        self.bar_caches.clear();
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
        self.settings.config = config;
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
                .filter(|path| is_solid_color_spec(path) || Path::new(path).is_file());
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
        if self.locked || !self.bar_visible || self.fullscreen_active {
            return false;
        }
        if output_name.is_some_and(|n| self.hidden_bar_outputs.contains(n)) {
            return false;
        }
        let Some(bar_cfg) = self.settings.config.bars.first() else {
            return false;
        };
        if !bar_cfg.enabled {
            return false;
        }
        let auto_hide = bar_cfg.auto_hide || bar_cfg.smart_auto_hide;
        if auto_hide {
            let out_key = output_name
                .filter(|n| !n.is_empty())
                .unwrap_or("__primary__");
            let smart_keep =
                bar_cfg.smart_auto_hide && self.output_smart_auto_hide_keep(output_name);
            let panel_open = self.panel_manager.active().is_some()
                || self.active_tray_menu.is_some()
                || self.bar_peek_forced;
            let now_ms = self.motion_elapsed_ms();
            let visible = self
                .bar_auto_hide_by_output
                .get(out_key)
                .map_or(smart_keep || panel_open, |c| {
                    c.is_visible_at(now_ms, true, smart_keep, panel_open)
                });
            if !visible {
                return false;
            }
        }
        true
    }

    fn should_absorb_osd(&self, output_name: Option<&str>) -> bool {
        self.settings.config.island.effective_absorb_osd()
            && Self::osd_kind_absorbable(self.osd.kind)
            && self.bar_visible_for_osd(output_name)
    }

    fn absorbed_osd_snapshot(&self) -> Option<kaze_shell_bar::widget::AbsorbedOsdSnapshot> {
        if !self.osd_absorbed_active
            || !self.osd.is_active_at(Instant::now())
            || !self.should_absorb_osd(self.focused_output.as_deref())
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

    fn set_dnd_state(&mut self, enabled: bool, sync_backend: bool) {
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
        self.hidden_bar_outputs.clear();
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
            self.bar_height = bar.thickness.clamp(28, 72) as u32;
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

    fn sync_timer_island_activity(&mut self, now: Instant) {
        match &self.focus_timer {
            FocusTimerState::Idle => {
                self.island_activities.remove("timer");
            }
            FocusTimerState::Running {
                deadline,
                total_secs,
                label,
                ..
            } => {
                let rem = deadline
                    .saturating_duration_since(now)
                    .as_millis()
                    .div_ceil(1000) as u64;
                let payload = serde_json::json!({
                    "state": "running",
                    "remaining": rem,
                    "total": total_secs,
                    "label": label,
                });
                self.island_activities
                    .insert("timer".to_owned(), payload.to_string());
            }
            FocusTimerState::Paused {
                remaining,
                total_secs,
                label,
                ..
            } => {
                let rem = remaining.as_millis().div_ceil(1000) as u64;
                let payload = serde_json::json!({
                    "state": "paused",
                    "remaining": rem,
                    "total": total_secs,
                    "label": label,
                });
                self.island_activities
                    .insert("timer".to_owned(), payload.to_string());
            }
        }
    }

    fn timer_status_snapshot(&self, now: Instant) -> crate::application_ui::TimerStatusSnapshot {
        match &self.focus_timer {
            FocusTimerState::Idle => crate::application_ui::TimerStatusSnapshot {
                state: "idle".to_owned(),
                remaining_secs: 0,
                total_secs: 0,
                label: String::new(),
                dnd_managed: false,
            },
            FocusTimerState::Running {
                deadline,
                total_secs,
                label,
                dnd_restore_off,
                ..
            } => crate::application_ui::TimerStatusSnapshot {
                state: "running".to_owned(),
                remaining_secs: deadline
                    .saturating_duration_since(now)
                    .as_millis()
                    .div_ceil(1000) as u64,
                total_secs: *total_secs,
                label: label.clone(),
                dnd_managed: *dnd_restore_off,
            },
            FocusTimerState::Paused {
                remaining,
                total_secs,
                label,
                dnd_restore_off,
            } => crate::application_ui::TimerStatusSnapshot {
                state: "paused".to_owned(),
                remaining_secs: remaining.as_millis().div_ceil(1000) as u64,
                total_secs: *total_secs,
                label: label.clone(),
                dnd_managed: *dnd_restore_off,
            },
        }
    }

    fn focus_timer_next_tick_ms(&self, now: Instant) -> Option<i32> {
        let FocusTimerState::Running { deadline, .. } = &self.focus_timer else {
            return None;
        };
        let rem_ms = deadline.saturating_duration_since(now).as_millis() as u64;
        if rem_ms == 0 {
            Some(0)
        } else {
            let next_boundary_ms = ((rem_ms - 1) % 1000) + 1;
            Some(next_boundary_ms.min(i32::MAX as u64) as i32)
        }
    }

    fn recording_next_tick_ms(&self, now: Instant) -> Option<i32> {
        let started = self.recording_started_at?;
        let elapsed_ms = now.saturating_duration_since(started).as_millis() as u64;
        let next_ms = 1000 - (elapsed_ms % 1000);
        Some(next_ms.clamp(1, 1000) as i32)
    }

    fn tick_recording_activity(&mut self, now: Instant) {
        if let Some(started) = self.recording_started_at {
            let secs = now.saturating_duration_since(started).as_secs();
            if self.recording_last_secs != Some(secs) {
                self.recording_last_secs = Some(secs);
                self.mark_bar_dirty();
            }
        }
    }

    fn mark_timer_surfaces_dirty(&mut self) {
        self.mark_bar_dirty();
        if self.panel_manager.active() == Some(&PanelId::ControlCenter) {
            self.mark_panel_dirty();
        }
    }

    fn start_focus_timer(&mut self, secs: u64, dnd: bool, label: String) {
        let secs = secs.clamp(1, 86_400);
        let clean_label: String = label.chars().filter(|c| !c.is_control()).take(32).collect();
        let prev_restore = match &self.focus_timer {
            FocusTimerState::Running {
                dnd_restore_off, ..
            }
            | FocusTimerState::Paused {
                dnd_restore_off, ..
            } => *dnd_restore_off,
            FocusTimerState::Idle => false,
        };
        let dnd_restore_off = if dnd {
            if !self.notifications.dnd {
                self.set_dnd_state(true, true);
                true
            } else {
                prev_restore
            }
        } else {
            if prev_restore {
                self.set_dnd_state(false, true);
            }
            false
        };
        let now = Instant::now();
        self.focus_timer = FocusTimerState::Running {
            deadline: now + Duration::from_secs(secs),
            total_secs: secs,
            label: clean_label,
            dnd_restore_off,
            last_displayed_secs: secs,
        };
        self.sync_timer_island_activity(now);
        self.mark_timer_surfaces_dirty();
    }

    fn pause_focus_timer(&mut self) {
        let now = Instant::now();
        if let FocusTimerState::Running {
            deadline,
            total_secs,
            label,
            dnd_restore_off,
            ..
        } = &self.focus_timer
        {
            let remaining = deadline.saturating_duration_since(now);
            if remaining.is_zero() {
                let restore = *dnd_restore_off;
                self.focus_timer = FocusTimerState::Idle;
                if restore {
                    self.set_dnd_state(false, true);
                }
            } else {
                self.focus_timer = FocusTimerState::Paused {
                    remaining,
                    total_secs: *total_secs,
                    label: label.clone(),
                    dnd_restore_off: *dnd_restore_off,
                };
            }
            self.sync_timer_island_activity(now);
            self.mark_timer_surfaces_dirty();
        }
    }

    fn resume_focus_timer(&mut self) {
        let now = Instant::now();
        if let FocusTimerState::Paused {
            remaining,
            total_secs,
            label,
            dnd_restore_off,
        } = &self.focus_timer
        {
            let rem_secs = remaining.as_millis().div_ceil(1000) as u64;
            self.focus_timer = FocusTimerState::Running {
                deadline: now + *remaining,
                total_secs: *total_secs,
                label: label.clone(),
                dnd_restore_off: *dnd_restore_off,
                last_displayed_secs: rem_secs,
            };
            self.sync_timer_island_activity(now);
            self.mark_timer_surfaces_dirty();
        }
    }

    fn toggle_focus_timer(&mut self) {
        match self.focus_timer {
            FocusTimerState::Running { .. } => self.pause_focus_timer(),
            FocusTimerState::Paused { .. } => self.resume_focus_timer(),
            FocusTimerState::Idle => {}
        }
    }

    fn stop_focus_timer(&mut self) {
        let prev = std::mem::replace(&mut self.focus_timer, FocusTimerState::Idle);
        if let FocusTimerState::Running {
            dnd_restore_off: true,
            ..
        }
        | FocusTimerState::Paused {
            dnd_restore_off: true,
            ..
        } = prev
        {
            self.set_dnd_state(false, true);
        }
        self.island_activities.remove("timer");
        self.mark_timer_surfaces_dirty();
    }

    fn extend_focus_timer(&mut self, add_secs: u64) {
        let now = Instant::now();
        let max_dur = Duration::from_secs(86_400);
        let changed = match &mut self.focus_timer {
            FocusTimerState::Running {
                deadline,
                total_secs,
                last_displayed_secs,
                ..
            } => {
                let current_rem = deadline.saturating_duration_since(now);
                let next_rem = current_rem
                    .saturating_add(Duration::from_secs(add_secs))
                    .min(max_dur);
                *deadline = now + next_rem;
                *total_secs = total_secs.saturating_add(add_secs).min(86_400);
                *last_displayed_secs = next_rem.as_millis().div_ceil(1000) as u64;
                true
            }
            FocusTimerState::Paused {
                remaining,
                total_secs,
                ..
            } => {
                *remaining = remaining
                    .saturating_add(Duration::from_secs(add_secs))
                    .min(max_dur);
                *total_secs = total_secs.saturating_add(add_secs).min(86_400);
                true
            }
            FocusTimerState::Idle => false,
        };
        if changed {
            self.sync_timer_island_activity(now);
            self.mark_timer_surfaces_dirty();
        }
    }

    fn tick_focus_timer(&mut self, now: Instant) -> Option<(String, bool)> {
        let finished = match &mut self.focus_timer {
            FocusTimerState::Running {
                deadline,
                last_displayed_secs,
                ..
            } => {
                if now >= *deadline {
                    true
                } else {
                    let rem = deadline
                        .saturating_duration_since(now)
                        .as_millis()
                        .div_ceil(1000) as u64;
                    if rem != *last_displayed_secs {
                        *last_displayed_secs = rem;
                        self.sync_timer_island_activity(now);
                        self.mark_timer_surfaces_dirty();
                    }
                    false
                }
            }
            _ => false,
        };
        if !finished {
            return None;
        }
        let prev = std::mem::replace(&mut self.focus_timer, FocusTimerState::Idle);
        self.island_activities.remove("timer");
        self.mark_timer_surfaces_dirty();
        match prev {
            FocusTimerState::Running {
                label,
                dnd_restore_off,
                ..
            } => Some((label, dnd_restore_off)),
            _ => None,
        }
    }

    fn show_osd(&mut self, kind: OsdKind, value: f32, muted: bool) {
        let osd_cfg = &self.settings.config.osd;
        if !osd_cfg.enabled {
            return;
        }
        let kind_enabled = match kind {
            OsdKind::Volume => osd_cfg.kinds.volume && osd_cfg.kinds.volume_output,
            OsdKind::Microphone | OsdKind::MicVolume => {
                osd_cfg.kinds.volume && osd_cfg.kinds.volume_input
            }
            OsdKind::Brightness => osd_cfg.kinds.brightness,
            OsdKind::KeyboardBacklight => osd_cfg.kinds.keyboard_backlight,
            OsdKind::CapsLock | OsdKind::LockKeys => osd_cfg.kinds.lock_keys,
            OsdKind::KeyboardLayout => osd_cfg.kinds.keyboard_layout,
            OsdKind::Media => osd_cfg.kinds.media,
            OsdKind::Privacy => osd_cfg.kinds.privacy,
            OsdKind::PowerProfile => osd_cfg.kinds.power_profile,
        };
        if !kind_enabled {
            return;
        }
        let delay = osd_cfg.hide_delay_ms.clamp(300, 10_000) as u64;
        self.osd.kind = kind;
        self.osd.value = value.clamp(0.0, 1.5);
        self.osd.set_muted(muted);
        self.osd.show_for_ms(delay);
        if self.should_absorb_osd(self.focused_output.as_deref()) {
            self.osd_absorbed_active = true;
            self.mark_bar_dirty();
            if self.motion.has_osd_animations() {
                self.mark_osd_dirty();
            }
        } else {
            if self.osd_absorbed_active {
                self.osd_absorbed_active = false;
                self.mark_bar_dirty();
            }
            self.mark_osd_dirty();
        }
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
                self.wallpaper_path = Some(chosen.clone());
                self.wallpaper_panel.set_active(&chosen);
                self.pending_wallpaper_writes.push((None, chosen.clone()));
                if self.settings.config.theme.source
                    == kaze_config::config_types::PaletteSource::Wallpaper
                {
                    self.trigger_wallpaper_theme_extraction(&chosen);
                }
                self.pending_hooks.push((
                    kaze_hooks::HookKind::WallpaperChanged,
                    vec![("KAZE_SHELL_WALLPAPER_PATH".to_owned(), chosen)],
                ));
                self.mark_wallpaper_dirty();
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
            self.style = style;
            self.dark_mode = dark;
            self.trigger_theme_templates(generated, dark);
        }
    }

    fn apply_selected_wallpaper(&mut self, path: &str) {
        let target_monitor = self.wallpaper_target_monitor.clone();
        let connector =
            (target_monitor != "ALL" && !target_monitor.is_empty()).then_some(target_monitor);
        if connector.is_none() {
            self.wallpaper_path = Some(path.to_owned());
            self.wallpaper_panel.set_active(path);
        }
        self.pending_wallpaper_writes
            .push((connector, path.to_owned()));
        if self.settings.config.theme.source == kaze_config::config_types::PaletteSource::Wallpaper
        {
            self.trigger_wallpaper_theme_extraction(path);
        }
        self.pending_hooks.push((
            kaze_hooks::HookKind::WallpaperChanged,
            vec![("KAZE_SHELL_WALLPAPER_PATH".to_owned(), path.to_owned())],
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
        if self.active_tray_menu.is_some() {
            self.close_tray_menu();
        }
        let prev_active = self.panel_manager.active().cloned();
        let prev_anchor = (
            self.panel_manager.context().anchor_x,
            self.panel_manager.context().anchor_y,
        );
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
                    self.populate_theme_hub();
                }
                PanelId::Custom(name) if name == "keybinds" => {
                    self.keybinds_scroll = 0.0;
                    self.keybinds_input.set_value("");
                    self.keybinds_input.set_preedit("");
                    self.populate_keybinds();
                }
                PanelId::Custom(name) if name == "vm" => {
                    if let Some(p) = page {
                        if p.eq_ignore_ascii_case("create") {
                            self.vm_hub_tab = extras::VmHubTab::Create;
                        } else {
                            self.vm_hub_tab = extras::VmHubTab::Instances;
                        }
                    } else {
                        self.vm_hub_tab = extras::VmHubTab::Instances;
                    }
                    self.vm_hub_scroll = 0.0;
                    self.vm_hub_status.clear();
                    self.vm_hub_armed_delete = None;
                    self.vm_hub_name_input.set_value("");
                    self.vm_hub_name_input.set_preedit("");
                    self.populate_vm_hub();
                }
                _ => {}
            }
            self.finalize_panel_open_anchor(&id, prev_active.as_ref(), prev_anchor, anchor);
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

    pub fn refresh_clock(&mut self) -> bool {
        let (clock, date) = format_local_clock();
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
        }
        changed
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
                .map(|w| {
                    let workspace_id = self
                        .workspaces
                        .iter()
                        .find(|ws| ws.name == w.workspace || ws.id.to_string() == w.workspace)
                        .map(|ws| ws.id)
                        .unwrap_or_else(|| w.workspace.parse::<i32>().unwrap_or(0));
                    WindowSnapshot {
                        id: w.id.clone(),
                        title: w.title.clone(),
                        app_id: w.app_id.clone(),
                        workspace_id,
                        active: w.focused,
                        urgent: false,
                        minimized: self.minimized_windows.contains(&w.id),
                    }
                })
                .collect(),
            window_workspaces: self
                .running_windows
                .iter()
                .map(|w| (w.id.clone(), w.workspace.clone()))
                .collect(),
            taskbar_pinned_apps: self.taskbar_pinned_apps.clone(),
            app_icon_paths: {
                let mut map = std::collections::BTreeMap::new();
                for w in &self.running_windows {
                    if !w.app_id.is_empty() {
                        if let Some(path) = self.icon_paths.get(&w.app_id) {
                            map.insert(w.app_id.clone(), path.clone());
                        } else if let Some(de) = self.desktop_entries.iter().find(|e| {
                            e.id.eq_ignore_ascii_case(&w.app_id)
                                || e.name.eq_ignore_ascii_case(&w.app_id)
                                || (!e.startup_wm_class.is_empty()
                                    && e.startup_wm_class.eq_ignore_ascii_case(&w.app_id))
                        }) {
                            let key = de.path.to_string_lossy();
                            if let Some(path) = self.icon_paths.get(key.as_ref()) {
                                map.insert(w.app_id.clone(), path.clone());
                            }
                        }
                    }
                }
                for app_id in &self.taskbar_pinned_apps {
                    if let Some(path) = self.icon_paths.get(app_id) {
                        map.insert(app_id.clone(), path.clone());
                    }
                }
                map
            },
            active_window_title: self.active_window_title.clone(),
            active_window_class: self
                .running_windows
                .iter()
                .find(|w| w.focused)
                .map(|w| w.app_id.clone())
                .unwrap_or_default(),
            clock: self.clock_text.clone(),
            date: self.date_text.clone(),
            cpu_percent: self.cpu_percent,
            ram_percent: self.ram_percent,
            volume_percent: self.audio_volume,
            volume_muted: self.audio_muted,
            mic_percent: (self.control_center.mic_volume * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8,
            mic_muted: self.control_center.mic_muted,
            brightness_percent: self.brightness_percent,
            battery_percent: self.battery_percent,
            battery_charging: self.battery_charging,
            battery_plugged: self.battery_plugged,
            battery_time_remaining: self.battery_time_remaining.clone(),
            power_profile: self.power_profile.clone(),
            network_connected: self.network_connected || self.wifi_enabled,
            network_kind: if !self.network_kind.is_empty() {
                self.network_kind.clone()
            } else if self.wifi_enabled {
                "wifi".to_owned()
            } else {
                "wired".to_owned()
            },
            network_ssid: self.network_ssid.clone(),
            network_signal: self.network_signal,
            network_vpn: self.network_vpn,
            network_status: self.network_status.clone(),
            bluetooth_adapter_present: self.bluetooth_available,
            bluetooth_powered: self.bluetooth_powered,
            bluetooth_connected: self.bluetooth_connected_count > 0,
            bluetooth_connected_count: self.bluetooth_connected_count,
            media_playing: self.media_playing,
            media_title: self.media_title.clone(),
            media_artist: self.media_artist.clone(),
            media_player: self.media_player.clone(),
            media_has_player: self.media_playing
                || !self.media_title.is_empty()
                || !self.media_artist.is_empty(),
            tray_items: {
                let tray_cfg_raw = self.settings.config.widgets.get("tray");
                let tray_cfg = kaze_shell_bar::widgets_rich::resolve_tray_config(tray_cfg_raw);
                let explicit_passive = tray_cfg_raw
                    .and_then(|w| w.find_setting("passive"))
                    .and_then(|v| v.as_strings())
                    .unwrap_or(&[]);
                if !self.tray_meta.is_empty() {
                    let mut visible_items: Vec<&LiveTrayItem> = self
                        .tray_meta
                        .iter()
                        .filter(|item| {
                            !tray_cfg.hidden.iter().any(|h| {
                                item.id.eq_ignore_ascii_case(h)
                                    || item.title.eq_ignore_ascii_case(h)
                            }) && !(tray_cfg.hide_passive
                                && !item.attention
                                && explicit_passive.iter().any(|p| {
                                    item.id.eq_ignore_ascii_case(p)
                                        || item.title.eq_ignore_ascii_case(p)
                                }))
                        })
                        .collect();
                    visible_items.sort_by_key(|item| {
                        let is_pinned = tray_cfg.pinned.iter().any(|p| {
                            item.id.eq_ignore_ascii_case(p) || item.title.eq_ignore_ascii_case(p)
                        });
                        !is_pinned
                    });
                    let mut out: Vec<TrayItemSnapshot> = Vec::new();
                    let mut has_drawer_items = false;
                    for item in visible_items {
                        let is_pinned = tray_cfg.pinned.iter().any(|p| {
                            item.id.eq_ignore_ascii_case(p) || item.title.eq_ignore_ascii_case(p)
                        });
                        if tray_cfg.drawer && !is_pinned && !item.attention {
                            has_drawer_items = true;
                            continue;
                        }
                        let blacklisted =
                            tray_cfg.is_icon_override_blacklisted(&item.id, &item.title);
                        let icon_name = if blacklisted {
                            if item.icon_rgba.is_some() || item.attention_icon_rgba.is_some() {
                                format!("tray-pixmap:{}", item.id)
                            } else {
                                item.icon_name.clone()
                            }
                        } else if !item.icon_name.is_empty() {
                            item.icon_name.clone()
                        } else if item.icon_rgba.is_some() || item.attention_icon_rgba.is_some() {
                            format!("tray-pixmap:{}", item.id)
                        } else {
                            String::new()
                        };
                        out.push(TrayItemSnapshot {
                            id: item.id.clone(),
                            title: item.title.clone(),
                            icon_name,
                            tooltip: item.tooltip.clone(),
                            has_menu: item.has_menu,
                            attention: item.attention,
                        });
                    }
                    if tray_cfg.drawer && has_drawer_items {
                        out.push(TrayItemSnapshot {
                            id: "__tray_drawer__".to_owned(),
                            title: "Tray Drawer".to_owned(),
                            icon_name: "chevron-up".to_owned(),
                            tooltip: "Hidden tray items".to_owned(),
                            has_menu: true,
                            attention: false,
                        });
                    }
                    out
                } else {
                    self.tray_items
                        .iter()
                        .filter(|id| {
                            !tray_cfg.hidden.iter().any(|h| id.eq_ignore_ascii_case(h))
                                && !(tray_cfg.hide_passive
                                    && explicit_passive.iter().any(|p| id.eq_ignore_ascii_case(p)))
                        })
                        .map(|id| {
                            let lower = id.to_ascii_lowercase();
                            let blacklisted = tray_cfg.is_icon_override_blacklisted(id, id);
                            let icon_name = if blacklisted {
                                id.clone()
                            } else if lower.contains("fcitx")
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
                        .collect()
                }
            },
            passive_tray_ids: {
                let tray_cfg_raw = self.settings.config.widgets.get("tray");
                let explicit_passive = tray_cfg_raw
                    .and_then(|w| w.find_setting("passive"))
                    .and_then(|v| v.as_strings())
                    .unwrap_or(&[]);
                let mut passive: Vec<String> = self
                    .tray_items
                    .iter()
                    .filter(|id| {
                        (!self.tray_meta.is_empty()
                            && !self.tray_meta.iter().any(|item| &item.id == *id))
                            || explicit_passive.iter().any(|p| id.eq_ignore_ascii_case(p))
                    })
                    .cloned()
                    .collect();
                for p in explicit_passive {
                    if !passive.iter().any(|x| x.eq_ignore_ascii_case(p)) {
                        passive.push(p.clone());
                    }
                }
                passive
            },
            marquee_time_ms: if self.bar_has_active_marquee() {
                self.motion_elapsed_ms().max(1)
            } else {
                0
            },
            notification_count: self.notification_history.len() as u32,
            do_not_disturb: self.notifications.dnd,
            keyboard_layout: self.keyboard_layout.clone(),
            caps_lock: self.caps_lock,
            privacy_mic: self.privacy_mic,
            privacy_camera: self.privacy_camera,
            privacy_screen: self.privacy_screen,
            nightlight_active: self.nightlight_active,
            nightlight_forced: self.nightlight_forced,
            caffeine_active: self.caffeine_active,
            idle_inhibited: self.caffeine_active,
            dark_mode: self.dark_mode,
            clipboard_count: self.clipboard.entries.len() as u32,
            wallpaper_name: self
                .wallpaper_path
                .as_deref()
                .and_then(|p| Path::new(p).file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            vm_running_count: self.vm_running_count,
            vm_status_detail: self.vm_status_detail.clone(),
            display_status_mode: self
                .display_status
                .as_ref()
                .map(|(m, _)| m.clone())
                .unwrap_or_default(),
            display_status_detail: self
                .display_status
                .as_ref()
                .map(|(_, d)| d.clone())
                .unwrap_or_default(),
            island_activities: self
                .island_activities
                .iter()
                .map(|(id, raw)| parse_island_activity_view(id, raw))
                .collect(),
            recording_elapsed_secs: self
                .recording_started_at
                .map(|started| Instant::now().saturating_duration_since(started).as_secs()),
            timer_active: !matches!(self.focus_timer, FocusTimerState::Idle),
            timer_paused: matches!(self.focus_timer, FocusTimerState::Paused { .. }),
            timer_remaining_secs: self.timer_status_snapshot(Instant::now()).remaining_secs,
            timer_label: match &self.focus_timer {
                FocusTimerState::Running { label, .. } | FocusTimerState::Paused { label, .. } => {
                    label.clone()
                }
                FocusTimerState::Idle => String::new(),
            },
            absorbed_osd: self.absorbed_osd_snapshot(),
            ..BarSnapshot::default()
        }
    }

    fn default_output_name(&self) -> String {
        self.focused_output
            .clone()
            .or_else(|| self.output_sizes.keys().next().cloned())
            .unwrap_or_else(|| "default".to_owned())
    }

    fn output_identity(name: &str) -> kaze_config::config_types::OutputIdentity<'_> {
        kaze_config::config_types::OutputIdentity {
            connector_name: name,
            description: "",
            make: "",
            model: "",
            serial_number: "",
        }
    }

    fn matching_bars_for_output(
        &self,
        output_name: Option<&str>,
        width: u32,
        height: u32,
    ) -> Vec<(usize, kaze_config::config_types::BarConfig)> {
        if self.settings.config.bars.is_empty() {
            return vec![(0, kaze_config::config_types::BarConfig::default())];
        }
        let Some(out_name) = output_name.filter(|n| !n.is_empty() && *n != "__primary__") else {
            return self
                .settings
                .config
                .bars
                .iter()
                .enumerate()
                .filter(|(idx, bar)| *idx == 0 || bar.enabled)
                .map(|(idx, bar)| (idx, bar.clone()))
                .collect();
        };
        let identity = Self::output_identity(out_name);
        let mut matched = Vec::new();
        for (idx, base) in self.settings.config.bars.iter().enumerate() {
            if idx > 0
                && !base.name.is_empty()
                && base.name != "default"
                && !base.name.eq_ignore_ascii_case(out_name)
                && self.output_sizes.contains_key(&base.name)
            {
                continue;
            }
            let resolved =
                ConfigService::resolve_bar_for_output(base, &identity, width as i32, height as i32);
            if idx == 0 || resolved.enabled {
                matched.push((idx, resolved));
            }
        }
        if matched.is_empty() {
            let base = &self.settings.config.bars[0];
            matched.push((
                0,
                ConfigService::resolve_bar_for_output(base, &identity, width as i32, height as i32),
            ));
        }
        matched
    }

    fn primary_bar_config_for_output(
        &self,
        output_name: Option<&str>,
        width: u32,
        height: u32,
    ) -> kaze_config::config_types::BarConfig {
        let mut cfg = self
            .matching_bars_for_output(output_name, width, height)
            .into_iter()
            .next()
            .map(|(_, cfg)| cfg)
            .unwrap_or_default();
        if output_name.is_none() || output_name == Some("__primary__") {
            cfg.background_opacity = self.bar_bg_opacity;
        }
        cfg
    }

    fn bar_surface_dims(
        &self,
        bar_cfg: &kaze_config::config_types::BarConfig,
        output_w: u32,
        output_h: u32,
    ) -> (u32, u32) {
        let thickness = bar_cfg.thickness.clamp(28, 72) as u32;
        let margin_ends = bar_cfg
            .margin_ends
            .resolve(if matches!(bar_cfg.position.as_str(), "left" | "right") {
                output_h as i32
            } else {
                output_w as i32
            })
            .clamp(0, 512) as u32;
        if matches!(bar_cfg.position.as_str(), "left" | "right") {
            (
                thickness,
                output_h
                    .saturating_sub(margin_ends.saturating_mul(2))
                    .max(320),
            )
        } else {
            (
                output_w
                    .saturating_sub(margin_ends.saturating_mul(2))
                    .max(320),
                thickness,
            )
        }
    }

    fn bar_cache_hit_and_render(
        &mut self,
        cache_key: &str,
        bar_cfg: &kaze_config::config_types::BarConfig,
        width: u32,
        height: u32,
        hover_pos: Option<Point>,
    ) -> (Scene, Vec<ParityBarHit>) {
        let size = if matches!(bar_cfg.position.as_str(), "left" | "right") {
            (width.max(24), height.max(320))
        } else {
            (width.max(320), height.max(24))
        };
        let snapshot = self.build_bar_snapshot();
        let widget_configs = &self.settings.config.widgets;
        let rebuild = match self.bar_caches.get(cache_key) {
            Some(entry) => {
                &entry.config != bar_cfg
                    || &entry.widget_configs != widget_configs
                    || entry.size != size
            }
            None => true,
        };
        if rebuild {
            let bar = build_configured_bar(bar_cfg, widget_configs, size.0, size.1);
            self.bar_caches.insert(
                cache_key.to_owned(),
                CachedBarEntry {
                    config: bar_cfg.clone(),
                    widget_configs: widget_configs.clone(),
                    size,
                    bar,
                    layout_cache: None,
                    hits: Vec::new(),
                    hovered: None,
                    has_marquee_overflow: false,
                },
            );
        }
        let motion = self.motion.bar_motion();
        let entry = self
            .bar_caches
            .get_mut(cache_key)
            .expect("cached bar entry inserted");
        entry.bar.set_motion(motion);
        let next_hovered = hover_pos.and_then(|pos| {
            entry
                .hits
                .iter()
                .rev()
                .find(|hit| hit.rect.contains(pos))
                .map(|hit| (hit.widget, hit.sub_item.clone()))
        });
        entry.hovered = next_hovered;
        render_cached_bar_entry(
            entry,
            &snapshot,
            &self.style,
            motion,
            &self.tray_meta,
            &self.icon_paths,
            self.live_mode,
        )
    }

    fn bar_has_active_marquee(&self) -> bool {
        let widget_title_scroll = |kind: &str| {
            self.settings
                .config
                .widgets
                .get(kind)
                .map_or("none", |w| w.get_string("title_scroll", "none"))
        };
        let active_scroll = widget_title_scroll("active_window");
        let media_scroll = widget_title_scroll("media");
        if active_scroll == "none" && media_scroll == "none" {
            return false;
        }
        let has_active_text = !self.active_window_title.is_empty();
        let has_media_text = !self.media_title.is_empty() || !self.media_artist.is_empty();
        self.bar_caches.values().any(|entry| {
            if !entry.has_marquee_overflow {
                return false;
            }
            let has_widget = |kind: &str| {
                entry.config.start_widgets.iter().any(|w| w == kind)
                    || entry.config.center_widgets.iter().any(|w| w == kind)
                    || entry.config.end_widgets.iter().any(|w| w == kind)
            };
            let always_active =
                (active_scroll == "always" && has_active_text && has_widget("active_window"))
                    || (media_scroll == "always" && has_media_text && has_widget("media"));
            let hover_active = entry.hovered.as_ref().is_some_and(|(idx, _)| {
                let kind = entry
                    .config
                    .start_widgets
                    .iter()
                    .chain(entry.config.center_widgets.iter())
                    .chain(entry.config.end_widgets.iter())
                    .nth(*idx)
                    .map(String::as_str);
                matches!(kind, Some("active_window"))
                    && active_scroll == "on_hover"
                    && has_active_text
                    || matches!(kind, Some("media")) && media_scroll == "on_hover" && has_media_text
            });
            always_active || hover_active
        })
    }

    fn trigger_bar_workspace_peek(&mut self) {
        let now_ms = self.motion_elapsed_ms();
        let mut keys: Vec<(String, u32, u32)> = Vec::new();
        if self.output_sizes.is_empty() {
            keys.push(("__primary__".to_owned(), self.monitor_w, self.monitor_h));
        } else {
            for (name, &(w, h)) in &self.output_sizes {
                keys.push((name.clone(), w, h));
            }
            if !self.output_sizes.contains_key("__primary__") {
                keys.push(("__primary__".to_owned(), self.monitor_w, self.monitor_h));
            }
        }
        let mut changed = false;
        for (out_key, ow, oh) in keys {
            let out_opt = (out_key != "__primary__").then_some(out_key.as_str());
            let bars = self.matching_bars_for_output(out_opt, ow, oh);
            if bars.iter().any(|(_, cfg)| {
                (cfg.auto_hide || cfg.smart_auto_hide) && cfg.show_on_workspace_switch
            }) && self
                .bar_auto_hide_by_output
                .entry(out_key)
                .or_default()
                .trigger_peek(now_ms, 1500)
            {
                changed = true;
            }
        }
        if changed {
            self.mark_bar_dirty();
        }
    }

    fn has_bar_auto_hide_slide_animating(&self) -> bool {
        let now_ms = self.motion_elapsed_ms();
        let panel_or_menu_open =
            self.panel_manager.active().is_some() || self.active_tray_menu.is_some();
        self.bar_auto_hide_by_output.iter().any(|(out_key, ctrl)| {
            let out_opt = (out_key != "__primary__").then_some(out_key.as_str());
            let (ow, oh) = out_opt
                .and_then(|n| self.output_sizes.get(n).copied())
                .unwrap_or((self.monitor_w, self.monitor_h));
            let smart_keep = self.output_smart_auto_hide_keep(out_opt);
            self.matching_bars_for_output(out_opt, ow, oh)
                .into_iter()
                .any(|(_, cfg)| {
                    let auto_hide = cfg.auto_hide || cfg.smart_auto_hide;
                    let bar_smart_keep = cfg.smart_auto_hide && smart_keep;
                    let target =
                        ctrl.is_visible_at(now_ms, auto_hide, bar_smart_keep, panel_or_menu_open);
                    auto_hide && ctrl.is_slide_animating(target)
                })
        })
    }

    fn has_dock_auto_hide_slide_animating(&self) -> bool {
        let now_ms = self.motion_elapsed_ms();
        self.dock_auto_hide_by_output.iter().any(|(out_key, ctrl)| {
            let out_opt = (out_key != "__primary__").then_some(out_key.as_str());
            let dock_cfg = match out_opt {
                Some(out) => ConfigService::resolve_dock_for_output(
                    &self.settings.config.dock,
                    &Self::output_identity(out),
                ),
                None => self.settings.config.dock.clone(),
            };
            let dock_auto = dock_cfg.auto_hide || dock_cfg.smart_auto_hide;
            let dock_smart_keep =
                dock_cfg.smart_auto_hide && self.output_smart_auto_hide_keep(out_opt);
            let target = ctrl.is_visible_at(now_ms, dock_auto, dock_smart_keep, false);
            dock_auto && ctrl.is_slide_animating(target)
        })
    }

    fn tick_auto_hide_slides(&mut self, now: Instant) {
        let dt_ms = self.last_auto_hide_tick.replace(now).map_or(16.0, |prev| {
            now.saturating_duration_since(prev).as_secs_f32() * 1000.0
        });
        let duration_ms = if self.motion.is_active_mode() {
            150.0 / self.motion.speed().clamp(0.5, 2.2)
        } else {
            0.0
        };
        let now_ms = self.motion_elapsed_ms();
        let panel_or_menu_open =
            self.panel_manager.active().is_some() || self.active_tray_menu.is_some();
        let mut bar_keys: Vec<String> = self.bar_auto_hide_by_output.keys().cloned().collect();
        for out in self.output_sizes.keys() {
            if !bar_keys.contains(out) {
                bar_keys.push(out.clone());
            }
        }
        if !bar_keys.iter().any(|k| k == "__primary__") {
            bar_keys.push("__primary__".to_owned());
        }
        let mut bar_sliding = false;
        for out_key in bar_keys {
            let out_opt = (out_key != "__primary__").then_some(out_key.as_str());
            let (ow, oh) = out_opt
                .and_then(|n| self.output_sizes.get(n).copied())
                .unwrap_or((self.monitor_w, self.monitor_h));
            let smart_keep = self.output_smart_auto_hide_keep(out_opt);
            let bars = self.matching_bars_for_output(out_opt, ow, oh);
            let Some((_, cfg)) = bars.into_iter().next() else {
                continue;
            };
            let auto_hide = cfg.auto_hide || cfg.smart_auto_hide;
            if !auto_hide && !self.bar_auto_hide_by_output.contains_key(&out_key) {
                continue;
            }
            let bar_smart_keep = cfg.smart_auto_hide && smart_keep;
            let (ticked, animating) = {
                let ctrl = self
                    .bar_auto_hide_by_output
                    .entry(out_key)
                    .or_insert_with(|| AutoHideController::new(!auto_hide));
                let target =
                    ctrl.is_visible_at(now_ms, auto_hide, bar_smart_keep, panel_or_menu_open);
                (
                    ctrl.tick_slide(target, dt_ms, duration_ms),
                    ctrl.is_slide_animating(target),
                )
            };
            if ticked {
                self.mark_bar_dirty();
            }
            if animating {
                bar_sliding = true;
            }
        }
        let mut dock_keys: Vec<String> = self.dock_auto_hide_by_output.keys().cloned().collect();
        for out in self.output_sizes.keys() {
            if !dock_keys.contains(out) {
                dock_keys.push(out.clone());
            }
        }
        if !dock_keys.iter().any(|k| k == "__primary__") {
            dock_keys.push("__primary__".to_owned());
        }
        let mut dock_sliding = false;
        for out_key in dock_keys {
            let out_opt = (out_key != "__primary__").then_some(out_key.as_str());
            let dock_cfg = match out_opt {
                Some(out) => ConfigService::resolve_dock_for_output(
                    &self.settings.config.dock,
                    &Self::output_identity(out),
                ),
                None => self.settings.config.dock.clone(),
            };
            let dock_auto = dock_cfg.auto_hide || dock_cfg.smart_auto_hide;
            if !dock_auto && !self.dock_auto_hide_by_output.contains_key(&out_key) {
                continue;
            }
            let dock_smart_keep =
                dock_cfg.smart_auto_hide && self.output_smart_auto_hide_keep(out_opt);
            let (ticked, animating) = {
                let ctrl = self
                    .dock_auto_hide_by_output
                    .entry(out_key)
                    .or_insert_with(|| AutoHideController::new(!dock_auto));
                let target = ctrl.is_visible_at(now_ms, dock_auto, dock_smart_keep, false);
                (
                    ctrl.tick_slide(target, dt_ms, duration_ms),
                    ctrl.is_slide_animating(target),
                )
            };
            if ticked {
                self.mark_dock_dirty();
            }
            if animating {
                dock_sliding = true;
            }
        }
        if !bar_sliding && !dock_sliding {
            self.last_auto_hide_tick = None;
        }
    }

    fn build_bar_with_config(
        &self,
        bar_cfg: &kaze_config::config_types::BarConfig,
        width: u32,
        height: u32,
        hover_pos: Option<Point>,
        populate_hits: bool,
    ) -> (ConfiguredBar, BarSnapshot) {
        let snapshot = self.build_bar_snapshot();
        let is_vertical = matches!(bar_cfg.position.as_str(), "left" | "right");
        let (bar_w, bar_h) = if is_vertical {
            (width.max(24), height.max(320))
        } else {
            (width.max(320), height.max(24))
        };
        let mut bar = build_configured_bar(bar_cfg, &self.settings.config.widgets, bar_w, bar_h);
        bar.set_motion(self.motion.bar_motion());
        if populate_hits {
            let _ = bar.scene(&snapshot, &self.style);
        }
        if let Some(position) = hover_pos {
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
        self.build_dock_for_output(None)
    }

    fn build_dock_for_output(&self, output_key: Option<&str>) -> Dock {
        let dock_cfg = match output_key.filter(|k| !k.is_empty() && *k != "__primary__") {
            Some(out) => ConfigService::resolve_dock_for_output(
                &self.settings.config.dock,
                &Self::output_identity(out),
            ),
            None => self.settings.config.dock.clone(),
        };
        let window_matches_entry = |w: &LiveWindow, entry: &DesktopEntry| {
            w.app_id.eq_ignore_ascii_case(&entry.id)
                || w.app_id.eq_ignore_ascii_case(&entry.name)
                || (!entry.startup_wm_class.is_empty()
                    && w.app_id.eq_ignore_ascii_case(&entry.startup_wm_class))
                || w.title.eq_ignore_ascii_case(&entry.name)
        };
        let mut apps: Vec<DockApp> = if self.pinned_apps.is_empty() {
            self.desktop_entries
                .iter()
                .filter(|entry| !entry.no_display)
                .take(5)
                .map(|entry| {
                    let running = self
                        .running_windows
                        .iter()
                        .any(|w| window_matches_entry(w, entry));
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
                            let running = self
                                .running_windows
                                .iter()
                                .any(|w| window_matches_entry(w, entry));
                            DockApp {
                                id: entry.path.to_string_lossy().into_owned(),
                                title: entry.name.clone(),
                                running,
                                pinned: true,
                            }
                        })
                })
                .collect()
        };
        if dock_cfg.show_running {
            let mut seen_ids: HashSet<String> = apps.iter().map(|a| a.id.clone()).collect();
            for win in &self.running_windows {
                if win.app_id.is_empty() {
                    continue;
                }
                if let Some(entry) = self
                    .desktop_entries
                    .iter()
                    .find(|e| window_matches_entry(win, e))
                {
                    let path_id = entry.path.to_string_lossy().into_owned();
                    if seen_ids.insert(path_id.clone()) {
                        apps.push(DockApp {
                            id: path_id,
                            title: entry.name.clone(),
                            running: true,
                            pinned: false,
                        });
                    }
                } else {
                    let win_key = format!("app:{}", win.app_id);
                    if seen_ids.insert(win_key.clone()) {
                        apps.push(DockApp {
                            id: win_key,
                            title: if win.title.is_empty() {
                                win.app_id.clone()
                            } else {
                                win.title.clone()
                            },
                            running: true,
                            pinned: false,
                        });
                    }
                }
            }
        }
        let state = DockState {
            apps,
            hovered: None,
            auto_hide: dock_cfg.auto_hide,
            floating: true,
            visibility: Default::default(),
        };
        let width = (state.apps.len() as u32 * 52 + 24).clamp(160, 960);
        let mut dock = Dock::new(width, 56, state, &self.style);
        dock.configure_from(&dock_cfg);
        for app in &dock.state.apps.clone() {
            let mut windows = Vec::new();
            let mut desktop_actions = Vec::new();
            if let Some(app_id) = app.id.strip_prefix("app:") {
                for w in &self.running_windows {
                    if w.app_id.eq_ignore_ascii_case(app_id) {
                        windows.push(DockWindowInfo {
                            id: w.id.clone(),
                            title: w.title.clone(),
                            active: w.focused,
                            minimized: self.minimized_windows.contains(&w.id),
                        });
                    }
                }
            } else if let Some(entry) = self
                .desktop_entries
                .iter()
                .find(|e| e.path == Path::new(&app.id))
            {
                for w in &self.running_windows {
                    if window_matches_entry(w, entry) {
                        windows.push(DockWindowInfo {
                            id: w.id.clone(),
                            title: w.title.clone(),
                            active: w.focused,
                            minimized: self.minimized_windows.contains(&w.id),
                        });
                    }
                }
                desktop_actions = entry
                    .actions
                    .iter()
                    .map(|a| DockDesktopAction {
                        id: a.id.clone(),
                        name: a.name.clone(),
                        exec: a.exec.clone(),
                    })
                    .collect();
            }
            dock.set_app_meta(
                app.id.clone(),
                DockAppMeta {
                    windows,
                    desktop_actions,
                },
            );
        }
        if !self.icon_paths.is_empty() {
            dock.set_icon_paths(self.icon_paths.clone());
        }
        let (rec_w, rec_h) = dock.recommended_size();
        dock.size = (rec_w.max(36), rec_h.max(36));
        let hover_key = output_key.unwrap_or("__primary__");
        let hover_pos = self.dock_hover_by_output.get(hover_key).copied();
        if let Some(drag) = self
            .dock_drag_press
            .as_ref()
            .filter(|d| d.output_key == hover_key)
            .and_then(|d| d.active.clone())
        {
            dock.set_drag_state(Some(drag));
        }
        if let Some(position) = hover_pos {
            dock.set_pointer_pos(Some(position));
        }
        if dock_cfg.magnification {
            let (ptr_main, strength) = self.motion.dock_motion();
            if hover_pos.is_some() || (ptr_main.is_some() && strength > 0.01) {
                dock.set_magnification_motion(ptr_main, strength);
            }
        }
        let _ = dock.draw_list(&self.style);
        if let Some(position) = hover_pos {
            dock.set_hover(position);
        }
        dock
    }

    fn output_rect_for_name(
        &self,
        output_name: Option<&str>,
        fallback_w: u32,
        fallback_h: u32,
    ) -> (i32, i32, u32, u32) {
        if let Some(name) = output_name.filter(|n| !n.is_empty()) {
            if let Some((_, rect)) = self.all_output_rects.iter().find(|(n, _)| n == name) {
                return (rect.x, rect.y, rect.width.max(1), rect.height.max(1));
            }
        }
        if let Some((_, rect)) = self.all_output_rects.first() {
            return (rect.x, rect.y, rect.width.max(1), rect.height.max(1));
        }
        (0, 0, fallback_w.max(1), fallback_h.max(1))
    }

    fn render_eyedropper_scene(
        &self,
        output_name: Option<&str>,
        monitor_w: u32,
        monitor_h: u32,
    ) -> Scene {
        let mut scene = Scene::new(monitor_w, monitor_h);
        if let Some((ref overlay, ref map, _)) = self.eyedropper_overlay {
            let entry = output_name
                .filter(|n| !n.is_empty())
                .and_then(|n| map.iter().find(|(out, _, _, _)| out == n))
                .or_else(|| map.first());
            if let Some((_, raw_id, w, h)) = entry {
                let oid = kaze_wayland::core_wl::wayland_connection::OutputId(*raw_id);
                if let Some(img) = overlay.paint_output(oid, (*w as i32, *h as i32), 1.0) {
                    if let Some(tex) =
                        kaze_render::core::Texture::new(img.width(), img.height(), img.into_raw())
                    {
                        scene.push(kaze_render::RenderCommand::Image {
                            rect: kaze_render::Rect::new(
                                0.0,
                                0.0,
                                monitor_w as f32,
                                monitor_h as f32,
                            ),
                            texture: tex,
                        });
                    }
                }
            }
        }
        scene
    }

    fn render_region_capture_scene(
        &self,
        output_name: Option<&str>,
        monitor_w: u32,
        monitor_h: u32,
    ) -> Scene {
        let mut scene = Scene::new(monitor_w, monitor_h);
        let (ox, oy, ow, oh) = self.output_rect_for_name(output_name, monitor_w, monitor_h);
        if let Some((ref overlay, ref frozen, _)) = self.region_overlay {
            let out_rect = kaze_capture::screenshot_geometry::LogicalRect {
                x: ox,
                y: oy,
                width: ow as i32,
                height: oh as i32,
            };
            if let Ok((img, _)) = overlay.paint_output(out_rect, 1.0, frozen.as_ref(), true, None) {
                if let Some(tex) =
                    kaze_render::core::Texture::new(img.width(), img.height(), img.into_raw())
                {
                    scene.push(kaze_render::RenderCommand::Image {
                        rect: kaze_render::Rect::new(0.0, 0.0, monitor_w as f32, monitor_h as f32),
                        texture: tex,
                    });
                }
            }
        }
        scene
    }

    fn open_pin_overlay(
        &mut self,
        cropped: kaze_capture::ScreencopyImage,
        rect: kaze_capture::screenshot_geometry::LogicalRect,
    ) {
        let (orig_w, orig_h) = cropped.dimensions();
        let Some(texture) = kaze_render::core::Texture::new(orig_w, orig_h, cropped.into_raw())
        else {
            return;
        };
        let (ox, oy, ow, oh) = self.output_rect_for_name(
            self.focused_output.as_deref(),
            self.monitor_w,
            self.monitor_h,
        );
        let init_w = (rect.width.max(48) as u32).min(ow.saturating_sub(32).max(48));
        let scale = (init_w as f32 / orig_w.max(1) as f32).clamp(0.25, 2.0);
        let draw_w = ((orig_w as f32 * scale).round() as i32).max(48);
        let draw_h = ((orig_h as f32 * scale).round() as i32).max(48);
        let x = (rect.x - ox).clamp(8, (ow as i32 - draw_w - 8).max(8));
        let y = (rect.y - oy).clamp(8, (oh as i32 - draw_h - 8).max(8));
        self.pin_overlay = Some(PinOverlayState {
            texture,
            orig_w,
            orig_h,
            x,
            y,
            scale,
            opacity: 1.0,
            show_border: true,
            hovered: false,
            hover_btn: None,
            drag_grab: None,
            pending_drag_pos: None,
        });
        self.mark_dirty("kaze-pin");
    }

    fn close_pin_overlay(&mut self) {
        if self.pin_overlay.take().is_some() {
            self.pin_trim_pending = true;
            self.mark_dirty("kaze-pin");
        }
    }

    fn pin_surface_size(pin: &PinOverlayState, monitor_w: u32, monitor_h: u32) -> (u32, u32) {
        let max_w = monitor_w.saturating_sub(32).max(80);
        let max_h = monitor_h.saturating_sub(32).max(80);
        let w = ((pin.orig_w as f32 * pin.scale).round() as u32).clamp(64, max_w);
        let h = ((pin.orig_h as f32 * pin.scale).round() as u32).clamp(48, max_h);
        (w, h)
    }

    fn pin_toolbar_buttons(w: u32) -> Vec<(PinButton, kaze_render::Rect, &'static str)> {
        let btn_h = 24.0;
        let pad = 8.0;
        let gap = 6.0;
        let wf = w as f32;
        let mut out = Vec::with_capacity(4);
        let close_w = 24.0;
        let close_x = (wf - pad - close_w).max(4.0);
        out.push((
            PinButton::Close,
            kaze_render::Rect::new(close_x, pad, close_w, btn_h),
            "X",
        ));
        let mut cursor_x = close_x;
        for (kind, label, bw) in [
            (PinButton::Copy, "COPY", 46.0),
            (PinButton::Save, "SAVE", 46.0),
            (PinButton::Ocr, "OCR", 38.0),
        ] {
            let next_x = cursor_x - gap - bw;
            if next_x >= pad {
                out.push((kind, kaze_render::Rect::new(next_x, pad, bw, btn_h), label));
                cursor_x = next_x;
            } else {
                break;
            }
        }
        out
    }

    fn render_pin_surface(&self, monitor_w: u32, monitor_h: u32) -> Option<(SurfaceSpec, Scene)> {
        let pin = self.pin_overlay.as_ref()?;
        let (w, h) = Self::pin_surface_size(pin, monitor_w, monitor_h);
        let border_c = ColorF::rgba(
            self.style.primary.r,
            self.style.primary.g,
            self.style.primary.b,
            0.9 * pin.opacity,
        );
        let radius = if pin.show_border { 10.0 } else { 0.0 };
        let mut ops = Vec::with_capacity(14);
        ops.push(kaze_render::PaintOp::Image {
            rect: kaze_render::Rect::new(0.0, 0.0, w as f32, h as f32),
            texture: pin.texture.clone(),
            style: kaze_render::core::styles::ImageStyle {
                fit_mode: kaze_render::core::styles::ImageFitMode::Stretch,
                opacity: pin.opacity.clamp(0.2, 1.0),
                radius,
                ..kaze_render::core::styles::ImageStyle::default()
            },
            transform: kaze_render::core::styles::Mat3::identity(),
        });
        if pin.show_border {
            ops.push(kaze_render::PaintOp::Rect {
                rect: kaze_render::Rect::new(0.0, 0.0, w as f32, h as f32),
                style: kaze_render::core::styles::RectStyle {
                    fill: kaze_render::core::styles::FillStyle::Solid(ColorF::transparent()),
                    border_color: border_c,
                    border_width: 1.5,
                    radii: kaze_render::core::styles::Radii::uniform(10.0),
                    ..kaze_render::core::styles::RectStyle::default()
                },
                transform: kaze_render::core::styles::Mat3::identity(),
            });
        }
        if pin.hovered {
            let buttons = Self::pin_toolbar_buttons(w);
            let bg_idle = ColorF::rgba(
                self.style.surface_variant.r,
                self.style.surface_variant.g,
                self.style.surface_variant.b,
                0.92,
            );
            let bg_hot = ColorF::rgba(
                self.style.primary.r,
                self.style.primary.g,
                self.style.primary.b,
                0.95,
            );
            let fg_idle =
                ColorF::rgba(self.style.text.r, self.style.text.g, self.style.text.b, 1.0);
            let fg_hot = ColorF::rgba(
                self.style.on_primary.r,
                self.style.on_primary.g,
                self.style.on_primary.b,
                1.0,
            );
            for (btn_kind, btn_rect, label) in buttons {
                let hot = pin.hover_btn == Some(btn_kind);
                ops.push(kaze_render::PaintOp::Rect {
                    rect: btn_rect,
                    style: kaze_render::core::styles::RectStyle {
                        fill: kaze_render::core::styles::FillStyle::Solid(if hot {
                            bg_hot
                        } else {
                            bg_idle
                        }),
                        border_color: border_c,
                        border_width: 1.0,
                        radii: kaze_render::core::styles::Radii::uniform(6.0),
                        ..kaze_render::core::styles::RectStyle::default()
                    },
                    transform: kaze_render::core::styles::Mat3::identity(),
                });
                ops.push(kaze_render::PaintOp::Text {
                    rect: btn_rect,
                    payload: kaze_render::scene::graph::TextPayload {
                        text: label.to_owned(),
                        font_family: String::new(),
                        font_size: 11.0,
                        font_weight: 700,
                        italic: false,
                        color: if hot { fg_hot } else { fg_idle },
                        align: kaze_render::scene::graph::TextAlign::Center,
                        wrap: kaze_render::scene::graph::TextWrap::None,
                        max_lines: 1,
                        ellipsis: false,
                        baseline_mode: kaze_render::scene::graph::TextBaselineMode::CapCentered,
                        single_pua_ink_center: false,
                    },
                    transform: kaze_render::core::styles::Mat3::identity(),
                });
            }
            if w >= 110 && h >= 72 {
                let scale_pct = (pin.scale * 100.0).round() as u32;
                let badge_text = if pin.opacity >= 0.995 {
                    format!("{scale_pct}%")
                } else {
                    let op_pct = (pin.opacity * 100.0).round() as u32;
                    format!("{scale_pct}% | {op_pct}%")
                };
                let badge_w = ((badge_text.len() as f32 * 7.0) + 14.0)
                    .clamp(44.0, (w as f32 - 16.0).max(44.0));
                let badge_h = 20.0;
                let badge_rect = kaze_render::Rect::new(
                    8.0,
                    (h as f32 - 8.0 - badge_h).max(4.0),
                    badge_w,
                    badge_h,
                );
                ops.push(kaze_render::PaintOp::Rect {
                    rect: badge_rect,
                    style: kaze_render::core::styles::RectStyle {
                        fill: kaze_render::core::styles::FillStyle::Solid(bg_idle),
                        border_color: border_c,
                        border_width: 1.0,
                        radii: kaze_render::core::styles::Radii::uniform(6.0),
                        ..kaze_render::core::styles::RectStyle::default()
                    },
                    transform: kaze_render::core::styles::Mat3::identity(),
                });
                ops.push(kaze_render::PaintOp::Text {
                    rect: badge_rect,
                    payload: kaze_render::scene::graph::TextPayload {
                        text: badge_text,
                        font_family: String::new(),
                        font_size: 10.5,
                        font_weight: 600,
                        italic: false,
                        color: fg_idle,
                        align: kaze_render::scene::graph::TextAlign::Center,
                        wrap: kaze_render::scene::graph::TextWrap::None,
                        max_lines: 1,
                        ellipsis: false,
                        baseline_mode: kaze_render::scene::graph::TextBaselineMode::CapCentered,
                        single_pua_ink_center: false,
                    },
                    transform: kaze_render::core::styles::Mat3::identity(),
                });
            }
        }
        let paint = kaze_render::scene::graph::PaintScene {
            width: w,
            height: h,
            scale: 1.0,
            ops,
        };
        Some((
            SurfaceSpec {
                id: "kaze-pin".to_owned(),
                namespace: "kaze-pin".to_owned(),
                role: LayerRole::Top,
                anchor: Anchor::TOP | Anchor::LEFT,
                width: w,
                height: h,
                exclusive_zone: -1,
                margins: (pin.y, 0, 0, pin.x),
                keyboard_mode: KeyboardMode::OnDemand,
                input_rect: None,
            },
            Scene::from_paint_scene(paint),
        ))
    }

    fn pin_screenshot_dir(&self) -> PathBuf {
        let configured = self.settings.config.shell.screenshot.directory.trim();
        if !configured.is_empty() {
            if let Some(rest) = configured.strip_prefix("~/") {
                if let Some(home) = std::env::var_os("HOME") {
                    return PathBuf::from(home).join(rest);
                }
            }
            return PathBuf::from(configured);
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Pictures/Screenshots");
        }
        PathBuf::from("/tmp")
    }

    fn spawn_pin_copy_job(&self, pin: &PinOverlayState) {
        if cfg!(test) {
            return;
        }
        let w = pin.texture.width;
        let h = pin.texture.height;
        let pixels = Arc::clone(&pin.texture.pixels);
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-pin-copy".to_owned())
            .spawn(move || {
                if let Some(img) = kaze_capture::ScreencopyImage::from_raw(w, h, (*pixels).clone())
                {
                    let mut png = Vec::new();
                    if kaze_capture::screenshot_image::encode(
                        &img,
                        kaze_capture::screenshot_image::ScreenshotFormat::Png,
                        90,
                        &mut png,
                    )
                    .is_ok()
                    {
                        let _ = tx.send(CaptureJobResult::PinPngCopied(png));
                        if let Some(wake) = wakeup {
                            wake();
                        }
                    }
                }
            });
    }

    fn spawn_pin_save_job(&self, pin: &PinOverlayState) {
        if cfg!(test) {
            return;
        }
        let w = pin.texture.width;
        let h = pin.texture.height;
        let pixels = Arc::clone(&pin.texture.pixels);
        let dir = self.pin_screenshot_dir();
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let _ = std::thread::Builder::new()
            .name("kaze-pin-save".to_owned())
            .spawn(move || {
                let res = encode_and_save_pin_png(w, h, &pixels, &dir);
                let _ = tx.send(CaptureJobResult::PinSaved(res));
                if let Some(wake) = wakeup {
                    wake();
                }
            });
    }

    fn spawn_pin_ocr_job(&self, pin: &PinOverlayState) {
        if let Some(img) = kaze_capture::ScreencopyImage::from_raw(
            pin.texture.width,
            pin.texture.height,
            (*pin.texture.pixels).clone(),
        ) {
            self.spawn_capture_extract_job(img, true);
        }
    }

    fn spawn_capture_extract_job(&self, cropped: kaze_capture::ScreencopyImage, is_ocr: bool) {
        if cfg!(test) {
            return;
        }
        let tx = self.capture_job_tx.clone();
        let wakeup = self.wallpaper_scan_wakeup.clone();
        let thread_name = if is_ocr {
            "kaze-capture-ocr"
        } else {
            "kaze-capture-qr"
        };
        let _ = std::thread::Builder::new()
            .name(thread_name.to_owned())
            .spawn(move || {
                let mut png = Vec::new();
                if kaze_capture::screenshot_image::encode(
                    &cropped,
                    kaze_capture::screenshot_image::ScreenshotFormat::Png,
                    90,
                    &mut png,
                )
                .is_err()
                {
                    let err = (
                        "Capture failed".to_owned(),
                        "Could not encode selected region as PNG.".to_owned(),
                    );
                    let _ = tx.send(if is_ocr {
                        CaptureJobResult::OcrDone(Err(err))
                    } else {
                        CaptureJobResult::QrDone(Err(err))
                    });
                    if let Some(wake) = wakeup {
                        wake();
                    }
                    return;
                }
                let result = run_capture_tool_with_png(is_ocr, &png);
                let _ = tx.send(if is_ocr {
                    CaptureJobResult::OcrDone(result)
                } else {
                    CaptureJobResult::QrDone(result)
                });
                if let Some(wake) = wakeup {
                    wake();
                }
            });
    }

    fn apply_pending_pin_drag(&mut self, monitor_w: u32, monitor_h: u32) {
        let Some(pin) = self.pin_overlay.as_mut() else {
            return;
        };
        let Some(pos) = pin.pending_drag_pos.take() else {
            return;
        };
        let Some((gx, gy)) = pin.drag_grab else {
            return;
        };
        let dx = (pos.x - gx).round() as i32;
        let dy = (pos.y - gy).round() as i32;
        if dx == 0 && dy == 0 {
            return;
        }
        let (w, h) = Self::pin_surface_size(pin, monitor_w, monitor_h);
        let min_x = -(w as i32) + 48;
        let max_x = (monitor_w as i32 - 48).max(0);
        let min_y = -(h as i32) + 48;
        let max_y = (monitor_h as i32 - 48).max(0);
        pin.x = (pin.x + dx).clamp(min_x, max_x);
        pin.y = (pin.y + dy).clamp(min_y, max_y);
        self.mark_dirty("kaze-pin");
    }

    fn handle_pin_input(&mut self, event: &InputEvent) -> bool {
        let Some(pin_snapshot) = self.pin_overlay.as_ref() else {
            return false;
        };
        let (w, _) = Self::pin_surface_size(pin_snapshot, self.monitor_w, self.monitor_h);
        let buttons = Self::pin_toolbar_buttons(w);
        let hit_button = |p: Point| -> Option<PinButton> {
            buttons.iter().find_map(|(kind, r, _)| {
                (p.x >= r.x && p.x <= r.x + r.width && p.y >= r.y && p.y <= r.y + r.height)
                    .then_some(*kind)
            })
        };
        match event {
            InputEvent::Move(pos) => {
                if let Some(pin) = self.pin_overlay.as_mut() {
                    let prev_hover = pin.hovered;
                    let prev_btn = pin.hover_btn;
                    pin.hovered = true;
                    pin.hover_btn = hit_button(*pos);
                    if pin.drag_grab.is_some() {
                        pin.pending_drag_pos = Some(*pos);
                    }
                    return prev_hover != pin.hovered
                        || prev_btn != pin.hover_btn
                        || pin.drag_grab.is_some();
                }
                false
            }
            InputEvent::Leave => {
                if let Some(pin) = self.pin_overlay.as_mut() {
                    let changed = pin.hovered || pin.drag_grab.is_some() || pin.hover_btn.is_some();
                    pin.hovered = false;
                    pin.hover_btn = None;
                    pin.drag_grab = None;
                    pin.pending_drag_pos = None;
                    return changed;
                }
                false
            }
            InputEvent::Press { position, button } => {
                if *button == 3 || *button == 0x111 {
                    self.close_pin_overlay();
                    return true;
                }
                if *button == 1 || *button == 0x110 {
                    if let Some(clicked) = hit_button(*position) {
                        match clicked {
                            PinButton::Close => self.close_pin_overlay(),
                            PinButton::Copy => {
                                if let Some(pin) = self.pin_overlay.as_ref() {
                                    self.spawn_pin_copy_job(pin);
                                }
                            }
                            PinButton::Save => {
                                if let Some(pin) = self.pin_overlay.as_ref() {
                                    self.spawn_pin_save_job(pin);
                                }
                            }
                            PinButton::Ocr => {
                                if let Some(pin) = self.pin_overlay.as_ref() {
                                    self.spawn_pin_ocr_job(pin);
                                }
                            }
                        }
                        return true;
                    }
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.drag_grab = Some((position.x, position.y));
                        pin.pending_drag_pos = None;
                        return true;
                    }
                }
                false
            }
            InputEvent::Release { button, .. } => {
                if *button == 1 || *button == 0x110 {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        let was = pin.drag_grab.is_some();
                        pin.drag_grab = None;
                        pin.pending_drag_pos = None;
                        return was;
                    }
                }
                false
            }
            InputEvent::Scroll { dy, .. } => {
                if let Some(pin) = self.pin_overlay.as_mut() {
                    if self.current_modifiers.shift {
                        let step = if *dy < 0.0 { 0.08 } else { -0.08 };
                        pin.opacity = (pin.opacity + step).clamp(0.20, 1.0);
                    } else {
                        let factor = if *dy < 0.0 { 1.1 } else { 1.0 / 1.1 };
                        pin.scale = (pin.scale * factor).clamp(0.25, 4.0);
                    }
                    return true;
                }
                false
            }
            InputEvent::KeyPress { key, .. } => match key.as_str() {
                "Escape" | "q" | "Q" => {
                    self.close_pin_overlay();
                    true
                }
                "c" | "C" => {
                    if let Some(pin) = self.pin_overlay.as_ref() {
                        self.spawn_pin_copy_job(pin);
                    }
                    true
                }
                "s" | "S" => {
                    if let Some(pin) = self.pin_overlay.as_ref() {
                        self.spawn_pin_save_job(pin);
                    }
                    true
                }
                "o" | "O" => {
                    if let Some(pin) = self.pin_overlay.as_ref() {
                        self.spawn_pin_ocr_job(pin);
                    }
                    true
                }
                "b" | "B" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.show_border = !pin.show_border;
                        return true;
                    }
                    false
                }
                "0" | "1" | "KP_0" | "KP_1" => {
                    let mw = self.monitor_w;
                    let mh = self.monitor_h;
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.scale = 1.0;
                        pin.opacity = 1.0;
                        let (rw, rh) = Self::pin_surface_size(pin, mw, mh);
                        let min_x = -(rw as i32) + 48;
                        let max_x = (mw as i32 - 48).max(0);
                        let min_y = -(rh as i32) + 48;
                        let max_y = (mh as i32 - 48).max(0);
                        pin.x = pin.x.clamp(min_x, max_x);
                        pin.y = pin.y.clamp(min_y, max_y);
                        return true;
                    }
                    false
                }
                "plus" | "equal" | "KP_Add" | "+" | "=" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.scale = (pin.scale * 1.1).clamp(0.25, 4.0);
                        return true;
                    }
                    false
                }
                "minus" | "KP_Subtract" | "-" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.scale = (pin.scale / 1.1).clamp(0.25, 4.0);
                        return true;
                    }
                    false
                }
                "bracketleft" | "[" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.opacity = (pin.opacity - 0.1).clamp(0.20, 1.0);
                        return true;
                    }
                    false
                }
                "bracketright" | "]" => {
                    if let Some(pin) = self.pin_overlay.as_mut() {
                        pin.opacity = (pin.opacity + 0.1).clamp(0.20, 1.0);
                        return true;
                    }
                    false
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn handle_eyedropper_input(&mut self, output_name: Option<&str>, event: &InputEvent) -> bool {
        use kaze_capture::annotation_document::AnnotationPoint;
        use kaze_capture::ColorPickerOutcome as ScreenOutcome;

        let out_info = self.eyedropper_overlay.as_ref().and_then(|(_, map, _)| {
            output_name
                .filter(|n| !n.is_empty())
                .and_then(|n| map.iter().find(|(out, _, _, _)| out == n).cloned())
                .or_else(|| map.first().cloned())
        });
        if let (Some((ref mut overlay, _, reopen)), Some((_, raw_id, w, h))) =
            (self.eyedropper_overlay.as_mut(), out_info)
        {
            let oid = kaze_wayland::core_wl::wayland_connection::OutputId(raw_id);
            let logical = (w as i32, h as i32);
            let outcome = match event {
                InputEvent::Move(pos) => {
                    if overlay.handle_pointer_motion(
                        oid,
                        AnnotationPoint::new(f64::from(pos.x), f64::from(pos.y)),
                        logical,
                    ) {
                        self.mark_panel_dirty();
                        return true;
                    }
                    None
                }
                InputEvent::Scroll { dy, .. } => {
                    if overlay.handle_scroll(*dy) {
                        self.mark_panel_dirty();
                        return true;
                    }
                    None
                }
                InputEvent::Press { position, button } => overlay.handle_pointer_press(
                    oid,
                    AnnotationPoint::new(f64::from(position.x), f64::from(position.y)),
                    logical,
                    *button == 3 || *button == 0x111,
                ),
                InputEvent::KeyPress { key, modifiers } => {
                    let res = overlay.handle_key(key, modifiers.shift);
                    if res.is_none() {
                        self.mark_panel_dirty();
                        return true;
                    }
                    res
                }
                _ => None,
            };
            if let Some(outcome) = outcome {
                let active_format = overlay.format();
                let should_reopen = *reopen;
                self.eyedropper_overlay = None;
                match outcome {
                    ScreenOutcome::Picked(picked) => {
                        let copied = picked.format(active_format);
                        let col = ColorF::rgba(
                            f32::from(picked.r) / 255.0,
                            f32::from(picked.g) / 255.0,
                            f32::from(picked.b) / 255.0,
                            1.0,
                        );
                        self.color_picker_state.apply_eyedropper_sample(col, true);
                        self.pending_clipboard_ops
                            .push(PendingClipboardOp::CopyText(copied.clone()));
                        spawn_detached_wl_copy_text(copied.clone());
                        self.clipboard.entries.insert(
                            0,
                            ClipboardEntry {
                                text: copied.clone(),
                                pinned: false,
                            },
                        );
                        self.push_transient_notification(
                            9965,
                            "Color Picker".to_owned(),
                            "Color copied".to_owned(),
                            copied,
                            Duration::from_secs(3),
                        );
                        if should_reopen {
                            self.panel_manager
                                .open(PanelId::Custom("color-picker".into()));
                        } else {
                            self.panel_manager.close();
                        }
                    }
                    ScreenOutcome::Cancelled => {
                        if should_reopen {
                            self.panel_manager
                                .open(PanelId::Custom("color-picker".into()));
                        } else {
                            self.panel_manager.close();
                        }
                    }
                }
                self.mark_panel_dirty();
                return true;
            }
        }
        false
    }

    fn handle_region_capture_input(
        &mut self,
        output_name: Option<&str>,
        event: &InputEvent,
    ) -> bool {
        use kaze_capture::annotation_document::AnnotationPoint as CapPoint;
        use kaze_capture::screenshot_geometry::LogicalRect as CapRect;

        let (ox, oy, ow, oh) =
            self.output_rect_for_name(output_name, self.monitor_w, self.monitor_h);
        let handled_outcome = if let Some((ref mut overlay, _, _)) = self.region_overlay {
            let out_rect = CapRect {
                x: ox,
                y: oy,
                width: ow as i32,
                height: oh as i32,
            };
            let oid = kaze_wayland::core_wl::wayland_connection::OutputId(1);
            match event {
                InputEvent::Press { position, button } => overlay.press_in_output(
                    oid,
                    out_rect,
                    CapPoint::new(f64::from(position.x), f64::from(position.y)),
                    *button == 3 || *button == 0x111,
                    false,
                    false,
                ),
                InputEvent::Move(position) => {
                    overlay.motion_in_output(
                        out_rect,
                        CapPoint::new(f64::from(position.x), f64::from(position.y)),
                    );
                    self.mark_panel_dirty();
                    return true;
                }
                InputEvent::Release { .. } => overlay.release(),
                InputEvent::KeyPress { key, modifiers } => {
                    overlay.handle_key(key, modifiers.control, false)
                }
                _ => None,
            }
        } else {
            None
        };
        if let Some(outcome) = handled_outcome {
            let frozen = self.region_overlay.take().and_then(|(_, img, _)| img);
            self.panel_manager.close();
            self.finish_region_outcome(outcome, frozen);
            self.mark_panel_dirty();
            return true;
        }
        if matches!(event, InputEvent::Press { .. } | InputEvent::Release { .. }) {
            self.mark_panel_dirty();
            return true;
        }
        false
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
        SettingsTab::Bar | SettingsTab::Widgets => parity_session::SETTINGS_BAR_TAB,
        SettingsTab::Dock => 3,
        SettingsTab::Panels | SettingsTab::Launcher | SettingsTab::ControlCenter => 4,
        SettingsTab::Notifications => 5,
        SettingsTab::LockScreen | SettingsTab::Idle => 7,
        SettingsTab::Shortcuts | SettingsTab::General | SettingsTab::About => 9,
        SettingsTab::Plugins => parity_session::SETTINGS_PLUGINS_TAB,
        _ => 9,
    }
}

fn resolve_settings_context(raw: &str) -> Option<(usize, usize)> {
    let section = raw.split(':').next().unwrap_or(raw).trim();
    let norm: String = section
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect();
    match norm.as_str() {
        "appearance" | "theme" => Some((0, 0)),
        "interface" => Some((0, 1)),
        "motion" => Some((0, 2)),
        "borders" | "effects" => Some((0, 3)),
        "accessibility" => Some((0, 4)),
        "wallpaper" | "wallpapers" | "templates" | "template" => Some((1, 0)),
        "bar" | "bars" | "widgets" | "widget" => Some((parity_session::SETTINGS_BAR_TAB, 0)),
        "dock" | "desktop" | "canvas" => Some((3, 0)),
        "panels" | "panel" | "island" | "launcher" | "controlcenter" | "cc" => Some((4, 0)),
        "notifications" | "notification" | "osd" => Some((5, 0)),
        "display" | "nightlight" | "power" => Some((6, 0)),
        "lockscreen" | "lock" | "idle" | "session" => Some((7, 0)),
        "screenshot" | "capture" | "clipboard" => Some((8, 0)),
        "system" | "general" | "shell" | "services" | "service" | "keybinds" | "shortcuts"
        | "calendar" | "privacy" | "security" => Some((9, 0)),
        "hooks" | "hook" => Some((parity_session::SETTINGS_HOOKS_TAB, 0)),
        "plugins" | "plugin" => Some((parity_session::SETTINGS_PLUGINS_TAB, 0)),
        _ => None,
    }
}

impl ShellGuiState {
    fn settings_window_dims(&self) -> (u32, u32) {
        self.settings_window_size.unwrap_or_else(|| {
            parity_session::settings_window_size(self.monitor_w.max(640), self.monitor_h.max(480))
        })
    }

    fn settings_content_extent(&self) -> f32 {
        let (w, h) = self.settings_window_dims();
        let active_tab = self.settings.active_tab();
        let page = self.settings_page.filter(|(tab, _)| *tab == active_tab);
        let overridden_refs: Vec<&str> = self
            .settings_overridden_paths
            .iter()
            .map(String::as_str)
            .collect();
        let state = SettingsParity {
            tab: page.map_or_else(|| settings_page(active_tab), |(_, index)| index),
            active_subtab: if page.is_some() {
                self.settings_subtab
            } else {
                0
            },
            expanded_groups: self.settings_expanded_groups.as_deref(),
            query: self.settings.query(),
            advanced: self.settings_advanced,
            overridden_only: self.settings_overridden_only,
            overridden_paths: &overridden_refs,
            search_focused: self.settings_focus.as_deref() == Some("search"),
            focused_hit: self.settings_focus.as_deref(),
            hovered_hit: self.panel_hover.as_deref(),
            content_scroll: self.settings_scroll,
            sidebar_scroll: self.settings_sidebar_scroll,
        };
        let subview = match self.settings_subview {
            1 => parity_session::SettingsSubview::PaletteInspector,
            2 => parity_session::SettingsSubview::Hooks,
            3 => parity_session::SettingsSubview::Plugins,
            4 => self
                .settings_target_widget
                .as_deref()
                .map_or(parity_session::SettingsSubview::None, |w_name| {
                    parity_session::SettingsSubview::WidgetInspector(w_name)
                }),
            _ => parity_session::SettingsSubview::None,
        };
        let extras = parity_session::SettingsParityExtras {
            subview,
            ..parity_session::SettingsParityExtras::default()
        };
        parity_session::settings_content_extent(&self.settings.config, &state, &extras, w, h)
    }

    fn settings_content_max_scroll(&self) -> f32 {
        let (_, h) = self.settings_window_dims();
        let active_tab = self.settings.active_tab();
        let page = self.settings_page.filter(|(tab, _)| *tab == active_tab);
        let tab = page.map_or_else(|| settings_page(active_tab), |(_, index)| index);
        let subtabs =
            tab == 0 && self.settings.query().trim().is_empty() && self.settings_subview == 0;
        let vp_y = if subtabs { 166.0 } else { 122.0 };
        let vp_h = ((h as f32) - vp_y - 12.0).max(160.0);
        (self.settings_content_extent() - vp_h).max(0.0)
    }

    fn settings_sidebar_max_scroll(&self) -> f32 {
        let (_, h) = self.settings_window_dims();
        let vp_h = ((h as f32) - 61.0 - 16.0).max(144.0);
        (parity_session::settings_sidebar_extent() - vp_h).max(0.0)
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

fn resolve_uid_username(uid: u32) -> String {
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0u8; 1024];
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let rc = unsafe {
        libc::getpwuid_r(
            uid,
            &mut pwd,
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut result,
        )
    };
    if rc == 0 && !result.is_null() && !pwd.pw_name.is_null() {
        let name = unsafe { std::ffi::CStr::from_ptr(pwd.pw_name) }
            .to_string_lossy()
            .into_owned();
        if !name.is_empty() {
            return name;
        }
    }
    format!("uid:{uid}")
}

fn parse_percent_strict(arg: &str) -> Option<u8> {
    let cleaned = arg.trim().trim_end_matches('%');
    let value = cleaned.parse::<f32>().ok()?;
    if !value.is_finite() {
        return None;
    }
    if value <= 1.0 && cleaned.contains('.') {
        Some((value.clamp(0.0, 1.0) * 100.0).round() as u8)
    } else {
        Some(value.clamp(0.0, 100.0).round() as u8)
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

fn distinct_disk_mounts() -> Vec<&'static str> {
    use std::os::unix::fs::MetadataExt;
    let mut mounts = vec!["/"];
    let root_dev = std::fs::metadata("/").ok().map(|m| m.dev());
    if let Ok(home_meta) = std::fs::metadata("/home") {
        if root_dev != Some(home_meta.dev()) {
            mounts.push("/home");
        }
    }
    mounts
}

fn read_proc_total_cpu_ticks() -> u64 {
    let Ok(stat) = fs::read_to_string("/proc/stat") else {
        return 0;
    };
    let Some(first) = stat.lines().next() else {
        return 0;
    };
    first
        .split_whitespace()
        .skip(1)
        .filter_map(|part| part.parse::<u64>().ok())
        .sum()
}

fn parse_proc_stat_line(line: &str) -> Option<(String, u64, u64)> {
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    if close <= open {
        return None;
    }
    let name = line[open + 1..close].to_owned();
    let rest = line.get(close + 1..)?;
    let mut fields = rest.split_whitespace();
    let utime = fields.nth(11)?.parse::<u64>().ok()?;
    let stime = fields.next()?.parse::<u64>().ok()?;
    let rss = fields.nth(8)?.parse::<i64>().ok()?.max(0) as u64;
    Some((name, utime.saturating_add(stime), rss))
}

fn apply_system_stats(state: &mut ShellGuiState, monitor: &SystemMonitorService) {
    let stats = monitor.latest();
    let cpu = stats.cpu_usage_percent.round() as f32;
    let ram = stats.ram_usage_percent.round() as f32;
    state.cpu_percent = cpu;
    state.ram_percent = ram;
    state.cpu_cores = stats
        .cpu_core_usage_percent
        .iter()
        .map(|v| *v as f32)
        .collect();
    state.cpu_history.push_back(cpu);
    while state.cpu_history.len() > 32 {
        state.cpu_history.pop_front();
    }
    state.ram_history.push_back(ram);
    while state.ram_history.len() > 32 {
        state.ram_history.pop_front();
    }
    state.gpu_percent = stats.gpu_usage_percent.map(|v| v as f32);
    if let Some(gpu) = state.gpu_percent {
        state.gpu_history.push_back(gpu);
        while state.gpu_history.len() > 32 {
            state.gpu_history.pop_front();
        }
    }
    state.gpu_temp_c = stats.gpu_temp_c.map(|v| v as f32);
    state.gpu_vram_detail = match (stats.gpu_vram_used_bytes, stats.gpu_vram_total_bytes) {
        (Some(used), Some(total)) if total > 0 => format!(
            "{:.1}/{:.1} GB",
            used as f64 / 1_073_741_824.0,
            total as f64 / 1_073_741_824.0
        ),
        _ => String::new(),
    };
    state.cpu_temp_c = stats.cpu_temp_c.map(|v| v as f32);
    state.cpu_freq_ghz = (stats.cpu_freq_mhz > 0.0).then(|| (stats.cpu_freq_mhz / 1000.0) as f32);
    state.ram_detail = if stats.ram_total_mb > 0 {
        format!(
            "{:.1}/{:.1} GB",
            stats.ram_used_mb as f64 / 1024.0,
            stats.ram_total_mb as f64 / 1024.0
        )
    } else {
        String::new()
    };
    state.swap_percent = (stats.swap_total_mb > 0)
        .then(|| (stats.swap_used_mb as f32 / stats.swap_total_mb as f32) * 100.0);
    state.load_avg = format!(
        "{:.2}  {:.2}  {:.2}",
        stats.load_avg[0], stats.load_avg[1], stats.load_avg[2]
    );
    state.net_rx_rate = format_rate_bps(stats.net_rx_bytes_per_sec);
    state.net_tx_rate = format_rate_bps(stats.net_tx_bytes_per_sec);
    let mut disks = Vec::new();
    for mount in distinct_disk_mounts() {
        let p = Path::new(mount);
        if let Some(d) = monitor.disk_stats(p) {
            let total_gb = d.total_bytes as f64 / 1_073_741_824.0;
            let free_gb = d.available_bytes as f64 / 1_073_741_824.0;
            let used_gb = (total_gb - free_gb).max(0.0);
            disks.push((
                mount.to_owned(),
                d.usage_percent,
                format!("{used_gb:.1} / {total_gb:.1} GB"),
            ));
        }
    }
    state.sys_disks = disks;
    if state.panel_manager.active() == Some(&PanelId::ControlCenter)
        && state.control_center.active_tab == ControlCenterTab::System
    {
        state.sample_top_processes();
    }
    state.mark_bar_dirty();
    state.mark_desktop_widgets_dirty();
    if state.panel_manager.active() == Some(&PanelId::ControlCenter) {
        state.mark_panel_dirty();
    }
}

fn is_hyprland_compositor() -> bool {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|v| !v.is_empty()) {
        return true;
    }
    std::env::var("XDG_CURRENT_DESKTOP")
        .map(|d| d.to_ascii_lowercase().contains("hyprland"))
        .unwrap_or(false)
}

fn json_hex_rgb(obj: &serde_json::Value, keys: &[&str], fallback: [f32; 3]) -> [f32; 3] {
    for key in keys {
        if let Some(hex) = obj.get(*key).and_then(|v| v.as_str()) {
            let clean = hex.trim().trim_start_matches('#');
            if clean.len() == 6 {
                if let (Ok(r), Ok(g), Ok(b)) = (
                    u8::from_str_radix(&clean[0..2], 16),
                    u8::from_str_radix(&clean[2..4], 16),
                    u8::from_str_radix(&clean[4..6], 16),
                ) {
                    return [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
                }
            }
        }
    }
    fallback
}

fn parse_keybind_list_line(line: &str) -> Option<(String, String, String)> {
    let trimmed = line.trim();
    if !trimmed.starts_with('[') {
        return None;
    }
    let close = trimmed.find(']')?;
    let group = trimmed[1..close].trim().to_owned();
    let rest = trimmed[close + 1..].trim_start();
    let split_at = rest.find("  ")?;
    let chord = rest[..split_at].trim().to_owned();
    let desc = rest[split_at..].trim().to_owned();
    if group.is_empty() || chord.is_empty() || desc.is_empty() {
        return None;
    }
    Some((group, chord, desc))
}

fn is_valid_vm_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return false;
    }
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

fn is_valid_snapshot_name(tag: &str) -> bool {
    let bytes = tag.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 || bytes[0] == b'-' {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'_' | b'-'))
}

fn is_supported_vm_distro(distro: &str) -> bool {
    matches!(distro, "alpine" | "arch" | "debian" | "ubuntu" | "fedora")
}

fn panel_keyboard_mode(panel: &PanelId) -> KeyboardMode {
    match panel {
        PanelId::Launcher | PanelId::Clipboard | PanelId::Switcher | PanelId::Overview => {
            KeyboardMode::Exclusive
        }
        PanelId::Custom(name)
            if matches!(
                name.as_str(),
                "session"
                    | "polkit"
                    | "confirm"
                    | "annotate"
                    | "eyedropper"
                    | "region-capture"
                    | "theme-hub"
                    | "keybinds"
                    | "vm"
            ) =>
        {
            KeyboardMode::Exclusive
        }
        _ => KeyboardMode::OnDemand,
    }
}

fn resolve_panel_keyboard_mode(
    panel: &PanelId,
    use_focus_grab: bool,
    relaxed: bool,
) -> KeyboardMode {
    if use_focus_grab && !relaxed && !matches!(panel, PanelId::Custom(name) if name == "settings") {
        KeyboardMode::Exclusive
    } else {
        panel_keyboard_mode(panel)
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

fn setup_complete_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("kaze-shell/.setup-complete"));
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|home| PathBuf::from(home).join(".config/kaze-shell/.setup-complete"))
}

fn mark_setup_complete() {
    if let Some(path) = setup_complete_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, b"1\n");
    }
}

fn desktop_dirs_latest_mtime(sources: &DesktopSources) -> Option<SystemTime> {
    sources
        .user_data
        .iter()
        .chain(sources.data_dirs.iter())
        .filter_map(|dir| fs::metadata(dir.join("applications")).ok()?.modified().ok())
        .max()
}

fn launcher_grid_columns(config: &kaze_config::config_types::Config) -> usize {
    if config.shell.launcher.layout == kaze_config::config_types::LauncherLayout::Full
        && config.shell.launcher.app_grid
    {
        5
    } else {
        1
    }
}

fn min_brightness_percent(cfg: &kaze_config::config_types::BrightnessConfig) -> u8 {
    let raw = cfg.minimum_brightness;
    let pct = if raw <= 1.0 && raw > 0.0 {
        (raw * 100.0).round() as u8
    } else {
        raw.round().clamp(1.0, 100.0) as u8
    };
    pct.clamp(1, 100)
}

fn clipboard_store_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("kaze-shell/clipboard.json"));
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|home| PathBuf::from(home).join(".local/state/kaze-shell/clipboard.json"))
}

fn notification_history_store_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("kaze-shell/notification-history.json"));
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|home| PathBuf::from(home).join(".local/state/kaze-shell/notification-history.json"))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum FocusTimerState {
    #[default]
    Idle,
    Running {
        deadline: Instant,
        total_secs: u64,
        label: String,
        dnd_restore_off: bool,
        last_displayed_secs: u64,
    },
    Paused {
        remaining: Duration,
        total_secs: u64,
        label: String,
        dnd_restore_off: bool,
    },
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn sanitize_short_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn parse_island_activity_view(id: &str, raw: &str) -> kaze_shell_bar::widget::IslandActivityView {
    let mut view = kaze_shell_bar::widget::IslandActivityView {
        id: id.to_owned(),
        ..kaze_shell_bar::widget::IslandActivityView::default()
    };
    if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(raw) {
        if let Some(label) = map
            .get("label")
            .or_else(|| map.get("title"))
            .and_then(serde_json::Value::as_str)
        {
            view.label = sanitize_short_text(label, 32);
        }
        if let Some(mode) = map.get("mode").and_then(serde_json::Value::as_str) {
            view.mode = sanitize_short_text(mode, 24);
        }
        if let Some(ws) = map.get("ws").and_then(serde_json::Value::as_i64) {
            view.detail = format!("WS {ws}");
        } else if let Some(out) = map.get("output").and_then(serde_json::Value::as_str) {
            view.detail = sanitize_short_text(out, 24);
        } else if let Some(names) = map.get("names").and_then(serde_json::Value::as_array) {
            let joined: Vec<String> = names
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(|s| sanitize_short_text(s, 20))
                .filter(|s| !s.is_empty())
                .take(4)
                .collect();
            view.detail = joined.join(", ");
        }
        view.gif = map
            .get("gif")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        view.count = map
            .get("count")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;
    } else if !raw.trim().is_empty() && !raw.trim_start().starts_with(['{', '[']) {
        view.label = sanitize_short_text(raw, 24);
    }
    view
}

fn layout_state_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local/state"))
        })?;
    Some(base.join("kaze/layout-state.toml"))
}

fn load_layout_state_preset() -> Option<String> {
    let path = layout_state_path()?;
    let raw = std::fs::read_to_string(path).ok()?;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("preset") {
            let val = rest
                .trim_start()
                .strip_prefix('=')?
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            if let Some(canonical) = crate::application_ipc::canonical_layout_preset(val) {
                return Some(canonical.to_owned());
            }
        }
    }
    None
}

fn save_layout_state_preset(preset: &str) {
    let Some(path) = layout_state_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("toml.{}.tmp", std::process::id()));
    let body = format!("preset = \"{preset}\"\n");
    if std::fs::write(&tmp, body).is_ok() {
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn render_submap_hud_scene(style: &ThemeStyle, submap: &str, ui_scale: f32) -> (u32, u32, Scene) {
    let scale = ui_scale.clamp(0.75, 2.0);
    let label = match submap.to_ascii_lowercase().as_str() {
        "passthrough" => "PASSTHROUGH  [Super+Esc to exit]".to_owned(),
        "resize" => "RESIZE  [HJKL / Arrows, Esc to exit]".to_owned(),
        _ => format!("MODE: {}  [Esc to exit]", submap.to_ascii_uppercase()),
    };
    let font_size = (12.0 * scale).round();
    let char_w = (font_size * 0.62).max(6.0);
    let pad_x = (16.0 * scale).round();
    let pad_y = (8.0 * scale).round();
    let width =
        ((label.chars().count() as f32 * char_w + pad_x * 2.0).ceil() as u32).clamp(160, 520);
    let height = ((font_size + pad_y * 2.0).ceil() as u32).clamp(30, 56);
    let mut scene = Scene::new(width, height);
    let radius = kaze_render::core::CornerRadius::uniform((height as f32 * 0.5).min(18.0));
    let f2u = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let bg = Color::rgba(
        f2u(style.surface_variant.r),
        f2u(style.surface_variant.g),
        f2u(style.surface_variant.b),
        f2u(style.surface_variant.a),
    );
    let border = Color::rgba(
        f2u(style.primary.r),
        f2u(style.primary.g),
        f2u(style.primary.b),
        f2u(style.primary.a),
    );
    let fg = Color::rgba(
        f2u(style.text.r),
        f2u(style.text.g),
        f2u(style.text.b),
        f2u(style.text.a),
    );
    let full = kaze_render::Rect::new(0.0, 0.0, width as f32, height as f32);
    scene.push(kaze_render::RenderCommand::RoundedRect {
        rect: full,
        radius,
        color: bg,
    });
    scene.push(kaze_render::RenderCommand::Border {
        rect: full,
        radius,
        color: border,
        width: 1.5,
    });
    scene.push(kaze_render::RenderCommand::Text {
        position: kaze_render::core::Point::new(pad_x, pad_y),
        text: label,
        color: fg,
        size: font_size,
    });
    (width, height, scene)
}

fn load_keybinds_items() -> Vec<(String, String, String)> {
    let mut bins: Vec<PathBuf> = vec![PathBuf::from("kaze-keys")];
    if let Some(home) = std::env::var_os("HOME") {
        bins.push(PathBuf::from(home).join(".local/bin/kaze-keys"));
    }
    for bin in bins {
        let mut cmd = std::process::Command::new(&bin);
        cmd.arg("--list");
        if let Ok(out) =
            crate::live_features::command_output_bounded(&mut cmd, Duration::from_millis(800))
        {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let items: Vec<(String, String, String)> =
                    stdout.lines().filter_map(parse_keybind_list_line).collect();
                if !items.is_empty() {
                    return items;
                }
            }
        }
    }
    Vec::new()
}

fn wait_child_bounded(child: &mut std::process::Child, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        }
    }
}

fn spawn_detached_wl_copy_text(text: String) {
    if cfg!(test) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("kaze-wl-copy".to_owned())
        .spawn(move || {
            use std::io::Write;
            if let Ok(mut child) = std::process::Command::new("wl-copy")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                wait_child_bounded(&mut child, Duration::from_secs(2));
            }
        });
}

fn spawn_detached_wl_copy_png(png: Vec<u8>) {
    if cfg!(test) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("kaze-wl-copy-png".to_owned())
        .spawn(move || {
            use std::io::Write;
            if let Ok(mut child) = std::process::Command::new("wl-copy")
                .args(["--type", "image/png"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(&png);
                }
                wait_child_bounded(&mut child, Duration::from_secs(2));
            }
        });
}

fn spawn_detached_wl_copy_clear() {
    if cfg!(test) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("kaze-wl-clear".to_owned())
        .spawn(|| {
            if let Ok(mut child) = std::process::Command::new("wl-copy")
                .arg("--clear")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                wait_child_bounded(&mut child, Duration::from_secs(2));
            }
        });
}

fn encode_and_save_pin_png(w: u32, h: u32, pixels: &[u8], dir: &Path) -> Result<String, String> {
    static PIN_SAVE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

    let img = kaze_capture::ScreencopyImage::from_raw(w, h, pixels.to_vec())
        .ok_or_else(|| "Invalid pinned image buffer".to_owned())?;
    let mut png = Vec::new();
    kaze_capture::screenshot_image::encode(
        &img,
        kaze_capture::screenshot_image::ScreenshotFormat::Png,
        90,
        &mut png,
    )
    .map_err(|e| format!("PNG encode failed: {e}"))?;
    fs::create_dir_all(dir).map_err(|e| format!("Could not create directory: {e}"))?;
    let stamp = format_local_time("%Y%m%d-%H%M%S");
    let pid = std::process::id();
    let seq = PIN_SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut candidate = dir.join(format!("pin-{stamp}.png"));
    if candidate.exists() {
        candidate = dir.join(format!("pin-{stamp}-{seq}.png"));
        let mut extra = 1u32;
        while candidate.exists() {
            candidate = dir.join(format!("pin-{stamp}-{seq}-{extra}.png"));
            extra = extra.saturating_add(1);
        }
    }
    let tmp = dir.join(format!(".pin-{stamp}-{pid}-{seq}.tmp"));
    fs::write(&tmp, &png).map_err(|e| format!("Write failed: {e}"))?;
    if let Err(err) = fs::rename(&tmp, &candidate) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Rename failed: {err}"));
    }
    Ok(candidate.to_string_lossy().into_owned())
}

fn run_capture_tool_with_png(is_ocr: bool, png: &[u8]) -> Result<String, (String, String)> {
    use std::io::{Read, Write};

    let (bin, args): (&str, &[&str]) = if is_ocr {
        ("tesseract", &["stdin", "stdout"])
    } else {
        ("zbarimg", &["--quiet", "--raw", "-"])
    };
    let mut child = match std::process::Command::new(bin)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(if is_ocr {
                (
                    "OCR unavailable".to_owned(),
                    "Install tesseract and language data to extract text.".to_owned(),
                )
            } else {
                (
                    "QR decoder unavailable".to_owned(),
                    "Install zbar (zbarimg) to decode QR codes.".to_owned(),
                )
            });
        }
        Err(err) => {
            return Err(("Capture tool failed".to_owned(), err.to_string()));
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(png);
    }
    let stdout_handle = child.stdout.take().map(|stdout| {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let _ = stdout.take(1024 * 1024).read_to_end(&mut out);
            out
        })
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break None,
        }
    };
    let bytes = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let Some(status) = status else {
        return Err((
            "Capture tool timed out".to_owned(),
            format!("{bin} did not finish within 15s."),
        ));
    };
    let text = String::from_utf8_lossy(&bytes).trim().to_owned();
    if !status.success() || text.is_empty() {
        return Err(if is_ocr {
            (
                "No text detected".to_owned(),
                "Tesseract could not extract text from selection.".to_owned(),
            )
        } else {
            (
                "No QR code found".to_owned(),
                "No readable QR or barcode in selected region.".to_owned(),
            )
        });
    }
    Ok(text)
}

type ImeCursorRect = (i32, i32, i32, i32);

fn is_glidable_panel_hit(hit: &HitRegion) -> bool {
    let id = hit.id.as_str();
    if id.is_empty()
        || id.contains("scrollbar")
        || id.ends_with("-scroll")
        || id.starts_with("slider:")
        || id.starts_with("text:")
        || matches!(
            id,
            "search"
                | "input"
                | "filter"
                | "password"
                | "hex"
                | "network-identity-input"
                | "network-password-input"
                | "bluetooth-pair-input"
                | "notification-reply-input"
        )
    {
        return false;
    }
    !(hit.rect.width > 520.0 && hit.rect.height > 180.0)
}
