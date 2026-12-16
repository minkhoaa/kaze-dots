use crate::{
    draw_bridge::ui_draw_list_to_scene,
    focus_grab::{
        hyprland_focus_grab_manager_v1::HyprlandFocusGrabManagerV1,
        hyprland_focus_grab_v1::{self, HyprlandFocusGrabV1},
    },
    layer_spec::{Anchor, KeyboardMode, LayerRole, SurfaceSpec},
    shm_pool::{ShmSlot, MAX_SLOTS_PER_SURFACE, MAX_TOTAL_SHM_BYTES},
};
use kaze_core::core::{
    input::shortcut_keysym::{latin_shortcut_keysym, Keymap as ShortcutKeymap},
    poll_source::{PollFd, PollSource},
};
use kaze_render::Scene;
use kaze_ui::{
    geometry::Point,
    input::{InputEvent, Modifiers, TextEvent},
    ThemeStyle, UiRoot,
};
use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    fs::File,
    os::fd::{AsRawFd, OwnedFd, RawFd},
    os::unix::fs::FileExt,
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};
use wayland_client::{
    backend::ObjectId,
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_keyboard::{self, WlKeyboard},
        wl_output::{self, WlOutput},
        wl_pointer::{self, WlPointer},
        wl_region::WlRegion,
        wl_registry,
        wl_seat::{self, WlSeat},
        wl_shm::{Format, WlShm},
        wl_shm_pool::WlShmPool,
        wl_surface::{self, WlSurface},
        wl_touch::{self, WlTouch},
    },
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::{self, ExtBackgroundEffectManagerV1},
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1::{self, ExtSessionLockManagerV1},
    ext_session_lock_surface_v1::{self, ExtSessionLockSurfaceV1},
    ext_session_lock_v1::{self, ExtSessionLockV1},
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape as WpCursorShape, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3::ZwpTextInputManagerV3,
    zwp_text_input_v3::{self, ContentHint, ContentPurpose, ZwpTextInputV3},
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};
use wayland_protocols::xdg::shell::client::{
    xdg_popup::{self, XdgPopup},
    xdg_positioner::{self, XdgPositioner},
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};
use wayland_protocols::xdg::xdg_output::zv1::client::{
    zxdg_output_manager_v1::ZxdgOutputManagerV1,
    zxdg_output_v1::{self, ZxdgOutputV1},
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{self, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, ZwlrLayerSurfaceV1},
};
use xkbcommon::xkb;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorShape {
    #[default]
    Default,
    Pointer,
    Text,
    Grab,
    Grabbing,
    Crosshair,
    Move,
    NwseResize,
    NeswResize,
    EwResize,
    NsResize,
}

impl CursorShape {
    fn to_wp(self) -> WpCursorShape {
        match self {
            Self::Default => WpCursorShape::Default,
            Self::Pointer => WpCursorShape::Pointer,
            Self::Text => WpCursorShape::Text,
            Self::Grab => WpCursorShape::Grab,
            Self::Grabbing => WpCursorShape::Grabbing,
            Self::Crosshair => WpCursorShape::Crosshair,
            Self::Move => WpCursorShape::Move,
            Self::NwseResize => WpCursorShape::NwseResize,
            Self::NeswResize => WpCursorShape::NeswResize,
            Self::EwResize => WpCursorShape::EwResize,
            Self::NsResize => WpCursorShape::NsResize,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollSource {
    #[default]
    Wheel,
    Finger,
    Continuous,
    WheelTilt,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollMeta {
    pub source: ScrollSource,
    pub stop: (bool, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputMeta {
    Scroll(ScrollMeta),
    Touch,
    KeyRepeat,
}

impl InputMeta {
    pub fn scroll(self) -> Option<ScrollMeta> {
        match self {
            Self::Scroll(meta) => Some(meta),
            Self::Touch | Self::KeyRepeat => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PopupSpec {
    pub id: String,
    pub parent_id: String,
    pub is_parent_popup: bool,
    pub anchor_rect: (i32, i32, i32, i32),
    pub size: (u32, u32),
    pub anchor: u32,
    pub gravity: u32,
    pub constraint_adjustment: u32,
    pub offset: (i32, i32),
    pub grab: bool,
    pub serial: Option<u32>,
    pub reactive: bool,
}

impl PopupSpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("popup id cannot be empty".to_owned());
        }
        if self.parent_id.trim().is_empty() {
            return Err("popup parent_id cannot be empty".to_owned());
        }
        if self.size.0 == 0 || self.size.1 == 0 {
            return Err("popup size must be non-zero".to_owned());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutputInfo {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub scale: i32,
    pub x: i32,
    pub y: i32,
    pub make: String,
    pub model: String,
    pub description: String,
    pub physical_width_mm: i32,
    pub physical_height_mm: i32,
}

struct OutputState {
    info: OutputInfo,
    physical_width: u32,
    physical_height: u32,
    has_logical_size: bool,
    xdg_output: Option<ZxdgOutputV1>,
    proxy: WlOutput,
    global_name: u32,
}

impl OutputState {
    fn sync_effective_size(&mut self) {
        if !self.has_logical_size && self.physical_width > 0 && self.physical_height > 0 {
            let s = self.info.scale.max(1) as u32;
            self.info.width = (self.physical_width / s).max(1);
            self.info.height = (self.physical_height / s).max(1);
        }
    }
}

struct LockSurface {
    lock_id: String,
    surface: WlSurface,
    lock_surface: ExtSessionLockSurfaceV1,
    viewport: Option<WpViewport>,
    fractional_scale: Option<WpFractionalScaleV1>,
    fractional_scale_120: Option<u32>,
    output_id: u32,
    entered_outputs: Vec<u32>,
    width: u32,
    height: u32,
    scale: i32,
    configured: bool,
    scene: Scene,
    buffers: Vec<BufferSlot>,
    pending_redraw: bool,
    #[cfg(feature = "gpu-gles")]
    egl_window: Option<crate::egl_surface::EglWindow>,
    using_gpu: bool,
    last_buffer_size: Option<(u32, u32)>,
    frame_callback: Option<WlCallback>,
    frame_pending: bool,
    frame_ready: bool,
    sleep_frame: Option<WlCallback>,
    sleep_ready: bool,
}

impl LockSurface {
    fn request_sleep_frame(&mut self, queue: &QueueHandle<WaylandState>) {
        if !self.sleep_ready && self.sleep_frame.is_none() {
            self.sleep_frame = Some(self.surface.frame(queue, self.surface.id()));
        }
    }
}

fn all_lock_frames_ready(outputs: impl Iterator<Item = Option<(bool, bool)>>) -> bool {
    outputs.into_iter().all(|frame| frame == Some((true, true)))
}

struct LockState {
    lock: ExtSessionLockV1,
    confirmed: bool,
    surfaces: HashMap<u32, LockSurface>,
}

fn teardown_lock_surface(state: &mut WaylandState, surface: LockSurface) {
    state.surface_ids_by_object.remove(&surface.surface.id());
    if state.pointer_focus.as_deref() == Some(surface.lock_id.as_str()) {
        state.pointer_focus = None;
        state.cursor_shape = None;
        state.pending_scroll = PendingScroll::default();
    }
    if state.keyboard_focus.as_deref() == Some(surface.lock_id.as_str()) {
        state.keyboard_focus = None;
        state.compose_preedit_active = false;
        if let Some(compose) = &mut state.compose_state {
            compose.reset();
        }
    }
    if state.ime_surface.as_deref() == Some(surface.lock_id.as_str()) {
        state.ime_surface = None;
        state.ime_active_preedit = false;
        state.ime_pending_preedit = None;
        state.ime_pending_commit = None;
        state.ime_pending_delete = None;
    }
    if state
        .active_touch
        .as_ref()
        .is_some_and(|(_, sid, _)| sid == &surface.lock_id)
    {
        state.active_touch = None;
    }
    if state
        .held_key
        .as_ref()
        .is_some_and(|held| held.surface_id == surface.lock_id)
    {
        state.held_key = None;
    }
    drop(surface.frame_callback);
    #[cfg(feature = "gpu-gles")]
    if let Some(win) = surface.egl_window {
        state.destroy_egl_window(win);
    }
    if !surface.buffers.is_empty() {
        state.queue_deferred_redraws();
    }
    for slot in surface.buffers {
        slot.buffer.destroy();
    }
    if let Some(fs) = surface.fractional_scale {
        fs.destroy();
    }
    if let Some(vp) = surface.viewport {
        vp.destroy();
    }
    surface.lock_surface.destroy();
    surface.surface.destroy();
}
struct BufferSlot {
    buffer: WlBuffer,
    storage: ShmSlot,
    in_use: bool,
}

#[derive(Clone, Copy)]
enum ShmTarget<'a> {
    Surface(&'a str),
    Lock(u32),
}

fn prune_stale_buffers(buffers: &mut Vec<BufferSlot>, keep_size: Option<(u32, u32)>) {
    let mut idle = 0;
    buffers.retain(|slot| {
        if slot.in_use {
            return true;
        }
        if idle < 2 && keep_size == Some((slot.storage.width, slot.storage.height)) {
            idle += 1;
            return true;
        }
        slot.buffer.destroy();
        false
    });
}

fn compute_render_scale(
    logical_w: u32,
    logical_h: u32,
    scene: &Scene,
    use_fractional: bool,
    fractional_scale_120: Option<u32>,
    integer_scale: i32,
) -> f32 {
    let base_scale = if use_fractional {
        fractional_scale_120.map_or(integer_scale.max(1) as f32, |s| s as f32 / 120.0)
    } else {
        integer_scale.max(1) as f32
    };
    let lw = logical_w.max(1);
    let lh = logical_h.max(1);
    let sw = scene.width.max(1);
    let sh = scene.height.max(1);
    if sw == lw && sh == lh {
        return base_scale;
    }
    let sx = lw as f32 / sw as f32;
    let sy = lh as f32 / sh as f32;
    base_scale * sx.min(sy)
}
pub fn resolve_configure_size(
    width: u32,
    height: u32,
    default_width: u32,
    default_height: u32,
) -> (u32, u32) {
    (
        if width == 0 {
            default_width.max(1)
        } else {
            width
        },
        if height == 0 {
            default_height.max(1)
        } else {
            height
        },
    )
}

pub fn scaled_buffer_size(width: u32, height: u32, scale: i32) -> Option<(u32, u32)> {
    let scale = scale.max(1) as u32;
    Some((width.checked_mul(scale)?, height.checked_mul(scale)?))
}

fn output_index_by_name(outputs: &[OutputInfo], name: &str) -> Option<usize> {
    outputs.iter().position(|output| output.name == name)
}

#[derive(Clone, Copy)]
enum LockTransition {
    Locked,
    Finished,
}

fn apply_lock_transition(confirmed: &mut bool, transition: LockTransition) -> bool {
    match transition {
        LockTransition::Locked => *confirmed = true,
        LockTransition::Finished => return false,
    }
    true
}

pub fn reset_lost_capability_state(
    pointer_focus: &mut Option<String>,
    keyboard_focus: &mut Option<String>,
    repeat_rate: &mut i32,
    repeat_delay: &mut i32,
    pointer_capable: bool,
    keyboard_capable: bool,
) {
    if !pointer_capable {
        *pointer_focus = None;
    }
    if !keyboard_capable {
        *keyboard_focus = None;
        *repeat_rate = 0;
        *repeat_delay = 0;
    }
}

enum SurfaceRole {
    Layer(ZwlrLayerSurfaceV1),
    Toplevel {
        xdg_surface: XdgSurface,
        xdg_toplevel: XdgToplevel,
        pending_width: u32,
        pending_height: u32,
    },
    Popup {
        xdg_surface: XdgSurface,
        xdg_popup: XdgPopup,
        popup_spec: PopupSpec,
        pending_width: u32,
        pending_height: u32,
        configured_x: i32,
        configured_y: i32,
        reposition_token: u32,
    },
}

impl SurfaceRole {
    fn destroy(self) {
        match self {
            Self::Layer(layer) => layer.destroy(),
            Self::Toplevel {
                xdg_surface,
                xdg_toplevel,
                ..
            } => {
                xdg_toplevel.destroy();
                xdg_surface.destroy();
            }
            Self::Popup {
                xdg_surface,
                xdg_popup,
                ..
            } => {
                xdg_popup.destroy();
                xdg_surface.destroy();
            }
        }
    }
}

fn toplevel_title(id: &str) -> &'static str {
    if id.contains("settings") {
        "Kaze Settings"
    } else if id.contains("wizard") {
        "Kaze Setup"
    } else if id.contains("greeter") {
        "Kaze Greeter"
    } else {
        "Kaze Shell"
    }
}

pub fn normalize_scroll_delta(value120: i32, discrete: i32, axis_value: f64) -> f32 {
    if value120 != 0 {
        value120 as f32 / 120.0
    } else if discrete != 0 {
        discrete as f32
    } else if axis_value.is_finite() && axis_value.abs() > 1e-4 {
        (axis_value / 15.0) as f32
    } else {
        0.0
    }
}

#[derive(Clone, Debug)]
struct HeldKey {
    keycode: u32,
    surface_id: String,
    key_name: String,
    text: String,
    next_at: Instant,
}

#[derive(Default)]
struct PendingScroll {
    any: bool,
    source: ScrollSource,
    stop_x: bool,
    stop_y: bool,
    v120_x: i32,
    v120_y: i32,
    discrete_x: i32,
    discrete_y: i32,
    axis_x: f64,
    axis_y: f64,
}

impl PendingScroll {
    fn take_frame(&mut self) -> Option<(f32, f32, ScrollMeta)> {
        if !self.any {
            return None;
        }
        let dx = normalize_scroll_delta(self.v120_x, self.discrete_x, self.axis_x);
        let dy = normalize_scroll_delta(self.v120_y, self.discrete_y, self.axis_y);
        let meta = ScrollMeta {
            source: self.source,
            stop: (self.stop_x, self.stop_y),
        };
        *self = Self::default();
        if dx.abs() > 1e-4 || dy.abs() > 1e-4 || meta.stop.0 || meta.stop.1 {
            Some((dx, dy, meta))
        } else {
            None
        }
    }
}

struct XkbShortcutKeymap<'a>(&'a xkb::Keymap);

impl ShortcutKeymap for XkbShortcutKeymap<'_> {
    fn num_layouts_for_key(&self, keycode: u32) -> u32 {
        self.0.num_layouts_for_key(xkb::Keycode::new(keycode))
    }

    fn first_keysym_by_level(&self, keycode: u32, layout: u32, level: u32) -> Option<u32> {
        self.0
            .key_get_syms_by_level(xkb::Keycode::new(keycode), layout, level)
            .first()
            .map(|sym| sym.raw())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RenderBackendMode {
    #[default]
    Auto,
    Shm,
    Gpu,
}

impl RenderBackendMode {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "shm" | "software" | "cpu" => Self::Shm,
            "gpu" | "gles" | "egl" => Self::Gpu,
            _ => Self::Auto,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Shm => "shm",
            Self::Gpu => "gpu",
        }
    }

    pub fn from_env_override() -> Option<Self> {
        let raw = std::env::var("KAZE_SHELL_RENDER_BACKEND").ok()?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        Some(Self::parse(trimmed))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GpuSurfaceFilter {
    targets: Vec<String>,
}

impl Default for GpuSurfaceFilter {
    fn default() -> Self {
        Self::from_env()
    }
}

impl GpuSurfaceFilter {
    pub fn from_env() -> Self {
        match std::env::var("KAZE_SHELL_GPU_SURFACES") {
            Ok(raw) if !raw.trim().is_empty() => Self::parse(&raw),
            _ => Self {
                targets: vec!["all".to_owned()],
            },
        }
    }

    pub fn parse(raw: &str) -> Self {
        let targets = raw
            .split(',')
            .map(|item| item.trim().to_ascii_lowercase())
            .filter(|item| !item.is_empty())
            .collect();
        Self { targets }
    }

    pub fn allows(&self, surface_id: &str) -> bool {
        for target in &self.targets {
            match target.as_str() {
                "none" => return false,
                "all" => return true,
                "bar" if surface_id == "kaze-bar" || surface_id.starts_with("kaze-bar:") => {
                    return true;
                }
                "panel" if surface_id == "kaze-panel" => return true,
                "osd" if surface_id == "kaze-osd" || surface_id.starts_with("kaze-osd:") => {
                    return true;
                }
                "toast" if surface_id == "kaze-toast" || surface_id.starts_with("kaze-toast-") => {
                    return true;
                }
                "wallpaper"
                    if surface_id == "kaze-wallpaper"
                        || surface_id.starts_with("kaze-wallpaper:") =>
                {
                    return true;
                }
                "lock" | "lockscreen"
                    if surface_id == "kaze-lockscreen"
                        || surface_id.starts_with("kaze-lockscreen:") =>
                {
                    return true;
                }
                "dock" if surface_id == "kaze-dock" || surface_id.starts_with("kaze-dock:") => {
                    return true;
                }
                "greeter"
                    if surface_id == "kaze-greeter" || surface_id.starts_with("kaze-greeter:") =>
                {
                    return true;
                }
                "popup"
                    if surface_id == "kaze-tray-menu"
                        || surface_id.starts_with("kaze-tray-submenu-")
                        || surface_id == "kaze-tooltip" =>
                {
                    return true;
                }
                "widgets" if surface_id == "kaze-desktop-widgets" => return true,
                exact if exact == surface_id => return true,
                _ => {}
            }
        }
        false
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RenderTelemetry {
    pub backend_mode: String,
    pub gpu_active: bool,
    pub gpu_renderer: String,
    pub gpu_surfaces: Vec<String>,
    pub shm_surfaces: Vec<String>,
    pub gpu_swaps: u64,
    pub shm_commits: u64,
    pub gpu_fallbacks: u64,
    pub last_fallback_reason: Option<String>,
    pub last_frame_us: u64,
    pub p95_frame_us: u64,
}

fn is_wallpaper_surface_id(id: &str) -> bool {
    id == "kaze-wallpaper" || id.starts_with("kaze-wallpaper:")
}

type BlurRect = (i32, i32, i32, i32, f32);
type AppliedBlurKey = (Option<BlurRect>, u32, u32);

fn idle_anchor(enabled: bool, namespace: &str) -> bool {
    enabled && matches!(namespace, "kaze-bar" | "kaze-wallpaper")
}

struct LiveSurface {
    inhibitor: Option<ZwpIdleInhibitorV1>,
    input_exclusions: Vec<(i32, i32, i32, i32)>,
    surface: WlSurface,
    role: SurfaceRole,
    viewport: Option<WpViewport>,
    fractional_scale: Option<WpFractionalScaleV1>,
    fractional_scale_120: Option<u32>,
    background_effect: Option<ExtBackgroundEffectSurfaceV1>,
    blur_enabled: bool,
    blur_rect: Option<BlurRect>,
    blur_applied: Option<AppliedBlurKey>,
    configured: bool,
    configured_width: u32,
    configured_height: u32,
    pending_configure: bool,
    pending_property_commit: bool,
    scale: i32,
    output_id: Option<u32>,
    entered_outputs: Vec<u32>,
    spec: SurfaceSpec,
    buffers: Vec<BufferSlot>,
    pending_redraw: bool,
    #[cfg(feature = "gpu-gles")]
    egl_window: Option<crate::egl_surface::EglWindow>,
    using_gpu: bool,
    last_buffer_size: Option<(u32, u32)>,
    scene: Option<Scene>,
    rendered_empty: bool,
    frame_callback: Option<WlCallback>,
    frame_pending: bool,
    frame_ready: bool,
    wants_frame: bool,
}

struct TrayFrame {
    root: ObjectId,
    output: ObjectId,
    committed: bool,
}

#[derive(Default)]
struct WaylandState {
    tray_frame: Option<TrayFrame>,
    compositor: Option<WlCompositor>,
    shm: Option<WlShm>,
    layer_shell: Option<ZwlrLayerShellV1>,
    idle_manager: Option<(u32, ZwpIdleInhibitManagerV1)>,
    idle_inhibited: bool,
    xdg_wm_base: Option<XdgWmBase>,
    viewporter: Option<WpViewporter>,
    fractional_scale_manager: Option<WpFractionalScaleManagerV1>,
    xdg_output_manager: Option<ZxdgOutputManagerV1>,
    cursor_shape_manager: Option<WpCursorShapeManagerV1>,
    cursor_shape_device: Option<WpCursorShapeDeviceV1>,
    background_effect_manager: Option<ExtBackgroundEffectManagerV1>,
    supports_blur: bool,
    focus_grab_manager: Option<HyprlandFocusGrabManagerV1>,
    focus_grab: Option<HyprlandFocusGrabV1>,
    focus_grab_ids: Vec<String>,
    focus_grab_objects: Vec<ObjectId>,
    focus_grab_cleared: bool,
    text_input_manager: Option<ZwpTextInputManagerV3>,
    text_input: Option<ZwpTextInputV3>,
    ime_surface: Option<String>,
    ime_enabled: bool,
    ime_password: bool,
    ime_cursor_rect: Option<(i32, i32, i32, i32)>,
    ime_surrounding_text: String,
    ime_surrounding_cursor: i32,
    ime_surrounding_anchor: i32,
    ime_pending_preedit: Option<(String, i32, i32)>,
    ime_pending_commit: Option<String>,
    ime_pending_delete: Option<(u32, u32)>,
    ime_active_preedit: bool,
    lock_manager: Option<ExtSessionLockManagerV1>,
    lock_state: Option<LockState>,
    lock_finished: bool,
    outputs_changed: bool,
    seat: Option<WlSeat>,
    seat_global_name: Option<u32>,
    pointer: Option<WlPointer>,
    keyboard: Option<WlKeyboard>,
    touch: Option<WlTouch>,
    active_touch: Option<(i32, String, Point)>,
    outputs: HashMap<u32, OutputState>,
    surfaces: HashMap<String, LiveSurface>,
    surface_ids_by_object: HashMap<ObjectId, String>,
    closed_toplevels: Vec<String>,
    dismissed_popups: Vec<String>,
    pointer_focus: Option<String>,
    pointer_pos: (f32, f32),
    pointer_enter_serial: u32,
    last_pointer_press_serial: u32,
    last_keyboard_key_serial: u32,
    last_touch_down_serial: u32,
    last_input_serial: u32,
    cursor_shape: Option<CursorShape>,
    pending_scroll: PendingScroll,
    keyboard_focus: Option<String>,
    input_events: Vec<(String, InputEvent, Option<InputMeta>)>,
    xkb_context: Option<xkb::Context>,
    xkb_keymap: Option<xkb::Keymap>,
    xkb_state: Option<xkb::State>,
    compose_table: Option<xkb::compose::Table>,
    compose_state: Option<xkb::compose::State>,
    compose_preedit_active: bool,
    repeat_rate: i32,
    repeat_delay: i32,
    held_key: Option<HeldKey>,
    modifiers: Modifiers,
    lock_keys: Option<(bool, bool, bool)>,
    keyboard_layout: String,
    #[cfg(feature = "gpu-gles")]
    egl: Option<crate::egl_surface::EglRuntime>,
    #[cfg(feature = "gpu-gles")]
    egl_unavailable: bool,
    #[cfg(feature = "gpu-gles")]
    egl_init_allowed: bool,
    #[cfg(feature = "gpu-gles")]
    allow_software_gl: bool,
    render_backend_mode: RenderBackendMode,
    render_backend_env_override: Option<RenderBackendMode>,
    gpu_surface_filter: GpuSurfaceFilter,
    gpu_swaps: u64,
    shm_commits: u64,
    gpu_fallbacks: u64,
    last_fallback_reason: Option<String>,
    frame_samples_us: VecDeque<u64>,
    last_frame_us: u64,
    pending_redraws: Vec<String>,
    pending_lock_redraws: Vec<u32>,
    wallpaper_redraw_needed: bool,
}

impl WaylandState {
    fn cancel_active_touch(&mut self) {
        if let Some((_, surface_id, _)) = self.active_touch.take() {
            self.input_events
                .push((surface_id, InputEvent::TouchCancel, Some(InputMeta::Touch)));
        }
    }

    fn queue_deferred_redraws(&mut self) {
        for (id, live) in &self.surfaces {
            if live.pending_redraw && !live.pending_configure && !self.pending_redraws.contains(id)
            {
                self.pending_redraws.push(id.clone());
            }
        }
        if let Some(lock) = &self.lock_state {
            for (&global, live) in &lock.surfaces {
                if live.pending_redraw && !self.pending_lock_redraws.contains(&global) {
                    self.pending_lock_redraws.push(global);
                }
            }
        }
    }

    fn buffers_mut(&mut self, target: ShmTarget<'_>) -> Result<&mut Vec<BufferSlot>, String> {
        match target {
            ShmTarget::Surface(id) => self.surfaces.get_mut(id).map(|live| &mut live.buffers),
            ShmTarget::Lock(global) => self
                .lock_state
                .as_mut()
                .and_then(|lock| lock.surfaces.get_mut(&global))
                .map(|live| &mut live.buffers),
        }
        .ok_or_else(|| "missing SHM surface".to_owned())
    }

    fn all_buffers_mut(&mut self) -> impl Iterator<Item = &mut Vec<BufferSlot>> {
        self.surfaces
            .values_mut()
            .map(|live| &mut live.buffers)
            .chain(
                self.lock_state
                    .iter_mut()
                    .flat_map(|lock| lock.surfaces.values_mut())
                    .map(|live| &mut live.buffers),
            )
    }

    fn acquire_shm_slot(
        &mut self,
        target: ShmTarget<'_>,
        width: u32,
        height: u32,
        queue: &QueueHandle<Self>,
    ) -> Result<Option<usize>, String> {
        let buffers = self.buffers_mut(target)?;
        if let Some(index) = buffers.iter().position(|slot| {
            !slot.in_use && slot.storage.width == width && slot.storage.height == height
        }) {
            return Ok(Some(index));
        }
        let (_, needed) = ShmSlot::layout(width, height).map_err(|error| error.to_string())?;
        prune_stale_buffers(buffers, None);
        if buffers.len() >= MAX_SLOTS_PER_SURFACE {
            return Ok(None);
        }
        let mut total: usize = self
            .all_buffers_mut()
            .flatten()
            .map(|slot| slot.storage.byte_len())
            .sum();
        if total + needed > MAX_TOTAL_SHM_BYTES {
            for buffers in self.all_buffers_mut() {
                buffers.retain(|slot| {
                    if slot.in_use || total + needed <= MAX_TOTAL_SHM_BYTES {
                        return true;
                    }
                    total -= slot.storage.byte_len();
                    slot.buffer.destroy();
                    false
                });
                if total + needed <= MAX_TOTAL_SHM_BYTES {
                    break;
                }
            }
            if total + needed > MAX_TOTAL_SHM_BYTES {
                return Ok(None);
            }
        }
        let shm = self
            .shm
            .as_ref()
            .ok_or_else(|| "wl_shm unavailable".to_owned())?;
        let storage = ShmSlot::new(width, height).map_err(|error| error.to_string())?;
        let pool_size =
            i32::try_from(storage.byte_len()).map_err(|_| "shm pool size overflow".to_owned())?;
        let pool = shm.create_pool(storage.borrowed_fd(), pool_size, queue, ());
        let buffer = pool.create_buffer(
            0,
            width as i32,
            height as i32,
            storage.stride,
            Format::Argb8888,
            queue,
            (),
        );
        pool.destroy();
        let buffers = self.buffers_mut(target)?;
        buffers.push(BufferSlot {
            buffer,
            storage,
            in_use: false,
        });
        Ok(Some(buffers.len() - 1))
    }

    fn effective_render_backend(&self) -> RenderBackendMode {
        self.render_backend_env_override
            .unwrap_or(self.render_backend_mode)
    }

    fn queue_redraw(&mut self, id: &str) {
        if !self.pending_redraws.iter().any(|existing| existing == id) {
            self.pending_redraws.push(id.to_owned());
        }
    }

    fn sync_idle_inhibitors(&mut self, queue: &QueueHandle<Self>) {
        for live in self.surfaces.values_mut() {
            if let Some((_, manager)) = self
                .idle_manager
                .as_ref()
                .filter(|_| idle_anchor(self.idle_inhibited, &live.spec.namespace))
            {
                live.inhibitor
                    .get_or_insert_with(|| manager.create_inhibitor(&live.surface, queue, ()));
            } else if let Some(inhibitor) = live.inhibitor.take() {
                inhibitor.destroy();
            }
        }
    }

    fn queue_lock_redraw(&mut self, global_name: u32) {
        if !self.pending_lock_redraws.contains(&global_name) {
            self.pending_lock_redraws.push(global_name);
        }
    }

    fn bind_tray_root(&mut self, id: &str, surface: &WlSurface, output_id: Option<u32>) {
        if id == "kaze-tray-menu" {
            self.tray_frame = output_id
                .and_then(|id| self.outputs.get(&id))
                .map(|out| TrayFrame {
                    root: surface.id(),
                    output: out.proxy.id(),
                    committed: false,
                });
        }
    }

    fn record_tray_commit(&mut self, id: &str) {
        if id == "kaze-tray-menu" {
            if let Some(frame) = &mut self.tray_frame {
                frame.committed = self
                    .surfaces
                    .get(id)
                    .is_some_and(|s| s.surface.id() == frame.root);
            }
        }
    }

    fn committed_tray_output(&self) -> Option<u32> {
        let frame = self.tray_frame.as_ref().filter(|f| f.committed)?;
        let id = frame.output.protocol_id();
        let output = self.outputs.get(&id)?;
        (output.proxy.id() == frame.output).then_some(id)
    }

    fn record_frame_time(&mut self, duration: Duration) {
        let us = duration.as_micros().min(u128::from(u64::MAX)) as u64;
        self.last_frame_us = us;
        if self.frame_samples_us.len() >= 256 {
            self.frame_samples_us.pop_front();
        }
        self.frame_samples_us.push_back(us);
    }

    fn p95_frame_us(&self) -> u64 {
        if self.frame_samples_us.is_empty() {
            return 0;
        }
        let mut sorted: Vec<u64> = self.frame_samples_us.iter().copied().collect();
        sorted.sort_unstable();
        let idx = ((sorted.len() * 95) / 100).min(sorted.len() - 1);
        sorted[idx]
    }
}

pub struct WaylandPresenter {
    connection: Connection,
    flush_pending: Cell<bool>,
    disconnected: bool,
    queue: EventQueue<WaylandState>,
    state: WaylandState,
}

impl Drop for WaylandPresenter {
    fn drop(&mut self) {
        let ids: Vec<String> = self.state.surfaces.keys().cloned().collect();
        for id in ids {
            teardown_surface_tree(&mut self.state, &id);
        }
        if let Some((_, manager)) = self.state.idle_manager.take() {
            manager.destroy();
        }
        if let Some(grab) = self.state.focus_grab.take() {
            if grab.is_alive() {
                grab.destroy();
            }
        }
        if let Some(lock) = self.state.lock_state.take() {
            for surface in lock.surfaces.into_values() {
                teardown_lock_surface(&mut self.state, surface);
            }
            lock.lock.destroy();
        }
        let _ = self.flush_connection();
        #[cfg(feature = "gpu-gles")]
        if let Some(mut egl) = self.state.egl.take() {
            egl.shutdown();
        }
    }
}

impl WaylandPresenter {
    pub fn connect() -> Result<Self, String> {
        let connection = Connection::connect_to_env().map_err(|error| error.to_string())?;
        let mut queue = connection.new_event_queue();
        let handle = queue.handle();
        let _registry = connection.display().get_registry(&handle, ());
        let mut state = WaylandState {
            #[cfg(feature = "gpu-gles")]
            egl_init_allowed: true,
            #[cfg(feature = "gpu-gles")]
            allow_software_gl: std::env::var("KAZE_SHELL_ALLOW_SOFTWARE_GL")
                .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true")),
            render_backend_env_override: RenderBackendMode::from_env_override(),
            gpu_surface_filter: GpuSurfaceFilter::from_env(),
            ..WaylandState::default()
        };
        queue
            .roundtrip(&mut state)
            .map_err(|error| error.to_string())?;
        queue
            .roundtrip(&mut state)
            .map_err(|error| error.to_string())?;
        if state.compositor.is_none() || state.shm.is_none() || state.layer_shell.is_none() {
            return Err("compositor is missing required layer-shell globals".to_owned());
        }
        Ok(Self {
            connection,
            flush_pending: Cell::new(false),
            disconnected: false,
            queue,
            state,
        })
    }
    pub fn from_socket(stream: UnixStream) -> Result<Self, String> {
        let connection = Connection::from_socket(stream).map_err(|error| error.to_string())?;
        let queue = connection.new_event_queue();
        let handle = queue.handle();
        let _registry = connection.display().get_registry(&handle, ());
        let state = WaylandState {
            #[cfg(feature = "gpu-gles")]
            egl_init_allowed: false,
            render_backend_env_override: RenderBackendMode::from_env_override(),
            gpu_surface_filter: GpuSurfaceFilter::from_env(),
            ..WaylandState::default()
        };
        let presenter = Self {
            connection,
            flush_pending: Cell::new(false),
            disconnected: false,
            queue,
            state,
        };
        presenter.flush_connection()?;
        Ok(presenter)
    }
    pub fn set_render_backend_config(&mut self, mode: RenderBackendMode) {
        let prev = self.state.effective_render_backend();
        self.state.render_backend_mode = mode;
        let next = self.state.effective_render_backend();
        if prev != next {
            let mut wp_redraw = false;
            let ids: Vec<String> = self
                .state
                .surfaces
                .iter()
                .filter(|(id, live)| {
                    live.configured && (live.using_gpu || self.state.gpu_surface_filter.allows(id))
                })
                .map(|(id, live)| {
                    if is_wallpaper_surface_id(id) && live.scene.is_none() {
                        wp_redraw = true;
                    }
                    id.clone()
                })
                .collect();
            if wp_redraw {
                self.state.wallpaper_redraw_needed = true;
            }
            for id in ids {
                self.state.queue_redraw(&id);
            }
            let lock_globals: Vec<u32> = self
                .state
                .lock_state
                .as_ref()
                .map(|lock| {
                    lock.surfaces
                        .iter()
                        .filter(|(_, live)| {
                            live.configured
                                && (live.using_gpu
                                    || self.state.gpu_surface_filter.allows(&live.lock_id))
                        })
                        .map(|(&global_name, _)| global_name)
                        .collect()
                })
                .unwrap_or_default();
            for global_name in lock_globals {
                self.state.queue_lock_redraw(global_name);
            }
            self.flush_pending_redraws();
            let _ = self.flush_connection();
        }
    }
    pub fn prefers_gpu_transitions(&self) -> bool {
        #[cfg(feature = "gpu-gles")]
        {
            self.state.egl_init_allowed
                && !self.state.egl_unavailable
                && self.state.effective_render_backend() != RenderBackendMode::Shm
                && (self.state.gpu_surface_filter.allows("kaze-panel")
                    || self.state.gpu_surface_filter.allows("kaze-osd")
                    || self.state.gpu_surface_filter.allows("kaze-wallpaper"))
        }
        #[cfg(not(feature = "gpu-gles"))]
        {
            false
        }
    }
    pub fn render_telemetry(&self) -> RenderTelemetry {
        let mut gpu_surfaces = Vec::new();
        let mut shm_surfaces = Vec::new();
        for (id, live) in &self.state.surfaces {
            if live.using_gpu {
                gpu_surfaces.push(id.clone());
            } else {
                shm_surfaces.push(id.clone());
            }
        }
        if let Some(lock) = &self.state.lock_state {
            for live in lock.surfaces.values() {
                if live.using_gpu {
                    gpu_surfaces.push(live.lock_id.clone());
                } else {
                    shm_surfaces.push(live.lock_id.clone());
                }
            }
        }
        gpu_surfaces.sort();
        shm_surfaces.sort();
        #[cfg(feature = "gpu-gles")]
        let (gpu_active, gpu_renderer) = match &self.state.egl {
            Some(egl) => (true, egl.renderer_name().to_owned()),
            None => (false, String::new()),
        };
        #[cfg(not(feature = "gpu-gles"))]
        let (gpu_active, gpu_renderer) = (false, String::new());
        RenderTelemetry {
            backend_mode: self.state.effective_render_backend().as_str().to_owned(),
            gpu_active,
            gpu_renderer,
            gpu_surfaces,
            shm_surfaces,
            gpu_swaps: self.state.gpu_swaps,
            shm_commits: self.state.shm_commits,
            gpu_fallbacks: self.state.gpu_fallbacks,
            last_fallback_reason: self.state.last_fallback_reason.clone(),
            last_frame_us: self.state.last_frame_us,
            p95_frame_us: self.state.p95_frame_us(),
        }
    }
    fn flush_pending_redraws(&mut self) {
        let qh = self.queue.handle();
        if !self.state.pending_redraws.is_empty() {
            let ids = std::mem::take(&mut self.state.pending_redraws);
            for id in ids {
                let scene = self
                    .state
                    .surfaces
                    .get(&id)
                    .filter(|live| live.configured && !live.pending_configure)
                    .and_then(|live| live.scene.clone());
                if let Some(scene) = scene {
                    let _ = render_surface_with_damage_state(
                        &self.connection,
                        &mut self.state,
                        &id,
                        &scene,
                        None,
                        &qh,
                    );
                }
            }
        }
        if !self.state.pending_lock_redraws.is_empty() {
            let globals = std::mem::take(&mut self.state.pending_lock_redraws);
            for global_name in globals {
                let _ =
                    render_lock_surface_state(&self.connection, &mut self.state, global_name, &qh);
            }
        }
    }
    pub fn wayland_fd(&self) -> RawFd {
        self.connection.backend().poll_fd().as_raw_fd()
    }
    pub fn dispatch_pending(&mut self) -> Result<usize, String> {
        let dispatched = self
            .queue
            .dispatch_pending(&mut self.state)
            .map_err(|error| error.to_string())?;
        self.flush()?;
        Ok(dispatched)
    }
    pub fn read_and_dispatch(&mut self) -> Result<usize, String> {
        self.flush_nonblocking()?;
        let mut dispatched = 0usize;
        let guard = match self.connection.prepare_read() {
            Some(guard) => Some(guard),
            None => {
                dispatched += self
                    .queue
                    .dispatch_pending(&mut self.state)
                    .map_err(|error| error.to_string())?;
                self.connection.prepare_read()
            }
        };
        if let Some(guard) = guard {
            if let Err(error) = guard.read() {
                if !is_transient_wayland_error(&error) {
                    return Err(error.to_string());
                }
            }
        }
        dispatched += self
            .queue
            .dispatch_pending(&mut self.state)
            .map_err(|error| error.to_string())?;
        self.flush_nonblocking()?;
        Ok(dispatched)
    }
    pub fn needs_flush(&self) -> bool {
        self.flush_pending.get()
    }
    pub fn poll_events(&self) -> i16 {
        if self.needs_flush() {
            libc::POLLIN | libc::POLLOUT
        } else {
            libc::POLLIN
        }
    }
    fn flush_connection(&self) -> Result<(), String> {
        if self.disconnected {
            return Err("Wayland display disconnected".to_owned());
        }
        let pending = match self.connection.flush() {
            Ok(()) => false,
            Err(error) if is_transient_wayland_error(&error) => true,
            Err(error) => return Err(error.to_string()),
        };
        self.flush_pending.set(pending);
        Ok(())
    }
    pub fn flush(&mut self) -> Result<(), String> {
        self.flush_pending_redraws();
        self.flush_connection()
    }
    pub fn flush_nonblocking(&mut self) -> Result<(), String> {
        self.flush()
    }
    pub fn outputs_changed(&mut self) -> bool {
        std::mem::take(&mut self.state.outputs_changed)
    }
    pub fn take_wallpaper_redraw_needed(&mut self) -> bool {
        std::mem::take(&mut self.state.wallpaper_redraw_needed)
    }
    pub fn is_idle_for_trim(&self) -> bool {
        !self.has_pending_frames()
            && self.state.pending_redraws.is_empty()
            && self
                .state
                .surfaces
                .values()
                .all(|s| s.configured && !s.pending_configure)
    }
    pub fn trim_idle_caches(&mut self) {
        #[cfg(feature = "gpu-gles")]
        if let Some(egl) = self.state.egl.as_mut() {
            let win = self
                .state
                .surfaces
                .values_mut()
                .find_map(|s| s.egl_window.as_mut())
                .or_else(|| {
                    self.state
                        .lock_state
                        .as_mut()?
                        .surfaces
                        .values_mut()
                        .find_map(|s| s.egl_window.as_mut())
                });
            if let Some(win) = win {
                if let Err(err) = egl.trim_idle_caches(win).and_then(|_| egl.clear_current()) {
                    if err.is_fatal() {
                        self.state.handle_egl_error(err, None, None);
                        self.flush_pending_redraws();
                    }
                }
            }
        }
        for (id, live) in &mut self.state.surfaces {
            if is_wallpaper_surface_id(id)
                && live.configured
                && !live.pending_configure
                && !live.frame_pending
                && !live.pending_redraw
                && !self.state.pending_redraws.contains(id)
            {
                live.scene = None;
            }
        }
    }
    pub fn supports_session_lock(&self) -> bool {
        self.state.lock_manager.is_some()
    }
    pub fn supports_xdg_toplevel(&self) -> bool {
        self.state.xdg_wm_base.is_some()
    }
    pub fn drain_closed_toplevels(&mut self) -> Vec<String> {
        std::mem::take(&mut self.state.closed_toplevels)
    }
    pub fn drain_dismissed_popups(&mut self) -> Vec<String> {
        std::mem::take(&mut self.state.dismissed_popups)
    }
    pub fn popup_configured_position(&self, id: &str) -> Option<(i32, i32)> {
        self.state.surfaces.get(id).and_then(|live| {
            if let SurfaceRole::Popup {
                configured_x,
                configured_y,
                ..
            } = live.role
            {
                live.configured.then_some((configured_x, configured_y))
            } else {
                None
            }
        })
    }
    pub fn last_input_serial(&self) -> Option<u32> {
        (self.state.last_input_serial != 0).then_some(self.state.last_input_serial)
    }
    pub fn last_pointer_serial(&self) -> Option<u32> {
        (self.state.last_pointer_press_serial != 0).then_some(self.state.last_pointer_press_serial)
    }
    pub fn surface_configured_size(&self, id: &str) -> Option<(u32, u32)> {
        self.state.surfaces.get(id).and_then(|surface| {
            (surface.configured && surface.configured_width > 0 && surface.configured_height > 0)
                .then_some((surface.configured_width, surface.configured_height))
        })
    }
    pub fn is_session_locked(&self) -> bool {
        self.state
            .lock_state
            .as_ref()
            .is_some_and(|lock| lock.confirmed)
    }
    pub fn lock_ready_for_sleep(&self) -> bool {
        self.state.lock_state.as_ref().is_some_and(|lock| {
            lock.confirmed
                && all_lock_frames_ready(self.state.outputs.keys().map(|id| {
                    lock.surfaces
                        .get(id)
                        .map(|surface| (surface.configured, surface.sleep_ready))
                }))
        })
    }

    pub fn has_lock_state(&self) -> bool {
        self.state.lock_state.is_some()
    }
    pub fn take_lock_finished(&mut self) -> bool {
        std::mem::take(&mut self.state.lock_finished)
    }
    pub fn outputs(&self) -> Vec<OutputInfo> {
        self.state
            .outputs
            .values()
            .map(|output| output.info.clone())
            .collect()
    }
    pub fn primary_scale(&self) -> f32 {
        self.state
            .surfaces
            .values()
            .filter_map(|s| s.fractional_scale_120.map(|n| n as f32 / 120.0))
            .fold(
                self.state
                    .outputs
                    .values()
                    .map(|output| output.info.scale.max(1) as f32)
                    .fold(1.0_f32, f32::max),
                f32::max,
            )
    }
    pub fn set_cursor_shape(&mut self, shape: CursorShape) {
        if self.state.pointer_focus.is_none() || self.state.cursor_shape == Some(shape) {
            return;
        }
        if let Some(device) = self.state.cursor_shape_device.as_ref() {
            device.set_shape(self.state.pointer_enter_serial, shape.to_wp());
            self.state.cursor_shape = Some(shape);
            let _ = self.flush_connection();
        }
    }
    pub fn start_toplevel_move(&self, id: &str) {
        let Some(seat) = self.state.seat.as_ref() else {
            return;
        };
        let Some(live) = self.state.surfaces.get(id) else {
            return;
        };
        if let SurfaceRole::Toplevel { xdg_toplevel, .. } = &live.role {
            xdg_toplevel._move(seat, self.state.last_pointer_press_serial);
            let _ = self.flush_connection();
        }
    }
    pub fn caps_lock(&self) -> bool {
        self.lock_keys().is_some_and(|(caps, _, _)| caps)
    }
    pub fn lock_keys(&self) -> Option<(bool, bool, bool)> {
        self.state.lock_keys
    }

    pub fn set_idle_inhibited(&mut self, enabled: bool) {
        if self.state.idle_inhibited != enabled {
            self.state.idle_inhibited = enabled;
            self.state.sync_idle_inhibitors(&self.queue.handle());
        }
    }
    pub fn modifiers(&self) -> Modifiers {
        self.state.modifiers
    }
    pub fn keyboard_layout_count(&self) -> usize {
        self.state
            .xkb_keymap
            .as_ref()
            .map_or(0, |map| map.num_layouts() as usize)
    }
    pub fn keyboard_layout(&self) -> &str {
        &self.state.keyboard_layout
    }
    pub fn pointer_focus_surface(&self) -> Option<&str> {
        self.state.pointer_focus.as_deref()
    }
    pub fn keyboard_focus_surface(&self) -> Option<&str> {
        self.state.keyboard_focus.as_deref()
    }
    pub fn has_committed_tray_frame(&self) -> bool {
        self.state.committed_tray_output().is_some()
    }
    pub fn focused_output_name(&self) -> Option<String> {
        let focus_id = self
            .state
            .pointer_focus
            .as_deref()
            .or(self.state.keyboard_focus.as_deref())?;
        let output_id = self.state.surfaces.get(focus_id)?.output_id?;
        self.state
            .outputs
            .get(&output_id)
            .map(|o| o.info.name.clone())
    }
    pub fn next_repeat_timeout(&self) -> Option<Duration> {
        let held = self.state.held_key.as_ref()?;
        Some(held.next_at.saturating_duration_since(Instant::now()))
    }
    pub fn poll_key_repeat(&mut self) -> bool {
        let now = Instant::now();
        let rate = self.state.repeat_rate;
        if rate <= 0 {
            self.state.held_key = None;
            return false;
        }
        let Some(held) = self.state.held_key.as_mut() else {
            return false;
        };
        if self.state.keyboard_focus.as_deref() != Some(held.surface_id.as_str()) {
            self.state.held_key = None;
            return false;
        }
        if now < held.next_at {
            return false;
        }
        let interval = Duration::from_millis((1000 / rate).max(1) as u64);
        held.next_at = now + interval;
        let id = held.surface_id.clone();
        if !held.text.is_empty()
            && !self.state.modifiers.control
            && !self.state.modifiers.alt
            && !self.state.modifiers.super_key
        {
            self.state.input_events.push((
                id.clone(),
                InputEvent::TextInput(TextEvent::Commit(held.text.clone())),
                None,
            ));
        }
        self.state.input_events.push((
            id,
            InputEvent::KeyPress {
                key: held.key_name.clone(),
                modifiers: self.state.modifiers,
            },
            Some(InputMeta::KeyRepeat),
        ));
        true
    }
    pub fn request_frame(&mut self) {
        let target_id = [
            "kaze-panel",
            "kaze-panel-closing",
            "kaze-osd",
            "kaze-bar",
            "kaze-toast",
            "kaze-tooltip",
            "kaze-tray-menu",
            "kaze-tray-menu-closing",
            "kaze-wallpaper",
        ]
        .into_iter()
        .find(|id| self.state.surfaces.get(*id).is_some_and(|s| s.configured))
        .map(str::to_owned)
        .or_else(|| {
            self.state
                .surfaces
                .iter()
                .find(|(_, s)| s.configured)
                .map(|(id, _)| id.clone())
        });
        if let Some(id) = target_id {
            self.request_frame_for(&id);
            return;
        }
        if let Some(lock) = self.state.lock_state.as_mut() {
            if let Some(live) = lock
                .surfaces
                .values_mut()
                .find(|s| s.configured && !s.frame_pending && !s.pending_redraw)
            {
                let cb = live.surface.frame(&self.queue.handle(), live.surface.id());
                live.surface.commit();
                live.frame_callback = Some(cb);
                live.frame_pending = true;
                let _ = self.flush_connection();
            }
        }
    }
    pub fn request_frame_for(&mut self, id: &str) {
        let qh = self.queue.handle();
        if let Some(live) = self.state.surfaces.get_mut(id) {
            if !live.configured || live.frame_pending {
                return;
            }
            let cb = live.surface.frame(&qh, live.surface.id());
            live.surface.commit();
            live.frame_callback = Some(cb);
            live.frame_pending = true;
            let _ = self.flush_connection();
            return;
        }
        if id.starts_with("kaze-lockscreen") {
            if let Some(lock) = self.state.lock_state.as_mut() {
                if let Some(live) = lock.surfaces.values_mut().find(|s| {
                    s.lock_id == id && s.configured && !s.frame_pending && !s.pending_redraw
                }) {
                    let cb = live.surface.frame(&qh, live.surface.id());
                    live.surface.commit();
                    live.frame_callback = Some(cb);
                    live.frame_pending = true;
                    let _ = self.flush_connection();
                }
            }
        }
    }
    pub fn set_surface_wants_frame(&mut self, id: &str, wants: bool) {
        if let Some(live) = self.state.surfaces.get_mut(id) {
            live.wants_frame = wants;
        }
    }
    pub fn take_frame_ready(&mut self) -> bool {
        let mut any = false;
        for live in self.state.surfaces.values_mut() {
            if std::mem::take(&mut live.frame_ready) {
                any = true;
            }
        }
        if let Some(lock) = self.state.lock_state.as_mut() {
            for live in lock.surfaces.values_mut() {
                if std::mem::take(&mut live.frame_ready) {
                    any = true;
                }
            }
        }
        any
    }
    pub fn take_frame_ready_for(&mut self, id: &str) -> bool {
        if let Some(live) = self.state.surfaces.get_mut(id) {
            return std::mem::take(&mut live.frame_ready);
        }
        if id.starts_with("kaze-lockscreen") {
            if let Some(lock) = self.state.lock_state.as_mut() {
                if let Some(live) = lock.surfaces.values_mut().find(|s| s.lock_id == id) {
                    return std::mem::take(&mut live.frame_ready);
                }
            }
        }
        false
    }
    pub fn drain_ready_frames(&mut self) -> Vec<String> {
        let mut ready = Vec::new();
        for (id, live) in &mut self.state.surfaces {
            if std::mem::take(&mut live.frame_ready) {
                ready.push(id.clone());
            }
        }
        if let Some(lock) = self.state.lock_state.as_mut() {
            for live in lock.surfaces.values_mut() {
                if std::mem::take(&mut live.frame_ready) {
                    ready.push(live.lock_id.clone());
                }
            }
        }
        ready
    }
    pub fn has_pending_frame(&self) -> bool {
        self.has_pending_frames()
    }
    pub fn has_pending_frames(&self) -> bool {
        self.state.surfaces.values().any(|s| s.frame_pending)
            || self
                .state
                .lock_state
                .as_ref()
                .is_some_and(|lock| lock.surfaces.values().any(|s| s.frame_pending))
    }
    pub fn has_pending_frame_for(&self, id: &str) -> bool {
        if let Some(live) = self.state.surfaces.get(id) {
            return live.frame_pending;
        }
        if id.starts_with("kaze-lockscreen") {
            if let Some(lock) = self.state.lock_state.as_ref() {
                if let Some(live) = lock.surfaces.values().find(|s| s.lock_id == id) {
                    return live.frame_pending;
                }
            }
        }
        false
    }
    pub fn clear_pending_frame(&mut self) {
        for live in self.state.surfaces.values_mut() {
            live.frame_pending = false;
            live.frame_ready = false;
            live.wants_frame = false;
            live.frame_callback = None;
        }
        if let Some(lock) = self.state.lock_state.as_mut() {
            for live in lock.surfaces.values_mut() {
                live.frame_pending = false;
                live.frame_ready = false;
                live.frame_callback = None;
            }
        }
    }
    pub fn is_surface_mapped(&self, id: &str) -> bool {
        self.state
            .surfaces
            .get(id)
            .is_some_and(|live| live.configured && live.last_buffer_size.is_some())
    }
    pub fn has_focus_grab(&self) -> bool {
        self.state.focus_grab.is_some()
    }
    pub fn supports_focus_grab(&self) -> bool {
        self.state.focus_grab_manager.is_some()
    }
    pub fn set_focus_grab(&mut self, surface_ids: &[&str]) {
        let Some(manager) = self.state.focus_grab_manager.as_ref() else {
            return;
        };
        let mut desired_ids = Vec::new();
        let mut desired_objects = Vec::new();
        for &id in surface_ids {
            if let Some(live) = self.state.surfaces.get(id) {
                let obj = live.surface.id();
                if !desired_objects.contains(&obj) {
                    desired_ids.push(id.to_owned());
                    desired_objects.push(obj);
                }
            }
        }
        if desired_ids.is_empty() {
            self.clear_focus_grab();
            return;
        }
        if self.state.focus_grab.is_some() && self.state.focus_grab_objects == desired_objects {
            return;
        }
        if let Some(old) = self.state.focus_grab.take() {
            if old.is_alive() {
                old.destroy();
            }
        }
        let grab = manager.create_grab(&self.queue.handle(), ());
        if let Some(primary) = self.state.surfaces.get(&desired_ids[0]) {
            grab.add_surface(&primary.surface);
            grab.commit();
        }
        if desired_ids.len() > 1 {
            for id in &desired_ids[1..] {
                if let Some(live) = self.state.surfaces.get(id) {
                    grab.add_surface(&live.surface);
                }
            }
            grab.commit();
        }
        self.state.focus_grab = Some(grab);
        self.state.focus_grab_ids = desired_ids;
        self.state.focus_grab_objects = desired_objects;
        self.state.focus_grab_cleared = false;
        let _ = self.flush_connection();
    }
    pub fn set_layer_keyboard_mode(&mut self, id: &str, mode: KeyboardMode) {
        let Some(live) = self.state.surfaces.get_mut(id) else {
            return;
        };
        if live.spec.keyboard_mode == mode {
            return;
        }
        if let SurfaceRole::Layer(layer) = &live.role {
            layer.set_keyboard_interactivity(to_wp_keyboard_mode(mode, layer.version()));
            live.spec.keyboard_mode = mode;
            live.surface.commit();
            let _ = self.flush_connection();
        }
    }
    pub fn recommit_focus_grab(&mut self) {
        let Some(manager) = self.state.focus_grab_manager.as_ref() else {
            return;
        };
        if self.state.focus_grab_ids.is_empty() {
            return;
        }
        let mut ordered = Vec::new();
        if let Some(focused) = self.state.keyboard_focus.as_ref() {
            if self.state.focus_grab_ids.contains(focused)
                && self.state.surfaces.contains_key(focused)
            {
                ordered.push(focused.clone());
            }
        }
        for id in &self.state.focus_grab_ids {
            if !ordered.contains(id) && self.state.surfaces.contains_key(id) {
                ordered.push(id.clone());
            }
        }
        if ordered.is_empty() {
            self.clear_focus_grab();
            return;
        }
        let ordered_objects: Vec<ObjectId> = ordered
            .iter()
            .filter_map(|id| self.state.surfaces.get(id).map(|live| live.surface.id()))
            .collect();
        if let Some(old) = self.state.focus_grab.take() {
            if old.is_alive() {
                old.destroy();
            }
        }
        let grab = manager.create_grab(&self.queue.handle(), ());
        if let Some(primary) = self.state.surfaces.get(&ordered[0]) {
            grab.add_surface(&primary.surface);
            grab.commit();
        }
        if ordered.len() > 1 {
            for id in &ordered[1..] {
                if let Some(live) = self.state.surfaces.get(id) {
                    grab.add_surface(&live.surface);
                }
            }
            grab.commit();
        }
        self.state.focus_grab = Some(grab);
        self.state.focus_grab_ids = ordered;
        self.state.focus_grab_objects = ordered_objects;
        self.state.focus_grab_cleared = false;
        let _ = self.flush_connection();
    }
    pub fn clear_focus_grab(&mut self) {
        if let Some(grab) = self.state.focus_grab.take() {
            if grab.is_alive() {
                grab.destroy();
            }
            let _ = self.flush_connection();
        }
        self.state.focus_grab_ids.clear();
        self.state.focus_grab_objects.clear();
        self.state.focus_grab_cleared = false;
    }
    pub fn take_focus_grab_cleared(&mut self) -> bool {
        std::mem::take(&mut self.state.focus_grab_cleared)
    }
    pub fn supports_blur(&self) -> bool {
        self.state.supports_blur && self.state.background_effect_manager.is_some()
    }
    pub fn set_surface_blur(&mut self, id: &str, blur: bool) {
        let Some(live) = self.state.surfaces.get_mut(id) else {
            return;
        };
        if !blur {
            self.set_surface_blur_rect(id, None);
            return;
        }
        live.blur_enabled = true;
        live.blur_rect = None;
        if !self.state.supports_blur {
            return;
        }
        let (Some(manager), Some(compositor)) = (
            self.state.background_effect_manager.as_ref(),
            self.state.compositor.as_ref(),
        ) else {
            return;
        };
        let qh = self.queue.handle();
        if apply_surface_blur_region(live, manager, compositor, &qh) {
            live.surface.commit();
            let _ = self.flush_connection();
        }
    }
    pub fn set_surface_blur_rect(&mut self, id: &str, blur: Option<(i32, i32, i32, i32, f32)>) {
        let Some(live) = self.state.surfaces.get_mut(id) else {
            return;
        };
        let Some(rect) = blur else {
            let had_effect = live.background_effect.is_some();
            live.blur_enabled = false;
            live.blur_rect = None;
            live.blur_applied = None;
            if let Some(effect) = live.background_effect.take() {
                effect.set_blur_region(None);
                effect.destroy();
            }
            if had_effect {
                live.surface.commit();
                let _ = self.flush_connection();
            }
            return;
        };
        live.blur_enabled = true;
        live.blur_rect = Some(rect);
        if !self.state.supports_blur {
            return;
        }
        let (Some(manager), Some(compositor)) = (
            self.state.background_effect_manager.as_ref(),
            self.state.compositor.as_ref(),
        ) else {
            return;
        };
        let qh = self.queue.handle();
        if apply_surface_blur_region(live, manager, compositor, &qh) {
            live.surface.commit();
            let _ = self.flush_connection();
        }
    }
    pub fn prepare_surface_blur_rect(
        &mut self,
        id: &str,
        blur: Option<(i32, i32, i32, i32, f32)>,
        commit_if_changed: bool,
    ) {
        let Some(live) = self.state.surfaces.get_mut(id) else {
            return;
        };
        let Some(rect) = blur else {
            let had_effect = live.background_effect.is_some();
            live.blur_enabled = false;
            live.blur_rect = None;
            live.blur_applied = None;
            if let Some(effect) = live.background_effect.take() {
                effect.set_blur_region(None);
                effect.destroy();
            }
            if had_effect && commit_if_changed {
                live.surface.commit();
                let _ = self.flush_connection();
            }
            return;
        };
        live.blur_enabled = true;
        live.blur_rect = Some(rect);
        if !self.state.supports_blur {
            return;
        }
        let (Some(manager), Some(compositor)) = (
            self.state.background_effect_manager.as_ref(),
            self.state.compositor.as_ref(),
        ) else {
            return;
        };
        let qh = self.queue.handle();
        if apply_surface_blur_region(live, manager, compositor, &qh) && commit_if_changed {
            live.surface.commit();
            let _ = self.flush_connection();
        }
    }
    pub fn set_text_input_state(
        &mut self,
        enabled: bool,
        password: bool,
        cursor_rect: Option<(i32, i32, i32, i32)>,
    ) {
        self.set_text_input_state_with_surrounding(enabled, password, cursor_rect, None);
    }

    pub fn set_text_input_state_with_surrounding(
        &mut self,
        enabled: bool,
        password: bool,
        cursor_rect: Option<(i32, i32, i32, i32)>,
        surrounding: Option<(&str, usize, usize)>,
    ) {
        let (next_text, next_cursor, next_anchor) = if enabled && !password {
            surrounding
                .map(|(text, cursor, anchor)| clamp_surrounding_text(text, cursor, anchor))
                .unwrap_or_default()
        } else {
            (String::new(), 0, 0)
        };
        if self.state.ime_enabled == enabled
            && self.state.ime_password == password
            && self.state.ime_cursor_rect == cursor_rect
            && self.state.ime_surrounding_text == next_text
            && self.state.ime_surrounding_cursor == next_cursor
            && self.state.ime_surrounding_anchor == next_anchor
        {
            return;
        }
        self.state.ime_enabled = enabled;
        self.state.ime_password = password;
        self.state.ime_cursor_rect = cursor_rect;
        self.state.ime_surrounding_text = next_text;
        self.state.ime_surrounding_cursor = next_cursor;
        self.state.ime_surrounding_anchor = next_anchor;
        if !enabled || password {
            if self.state.ime_active_preedit {
                if let Some(id) = self.state.ime_surface.clone() {
                    self.state.input_events.push((
                        id,
                        InputEvent::TextInput(TextEvent::Preedit(String::new())),
                        None,
                    ));
                }
                self.state.ime_active_preedit = false;
            }
            self.state.ime_pending_preedit = None;
            self.state.ime_pending_commit = None;
            self.state.ime_pending_delete = None;
        }
        sync_text_input(&self.state);
        let _ = self.flush_connection();
    }
    pub fn upsert_surface(&mut self, spec: SurfaceSpec, scene: &Scene) -> Result<(), String> {
        self.upsert_surface_on_output(spec, None, scene)
    }
    pub fn render_surface_damaged(
        &mut self,
        spec: SurfaceSpec,
        output_name: Option<&str>,
        scene: &Scene,
        damage: Option<(i32, i32, i32, i32)>,
    ) -> Result<(), String> {
        self.upsert_surface_internal(spec, output_name, scene, damage, None)
    }
    pub fn upsert_surface_with_frame(
        &mut self,
        spec: SurfaceSpec,
        output_name: Option<&str>,
        scene: &Scene,
        damage: Option<(i32, i32, i32, i32)>,
        request_frame: bool,
    ) -> Result<(), String> {
        self.upsert_surface_internal(spec, output_name, scene, damage, Some(request_frame))
    }
    pub fn upsert_surface_on_output(
        &mut self,
        spec: SurfaceSpec,
        output_name: Option<&str>,
        scene: &Scene,
    ) -> Result<(), String> {
        self.upsert_surface_internal(spec, output_name, scene, None, None)
    }
    fn upsert_surface_internal(
        &mut self,
        spec: SurfaceSpec,
        output_name: Option<&str>,
        scene: &Scene,
        damage: Option<(i32, i32, i32, i32)>,
        wants_frame: Option<bool>,
    ) -> Result<(), String> {
        spec.validate()
            .map_err(|error| format!("invalid layer surface: {error:?}"))?;
        let use_toplevel = spec.role == LayerRole::Toplevel && self.state.xdg_wm_base.is_some();
        let tray_output = if spec.id == "kaze-tray-menu-closing" {
            let Some(owner) = self.state.committed_tray_output() else {
                self.remove_surface(&spec.id);
                return Ok(());
            };
            Some(owner)
        } else {
            None
        };
        let target_output_id = tray_output
            .or_else(|| {
                output_name.and_then(|name| {
                    self.state
                        .outputs
                        .iter()
                        .find_map(|(&id, out)| (out.info.name == name).then_some(id))
                })
            })
            .or_else(|| self.state.outputs.keys().next().copied());
        let recreate = self.state.surfaces.get(&spec.id).is_some_and(|surface| {
            match (&surface.role, use_toplevel) {
                (SurfaceRole::Toplevel { .. }, true) => false,
                (SurfaceRole::Layer(layer), false) => {
                    let role_layer_changed =
                        to_layer_shell_layer(surface.spec.role) != to_layer_shell_layer(spec.role);
                    ((tray_output.is_some() || output_name.is_some())
                        && surface.output_id != target_output_id)
                        || surface.spec.namespace != spec.namespace
                        || (role_layer_changed && layer.version() < 2)
                }
                _ => true,
            }
        });
        if recreate {
            self.remove_surface(&spec.id);
        }
        if let Some(surface) = self.state.surfaces.get_mut(&spec.id) {
            if let Some(wf) = wants_frame {
                surface.wants_frame = wf;
            }
            let empty_scene = scene_is_empty(scene);
            let spec_changed = surface.spec != spec;
            if surface.configured
                && !surface.pending_configure
                && !spec_changed
                && empty_scene
                && surface.rendered_empty
                && !surface.pending_redraw
                && !surface.wants_frame
            {
                return Ok(());
            }
            let stretch_w_changed = surface.spec.anchor.contains(Anchor::LEFT | Anchor::RIGHT)
                != spec.anchor.contains(Anchor::LEFT | Anchor::RIGHT);
            let stretch_h_changed = surface.spec.anchor.contains(Anchor::TOP | Anchor::BOTTOM)
                != spec.anchor.contains(Anchor::TOP | Anchor::BOTTOM);
            let needs_resize_configure = surface.spec.width != spec.width
                || surface.spec.height != spec.height
                || (spec.width == 0 && stretch_w_changed)
                || (spec.height == 0 && stretch_h_changed);
            if let SurfaceRole::Layer(layer) = &surface.role {
                if surface.spec.anchor != spec.anchor {
                    layer.set_anchor(zwlr_layer_surface_v1::Anchor::from_bits_truncate(
                        spec.anchor.bits(),
                    ));
                }
                if surface.spec.width != spec.width || surface.spec.height != spec.height {
                    layer.set_size(spec.width, spec.height);
                }
                let next_layer = to_layer_shell_layer(spec.role);
                if to_layer_shell_layer(surface.spec.role) != next_layer && layer.version() >= 2 {
                    layer.set_layer(next_layer);
                }
                if surface.spec.margins != spec.margins {
                    layer.set_margin(
                        spec.margins.0,
                        spec.margins.1,
                        spec.margins.2,
                        spec.margins.3,
                    );
                }
                if surface.spec.exclusive_zone != spec.exclusive_zone {
                    layer.set_exclusive_zone(spec.exclusive_zone);
                }
                if surface.spec.keyboard_mode != spec.keyboard_mode {
                    layer.set_keyboard_interactivity(to_wp_keyboard_mode(
                        spec.keyboard_mode,
                        layer.version(),
                    ));
                }
            }
            if surface.spec.input_rect != spec.input_rect
                || (surface.spec.role == LayerRole::OverlayPassthrough)
                    != (spec.role == LayerRole::OverlayPassthrough)
            {
                if let Some(compositor) = self.state.compositor.as_ref() {
                    apply_input_region(compositor, &surface.surface, &spec, &self.queue.handle());
                }
            }
            let size_mismatch = (spec.width > 0 && spec.width != surface.configured_width)
                || (spec.height > 0 && spec.height != surface.configured_height)
                || (spec.width == 0 && stretch_w_changed)
                || (spec.height == 0 && stretch_h_changed);
            let surface_id = spec.id.clone();
            if surface.spec.width != spec.width || surface.spec.height != spec.height {
                surface.input_exclusions.clear();
            }
            surface.spec = spec;
            surface.scene = Some(scene.clone());
            if !surface.configured {
                if spec_changed {
                    surface.pending_property_commit = true;
                    surface.surface.commit();
                }
            } else if needs_resize_configure && size_mismatch {
                surface.pending_configure = true;
                surface.surface.commit();
            } else if !surface.pending_configure {
                let qh = self.queue.handle();
                render_surface_with_damage_state(
                    &self.connection,
                    &mut self.state,
                    &surface_id,
                    scene,
                    damage,
                    &qh,
                )?;
            }
            self.flush_connection()?;
            return Ok(());
        }
        let compositor = self
            .state
            .compositor
            .as_ref()
            .ok_or_else(|| "wl_compositor unavailable".to_owned())?;
        let surface = compositor.create_surface(&self.queue.handle(), ());
        let output_infos: Vec<_> = self
            .state
            .outputs
            .values()
            .map(|output| output.info.clone())
            .collect();
        let selected = output_name.and_then(|name| output_index_by_name(&output_infos, name));
        let target_output = if let Some(id) = tray_output {
            self.state.outputs.get(&id)
        } else {
            selected
                .and_then(|index| self.state.outputs.values().nth(index))
                .or_else(|| self.state.outputs.values().next())
        };
        let scale = target_output.map_or(1, |output| output.info.scale.max(1));
        let viewport = self
            .state
            .viewporter
            .as_ref()
            .map(|vp| vp.get_viewport(&surface, &self.queue.handle(), ()));
        let fractional_scale =
            self.state.fractional_scale_manager.as_ref().map(|mgr| {
                mgr.get_fractional_scale(&surface, &self.queue.handle(), spec.id.clone())
            });
        if target_output.is_some() && fractional_scale.is_none() {
            surface.set_buffer_scale(scale);
        }
        apply_input_region(compositor, &surface, &spec, &self.queue.handle());
        let role = if use_toplevel {
            let wm_base = self
                .state
                .xdg_wm_base
                .as_ref()
                .ok_or_else(|| "xdg_wm_base unavailable".to_owned())?;
            let xdg_surface =
                wm_base.get_xdg_surface(&surface, &self.queue.handle(), spec.id.clone());
            let xdg_toplevel = xdg_surface.get_toplevel(&self.queue.handle(), spec.id.clone());
            xdg_toplevel.set_app_id(spec.namespace.clone());
            xdg_toplevel.set_title(toplevel_title(&spec.id).to_owned());
            xdg_toplevel.set_min_size(640, 480);
            xdg_surface.set_window_geometry(
                0,
                0,
                spec.width.clamp(1, i32::MAX as u32) as i32,
                spec.height.clamp(1, i32::MAX as u32) as i32,
            );
            SurfaceRole::Toplevel {
                xdg_surface,
                xdg_toplevel,
                pending_width: spec.width,
                pending_height: spec.height,
            }
        } else {
            let shell = self
                .state
                .layer_shell
                .as_ref()
                .ok_or_else(|| "layer shell unavailable".to_owned())?;
            let layer = to_layer_shell_layer(spec.role);
            let layer_surface = shell.get_layer_surface(
                &surface,
                target_output.map(|output| &output.proxy),
                layer,
                spec.namespace.clone(),
                &self.queue.handle(),
                spec.id.clone(),
            );
            layer_surface.set_size(spec.width, spec.height);
            layer_surface.set_anchor(zwlr_layer_surface_v1::Anchor::from_bits_truncate(
                spec.anchor.bits(),
            ));
            layer_surface.set_exclusive_zone(spec.exclusive_zone);
            layer_surface.set_margin(
                spec.margins.0,
                spec.margins.1,
                spec.margins.2,
                spec.margins.3,
            );
            layer_surface.set_keyboard_interactivity(to_wp_keyboard_mode(
                spec.keyboard_mode,
                layer_surface.version(),
            ));
            SurfaceRole::Layer(layer_surface)
        };
        surface.commit();
        self.state
            .surface_ids_by_object
            .insert(surface.id(), spec.id.clone());
        let output_id = target_output.map(|output| output.proxy.id().protocol_id());
        self.state.bind_tray_root(&spec.id, &surface, output_id);
        self.state.surfaces.insert(
            spec.id.clone(),
            LiveSurface {
                inhibitor: None,
                input_exclusions: Vec::new(),
                surface,
                role,
                viewport,
                fractional_scale,
                fractional_scale_120: None,
                background_effect: None,
                blur_enabled: false,
                blur_rect: None,
                blur_applied: None,
                configured: false,
                configured_width: spec.width,
                configured_height: spec.height,
                pending_configure: false,
                pending_property_commit: false,
                scale,
                output_id,
                entered_outputs: output_id.into_iter().collect(),
                spec,
                buffers: Vec::new(),
                pending_redraw: false,
                #[cfg(feature = "gpu-gles")]
                egl_window: None,
                using_gpu: false,
                last_buffer_size: None,
                scene: Some(scene.clone()),
                rendered_empty: false,
                frame_callback: None,
                frame_pending: false,
                frame_ready: false,
                wants_frame: wants_frame.unwrap_or(false),
            },
        );
        if self.state.idle_inhibited {
            self.state.sync_idle_inhibitors(&self.queue.handle());
        }
        self.flush_connection()?;
        Ok(())
    }
    pub fn upsert_popup(&mut self, spec: PopupSpec, scene: &Scene) -> Result<(), String> {
        self.upsert_popup_with_frame(spec, scene, false)
    }
    pub fn upsert_popup_with_frame(
        &mut self,
        spec: PopupSpec,
        scene: &Scene,
        wants_frame: bool,
    ) -> Result<(), String> {
        spec.validate()?;
        let can_reuse = self.state.surfaces.get(&spec.id).is_some_and(|live| {
            matches!(
                &live.role,
                SurfaceRole::Popup { popup_spec, .. }
                if popup_spec.parent_id == spec.parent_id
                    && popup_spec.is_parent_popup == spec.is_parent_popup
            )
        });
        if can_reuse {
            let parent_size = self
                .state
                .surfaces
                .get(&spec.parent_id)
                .map(|p| (p.configured_width, p.configured_height));
            let wm_base = self
                .state
                .xdg_wm_base
                .as_ref()
                .ok_or_else(|| "xdg_wm_base unavailable".to_owned())?;
            let qh = self.queue.handle();
            let mut need_recreate = false;
            if let Some(live) = self.state.surfaces.get_mut(&spec.id) {
                let mut size_changed = false;
                if let SurfaceRole::Popup {
                    xdg_popup,
                    popup_spec,
                    reposition_token,
                    ..
                } = &mut live.role
                {
                    let geom_changed = popup_spec.anchor_rect != spec.anchor_rect
                        || popup_spec.size != spec.size
                        || popup_spec.anchor != spec.anchor
                        || popup_spec.gravity != spec.gravity
                        || popup_spec.constraint_adjustment != spec.constraint_adjustment
                        || popup_spec.offset != spec.offset
                        || popup_spec.reactive != spec.reactive;
                    size_changed = popup_spec.size != spec.size;
                    if geom_changed {
                        if xdg_popup.version() >= 3 {
                            let pos = build_positioner(wm_base, &spec, parent_size, &qh);
                            *reposition_token = reposition_token.wrapping_add(1).max(1);
                            xdg_popup.reposition(&pos, *reposition_token);
                            pos.destroy();
                            *popup_spec = spec.clone();
                        } else {
                            need_recreate = true;
                        }
                    }
                }
                if !need_recreate {
                    let popup_id = spec.id.clone();
                    live.spec.width = spec.size.0;
                    live.spec.height = spec.size.1;
                    live.scene = Some(scene.clone());
                    live.wants_frame = wants_frame;
                    let should_render = live.configured && !size_changed;
                    if size_changed && !should_render {
                        live.pending_configure = true;
                        live.surface.commit();
                    }
                    if should_render {
                        render_surface_with_damage_state(
                            &self.connection,
                            &mut self.state,
                            &popup_id,
                            scene,
                            None,
                            &qh,
                        )?;
                    }
                    self.flush_connection()?;
                    return Ok(());
                }
            }
            if need_recreate {
                self.remove_surface(&spec.id);
            }
        } else if self.state.surfaces.contains_key(&spec.id) {
            self.remove_surface(&spec.id);
        }

        let wm_base = self
            .state
            .xdg_wm_base
            .as_ref()
            .ok_or_else(|| "xdg_wm_base unavailable".to_owned())?;
        let compositor = self
            .state
            .compositor
            .as_ref()
            .ok_or_else(|| "wl_compositor unavailable".to_owned())?;
        let parent_info = self
            .state
            .surfaces
            .get(&spec.parent_id)
            .map(|p| {
                let is_layer = matches!(p.role, SurfaceRole::Layer(_));
                (
                    p.output_id,
                    p.scale,
                    p.configured_width,
                    p.configured_height,
                    is_layer,
                )
            })
            .ok_or_else(|| format!("popup parent '{}' not found", spec.parent_id))?;
        let (parent_output_id, parent_scale, parent_w, parent_h, parent_is_layer) = parent_info;
        if spec.is_parent_popup && parent_is_layer {
            return Err(format!("popup parent '{}' is not a popup", spec.parent_id));
        }

        let qh = self.queue.handle();
        let surface = compositor.create_surface(&qh, ());
        let viewport = self
            .state
            .viewporter
            .as_ref()
            .map(|vp| vp.get_viewport(&surface, &qh, ()));
        let fractional_scale = self
            .state
            .fractional_scale_manager
            .as_ref()
            .map(|mgr| mgr.get_fractional_scale(&surface, &qh, spec.id.clone()));
        if fractional_scale.is_none() {
            surface.set_buffer_scale(parent_scale.max(1));
        }
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, spec.id.clone());
        let positioner = build_positioner(wm_base, &spec, Some((parent_w, parent_h)), &qh);
        let xdg_popup = {
            let parent = self
                .state
                .surfaces
                .get(&spec.parent_id)
                .ok_or_else(|| format!("popup parent '{}' not found", spec.parent_id))?;
            match &parent.role {
                SurfaceRole::Layer(layer) => {
                    let popup = xdg_surface.get_popup(None, &positioner, &qh, spec.id.clone());
                    layer.get_popup(&popup);
                    popup
                }
                SurfaceRole::Toplevel {
                    xdg_surface: parent_xdg,
                    ..
                }
                | SurfaceRole::Popup {
                    xdg_surface: parent_xdg,
                    ..
                } => xdg_surface.get_popup(Some(parent_xdg), &positioner, &qh, spec.id.clone()),
            }
        };
        positioner.destroy();
        xdg_surface.set_window_geometry(
            0,
            0,
            spec.size.0.clamp(1, i32::MAX as u32) as i32,
            spec.size.1.clamp(1, i32::MAX as u32) as i32,
        );
        if spec.grab {
            if let Some(serial) = spec.serial.filter(|&s| s != 0) {
                if let Some(seat) = self.state.seat.as_ref() {
                    xdg_popup.grab(seat, serial);
                }
            }
        }
        surface.commit();
        self.state
            .surface_ids_by_object
            .insert(surface.id(), spec.id.clone());
        self.state
            .bind_tray_root(&spec.id, &surface, parent_output_id);
        let synthetic_spec = SurfaceSpec {
            id: spec.id.clone(),
            namespace: spec.id.clone(),
            role: LayerRole::Overlay,
            anchor: Anchor::TOP | Anchor::LEFT,
            width: spec.size.0,
            height: spec.size.1,
            exclusive_zone: 0,
            margins: (0, 0, 0, 0),
            keyboard_mode: if spec.grab {
                KeyboardMode::OnDemand
            } else {
                KeyboardMode::None
            },
            input_rect: None,
        };
        let popup_w = spec.size.0;
        let popup_h = spec.size.1;
        self.state.surfaces.insert(
            spec.id.clone(),
            LiveSurface {
                inhibitor: None,
                input_exclusions: Vec::new(),
                surface,
                role: SurfaceRole::Popup {
                    xdg_surface,
                    xdg_popup,
                    popup_spec: spec,
                    pending_width: popup_w,
                    pending_height: popup_h,
                    configured_x: 0,
                    configured_y: 0,
                    reposition_token: 0,
                },
                viewport,
                fractional_scale,
                fractional_scale_120: None,
                background_effect: None,
                blur_enabled: false,
                blur_rect: None,
                blur_applied: None,
                configured: false,
                configured_width: popup_w,
                configured_height: popup_h,
                pending_configure: false,
                pending_property_commit: false,
                scale: parent_scale.max(1),
                output_id: parent_output_id,
                entered_outputs: parent_output_id.into_iter().collect(),
                spec: synthetic_spec,
                buffers: Vec::new(),
                pending_redraw: false,
                #[cfg(feature = "gpu-gles")]
                egl_window: None,
                using_gpu: false,
                last_buffer_size: None,
                scene: Some(scene.clone()),
                rendered_empty: false,
                frame_callback: None,
                frame_pending: false,
                frame_ready: false,
                wants_frame,
            },
        );
        self.flush_connection()?;
        Ok(())
    }
    pub fn reposition_popup(&mut self, spec: &PopupSpec) -> Result<(), String> {
        spec.validate()?;
        let wm_base = self
            .state
            .xdg_wm_base
            .as_ref()
            .ok_or_else(|| "xdg_wm_base unavailable".to_owned())?;
        let parent_size = self
            .state
            .surfaces
            .get(&spec.parent_id)
            .map(|p| (p.configured_width, p.configured_height));
        let qh = self.queue.handle();
        let Some(live) = self.state.surfaces.get_mut(&spec.id) else {
            return Err(format!("popup '{}' not found", spec.id));
        };
        let SurfaceRole::Popup {
            xdg_popup,
            popup_spec,
            reposition_token,
            ..
        } = &mut live.role
        else {
            return Err(format!("surface '{}' is not a popup", spec.id));
        };
        if popup_spec.parent_id != spec.parent_id
            || popup_spec.is_parent_popup != spec.is_parent_popup
        {
            return Err("cannot reparent an existing xdg_popup".to_owned());
        }
        if xdg_popup.version() < 3 {
            return Err("xdg_popup reposition requires xdg_wm_base v3+".to_owned());
        }
        let pos = build_positioner(wm_base, spec, parent_size, &qh);
        *reposition_token = reposition_token.wrapping_add(1).max(1);
        xdg_popup.reposition(&pos, *reposition_token);
        pos.destroy();
        *popup_spec = spec.clone();
        live.spec.width = spec.size.0;
        live.spec.height = spec.size.1;
        live.pending_configure = true;
        live.surface.commit();
        self.flush_connection()
    }
    pub fn remove_popup(&mut self, id: &str) {
        self.remove_surface(id);
    }
    pub fn set_input_exclusions(&mut self, id: &str, rects: &[(i32, i32, i32, i32)]) {
        let (Some(compositor), Some(live)) = (
            self.state.compositor.as_ref(),
            self.state.surfaces.get_mut(id),
        ) else {
            return;
        };
        if live.input_exclusions == rects {
            return;
        }
        live.input_exclusions = rects.to_vec();
        let region = compositor.create_region(&self.queue.handle(), ());
        region.add(0, 0, live.spec.width as i32, live.spec.height as i32);
        for &(x, y, w, h) in rects {
            if w > 0 && h > 0 {
                region.subtract(x, y, w, h);
            }
        }
        live.surface.set_input_region(Some(&region));
        region.destroy();
        live.surface.commit();
    }

    pub fn set_surface_input_rect(&mut self, id: &str, rect: Option<(i32, i32, i32, i32)>) {
        let (Some(compositor), Some(live)) = (
            self.state.compositor.as_ref(),
            self.state.surfaces.get_mut(id),
        ) else {
            return;
        };
        if live.spec.input_rect == rect {
            return;
        }
        live.spec.input_rect = rect;
        apply_input_region(compositor, &live.surface, &live.spec, &self.queue.handle());
        live.surface.commit();
        let _ = self.flush_connection();
    }
    pub fn set_surface_passthrough(&mut self, id: &str, passthrough: bool) {
        let (Some(compositor), Some(live)) = (
            self.state.compositor.as_ref(),
            self.state.surfaces.get_mut(id),
        ) else {
            return;
        };
        let target_role = if passthrough {
            LayerRole::OverlayPassthrough
        } else {
            LayerRole::Overlay
        };
        if live.spec.role == target_role {
            return;
        }
        live.spec.role = target_role;
        apply_input_region(compositor, &live.surface, &live.spec, &self.queue.handle());
        live.surface.commit();
        let _ = self.flush_connection();
    }
    pub fn lock_session(&mut self, initial_scenes: &[(String, Scene)]) -> Result<bool, String> {
        let Some(manager) = self.state.lock_manager.as_ref() else {
            return Ok(false);
        };
        if self.state.lock_state.is_some() {
            return Ok(true);
        }
        if !self.state.outputs.is_empty() && initial_scenes.is_empty() {
            return Err("lock scene required for each connected output".to_owned());
        }
        let compositor = self
            .state
            .compositor
            .as_ref()
            .ok_or_else(|| "wl_compositor unavailable".to_owned())?;
        self.state.lock_finished = false;
        let lock = manager.lock(&self.queue.handle(), ());
        let mut surfaces = HashMap::new();
        for output in self.state.outputs.values() {
            let Some((_, scene)) = initial_scenes
                .iter()
                .find(|(name, _)| !name.is_empty() && name == &output.info.name)
                .or_else(|| initial_scenes.first())
            else {
                for live in surfaces.into_values() {
                    teardown_lock_surface(&mut self.state, live);
                }
                lock.destroy();
                return Err("lock scene required for each connected output".to_owned());
            };
            let surface = compositor.create_surface(&self.queue.handle(), ());
            let lock_id = if output.info.name.is_empty() {
                "kaze-lockscreen".to_owned()
            } else {
                format!("kaze-lockscreen:{}", output.info.name)
            };
            let scale = output.info.scale.max(1);
            let viewport = self
                .state
                .viewporter
                .as_ref()
                .map(|vp| vp.get_viewport(&surface, &self.queue.handle(), ()));
            let fractional_scale = self.state.fractional_scale_manager.as_ref().map(|mgr| {
                mgr.get_fractional_scale(&surface, &self.queue.handle(), lock_id.clone())
            });
            if fractional_scale.is_none() {
                surface.set_buffer_scale(scale);
            }
            let lock_surface = lock.get_lock_surface(
                &surface,
                &output.proxy,
                &self.queue.handle(),
                output.global_name,
            );
            self.state
                .surface_ids_by_object
                .insert(surface.id(), lock_id.clone());
            let output_id = output.proxy.id().protocol_id();
            surfaces.insert(
                output.global_name,
                LockSurface {
                    lock_id,
                    surface,
                    lock_surface,
                    viewport,
                    fractional_scale,
                    fractional_scale_120: None,
                    output_id,
                    entered_outputs: vec![output_id],
                    width: output.info.width.max(1),
                    height: output.info.height.max(1),
                    scale,
                    configured: false,
                    scene: scene.clone(),
                    buffers: Vec::new(),
                    pending_redraw: false,
                    #[cfg(feature = "gpu-gles")]
                    egl_window: None,
                    using_gpu: false,
                    last_buffer_size: None,
                    frame_callback: None,
                    frame_pending: false,
                    frame_ready: false,
                    sleep_frame: None,
                    sleep_ready: false,
                },
            );
        }
        self.state.lock_state = Some(LockState {
            lock,
            confirmed: false,
            surfaces,
        });
        self.flush_nonblocking()?;
        Ok(true)
    }
    pub fn lock_surface_sizes(&self) -> Vec<(String, u32, u32)> {
        let Some(lock) = &self.state.lock_state else {
            return Vec::new();
        };
        lock.surfaces
            .iter()
            .filter_map(|(global_name, surface)| {
                let output = self
                    .state
                    .outputs
                    .values()
                    .find(|output| output.global_name == *global_name)?;
                Some((output.info.name.clone(), surface.width, surface.height))
            })
            .collect()
    }
    pub fn update_lock_scene(&mut self, output_name: &str, scene: &Scene) -> Result<(), String> {
        let target_globals: Vec<u32> = if output_name.is_empty() {
            Vec::new()
        } else {
            self.state
                .outputs
                .values()
                .filter(|output| output.info.name == output_name)
                .map(|output| output.global_name)
                .collect()
        };
        let lock = self
            .state
            .lock_state
            .as_mut()
            .ok_or_else(|| "session is not locked".to_owned())?;
        let mut to_render = Vec::new();
        for (&global_name, surface) in &mut lock.surfaces {
            if output_name.is_empty() || target_globals.contains(&global_name) {
                surface.scene = scene.clone();
                if surface.configured {
                    to_render.push(global_name);
                }
            }
        }
        let qh = self.queue.handle();
        for global_name in to_render {
            render_lock_surface_state(&self.connection, &mut self.state, global_name, &qh)?;
        }
        self.flush_connection()
    }
    pub fn ensure_lock_surfaces(
        &mut self,
        mut render_for_output: impl FnMut(&OutputInfo) -> Scene,
    ) -> Result<(), String> {
        let Some(compositor) = self.state.compositor.as_ref() else {
            return Ok(());
        };
        let Some(lock_state) = self.state.lock_state.as_mut() else {
            return Ok(());
        };
        let mut added = false;
        for output in self.state.outputs.values() {
            if lock_state.surfaces.contains_key(&output.global_name) {
                continue;
            }
            let scene = render_for_output(&output.info);
            let surface = compositor.create_surface(&self.queue.handle(), ());
            let lock_id = if output.info.name.is_empty() {
                "kaze-lockscreen".to_owned()
            } else {
                format!("kaze-lockscreen:{}", output.info.name)
            };
            let scale = output.info.scale.max(1);
            let viewport = self
                .state
                .viewporter
                .as_ref()
                .map(|vp| vp.get_viewport(&surface, &self.queue.handle(), ()));
            let fractional_scale = self.state.fractional_scale_manager.as_ref().map(|mgr| {
                mgr.get_fractional_scale(&surface, &self.queue.handle(), lock_id.clone())
            });
            if fractional_scale.is_none() {
                surface.set_buffer_scale(scale);
            }
            let lock_surface = lock_state.lock.get_lock_surface(
                &surface,
                &output.proxy,
                &self.queue.handle(),
                output.global_name,
            );
            self.state
                .surface_ids_by_object
                .insert(surface.id(), lock_id.clone());
            let output_id = output.proxy.id().protocol_id();
            lock_state.surfaces.insert(
                output.global_name,
                LockSurface {
                    lock_id,
                    surface,
                    lock_surface,
                    viewport,
                    fractional_scale,
                    fractional_scale_120: None,
                    output_id,
                    entered_outputs: vec![output_id],
                    width: output.info.width.max(1),
                    height: output.info.height.max(1),
                    scale,
                    configured: false,
                    scene,
                    buffers: Vec::new(),
                    pending_redraw: false,
                    #[cfg(feature = "gpu-gles")]
                    egl_window: None,
                    using_gpu: false,
                    last_buffer_size: None,
                    frame_callback: None,
                    frame_pending: false,
                    frame_ready: false,
                    sleep_frame: None,
                    sleep_ready: false,
                },
            );
            added = true;
        }
        if added {
            self.flush_connection()?;
        }
        Ok(())
    }
    pub fn unlock_session(&mut self) -> Result<(), String> {
        if let Some(lock) = self.state.lock_state.take() {
            if lock.confirmed {
                lock.lock.unlock_and_destroy();
            } else {
                lock.lock.destroy();
            }
            for surface in lock.surfaces.into_values() {
                teardown_lock_surface(&mut self.state, surface);
            }
        }
        self.flush_connection()
    }
    pub fn present_ui(&mut self, spec: SurfaceSpec, ui_root: &mut UiRoot) -> Result<(), String> {
        let style = ThemeStyle {
            surface: kaze_theme::color::RgbaColor::rgba(0.075, 0.075, 0.09, 1.0),
            surface_variant: kaze_theme::color::RgbaColor::rgba(0.13, 0.13, 0.16, 1.0),
            primary: kaze_theme::color::RgbaColor::rgba(0.55, 0.78, 0.72, 1.0),
            on_primary: kaze_theme::color::RgbaColor::rgba(0.06, 0.12, 0.11, 1.0),
            text: kaze_theme::color::RgbaColor::rgba(0.91, 0.91, 0.94, 1.0),
            muted: kaze_theme::color::RgbaColor::rgba(0.62, 0.63, 0.68, 1.0),
            outline: kaze_theme::color::RgbaColor::rgba(0.30, 0.31, 0.36, 1.0),
            danger: kaze_theme::color::RgbaColor::rgba(0.82, 0.36, 0.39, 1.0),
            radius: 8.0,
            spacing: 8.0,
            elevation: 4.0,
            typography_scale: 1.0,
            resolved_palette: None,
        };
        self.present_ui_with_style(spec, ui_root, &style)
    }
    pub fn present_ui_with_style(
        &mut self,
        spec: SurfaceSpec,
        ui_root: &mut UiRoot,
        style: &ThemeStyle,
    ) -> Result<(), String> {
        let list = ui_root.paint(style);
        let scene = ui_draw_list_to_scene(&list, spec.width, spec.height);
        self.upsert_surface(spec, &scene)
    }
    pub fn remove_surface(&mut self, id: &str) {
        teardown_surface_tree(&mut self.state, id);
    }
    pub fn drain_input_events(&mut self) -> Vec<(String, InputEvent)> {
        std::mem::take(&mut self.state.input_events)
            .into_iter()
            .filter(|(_, ev, _)| {
                !matches!(ev, InputEvent::Scroll { dx, dy, .. } if *dx == 0.0 && *dy == 0.0)
            })
            .map(|(id, ev, _)| (id, ev))
            .collect()
    }
    pub fn drain_input_events_with_origin(
        &mut self,
    ) -> Vec<(String, InputEvent, Option<InputMeta>)> {
        std::mem::take(&mut self.state.input_events)
    }
    pub fn drain_input_events_with_meta(
        &mut self,
    ) -> Vec<(String, InputEvent, Option<ScrollMeta>)> {
        self.drain_input_events_with_origin()
            .into_iter()
            .map(|(id, event, meta)| (id, event, meta.and_then(InputMeta::scroll)))
            .collect()
    }
}

fn to_layer_shell_layer(role: LayerRole) -> zwlr_layer_shell_v1::Layer {
    match role {
        LayerRole::Background => zwlr_layer_shell_v1::Layer::Background,
        LayerRole::Bottom => zwlr_layer_shell_v1::Layer::Bottom,
        LayerRole::Top | LayerRole::Toplevel => zwlr_layer_shell_v1::Layer::Top,
        LayerRole::Overlay | LayerRole::OverlayPassthrough => zwlr_layer_shell_v1::Layer::Overlay,
    }
}

fn to_wp_keyboard_mode(
    mode: KeyboardMode,
    layer_version: u32,
) -> zwlr_layer_surface_v1::KeyboardInteractivity {
    match mode {
        KeyboardMode::None => zwlr_layer_surface_v1::KeyboardInteractivity::None,
        KeyboardMode::Exclusive => zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive,
        KeyboardMode::OnDemand if layer_version >= 4 => {
            zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand
        }
        KeyboardMode::OnDemand => zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive,
    }
}

fn build_positioner(
    wm_base: &XdgWmBase,
    spec: &PopupSpec,
    parent_size: Option<(u32, u32)>,
    qh: &QueueHandle<WaylandState>,
) -> XdgPositioner {
    let pos = wm_base.create_positioner(qh, ());
    pos.set_size(
        spec.size.0.clamp(1, i32::MAX as u32) as i32,
        spec.size.1.clamp(1, i32::MAX as u32) as i32,
    );
    pos.set_anchor_rect(
        spec.anchor_rect.0,
        spec.anchor_rect.1,
        spec.anchor_rect.2.max(1),
        spec.anchor_rect.3.max(1),
    );
    if let Ok(anchor) = xdg_positioner::Anchor::try_from(spec.anchor) {
        pos.set_anchor(anchor);
    }
    if let Ok(gravity) = xdg_positioner::Gravity::try_from(spec.gravity) {
        pos.set_gravity(gravity);
    }
    pos.set_constraint_adjustment(xdg_positioner::ConstraintAdjustment::from_bits_truncate(
        spec.constraint_adjustment,
    ));
    pos.set_offset(spec.offset.0, spec.offset.1);
    if pos.version() >= 3 {
        if spec.reactive {
            pos.set_reactive();
        }
        if let Some((pw, ph)) = parent_size {
            if pw > 0 && ph > 0 {
                pos.set_parent_size(
                    pw.min(i32::MAX as u32) as i32,
                    ph.min(i32::MAX as u32) as i32,
                );
            }
        }
    }
    pos
}

fn teardown_surface_tree(state: &mut WaylandState, id: &str) {
    teardown_surface_tree_with_dismiss(state, id, false);
}

fn teardown_surface_tree_with_dismiss(
    state: &mut WaylandState,
    id: &str,
    record_dismissed_popups: bool,
) {
    let Some(surface) = state.surfaces.remove(id) else {
        return;
    };
    let is_popup = matches!(surface.role, SurfaceRole::Popup { .. });
    if record_dismissed_popups
        && is_popup
        && !state.dismissed_popups.iter().any(|existing| existing == id)
    {
        state.dismissed_popups.push(id.to_owned());
    }
    let mut children: Vec<String> = state
        .surfaces
        .iter()
        .filter_map(|(child_id, child)| match &child.role {
            SurfaceRole::Popup { popup_spec, .. } if popup_spec.parent_id == id => {
                Some(child_id.clone())
            }
            _ => None,
        })
        .collect();
    children.sort();
    for child_id in children {
        teardown_surface_tree_with_dismiss(state, &child_id, record_dismissed_popups);
    }
    teardown_live_surface(state, id, surface);
}

fn teardown_live_surface(state: &mut WaylandState, id: &str, surface: LiveSurface) {
    state.surface_ids_by_object.remove(&surface.surface.id());
    state.pending_redraws.retain(|pending| pending != id);
    if state.pointer_focus.as_deref() == Some(id) {
        state.pointer_focus = None;
        state.cursor_shape = None;
        state.pending_scroll = PendingScroll::default();
    }
    if state.keyboard_focus.as_deref() == Some(id) {
        state.keyboard_focus = None;
        state.compose_preedit_active = false;
        if let Some(compose) = &mut state.compose_state {
            compose.reset();
        }
    }
    if state.ime_surface.as_deref() == Some(id) {
        state.ime_surface = None;
        state.ime_active_preedit = false;
        state.ime_pending_preedit = None;
        state.ime_pending_commit = None;
        state.ime_pending_delete = None;
    }
    if state
        .active_touch
        .as_ref()
        .is_some_and(|(_, sid, _)| sid == id)
    {
        state.active_touch = None;
    }
    if state
        .held_key
        .as_ref()
        .is_some_and(|held| held.surface_id == id)
    {
        state.held_key = None;
    }
    drop(surface.frame_callback);
    #[cfg(feature = "gpu-gles")]
    if let Some(win) = surface.egl_window {
        state.destroy_egl_window(win);
    }
    if !surface.buffers.is_empty() {
        state.queue_deferred_redraws();
    }
    for slot in surface.buffers {
        slot.buffer.destroy();
    }
    if let Some(effect) = surface.background_effect {
        effect.set_blur_region(None);
        effect.destroy();
    }
    if let Some(fs) = surface.fractional_scale {
        fs.destroy();
    }
    if let Some(vp) = surface.viewport {
        vp.destroy();
    }
    if let Some(inhibitor) = surface.inhibitor {
        inhibitor.destroy();
    }
    surface.role.destroy();
    surface.surface.destroy();
}

pub fn tessellate_blur_rects(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    radius: f32,
) -> Vec<(i32, i32, i32, i32)> {
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let max_r = (w as f32 * 0.5).min(h as f32 * 0.5);
    let r = if radius.is_finite() {
        radius.clamp(0.0, max_r)
    } else {
        0.0
    };
    if r <= 0.5 {
        return vec![(x, y, w, h)];
    }
    let strip_px = if r <= 24.0 { 1 } else { 2 };
    let band = r.ceil() as i32;
    let middle_y = y + band;
    let middle_h = h - band * 2;
    let mut out = Vec::new();
    let inset = |dist: f32| -> i32 {
        let dy = r - dist;
        if dy <= 0.0 {
            0
        } else {
            (r - (r * r - dy * dy).max(0.0).sqrt()).ceil() as i32
        }
    };
    let mut row = 0;
    while row < band {
        let row_h = strip_px.min(band - row);
        let sample = (row + row_h) as f32;
        let edge_inset = inset(sample);
        let rw = w - edge_inset * 2;
        if rw > 0 {
            out.push((x + edge_inset, y + row, rw, row_h));
        }
        row += row_h;
    }
    if middle_h > 0 {
        out.push((x, middle_y, w, middle_h));
    }
    let bottom_start = y + h - band;
    let mut row = 0;
    while row < band {
        let row_h = strip_px.min(band - row);
        let sample = (band - row) as f32;
        let edge_inset = inset(sample);
        let rw = w - edge_inset * 2;
        if rw > 0 {
            out.push((x + edge_inset, bottom_start + row, rw, row_h));
        }
        row += row_h;
    }
    out
}

fn blur_intersects_surface(rects: &[(i32, i32, i32, i32)], surf_w: u32, surf_h: u32) -> bool {
    if surf_w == 0 || surf_h == 0 {
        return false;
    }
    rects.iter().any(|&(rx, ry, rw, rh)| {
        rw > 0
            && rh > 0
            && i64::from(rx) < i64::from(surf_w)
            && i64::from(ry) < i64::from(surf_h)
            && i64::from(rx) + i64::from(rw) > 0
            && i64::from(ry) + i64::from(rh) > 0
    })
}

fn apply_surface_blur_region(
    live: &mut LiveSurface,
    manager: &ExtBackgroundEffectManagerV1,
    compositor: &WlCompositor,
    qh: &QueueHandle<WaylandState>,
) -> bool {
    if !live.blur_enabled {
        return false;
    }
    let surf_w = live.configured_width.max(live.spec.width).max(1);
    let surf_h = live.configured_height.max(live.spec.height).max(1);
    let (rx, ry, rw, rh, raw_radius) =
        live.blur_rect
            .unwrap_or((0, 0, surf_w as i32, surf_h as i32, 0.0));
    let radius = if raw_radius.is_finite() {
        raw_radius
    } else {
        0.0
    };
    let sanitized_blur_rect = live.blur_rect.map(|(x, y, w, h, _)| (x, y, w, h, radius));
    let key = (sanitized_blur_rect, surf_w, surf_h);
    if live.blur_applied == Some(key) {
        return false;
    }
    live.blur_applied = Some(key);
    if rw <= 0 || rh <= 0 {
        if let Some(effect) = live.background_effect.as_ref() {
            effect.set_blur_region(None);
            return true;
        }
        return false;
    }
    let rects = tessellate_blur_rects(rx, ry, rw, rh, radius);
    if !blur_intersects_surface(&rects, surf_w, surf_h) {
        if let Some(effect) = live.background_effect.as_ref() {
            effect.set_blur_region(None);
            return true;
        }
        return false;
    }
    let effect = live
        .background_effect
        .get_or_insert_with(|| manager.get_background_effect(&live.surface, qh, ()));
    let region = compositor.create_region(qh, ());
    for (x, y, w, h) in rects {
        if w > 0 && h > 0 {
            region.add(x, y, w, h);
        }
    }
    effect.set_blur_region(Some(&region));
    region.destroy();
    true
}

pub fn compute_buffer_damage_rect(
    logical_damage: (i32, i32, i32, i32),
    logical_size: (u32, u32),
    buffer_size: (u32, u32),
) -> Option<(i32, i32, i32, i32)> {
    let (lx, ly, lw, lh) = logical_damage;
    if lw <= 0 || lh <= 0 || logical_size.0 == 0 || logical_size.1 == 0 {
        return None;
    }
    let scale_x = buffer_size.0 as f64 / logical_size.0 as f64;
    let scale_y = buffer_size.1 as f64 / logical_size.1 as f64;
    let max_w = buffer_size.0.min(i32::MAX as u32) as i32;
    let max_h = buffer_size.1.min(i32::MAX as u32) as i32;
    let x0 = ((f64::from(lx) * scale_x).floor() as i32).clamp(0, max_w);
    let y0 = ((f64::from(ly) * scale_y).floor() as i32).clamp(0, max_h);
    let x1 = (((f64::from(lx) + f64::from(lw)) * scale_x).ceil() as i32).clamp(0, max_w);
    let y1 = (((f64::from(ly) + f64::from(lh)) * scale_y).ceil() as i32).clamp(0, max_h);
    let bw = x1 - x0;
    let bh = y1 - y0;
    (bw > 0 && bh > 0).then_some((x0, y0, bw, bh))
}

fn apply_input_region(
    compositor: &WlCompositor,
    surface: &WlSurface,
    spec: &SurfaceSpec,
    qh: &QueueHandle<WaylandState>,
) {
    if spec.role == LayerRole::OverlayPassthrough {
        let empty_region = compositor.create_region(qh, ());
        surface.set_input_region(Some(&empty_region));
        empty_region.destroy();
    } else if let Some((x, y, w, h)) = spec.input_rect {
        let region = compositor.create_region(qh, ());
        if w > 0 && h > 0 {
            region.add(x, y, w, h);
        }
        surface.set_input_region(Some(&region));
        region.destroy();
    } else {
        surface.set_input_region(None);
    }
}

fn scene_is_empty(scene: &Scene) -> bool {
    scene.commands.is_empty() && scene.paint_scene.is_none() && scene.transition.is_none()
}

pub(crate) fn surface_eligible_for_gpu(logical_w: u32, logical_h: u32, empty_scene: bool) -> bool {
    !empty_scene && (logical_w > 32 || logical_h > 32)
}

#[cfg(feature = "gpu-gles")]
impl WaylandState {
    fn destroy_egl_window(&mut self, win: crate::egl_surface::EglWindow) {
        if let Some(egl) = self.egl.as_mut() {
            if let Err(err) = egl.destroy_window(win) {
                self.handle_egl_error(err, None, None);
            }
        }
    }

    fn handle_egl_error(
        &mut self,
        err: crate::egl_surface::EglCallError,
        skip_surface_id: Option<&str>,
        skip_lock_global: Option<u32>,
    ) {
        self.gpu_fallbacks = self.gpu_fallbacks.saturating_add(1);
        self.last_fallback_reason = Some(err.to_string());
        if err.is_fatal() {
            if let Some(egl) = self.egl.take() {
                handle_fatal_egl_error(self, egl, skip_surface_id, skip_lock_global);
            }
        }
    }
}

#[cfg(feature = "gpu-gles")]
fn handle_fatal_egl_error(
    state: &mut WaylandState,
    mut egl: crate::egl_surface::EglRuntime,
    skip_surface_id: Option<&str>,
    skip_lock_global: Option<u32>,
) {
    state.egl_unavailable = true;
    let mut destroy = |win| {
        if let Err(err) = egl.destroy_window(win) {
            state.last_fallback_reason = Some(err.to_string());
        }
    };
    let mut other_gpu_ids = Vec::new();
    for (other_id, surf) in &mut state.surfaces {
        if let Some(win) = surf.egl_window.take() {
            destroy(win);
            surf.using_gpu = false;
            if skip_surface_id != Some(other_id.as_str()) && surf.configured {
                other_gpu_ids.push(other_id.clone());
            }
        }
    }
    let mut other_lock_globals = Vec::new();
    if let Some(lock) = state.lock_state.as_mut() {
        for (&global_name, surf) in &mut lock.surfaces {
            if let Some(win) = surf.egl_window.take() {
                destroy(win);
                surf.using_gpu = false;
                if skip_lock_global != Some(global_name) && surf.configured {
                    other_lock_globals.push(global_name);
                }
            }
        }
    }
    egl.shutdown();
    for other_id in other_gpu_ids {
        if is_wallpaper_surface_id(&other_id)
            && state
                .surfaces
                .get(&other_id)
                .is_some_and(|s| s.scene.is_none())
        {
            state.wallpaper_redraw_needed = true;
        } else {
            state.queue_redraw(&other_id);
        }
    }
    for global_name in other_lock_globals {
        state.queue_lock_redraw(global_name);
    }
}

fn render_surface_with_damage_state(
    #[allow(unused_variables)] connection: &Connection,
    state: &mut WaylandState,
    id: &str,
    scene: &Scene,
    damage: Option<(i32, i32, i32, i32)>,
    queue: &QueueHandle<WaylandState>,
) -> Result<(), String> {
    let (
        logical_w,
        logical_h,
        width,
        height,
        use_viewport_1x1,
        use_fractional,
        empty_scene,
        size_changed,
    ) = {
        let Some(live) = state.surfaces.get(id) else {
            return Ok(());
        };
        let logical_w = live.configured_width.max(1);
        let logical_h = live.configured_height.max(1);
        let empty_scene = scene_is_empty(scene);
        let (width, height, use_viewport_1x1, use_fractional) =
            if empty_scene && live.viewport.is_some() {
                (1u32, 1u32, true, false)
            } else if let (Some(scale_120), Some(_)) = (live.fractional_scale_120, &live.viewport) {
                let bw = u32::try_from(((logical_w as u64 * scale_120 as u64 + 60) / 120).max(1))
                    .map_err(|_| "fractional buffer dimensions overflow".to_owned())?;
                let bh = u32::try_from(((logical_h as u64 * scale_120 as u64 + 60) / 120).max(1))
                    .map_err(|_| "fractional buffer dimensions overflow".to_owned())?;
                (bw, bh, false, true)
            } else {
                let (bw, bh) = scaled_buffer_size(logical_w, logical_h, live.scale)
                    .ok_or_else(|| "scaled buffer dimensions overflow".to_owned())?;
                (bw, bh, false, false)
            };
        let size_changed = live.last_buffer_size != Some((width, height));
        (
            logical_w,
            logical_h,
            width,
            height,
            use_viewport_1x1,
            use_fractional,
            empty_scene,
            size_changed,
        )
    };

    #[cfg(feature = "gpu-gles")]
    {
        let effective_mode = state.effective_render_backend();
        let wants_gpu = surface_eligible_for_gpu(logical_w, logical_h, empty_scene)
            && state.egl_init_allowed
            && !state.egl_unavailable
            && effective_mode != RenderBackendMode::Shm
            && state.gpu_surface_filter.allows(id);
        if wants_gpu {
            if state.egl.is_none() {
                let display_ptr = connection
                    .backend()
                    .display_ptr()
                    .cast::<std::ffi::c_void>();
                match unsafe {
                    crate::egl_surface::EglRuntime::init(display_ptr, state.allow_software_gl)
                } {
                    Ok(runtime) => {
                        state.egl = Some(runtime);
                    }
                    Err(reason) => {
                        state.egl_unavailable = true;
                        state.gpu_fallbacks = state.gpu_fallbacks.saturating_add(1);
                        state.last_fallback_reason = Some(reason);
                    }
                }
            }
            if let Some(mut egl) = state.egl.take() {
                let t0 = Instant::now();
                let gpu_result: Result<(), crate::egl_surface::EglCallError> = (|| {
                    let Some(live) = state.surfaces.get_mut(id) else {
                        return Ok(());
                    };
                    if live.egl_window.is_none() {
                        let surf_ptr = live.surface.id().as_ptr().cast::<std::ffi::c_void>();
                        let win = unsafe { egl.create_window(surf_ptr, width, height) }?;
                        live.egl_window = Some(win);
                    }
                    let Some(win) = live.egl_window.as_mut() else {
                        return Err(crate::egl_surface::EglCallError::Surface(
                            "missing EGL window".to_owned(),
                        ));
                    };
                    egl.resize_window(win, width, height);
                    if use_fractional {
                        live.surface.set_buffer_scale(1);
                        if let Some(vp) = &live.viewport {
                            vp.set_destination(
                                logical_w.clamp(1, i32::MAX as u32) as i32,
                                logical_h.clamp(1, i32::MAX as u32) as i32,
                            );
                        }
                    } else {
                        live.surface.set_buffer_scale(live.scale.max(1));
                        if let Some(vp) = &live.viewport {
                            vp.set_destination(-1, -1);
                        }
                    }
                    let render_scale = compute_render_scale(
                        logical_w,
                        logical_h,
                        scene,
                        use_fractional,
                        live.fractional_scale_120,
                        live.scale,
                    );
                    egl.render_scene(win, scene, render_scale)?;
                    if live.wants_frame && !live.frame_pending {
                        let cb = live.surface.frame(queue, live.surface.id());
                        live.frame_callback = Some(cb);
                        live.frame_pending = true;
                    }
                    let buf_damage = if size_changed || live.rendered_empty {
                        None
                    } else {
                        damage.and_then(|dmg| {
                            compute_buffer_damage_rect(dmg, (logical_w, logical_h), (width, height))
                        })
                    };
                    egl.swap_buffers(win, buf_damage)?;
                    live.using_gpu = true;
                    live.pending_redraw = false;
                    live.rendered_empty = false;
                    live.last_buffer_size = Some((width, height));
                    prune_stale_buffers(&mut live.buffers, None);
                    Ok(())
                })();
                state.egl = Some(egl);
                match gpu_result {
                    Ok(()) => {
                        state.gpu_swaps = state.gpu_swaps.saturating_add(1);
                        state.record_tray_commit(id);
                        state.record_frame_time(t0.elapsed());
                        return Ok(());
                    }
                    Err(err) => state.handle_egl_error(err, Some(id), None),
                }
            }
        }
        if let Some(live) = state.surfaces.get_mut(id) {
            live.using_gpu = false;
            if let Some(win) = live.egl_window.take() {
                state.destroy_egl_window(win);
            }
        }
    }

    let t0 = Instant::now();
    let index = state.acquire_shm_slot(ShmTarget::Surface(id), width, height, queue)?;
    let Some(live) = state.surfaces.get_mut(id) else {
        return Ok(());
    };
    let Some(index) = index else {
        live.pending_redraw = true;
        return Ok(());
    };
    let damage = if live.pending_redraw { None } else { damage };
    let res = render_surface_shm(
        index,
        live,
        scene,
        damage,
        queue,
        logical_w,
        logical_h,
        width,
        height,
        use_viewport_1x1,
        use_fractional,
        empty_scene,
        size_changed,
    );
    if res.is_ok() {
        live.pending_redraw = false;
        state.shm_commits = state.shm_commits.saturating_add(1);
        state.record_tray_commit(id);
        state.record_frame_time(t0.elapsed());
    }
    res
}

#[allow(clippy::too_many_arguments)]
fn render_surface_shm(
    index: usize,
    live: &mut LiveSurface,
    scene: &Scene,
    damage: Option<(i32, i32, i32, i32)>,
    queue: &QueueHandle<WaylandState>,
    logical_w: u32,
    logical_h: u32,
    width: u32,
    height: u32,
    use_viewport_1x1: bool,
    use_fractional: bool,
    empty_scene: bool,
    size_changed: bool,
) -> Result<(), String> {
    let render_scale = compute_render_scale(
        logical_w,
        logical_h,
        scene,
        use_fractional,
        live.fractional_scale_120,
        live.scale,
    );
    let slot = &mut live.buffers[index];
    let dst_w = logical_w.clamp(1, i32::MAX as u32) as i32;
    let dst_h = logical_h.clamp(1, i32::MAX as u32) as i32;
    if use_viewport_1x1 {
        slot.storage
            .clear_transparent()
            .map_err(|error| error.to_string())?;
        live.surface.set_buffer_scale(1);
        if let Some(vp) = &live.viewport {
            vp.set_destination(dst_w, dst_h);
        }
    } else {
        if use_fractional {
            live.surface.set_buffer_scale(1);
            if let Some(vp) = &live.viewport {
                vp.set_destination(dst_w, dst_h);
            }
        } else {
            live.surface.set_buffer_scale(live.scale.max(1));
            if let Some(vp) = &live.viewport {
                vp.set_destination(-1, -1);
            }
        }
        slot.storage
            .render_fitted(scene, render_scale)
            .map_err(|error| error.to_string())?;
    }
    slot.in_use = true;
    live.rendered_empty = empty_scene;
    live.last_buffer_size = Some((width, height));
    live.surface.attach(Some(&slot.buffer), 0, 0);
    if size_changed || use_viewport_1x1 || damage.is_none() {
        live.surface
            .damage_buffer(0, 0, width as i32, height as i32);
    } else if let Some(dmg) = damage {
        if let Some((bx, by, bw, bh)) =
            compute_buffer_damage_rect(dmg, (logical_w, logical_h), (width, height))
        {
            live.surface.damage_buffer(bx, by, bw, bh);
        }
    }
    if live.wants_frame && !live.frame_pending {
        let cb = live.surface.frame(queue, live.surface.id());
        live.frame_callback = Some(cb);
        live.frame_pending = true;
    }
    live.surface.commit();
    Ok(())
}

fn render_lock_surface_state(
    #[allow(unused_variables)] connection: &Connection,
    state: &mut WaylandState,
    global_name: u32,
    queue: &QueueHandle<WaylandState>,
) -> Result<(), String> {
    let (lock_id, logical_w, logical_h, width, height, use_fractional, scene, empty_scene) = {
        let Some(live) = state
            .lock_state
            .as_ref()
            .and_then(|lock| lock.surfaces.get(&global_name))
            .filter(|live| live.configured)
        else {
            return Ok(());
        };
        let logical_w = live.width.max(1);
        let logical_h = live.height.max(1);
        let (width, height, use_fractional) =
            if let (Some(scale_120), Some(_)) = (live.fractional_scale_120, &live.viewport) {
                let bw = u32::try_from(((logical_w as u64 * scale_120 as u64 + 60) / 120).max(1))
                    .map_err(|_| "fractional lock buffer dimensions overflow".to_owned())?;
                let bh = u32::try_from(((logical_h as u64 * scale_120 as u64 + 60) / 120).max(1))
                    .map_err(|_| "fractional lock buffer dimensions overflow".to_owned())?;
                (bw, bh, true)
            } else {
                let scale = live.scale.max(1);
                let (bw, bh) = scaled_buffer_size(logical_w, logical_h, scale)
                    .ok_or_else(|| "scaled lock buffer dimensions overflow".to_owned())?;
                (bw, bh, false)
            };
        let scene = live.scene.clone();
        let empty_scene = scene_is_empty(&scene);
        (
            live.lock_id.clone(),
            logical_w,
            logical_h,
            width,
            height,
            use_fractional,
            scene,
            empty_scene,
        )
    };

    #[cfg(feature = "gpu-gles")]
    {
        let effective_mode = state.effective_render_backend();
        let wants_gpu = surface_eligible_for_gpu(logical_w, logical_h, empty_scene)
            && state.egl_init_allowed
            && !state.egl_unavailable
            && effective_mode != RenderBackendMode::Shm
            && state.gpu_surface_filter.allows(&lock_id);
        if wants_gpu {
            if state.egl.is_none() {
                let display_ptr = connection
                    .backend()
                    .display_ptr()
                    .cast::<std::ffi::c_void>();
                match unsafe {
                    crate::egl_surface::EglRuntime::init(display_ptr, state.allow_software_gl)
                } {
                    Ok(runtime) => {
                        state.egl = Some(runtime);
                    }
                    Err(reason) => {
                        state.egl_unavailable = true;
                        state.gpu_fallbacks = state.gpu_fallbacks.saturating_add(1);
                        state.last_fallback_reason = Some(reason);
                    }
                }
            }
            if let Some(mut egl) = state.egl.take() {
                let t0 = Instant::now();
                let gpu_result: Result<(), crate::egl_surface::EglCallError> = (|| {
                    let Some(live) = state
                        .lock_state
                        .as_mut()
                        .and_then(|lock| lock.surfaces.get_mut(&global_name))
                    else {
                        return Ok(());
                    };
                    if live.egl_window.is_none() {
                        let surf_ptr = live.surface.id().as_ptr().cast::<std::ffi::c_void>();
                        let win = unsafe { egl.create_window(surf_ptr, width, height) }?;
                        live.egl_window = Some(win);
                    }
                    let Some(win) = live.egl_window.as_mut() else {
                        return Err(crate::egl_surface::EglCallError::Surface(
                            "missing EGL window".to_owned(),
                        ));
                    };
                    egl.resize_window(win, width, height);
                    if use_fractional {
                        live.surface.set_buffer_scale(1);
                        if let Some(vp) = &live.viewport {
                            vp.set_destination(
                                logical_w.clamp(1, i32::MAX as u32) as i32,
                                logical_h.clamp(1, i32::MAX as u32) as i32,
                            );
                        }
                    } else {
                        live.surface.set_buffer_scale(live.scale.max(1));
                        if let Some(vp) = &live.viewport {
                            vp.set_destination(-1, -1);
                        }
                    }
                    let render_scale = compute_render_scale(
                        logical_w,
                        logical_h,
                        &scene,
                        use_fractional,
                        live.fractional_scale_120,
                        live.scale,
                    );
                    egl.render_scene(win, &scene, render_scale)?;
                    if !live.sleep_ready && live.sleep_frame.is_none() {
                        live.sleep_frame = Some(live.surface.frame(queue, live.surface.id()));
                    }
                    egl.swap_buffers(win, None)?;
                    live.using_gpu = true;
                    live.pending_redraw = false;
                    live.last_buffer_size = Some((width, height));
                    prune_stale_buffers(&mut live.buffers, None);
                    Ok(())
                })();
                state.egl = Some(egl);
                match gpu_result {
                    Ok(()) => {
                        state.gpu_swaps = state.gpu_swaps.saturating_add(1);
                        state.record_frame_time(t0.elapsed());
                        return Ok(());
                    }
                    Err(err) => state.handle_egl_error(err, None, Some(global_name)),
                }
            }
        }
        if let Some(live) = state
            .lock_state
            .as_mut()
            .and_then(|lock| lock.surfaces.get_mut(&global_name))
        {
            live.using_gpu = false;
            if let Some(win) = live.egl_window.take() {
                state.destroy_egl_window(win);
            }
        }
    }

    let t0 = Instant::now();
    let index = state.acquire_shm_slot(ShmTarget::Lock(global_name), width, height, queue)?;
    let Some(live) = state
        .lock_state
        .as_mut()
        .and_then(|lock| lock.surfaces.get_mut(&global_name))
    else {
        return Ok(());
    };
    let Some(index) = index else {
        live.pending_redraw = true;
        return Ok(());
    };
    let res = render_lock_surface(live, index, &scene, queue, width, height, use_fractional);
    if res.is_ok() {
        live.pending_redraw = false;
        state.shm_commits = state.shm_commits.saturating_add(1);
        state.record_frame_time(t0.elapsed());
    }
    res
}

fn render_lock_surface(
    live: &mut LockSurface,
    index: usize,
    scene: &Scene,
    queue: &QueueHandle<WaylandState>,
    width: u32,
    height: u32,
    use_fractional: bool,
) -> Result<(), String> {
    let logical_w = live.width.max(1);
    let logical_h = live.height.max(1);
    if use_fractional {
        live.surface.set_buffer_scale(1);
        if let Some(vp) = &live.viewport {
            vp.set_destination(
                logical_w.clamp(1, i32::MAX as u32) as i32,
                logical_h.clamp(1, i32::MAX as u32) as i32,
            );
        }
    } else {
        live.surface.set_buffer_scale(live.scale.max(1));
        if let Some(vp) = &live.viewport {
            vp.set_destination(-1, -1);
        }
    }
    let render_scale = compute_render_scale(
        logical_w,
        logical_h,
        scene,
        use_fractional,
        live.fractional_scale_120,
        live.scale,
    );
    let slot = &mut live.buffers[index];
    slot.storage
        .render_fitted(scene, render_scale)
        .map_err(|error| error.to_string())?;
    slot.in_use = true;
    live.last_buffer_size = Some((width, height));
    live.surface.attach(Some(&slot.buffer), 0, 0);
    live.surface
        .damage_buffer(0, 0, width as i32, height as i32);
    live.request_sleep_frame(queue);
    live.surface.commit();
    Ok(())
}
impl Dispatch<ExtSessionLockManagerV1, ()> for WaylandState {
    fn event(
        _: &mut Self,
        _: &ExtSessionLockManagerV1,
        _: ext_session_lock_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<WlCallback, ObjectId> for WaylandState {
    fn event(
        state: &mut Self,
        cb_proxy: &WlCallback,
        event: wl_callback::Event,
        surface_id: &ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. }) {
            for live in state.surfaces.values_mut() {
                if live.surface.id() == *surface_id {
                    if live.frame_callback.as_ref() == Some(cb_proxy) {
                        live.frame_pending = false;
                        live.frame_ready = true;
                        live.frame_callback = None;
                    }
                    return;
                }
            }
            if let Some(lock) = state.lock_state.as_mut() {
                for live in lock.surfaces.values_mut() {
                    if live.surface.id() == *surface_id {
                        if live.sleep_frame.as_ref() == Some(cb_proxy) {
                            live.sleep_frame = None;
                            live.sleep_ready = true;
                        }
                        if live.frame_callback.as_ref() == Some(cb_proxy) {
                            live.frame_pending = false;
                            live.frame_ready = true;
                            live.frame_callback = None;
                        }
                        return;
                    }
                }
            }
        }
    }
}

impl Dispatch<ExtSessionLockV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &ExtSessionLockV1,
        event: ext_session_lock_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !state
            .lock_state
            .as_ref()
            .is_some_and(|lock| lock.lock == *proxy)
        {
            return;
        }
        match event {
            ext_session_lock_v1::Event::Locked => {
                if let Some(lock) = &mut state.lock_state {
                    apply_lock_transition(&mut lock.confirmed, LockTransition::Locked);
                }
            }
            ext_session_lock_v1::Event::Finished => {
                if let Some(mut lock) = state.lock_state.take() {
                    let _ = apply_lock_transition(&mut lock.confirmed, LockTransition::Finished);
                    for surface in lock.surfaces.into_values() {
                        teardown_lock_surface(state, surface);
                    }
                    lock.lock.destroy();
                    state.lock_finished = true;
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<ExtSessionLockSurfaceV1, u32> for WaylandState {
    fn event(
        state: &mut Self,
        surface: &ExtSessionLockSurfaceV1,
        event: ext_session_lock_surface_v1::Event,
        global_name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            let mut should_redraw = false;
            if let Some(lock) = &mut state.lock_state {
                if let Some(live) = lock.surfaces.get_mut(global_name) {
                    if live.lock_surface != *surface {
                        return;
                    }
                    surface.ack_configure(serial);
                    let next_w = width.max(1);
                    let next_h = height.max(1);
                    if live.width != next_w
                        || live.height != next_h
                        || live.scene.width != next_w
                        || live.scene.height != next_h
                    {
                        state.outputs_changed = true;
                    }
                    live.width = next_w;
                    live.height = next_h;
                    live.sleep_frame = None;
                    live.sleep_ready = false;
                    live.configured = true;
                    should_redraw = true;
                }
            }
            if should_redraw {
                state.queue_lock_redraw(*global_name);
            }
        }
    }
}
impl PollSource for WaylandPresenter {
    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        if self.disconnected {
            return;
        }
        let fd = self.wayland_fd();
        if fd < 0 {
            return;
        }
        fds.push(PollFd {
            fd,
            events: self.poll_events(),
            revents: 0,
        });
    }
    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        let Some(fd) = fds.get(start) else {
            return;
        };
        if self.disconnected || fd.fd != self.wayland_fd() {
            return;
        }
        let events = fd.revents;
        if events & (libc::POLLERR | libc::POLLNVAL) != 0
            || (events & libc::POLLOUT != 0 && self.flush().is_err())
            || (events & libc::POLLIN != 0 && self.read_and_dispatch().is_err())
            || events & libc::POLLHUP != 0
        {
            self.disconnected = true;
            self.flush_pending.set(false);
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for WaylandState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::GlobalRemove { name } = event {
            if state
                .idle_manager
                .as_ref()
                .is_some_and(|(global, _)| *global == name)
            {
                if let Some((_, manager)) = state.idle_manager.take() {
                    state.sync_idle_inhibitors(queue);
                    manager.destroy();
                }
            }
            if state.seat_global_name == Some(name) {
                state.seat_global_name = None;
                state.lock_keys = None;
                if let Some(dev) = state.cursor_shape_device.take() {
                    dev.destroy();
                }
                if let Some(pointer) = state.pointer.take() {
                    pointer.release();
                }
                if let Some(keyboard) = state.keyboard.take() {
                    keyboard.release();
                }
                if let Some(touch) = state.touch.take() {
                    touch.release();
                }
                if let Some(ti) = state.text_input.take() {
                    ti.destroy();
                }
                if let Some(seat) = state.seat.take() {
                    if seat.version() >= 5 {
                        seat.release();
                    }
                }
                if let Some(id) = state.pointer_focus.take() {
                    state.input_events.push((id, InputEvent::Leave, None));
                }
                state.cursor_shape = None;
                state.pending_scroll = PendingScroll::default();
                if let Some(id) = state.keyboard_focus.take() {
                    if state.compose_preedit_active {
                        state.input_events.push((
                            id,
                            InputEvent::TextInput(TextEvent::Preedit(String::new())),
                            None,
                        ));
                    }
                }
                state.held_key = None;
                state.cancel_active_touch();
                state.repeat_rate = 0;
                state.repeat_delay = 0;
                state.compose_preedit_active = false;
                if let Some(compose) = &mut state.compose_state {
                    compose.reset();
                }
                if let Some(id) = state.ime_surface.take() {
                    if state.ime_active_preedit {
                        state.input_events.push((
                            id,
                            InputEvent::TextInput(TextEvent::Preedit(String::new())),
                            None,
                        ));
                    }
                }
                state.ime_active_preedit = false;
                state.ime_pending_preedit = None;
                state.ime_pending_commit = None;
                state.ime_pending_delete = None;
                return;
            }
            let removed = state
                .outputs
                .iter()
                .find_map(|(id, output)| (output.global_name == name).then_some(*id));
            if let Some(id) = removed {
                if let Some(out) = state.outputs.remove(&id) {
                    if let Some(xdg) = out.xdg_output {
                        xdg.destroy();
                    }
                    if out.proxy.version() >= 3 {
                        out.proxy.release();
                    }
                }
                let mut redraw_ids = Vec::new();
                let mut need_wp_redraw = false;
                for (sid, live) in &mut state.surfaces {
                    live.entered_outputs.retain(|&oid| oid != id);
                    if live.output_id == Some(id) {
                        live.output_id = live.entered_outputs.last().copied();
                        if let Some(fallback_oid) = live.output_id {
                            let fallback_scale = state
                                .outputs
                                .get(&fallback_oid)
                                .map(|o| o.info.scale.max(1))
                                .unwrap_or(1);
                            if live.fractional_scale_120.is_none() && live.scale != fallback_scale {
                                live.scale = fallback_scale;
                                if live.configured {
                                    if live.scene.is_some() {
                                        redraw_ids.push(sid.clone());
                                    } else if is_wallpaper_surface_id(sid) {
                                        need_wp_redraw = true;
                                    }
                                }
                            }
                        }
                    }
                }
                if need_wp_redraw {
                    state.wallpaper_redraw_needed = true;
                }
                for sid in redraw_ids {
                    state.queue_redraw(&sid);
                }
                state.outputs_changed = true;
            }
            let removed_lock_surface = state
                .lock_state
                .as_mut()
                .and_then(|lock| lock.surfaces.remove(&name));
            if let Some(surface) = removed_lock_surface {
                state.pending_lock_redraws.retain(|&g| g != name);
                teardown_lock_surface(state, surface);
            }
            let mut lock_redraws = Vec::new();
            if let Some(lock) = &mut state.lock_state {
                if let Some(id) = removed {
                    for (&global_name, live) in lock.surfaces.iter_mut() {
                        live.entered_outputs.retain(|&oid| oid != id);
                        if live.output_id == id {
                            if let Some(&fallback_oid) = live.entered_outputs.last() {
                                live.output_id = fallback_oid;
                                let fallback_scale = state
                                    .outputs
                                    .get(&fallback_oid)
                                    .map(|o| o.info.scale.max(1))
                                    .unwrap_or(1);
                                if live.fractional_scale_120.is_none()
                                    && live.scale != fallback_scale
                                {
                                    live.scale = fallback_scale;
                                    if live.configured {
                                        lock_redraws.push(global_name);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for global_name in lock_redraws {
                state.queue_lock_redraw(global_name);
            }
            return;
        }
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_compositor" if version >= 4 => {
                    state.compositor = Some(registry.bind(name, version.min(6), queue, ()))
                }
                "wl_shm" => state.shm = Some(registry.bind(name, 1, queue, ())),
                "zwp_idle_inhibit_manager_v1" if state.idle_manager.is_none() => {
                    state.idle_manager = Some((name, registry.bind(name, 1, queue, ())));
                    state.sync_idle_inhibitors(queue);
                }
                "ext_session_lock_manager_v1" => {
                    state.lock_manager = Some(registry.bind(name, version.min(1), queue, ()))
                }
                "wl_seat" if version >= 5 && state.seat.is_none() => {
                    let seat: WlSeat = registry.bind(name, version.min(9), queue, ());
                    if state.text_input.is_none() {
                        if let Some(mgr) = state.text_input_manager.as_ref() {
                            state.text_input = Some(mgr.get_text_input(&seat, queue, ()));
                        }
                    }
                    state.seat = Some(seat);
                    state.seat_global_name = Some(name);
                }
                "zwp_text_input_manager_v3" => {
                    let mgr: ZwpTextInputManagerV3 = registry.bind(name, version.min(1), queue, ());
                    if state.text_input.is_none() {
                        if let Some(seat) = state.seat.as_ref() {
                            state.text_input = Some(mgr.get_text_input(seat, queue, ()));
                        }
                    }
                    state.text_input_manager = Some(mgr);
                }
                "hyprland_focus_grab_manager_v1" => {
                    state.focus_grab_manager = Some(registry.bind(name, version.min(1), queue, ()));
                }
                "ext_background_effect_manager_v1" => {
                    state.background_effect_manager =
                        Some(registry.bind(name, version.min(1), queue, ()));
                }
                "zwlr_layer_shell_v1" => {
                    state.layer_shell = Some(registry.bind(name, version.clamp(1, 4), queue, ()))
                }
                "xdg_wm_base" => {
                    state.xdg_wm_base = Some(registry.bind(name, version.clamp(1, 6), queue, ()))
                }
                "wp_viewporter" => {
                    state.viewporter = Some(registry.bind(name, version.min(1), queue, ()))
                }
                "wp_fractional_scale_manager_v1" => {
                    state.fractional_scale_manager =
                        Some(registry.bind(name, version.min(1), queue, ()))
                }
                "wp_cursor_shape_manager_v1" => {
                    let mgr: WpCursorShapeManagerV1 =
                        registry.bind(name, version.min(1), queue, ());
                    if let Some(pointer) = state.pointer.as_ref() {
                        state.cursor_shape_device = Some(mgr.get_pointer(pointer, queue, ()));
                    }
                    state.cursor_shape_manager = Some(mgr);
                }
                "zxdg_output_manager_v1" => {
                    let mgr: ZxdgOutputManagerV1 =
                        registry.bind(name, version.clamp(1, 3), queue, ());
                    for (&oid, out) in &mut state.outputs {
                        if out.xdg_output.is_none() {
                            out.xdg_output = Some(mgr.get_xdg_output(&out.proxy, queue, oid));
                        }
                    }
                    state.xdg_output_manager = Some(mgr);
                }
                "wl_output" if version >= 2 => {
                    let output: WlOutput = registry.bind(name, version.min(4), queue, ());
                    let oid = output.id().protocol_id();
                    let xdg_output = state
                        .xdg_output_manager
                        .as_ref()
                        .map(|mgr| mgr.get_xdg_output(&output, queue, oid));
                    state.outputs_changed = true;
                    state.outputs.insert(
                        oid,
                        OutputState {
                            global_name: name,
                            physical_width: 0,
                            physical_height: 0,
                            has_logical_size: false,
                            xdg_output,
                            info: OutputInfo {
                                scale: 1,
                                ..OutputInfo::default()
                            },
                            proxy: output,
                        },
                    );
                }
                _ => {}
            }
        }
    }
}
impl Dispatch<WlOutput, ()> for WaylandState {
    fn event(
        state: &mut Self,
        output: &WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let oid = output.id().protocol_id();
        if let Some(info) = state.outputs.get_mut(&oid) {
            if info.proxy != *output {
                return;
            }
            match event {
                wl_output::Event::Geometry {
                    x,
                    y,
                    physical_width,
                    physical_height,
                    make,
                    model,
                    ..
                } => {
                    if !info.has_logical_size {
                        info.info.x = x;
                        info.info.y = y;
                    }
                    info.info.physical_width_mm = physical_width;
                    info.info.physical_height_mm = physical_height;
                    info.info.make = make;
                    info.info.model = model;
                    state.outputs_changed = true;
                }
                wl_output::Event::Mode {
                    flags,
                    width,
                    height,
                    ..
                } => {
                    let is_current = matches!(
                        flags,
                        wayland_client::WEnum::Value(f) if f.contains(wl_output::Mode::Current)
                    );
                    if is_current || info.physical_width == 0 {
                        info.physical_width = width.max(0) as u32;
                        info.physical_height = height.max(0) as u32;
                        info.sync_effective_size();
                        state.outputs_changed = true;
                    }
                }
                wl_output::Event::Scale { factor } => {
                    let next_scale = factor.max(1);
                    info.info.scale = next_scale;
                    info.sync_effective_size();
                    state.outputs_changed = true;
                    let mut redraw_ids = Vec::new();
                    for (sid, live) in &mut state.surfaces {
                        if live.output_id == Some(oid) {
                            live.scale = next_scale;
                            if live.fractional_scale_120.is_none() && live.configured {
                                if live.scene.is_some() {
                                    redraw_ids.push(sid.clone());
                                } else if is_wallpaper_surface_id(sid) {
                                    state.wallpaper_redraw_needed = true;
                                }
                            }
                        }
                    }
                    for sid in redraw_ids {
                        state.queue_redraw(&sid);
                    }
                    let mut lock_redraws = Vec::new();
                    if let Some(lock) = state.lock_state.as_mut() {
                        for (&global_name, live) in lock.surfaces.iter_mut() {
                            if live.output_id == oid {
                                live.scale = next_scale;
                                if live.fractional_scale_120.is_none() && live.configured {
                                    lock_redraws.push(global_name);
                                }
                            }
                        }
                    }
                    for global_name in lock_redraws {
                        state.queue_lock_redraw(global_name);
                    }
                }
                wl_output::Event::Name { name } => {
                    info.info.name = name;
                    state.outputs_changed = true;
                }
                wl_output::Event::Description { description } => {
                    info.info.description = description;
                    state.outputs_changed = true;
                }
                _ => {}
            }
        }
    }
}
impl Dispatch<WlSeat, ()> for WaylandState {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if state.seat.as_ref() != Some(seat) {
            return;
        }
        if let wl_seat::Event::Capabilities {
            capabilities: wayland_client::WEnum::Value(capabilities),
        } = event
        {
            let pointer_capable = capabilities.contains(wl_seat::Capability::Pointer);
            let keyboard_capable = capabilities.contains(wl_seat::Capability::Keyboard);
            let prev_pointer_focus = (!pointer_capable)
                .then(|| state.pointer_focus.clone())
                .flatten();
            let prev_keyboard_focus = (!keyboard_capable)
                .then(|| state.keyboard_focus.clone())
                .flatten();
            reset_lost_capability_state(
                &mut state.pointer_focus,
                &mut state.keyboard_focus,
                &mut state.repeat_rate,
                &mut state.repeat_delay,
                pointer_capable,
                keyboard_capable,
            );
            let pointer_lost = !pointer_capable;
            let keyboard_lost = !keyboard_capable;
            if pointer_lost {
                if let Some(dev) = state.cursor_shape_device.take() {
                    dev.destroy();
                }
                if let Some(pointer) = state.pointer.take() {
                    pointer.release();
                }
                if let Some(id) = prev_pointer_focus {
                    state.input_events.push((id, InputEvent::Leave, None));
                }
                state.pointer_focus = None;
                state.cursor_shape = None;
                state.pending_scroll = PendingScroll::default();
            }
            if keyboard_lost {
                state.lock_keys = None;
                if let Some(keyboard) = state.keyboard.take() {
                    keyboard.release();
                }
                if state.compose_preedit_active {
                    if let Some(id) = prev_keyboard_focus {
                        state.input_events.push((
                            id,
                            InputEvent::TextInput(TextEvent::Preedit(String::new())),
                            None,
                        ));
                    }
                }
                state.held_key = None;
                state.compose_preedit_active = false;
                if let Some(compose) = &mut state.compose_state {
                    compose.reset();
                }
            }
            if capabilities.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                let pointer = seat.get_pointer(queue, ());
                if let Some(mgr) = state.cursor_shape_manager.as_ref() {
                    state.cursor_shape_device = Some(mgr.get_pointer(&pointer, queue, ()));
                }
                state.pointer = Some(pointer);
            }
            if capabilities.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(queue, ()));
            }
            let touch_capable = capabilities.contains(wl_seat::Capability::Touch);
            if !touch_capable {
                if let Some(touch) = state.touch.take() {
                    touch.release();
                }
                state.cancel_active_touch();
            } else if state.touch.is_none() {
                state.touch = Some(seat.get_touch(queue, ()));
            }
        }
    }
}
impl Dispatch<WlPointer, ()> for WaylandState {
    fn event(
        state: &mut Self,
        pointer: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.pointer.as_ref() != Some(pointer) {
            return;
        }
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
                ..
            } => {
                let id = state.surface_ids_by_object.get(&surface.id()).cloned();
                if state.pointer_focus != id {
                    if let Some(prev_id) = state.pointer_focus.take() {
                        state.input_events.push((prev_id, InputEvent::Leave, None));
                    }
                    state.pending_scroll = PendingScroll::default();
                }
                state.pointer_focus = id.clone();
                state.pointer_pos = (surface_x as f32, surface_y as f32);
                state.pointer_enter_serial = serial;
                state.cursor_shape = None;
                if let Some(dev) = state.cursor_shape_device.as_ref() {
                    dev.set_shape(serial, WpCursorShape::Default);
                    state.cursor_shape = Some(CursorShape::Default);
                }
                if let Some(id) = id {
                    state.input_events.push((
                        id,
                        InputEvent::Move(Point {
                            x: surface_x as f32,
                            y: surface_y as f32,
                        }),
                        None,
                    ));
                }
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                state.pointer_pos = (surface_x as f32, surface_y as f32);
                if let Some(id) = state.pointer_focus.clone() {
                    state.input_events.push((
                        id,
                        InputEvent::Move(Point {
                            x: surface_x as f32,
                            y: surface_y as f32,
                        }),
                        None,
                    ));
                }
            }
            wl_pointer::Event::Button {
                serial,
                button,
                state: pressed,
                ..
            } if matches!(button, 0x110..=0x116) => {
                if pressed == wayland_client::WEnum::Value(wl_pointer::ButtonState::Pressed) {
                    state.last_pointer_press_serial = serial;
                    if serial != 0 {
                        state.last_input_serial = serial;
                    }
                    if let Some(compose) = &mut state.compose_state {
                        compose.reset();
                    }
                    if state.compose_preedit_active {
                        state.compose_preedit_active = false;
                        if let Some(kb_id) = state.keyboard_focus.clone() {
                            state.input_events.push((
                                kb_id,
                                InputEvent::TextInput(TextEvent::Preedit(String::new())),
                                None,
                            ));
                        }
                    }
                }
                if let Some(id) = state.pointer_focus.clone() {
                    let position = Point {
                        x: state.pointer_pos.0,
                        y: state.pointer_pos.1,
                    };
                    let event = match pressed {
                        wayland_client::WEnum::Value(wl_pointer::ButtonState::Pressed) => {
                            Some(InputEvent::Press { position, button })
                        }
                        wayland_client::WEnum::Value(wl_pointer::ButtonState::Released) => {
                            Some(InputEvent::Release { position, button })
                        }
                        _ => None,
                    };
                    if let Some(event) = event {
                        state.input_events.push((id, event, None));
                    }
                }
            }
            wl_pointer::Event::Axis { axis, value, .. } => match axis {
                wayland_client::WEnum::Value(wl_pointer::Axis::VerticalScroll) => {
                    state.pending_scroll.any = true;
                    state.pending_scroll.axis_y += value;
                }
                wayland_client::WEnum::Value(wl_pointer::Axis::HorizontalScroll) => {
                    state.pending_scroll.any = true;
                    state.pending_scroll.axis_x += value;
                }
                _ => {}
            },
            wl_pointer::Event::AxisSource { axis_source } => {
                state.pending_scroll.source = match axis_source {
                    wayland_client::WEnum::Value(wl_pointer::AxisSource::Finger) => {
                        ScrollSource::Finger
                    }
                    wayland_client::WEnum::Value(wl_pointer::AxisSource::Continuous) => {
                        ScrollSource::Continuous
                    }
                    wayland_client::WEnum::Value(wl_pointer::AxisSource::WheelTilt) => {
                        ScrollSource::WheelTilt
                    }
                    _ => ScrollSource::Wheel,
                };
            }
            wl_pointer::Event::AxisStop { axis, .. } => match axis {
                wayland_client::WEnum::Value(wl_pointer::Axis::VerticalScroll) => {
                    state.pending_scroll.any = true;
                    state.pending_scroll.stop_y = true;
                }
                wayland_client::WEnum::Value(wl_pointer::Axis::HorizontalScroll) => {
                    state.pending_scroll.any = true;
                    state.pending_scroll.stop_x = true;
                }
                _ => {}
            },
            wl_pointer::Event::AxisDiscrete { axis, discrete } => match axis {
                wayland_client::WEnum::Value(wl_pointer::Axis::VerticalScroll) => {
                    state.pending_scroll.any = true;
                    state.pending_scroll.discrete_y += discrete;
                }
                wayland_client::WEnum::Value(wl_pointer::Axis::HorizontalScroll) => {
                    state.pending_scroll.any = true;
                    state.pending_scroll.discrete_x += discrete;
                }
                _ => {}
            },
            wl_pointer::Event::AxisValue120 { axis, value120 } => match axis {
                wayland_client::WEnum::Value(wl_pointer::Axis::VerticalScroll) => {
                    state.pending_scroll.any = true;
                    state.pending_scroll.v120_y += value120;
                }
                wayland_client::WEnum::Value(wl_pointer::Axis::HorizontalScroll) => {
                    state.pending_scroll.any = true;
                    state.pending_scroll.v120_x += value120;
                }
                _ => {}
            },
            wl_pointer::Event::Frame => {
                if let Some((dx, dy, meta)) = state.pending_scroll.take_frame() {
                    if let Some(id) = state.pointer_focus.clone() {
                        state.input_events.push((
                            id,
                            InputEvent::Scroll {
                                position: Point {
                                    x: state.pointer_pos.0,
                                    y: state.pointer_pos.1,
                                },
                                dx,
                                dy,
                            },
                            Some(InputMeta::Scroll(meta)),
                        ));
                    }
                }
            }
            wl_pointer::Event::Leave { surface, .. } => {
                let leaving = state
                    .surface_ids_by_object
                    .get(&surface.id())
                    .map(String::as_str);
                if leaving.is_some() && state.pointer_focus.as_deref() == leaving {
                    state.cursor_shape = None;
                    state.pending_scroll = PendingScroll::default();
                    if let Some(id) = state.pointer_focus.take() {
                        state.input_events.push((id, InputEvent::Leave, None));
                    }
                }
            }
            _ => {}
        }
    }
}

const MAX_KEYMAP_SIZE: usize = 16 * 1024 * 1024;

fn load_xkb_keymap_from_fd(
    context: &xkb::Context,
    fd: OwnedFd,
    size: usize,
) -> Option<xkb::Keymap> {
    if size == 0 || size > MAX_KEYMAP_SIZE {
        return None;
    }
    let file = File::from(fd);
    let mut bytes = vec![0; size];
    file.read_exact_at(&mut bytes, 0).ok()?;
    if let Some(end) = bytes.iter().position(|&byte| byte == 0) {
        bytes.truncate(end);
    }
    let text = String::from_utf8(bytes).ok()?;
    xkb::Keymap::new_from_string(
        context,
        text,
        xkb::KEYMAP_FORMAT_TEXT_V1,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
}

impl Dispatch<WlKeyboard, ()> for WaylandState {
    fn event(
        state: &mut Self,
        keyboard: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.keyboard.as_ref() != Some(keyboard) {
            return;
        }
        match event {
            wl_keyboard::Event::Keymap {
                format: wayland_client::WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
                fd,
                size,
            } => {
                state.held_key = None;
                if state.compose_preedit_active {
                    state.compose_preedit_active = false;
                    if let Some(id) = state.keyboard_focus.clone() {
                        state.input_events.push((
                            id,
                            InputEvent::TextInput(TextEvent::Preedit(String::new())),
                            None,
                        ));
                    }
                }
                if let Some(compose) = &mut state.compose_state {
                    compose.reset();
                }
                let context = state
                    .xkb_context
                    .get_or_insert_with(|| xkb::Context::new(xkb::CONTEXT_NO_FLAGS));
                if let Some(keymap) = load_xkb_keymap_from_fd(context, fd, size as usize) {
                    state.xkb_state = Some(xkb::State::new(&keymap));
                    if let Some(context) = &state.xkb_context {
                        let non_empty_env = |key: &str| {
                            std::env::var(key)
                                .ok()
                                .filter(|value| !value.trim().is_empty())
                        };
                        let locale = non_empty_env("LC_ALL")
                            .or_else(|| non_empty_env("LC_CTYPE"))
                            .or_else(|| non_empty_env("LANG"))
                            .unwrap_or_else(|| "C.UTF-8".to_owned());
                        if let Ok(table) = xkb::compose::Table::new_from_locale(
                            context,
                            std::ffi::OsStr::new(&locale),
                            xkb::compose::COMPILE_NO_FLAGS,
                        ) {
                            state.compose_state = Some(xkb::compose::State::new(
                                &table,
                                xkb::compose::STATE_NO_FLAGS,
                            ));
                            state.compose_table = Some(table);
                        }
                    }
                    state.xkb_keymap = Some(keymap);
                }
            }
            wl_keyboard::Event::Enter { surface, .. } => {
                let next_focus = state.surface_ids_by_object.get(&surface.id()).cloned();
                if state.keyboard_focus != next_focus {
                    if state.compose_preedit_active {
                        state.compose_preedit_active = false;
                        if let Some(prev_id) = state.keyboard_focus.clone() {
                            state.input_events.push((
                                prev_id,
                                InputEvent::TextInput(TextEvent::Preedit(String::new())),
                                None,
                            ));
                        }
                    }
                    state.held_key = None;
                    if let Some(compose) = &mut state.compose_state {
                        compose.reset();
                    }
                    state.keyboard_focus = next_focus;
                }
            }
            wl_keyboard::Event::Leave { surface, .. } => {
                let leaving = state
                    .surface_ids_by_object
                    .get(&surface.id())
                    .map(String::as_str);
                if leaving.is_some() && state.keyboard_focus.as_deref() == leaving {
                    if state.compose_preedit_active {
                        state.compose_preedit_active = false;
                        if let Some(id) = state.keyboard_focus.clone() {
                            state.input_events.push((
                                id,
                                InputEvent::TextInput(TextEvent::Preedit(String::new())),
                                None,
                            ));
                        }
                    }
                    state.keyboard_focus = None;
                    state.held_key = None;
                    if let Some(compose) = &mut state.compose_state {
                        compose.reset();
                    }
                }
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                state.repeat_rate = rate;
                state.repeat_delay = delay;
                if rate <= 0 {
                    state.held_key = None;
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let (Some(keymap), Some(xkb_state)) = (&state.xkb_keymap, &mut state.xkb_state) {
                    xkb_state.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                    let active = xkb_state.serialize_mods(xkb::STATE_MODS_EFFECTIVE);
                    let mod_active = |name: &str| {
                        let index = keymap.mod_get_index(name);
                        index != xkb::MOD_INVALID && index < 32 && (active & (1u32 << index)) != 0
                    };
                    state.modifiers = Modifiers {
                        shift: mod_active("Shift"),
                        control: mod_active("Control"),
                        alt: mod_active("Mod1"),
                        super_key: mod_active("Mod4"),
                    };
                    state.lock_keys = Some((
                        xkb_state.led_name_is_active(xkb::LED_NAME_CAPS),
                        xkb_state.led_name_is_active(xkb::LED_NAME_NUM),
                        xkb_state.led_name_is_active(xkb::LED_NAME_SCROLL),
                    ));
                    state.keyboard_layout = keymap.layout_get_name(group).to_owned();
                }
            }
            wl_keyboard::Event::Key {
                serial,
                key,
                state: key_state,
                ..
            } => {
                let is_pressed =
                    key_state == wayland_client::WEnum::Value(wl_keyboard::KeyState::Pressed);
                if is_pressed {
                    state.last_keyboard_key_serial = serial;
                    if serial != 0 {
                        state.last_input_serial = serial;
                    }
                }
                if !is_pressed
                    && state
                        .held_key
                        .as_ref()
                        .is_some_and(|held| held.keycode == key)
                {
                    state.held_key = None;
                }
                if let (Some(id), Some(xkb_state)) =
                    (state.keyboard_focus.clone(), state.xkb_state.as_ref())
                {
                    let code = xkb::Keycode::new(key.saturating_add(8));
                    let mut sym = xkb_state.key_get_one_sym(code);
                    let mut text = if is_pressed {
                        xkb_state.key_get_utf8(code)
                    } else {
                        String::new()
                    };
                    let has_shortcut_mod =
                        state.modifiers.control || state.modifiers.alt || state.modifiers.super_key;
                    if is_pressed {
                        if has_shortcut_mod {
                            if let Some(compose) = &mut state.compose_state {
                                compose.reset();
                            }
                            if state.compose_preedit_active {
                                state.compose_preedit_active = false;
                                state.input_events.push((
                                    id.clone(),
                                    InputEvent::TextInput(TextEvent::Preedit(String::new())),
                                    None,
                                ));
                            }
                        } else if let Some(compose) = &mut state.compose_state {
                            compose.feed(sym);
                            match compose.status() {
                                xkb::compose::Status::Composed => {
                                    if state.compose_preedit_active {
                                        state.compose_preedit_active = false;
                                        state.input_events.push((
                                            id.clone(),
                                            InputEvent::TextInput(
                                                TextEvent::Preedit(String::new()),
                                            ),
                                            None,
                                        ));
                                    }
                                    if let Some(composed) = compose.utf8() {
                                        text = composed;
                                    }
                                    if let Some(composed_sym) = compose.keysym() {
                                        sym = composed_sym;
                                    }
                                    compose.reset();
                                }
                                xkb::compose::Status::Composing => {
                                    let mut preview = xkb_state.key_get_utf8(code);
                                    if preview.is_empty() || preview.chars().all(char::is_control) {
                                        let sym_name = xkb::keysym_get_name(sym);
                                        if let Some(base_name) = sym_name.strip_prefix("dead_") {
                                            let base_sym = xkb::keysym_from_name(
                                                base_name,
                                                xkb::KEYSYM_NO_FLAGS,
                                            );
                                            if base_sym.raw() != 0 {
                                                let ch = xkb::keysym_to_utf32(base_sym);
                                                if let Some(c) = char::from_u32(ch) {
                                                    if !c.is_control() {
                                                        preview = c.to_string();
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if !preview.is_empty() && !preview.chars().all(char::is_control)
                                    {
                                        state.compose_preedit_active = true;
                                        state.input_events.push((
                                            id.clone(),
                                            InputEvent::TextInput(TextEvent::Preedit(preview)),
                                            None,
                                        ));
                                    }
                                    text.clear();
                                }
                                xkb::compose::Status::Cancelled => {
                                    compose.reset();
                                    if state.compose_preedit_active {
                                        state.compose_preedit_active = false;
                                        state.input_events.push((
                                            id.clone(),
                                            InputEvent::TextInput(
                                                TextEvent::Preedit(String::new()),
                                            ),
                                            None,
                                        ));
                                    }
                                }
                                xkb::compose::Status::Nothing => {}
                            }
                        }
                    }
                    if has_shortcut_mod {
                        if let Some(keymap) = state.xkb_keymap.as_ref() {
                            let adapter = XkbShortcutKeymap(keymap);
                            if let Some(latin) =
                                latin_shortcut_keysym(Some(&adapter), key.saturating_add(8))
                            {
                                sym = xkb::Keysym::new(latin);
                            }
                        }
                    }
                    let name = xkb::keysym_get_name(sym);
                    let event = if is_pressed {
                        let printable = !text.is_empty() && !text.chars().all(char::is_control);
                        let allow_text = printable
                            && !state.modifiers.control
                            && !state.modifiers.alt
                            && !state.modifiers.super_key;
                        if allow_text {
                            state.input_events.push((
                                id.clone(),
                                InputEvent::TextInput(TextEvent::Commit(text.clone())),
                                None,
                            ));
                        }
                        let repeats = state
                            .xkb_keymap
                            .as_ref()
                            .is_some_and(|km| km.key_repeats(code));
                        if repeats && state.repeat_rate > 0 {
                            state.held_key = Some(HeldKey {
                                keycode: key,
                                surface_id: id.clone(),
                                key_name: name.clone(),
                                text: if printable { text } else { String::new() },
                                next_at: Instant::now()
                                    + Duration::from_millis(state.repeat_delay.max(1) as u64),
                            });
                        } else {
                            state.held_key = None;
                        }
                        InputEvent::KeyPress {
                            key: name,
                            modifiers: state.modifiers,
                        }
                    } else {
                        InputEvent::KeyRelease {
                            key: name,
                            modifiers: state.modifiers,
                        }
                    };
                    state.input_events.push((id, event, None));
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<ZwlrLayerSurfaceV1, String> for WaylandState {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        id: &String,
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                let supports_blur = state.supports_blur;
                let bg_mgr = state.background_effect_manager.as_ref();
                let compositor = state.compositor.as_ref();
                if let Some(live) = state.surfaces.get_mut(id) {
                    if !matches!(&live.role, SurfaceRole::Layer(active) if active == layer) {
                        return;
                    }
                    layer.ack_configure(serial);
                    (live.configured_width, live.configured_height) =
                        resolve_configure_size(width, height, live.spec.width, live.spec.height);
                    live.configured = true;
                    live.pending_configure = false;
                    live.pending_property_commit = false;
                    let mut should_redraw = false;
                    if supports_blur && live.blur_enabled {
                        if let (Some(mgr), Some(comp)) = (bg_mgr, compositor) {
                            apply_surface_blur_region(live, mgr, comp, queue);
                        }
                    }
                    if live.scene.is_some() {
                        should_redraw = true;
                    } else if is_wallpaper_surface_id(id) {
                        state.wallpaper_redraw_needed = true;
                    }
                    if should_redraw {
                        state.queue_redraw(id);
                    }
                }
            }
            zwlr_layer_surface_v1::Event::Closed
                if state.surfaces.get(id).is_some_and(
                    |live| matches!(&live.role, SurfaceRole::Layer(active) if active == layer),
                ) =>
            {
                teardown_surface_tree_with_dismiss(state, id, true);
            }
            _ => {}
        }
    }
}
impl Dispatch<XdgWmBase, ()> for WaylandState {
    fn event(
        _: &mut Self,
        wm_base: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}
impl Dispatch<XdgSurface, String> for WaylandState {
    fn event(
        state: &mut Self,
        xdg_surface: &XdgSurface,
        event: xdg_surface::Event,
        id: &String,
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            let supports_blur = state.supports_blur;
            let bg_mgr = state.background_effect_manager.as_ref();
            let compositor = state.compositor.as_ref();
            if let Some(live) = state.surfaces.get_mut(id) {
                let matches_role = matches!(
                    &live.role,
                    SurfaceRole::Toplevel {
                        xdg_surface: active,
                        ..
                    } | SurfaceRole::Popup {
                        xdg_surface: active,
                        ..
                    } if active == xdg_surface
                );
                if !matches_role {
                    return;
                }
                xdg_surface.ack_configure(serial);
                match &live.role {
                    SurfaceRole::Toplevel {
                        pending_width,
                        pending_height,
                        ..
                    } => {
                        (live.configured_width, live.configured_height) = resolve_configure_size(
                            *pending_width,
                            *pending_height,
                            live.spec.width,
                            live.spec.height,
                        );
                    }
                    SurfaceRole::Popup {
                        pending_width,
                        pending_height,
                        popup_spec,
                        ..
                    } => {
                        (live.configured_width, live.configured_height) = resolve_configure_size(
                            *pending_width,
                            *pending_height,
                            popup_spec.size.0,
                            popup_spec.size.1,
                        );
                    }
                    SurfaceRole::Layer(_) => {}
                }
                xdg_surface.set_window_geometry(
                    0,
                    0,
                    live.configured_width.clamp(1, i32::MAX as u32) as i32,
                    live.configured_height.clamp(1, i32::MAX as u32) as i32,
                );
                live.configured = true;
                live.pending_configure = false;
                live.pending_property_commit = false;
                if supports_blur && live.blur_enabled {
                    if let (Some(mgr), Some(comp)) = (bg_mgr, compositor) {
                        apply_surface_blur_region(live, mgr, comp, queue);
                    }
                }
                let should_redraw = live.scene.is_some();
                if should_redraw {
                    state.queue_redraw(id);
                }
            }
        }
    }
}
impl Dispatch<XdgPopup, String> for WaylandState {
    fn event(
        state: &mut Self,
        popup: &XdgPopup,
        event: xdg_popup::Event,
        id: &String,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_popup::Event::Configure {
                x,
                y,
                width,
                height,
            } => {
                if let Some(live) = state.surfaces.get_mut(id) {
                    if let SurfaceRole::Popup {
                        xdg_popup,
                        pending_width,
                        pending_height,
                        configured_x,
                        configured_y,
                        ..
                    } = &mut live.role
                    {
                        if xdg_popup != popup {
                            return;
                        }
                        *configured_x = x;
                        *configured_y = y;
                        *pending_width = width.max(0) as u32;
                        *pending_height = height.max(0) as u32;
                    }
                }
            }
            xdg_popup::Event::PopupDone
                if state.surfaces.get(id).is_some_and(|live| {
                    matches!(&live.role, SurfaceRole::Popup { xdg_popup, .. } if xdg_popup == popup)
                }) =>
            {
                teardown_surface_tree_with_dismiss(state, id, true);
            }
            xdg_popup::Event::Repositioned { .. } => {}
            _ => {}
        }
    }
}
impl Dispatch<XdgToplevel, String> for WaylandState {
    fn event(
        state: &mut Self,
        toplevel: &XdgToplevel,
        event: xdg_toplevel::Event,
        id: &String,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                if let Some(live) = state.surfaces.get_mut(id) {
                    if let SurfaceRole::Toplevel {
                        xdg_toplevel,
                        pending_width,
                        pending_height,
                        ..
                    } = &mut live.role
                    {
                        if xdg_toplevel != toplevel {
                            return;
                        }
                        *pending_width = width.max(0) as u32;
                        *pending_height = height.max(0) as u32;
                    }
                }
            }
            xdg_toplevel::Event::Close
                if state.surfaces.get(id).is_some_and(|live| {
                    matches!(&live.role, SurfaceRole::Toplevel { xdg_toplevel, .. } if xdg_toplevel == toplevel)
                }) =>
            {
                state.closed_toplevels.push(id.clone());
            }
            _ => {}
        }
    }
}
impl Dispatch<WlBuffer, ()> for WaylandState {
    fn event(
        state: &mut Self,
        buffer: &WlBuffer,
        event: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            if let Some(lock) = &mut state.lock_state {
                for live in lock.surfaces.values_mut() {
                    if let Some(slot) = live
                        .buffers
                        .iter_mut()
                        .find(|slot| slot.buffer.id() == buffer.id())
                    {
                        slot.in_use = false;
                        let keep = (!live.using_gpu).then_some(live.last_buffer_size).flatten();
                        prune_stale_buffers(&mut live.buffers, keep);
                        state.queue_deferred_redraws();
                        return;
                    }
                }
            }
            for live in state.surfaces.values_mut() {
                if let Some(slot) = live
                    .buffers
                    .iter_mut()
                    .find(|slot| slot.buffer.id() == buffer.id())
                {
                    slot.in_use = false;
                    let keep = (!live.using_gpu).then_some(live.last_buffer_size).flatten();
                    prune_stale_buffers(&mut live.buffers, keep);
                    state.queue_deferred_redraws();
                    break;
                }
            }
        }
    }
}
fn is_transient_wayland_error(error: &wayland_client::backend::WaylandError) -> bool {
    matches!(
        error,
        wayland_client::backend::WaylandError::Io(io_err)
            if matches!(
                io_err.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
            )
    )
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use std::{io::Write, os::fd::FromRawFd};

    const WALLPAPER: &str = "kaze-wallpaper";
    const OUTPUT: u32 = 5;

    #[test]
    fn key_repeat_keeps_text_delivery_and_marks_the_repeated_keypress() {
        let (client, _peer) = UnixStream::pair().expect("local socket pair");
        let mut presenter = WaylandPresenter::from_socket(client).expect("presenter");
        presenter.state.repeat_rate = 25;
        presenter.state.keyboard_focus = Some("kaze-panel".into());
        presenter.state.held_key = Some(HeldKey {
            keycode: 25,
            surface_id: "kaze-panel".into(),
            key_name: "p".into(),
            text: "p".into(),
            next_at: Instant::now(),
        });
        assert!(presenter.poll_key_repeat());
        let events = presenter.drain_input_events_with_origin();
        assert!(matches!(
            events.as_slice(),
            [
                (first, InputEvent::TextInput(TextEvent::Commit(text)), None),
                (second, InputEvent::KeyPress { key, .. }, Some(InputMeta::KeyRepeat)),
            ] if first == "kaze-panel" && second == first && text == "p" && key == "p"
        ));
    }

    #[test]
    fn touch_cancel_is_delivered_once_without_a_release() {
        let mut state = WaylandState {
            active_touch: Some((5, "kaze-panel".to_owned(), Point::default())),
            ..WaylandState::default()
        };
        state.cancel_active_touch();
        state.cancel_active_touch();
        assert!(state.active_touch.is_none());
        assert!(matches!(
            state.input_events.as_slice(),
            [(id, InputEvent::TouchCancel, Some(InputMeta::Touch))] if id == "kaze-panel"
        ));
    }

    #[test]
    fn presenter_polls_for_writes_only_while_flush_is_blocked() {
        let (mut client, mut peer) = UnixStream::pair().expect("socket pair");
        client.set_nonblocking(true).expect("nonblocking client");
        peer.set_nonblocking(true).expect("nonblocking peer");
        let full = std::io::copy(&mut std::io::repeat(0), &mut client).expect_err("full socket");
        assert_eq!(full.kind(), std::io::ErrorKind::WouldBlock);

        let mut presenter = WaylandPresenter::from_socket(client).expect("presenter");
        assert!(presenter.needs_flush());
        presenter.dispatch_pending().expect("still blocked");
        let mut fds = Vec::new();
        presenter.append_poll_fds(&mut fds);
        fds[0].revents = libc::POLLOUT;
        presenter.dispatch(&fds, 0);
        assert_eq!(presenter.poll_events(), libc::POLLIN | libc::POLLOUT);

        let drained = std::io::copy(&mut peer, &mut std::io::sink()).expect_err("empty socket");
        assert_eq!(drained.kind(), std::io::ErrorKind::WouldBlock);
        presenter.flush().expect("writable");
        assert!(!presenter.needs_flush());
        assert_eq!(presenter.poll_events(), libc::POLLIN);
    }

    #[test]
    fn disconnected_presenter_stops_polling() {
        for events in [
            libc::POLLERR,
            libc::POLLNVAL,
            libc::POLLHUP,
            libc::POLLIN,
            libc::POLLOUT,
        ] {
            let (client, peer) = UnixStream::pair().expect("socket pair");
            let mut presenter = WaylandPresenter::from_socket(client).expect("presenter");
            if events == libc::POLLOUT {
                let _registry = presenter
                    .connection
                    .display()
                    .get_registry(&presenter.queue.handle(), ());
            }
            presenter.flush_pending.set(true);
            let mut fds = Vec::new();
            presenter.append_poll_fds(&mut fds);
            assert_eq!(fds[0].events, libc::POLLIN | libc::POLLOUT);
            drop(peer);
            fds[0].revents = events;
            presenter.dispatch(&fds, 0);
            assert!(!presenter.needs_flush());
            fds.clear();
            presenter.append_poll_fds(&mut fds);
            assert!(fds.is_empty());
        }
    }

    fn shm_presenter() -> (WaylandPresenter, UnixStream) {
        let (client, peer) = UnixStream::pair().expect("socket pair");
        let mut presenter = WaylandPresenter::from_socket(client).expect("presenter");
        let queue = presenter.queue.handle();
        let registry = presenter.connection.display().get_registry(&queue, ());
        for (name, interface, version) in [
            (1, "wl_compositor", 4),
            (2, "wl_shm", 1),
            (3, "zwlr_layer_shell_v1", 4),
            (4, "ext_session_lock_manager_v1", 1),
            (OUTPUT, "wl_output", 4),
        ] {
            WaylandState::event(
                &mut presenter.state,
                &registry,
                wl_registry::Event::Global {
                    name,
                    interface: interface.to_owned(),
                    version,
                },
                &(),
                &presenter.connection,
                &queue,
            );
        }
        let spec = SurfaceSpec {
            id: WALLPAPER.to_owned(),
            namespace: WALLPAPER.to_owned(),
            ..SurfaceSpec::default()
        };
        let scene = Scene::new(1, 1);
        presenter.upsert_surface(spec, &scene).expect("wallpaper");
        assert!(presenter
            .lock_session(&[(String::new(), scene)])
            .expect("lock"));
        let state = &mut presenter.state;
        state
            .surfaces
            .get_mut(WALLPAPER)
            .expect("surface")
            .configured = true;
        let lock = state.lock_state.as_mut().expect("lock");
        lock.surfaces
            .get_mut(&OUTPUT)
            .expect("lock surface")
            .configured = true;
        (presenter, peer)
    }

    fn release(presenter: &mut WaylandPresenter, buffer: &WlBuffer) {
        WaylandState::event(
            &mut presenter.state,
            buffer,
            wl_buffer::Event::Release,
            &(),
            &presenter.connection,
            &presenter.queue.handle(),
        );
    }

    #[test]
    fn busy_surfaces_defer_until_release_and_trim_idle_slots() -> Result<(), String> {
        let (mut presenter, _peer) = shm_presenter();
        for _ in 0..5 {
            presenter.state.queue_redraw(WALLPAPER);
            presenter.state.queue_lock_redraw(OUTPUT);
            presenter.flush_pending_redraws();
        }
        assert_eq!(MAX_SLOTS_PER_SURFACE, 3);
        assert_eq!(presenter.state.shm_commits, 6);
        presenter.trim_idle_caches();
        let live = &presenter.state.surfaces[WALLPAPER];
        assert!(live.pending_redraw && live.scene.is_some());
        let lock = presenter.state.lock_state.as_ref().expect("lock");
        assert!(lock.surfaces[&OUTPUT].pending_redraw);

        for target in [ShmTarget::Surface(WALLPAPER), ShmTarget::Lock(OUTPUT)] {
            let slots = presenter.state.buffers_mut(target)?;
            assert_eq!(slots.len(), 3);
            assert!(slots.iter().all(|slot| slot.in_use));
            let buffers: Vec<_> = slots.iter().map(|slot| slot.buffer.clone()).collect();
            let commits = presenter.state.shm_commits;
            release(&mut presenter, &buffers[1]);
            presenter.flush()?;
            assert_eq!(presenter.state.shm_commits, commits + 1);
            let slots = presenter.state.buffers_mut(target)?;
            assert_eq!(slots.len(), 3);
            assert!(slots[1].in_use && slots[1].buffer == buffers[1]);
            for buffer in &buffers {
                release(&mut presenter, buffer);
            }
            assert_eq!(presenter.state.buffers_mut(target)?.len(), 2);
        }
        presenter.flush()?;
        assert_eq!(presenter.state.shm_commits, 8);
        Ok(())
    }

    #[test]
    fn aggregate_shm_budget_reclaims_other_surfaces_only_after_release() -> Result<(), String> {
        let (mut presenter, _peer) = shm_presenter();
        let queue = presenter.queue.handle();
        let state = &mut presenter.state;
        let regular = ShmTarget::Surface(WALLPAPER);
        let lock = ShmTarget::Lock(OUTPUT);
        assert_eq!(MAX_TOTAL_SHM_BYTES, 256 * 1024 * 1024);
        for target in [regular, lock, regular, lock] {
            let index = state
                .acquire_shm_slot(target, 4096, 4096, &queue)?
                .expect("space up to the exact budget");
            state.buffers_mut(target)?[index].in_use = true;
        }
        let live = state.surfaces.get_mut(WALLPAPER).expect("wallpaper");
        live.last_buffer_size = Some((4096, 4096));
        let buffer = live.buffers[0].buffer.clone();
        presenter.update_lock_scene("", &Scene::new(1, 1))?;
        assert_eq!(presenter.state.shm_commits, 0);
        assert_eq!(presenter.state.buffers_mut(lock)?.len(), 2);
        release(&mut presenter, &buffer);
        assert_eq!(presenter.state.buffers_mut(regular)?.len(), 2);
        presenter.dispatch_pending()?;
        assert_eq!(presenter.state.shm_commits, 1);
        let remaining = presenter.state.buffers_mut(regular)?;
        assert_eq!(remaining.len(), 1);
        assert!(remaining[0].in_use && remaining[0].buffer != buffer);
        assert_eq!(presenter.state.buffers_mut(lock)?.len(), 3);
        Ok(())
    }

    #[test]
    fn keymap_reads_owned_bytes_from_offset_zero_and_checks_bounds() {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "evdev",
            "pc105",
            "us",
            "",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("US keymap");
        let mut bytes = keymap
            .get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
            .into_bytes();
        bytes.push(0);
        let fd = unsafe { libc::memfd_create(c"kaze-test-keymap".as_ptr(), libc::MFD_CLOEXEC) };
        assert!(fd >= 0);
        let mut file = unsafe { File::from_raw_fd(fd) };
        file.write_all(&bytes).expect("write keymap");
        let load = |size| {
            load_xkb_keymap_from_fd(
                &context,
                file.try_clone().expect("clone keymap").into(),
                size,
            )
        };
        assert!(load(bytes.len()).is_some());
        assert!(load(0).is_none());
        assert!(load(bytes.len() + 1).is_none());
        file.set_len((MAX_KEYMAP_SIZE + 1) as u64)
            .expect("pad keymap");
        assert!(load(MAX_KEYMAP_SIZE + 1).is_none());
    }

    #[test]
    fn keymap_rejects_invalid_utf8() {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let fd = unsafe { libc::memfd_create(c"kaze-test-keymap".as_ptr(), libc::MFD_CLOEXEC) };
        assert!(fd >= 0);
        let mut file = unsafe { File::from_raw_fd(fd) };
        file.write_all(&[0xff, 0]).expect("write invalid keymap");
        assert!(load_xkb_keymap_from_fd(&context, file.into(), 2).is_none());
    }

    #[test]
    fn sleep_requires_all_output_frames() {
        let ready = Some((true, true));
        for stalled in [None, Some((false, true)), Some((true, false))] {
            assert!(!super::all_lock_frames_ready([ready, stalled].into_iter()));
        }
        assert!(super::all_lock_frames_ready([ready, ready].into_iter()));
    }

    #[test]
    fn caffeine_only_inhibits_managed_anchors_while_active() {
        for namespace in ["kaze-wallpaper", "kaze-bar"] {
            assert!(idle_anchor(true, namespace));
            assert!(!idle_anchor(false, namespace));
        }
        assert!(!idle_anchor(true, "kaze-panel"));
        assert!(!idle_anchor(true, "kaze-toast"));
    }

    #[test]
    fn lock_state_transitions_confirm_and_finish() {
        let mut confirmed = false;
        assert!(apply_lock_transition(
            &mut confirmed,
            LockTransition::Locked
        ));
        assert!(confirmed);
        assert!(!apply_lock_transition(
            &mut confirmed,
            LockTransition::Finished
        ));
    }

    #[test]
    fn output_lookup_matches_name() {
        let outputs = vec![
            OutputInfo {
                name: "one".to_owned(),
                ..OutputInfo::default()
            },
            OutputInfo {
                name: "two".to_owned(),
                ..OutputInfo::default()
            },
        ];
        assert_eq!(output_index_by_name(&outputs, "two"), Some(1));
        assert_eq!(output_index_by_name(&outputs, "missing"), None);
    }

    #[test]
    fn compute_render_scale_is_isotropic_under_fractional_scaling() {
        let vertical_bar = Scene::new(38, 1080);
        let scale = compute_render_scale(38, 1080, &vertical_bar, true, Some(150), 2);
        assert!((scale - 1.25).abs() < 1e-6);

        let integer = compute_render_scale(38, 1080, &vertical_bar, false, Some(150), 2);
        assert!((integer - 2.0).abs() < 1e-6);

        let mismatched = Scene::new(192, 108);
        let fitted = compute_render_scale(108, 192, &mismatched, false, None, 1);
        assert!((fitted - (108.0 / 192.0)).abs() < 1e-6);
    }
}

impl Dispatch<ZxdgOutputV1, u32> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        oid: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Some(out) = state.outputs.get_mut(oid) {
            if out.xdg_output.as_ref() != Some(proxy) {
                return;
            }
            match event {
                zxdg_output_v1::Event::LogicalPosition { x, y } => {
                    out.info.x = x;
                    out.info.y = y;
                    state.outputs_changed = true;
                }
                zxdg_output_v1::Event::LogicalSize { width, height } => {
                    if width > 0 && height > 0 {
                        out.info.width = width as u32;
                        out.info.height = height as u32;
                        out.has_logical_size = true;
                        state.outputs_changed = true;
                    }
                }
                zxdg_output_v1::Event::Name { name } => {
                    out.info.name = name;
                    state.outputs_changed = true;
                }
                zxdg_output_v1::Event::Description { description } => {
                    out.info.description = description;
                    state.outputs_changed = true;
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<WpFractionalScaleV1, String> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        id: &String,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            if scale == 0 {
                return;
            }
            let next = scale.clamp(12, 1920);
            if let Some(live) = state.surfaces.get_mut(id) {
                if live.fractional_scale.as_ref() != Some(proxy) {
                    return;
                }
                let mut should_redraw = false;
                let mut need_wp_redraw = false;
                if live.fractional_scale_120 != Some(next) {
                    live.fractional_scale_120 = Some(next);
                    if live.configured {
                        if live.scene.is_some() {
                            should_redraw = true;
                        } else if is_wallpaper_surface_id(id) {
                            need_wp_redraw = true;
                        }
                    }
                }
                if need_wp_redraw {
                    state.wallpaper_redraw_needed = true;
                }
                if should_redraw {
                    state.queue_redraw(id);
                }
                return;
            }
            if id.starts_with("kaze-lockscreen") {
                let mut redraw_global = None;
                if let Some(lock) = state.lock_state.as_mut() {
                    if let Some((&global_name, live)) = lock.surfaces.iter_mut().find(|(_, s)| {
                        s.lock_id == *id && s.fractional_scale.as_ref() == Some(proxy)
                    }) {
                        if live.fractional_scale_120 != Some(next) {
                            live.fractional_scale_120 = Some(next);
                            if live.configured {
                                redraw_global = Some(global_name);
                            }
                        }
                    }
                }
                if let Some(global_name) = redraw_global {
                    state.queue_lock_redraw(global_name);
                }
            }
        }
    }
}

impl Dispatch<WlSurface, ()> for WaylandState {
    fn event(
        state: &mut Self,
        surface: &WlSurface,
        event: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let (output_proxy, enter) = match event {
            wl_surface::Event::Enter { output } => (output, true),
            wl_surface::Event::Leave { output } => (output, false),
            _ => return,
        };
        let oid = output_proxy.id().protocol_id();
        let out_scale = state
            .outputs
            .get(&oid)
            .map(|o| o.info.scale.max(1))
            .unwrap_or(1);
        if let Some(id) = state.surface_ids_by_object.get(&surface.id()).cloned() {
            let mut should_redraw = false;
            let mut need_wp_redraw = false;
            if let Some(live) = state.surfaces.get_mut(&id) {
                if live.surface != *surface {
                    return;
                }
                if enter {
                    if !live.entered_outputs.contains(&oid) {
                        live.entered_outputs.push(oid);
                    }
                    live.output_id = Some(oid);
                    if live.fractional_scale_120.is_none() && live.scale != out_scale {
                        live.scale = out_scale;
                        if live.configured {
                            if live.scene.is_some() {
                                should_redraw = true;
                            } else if is_wallpaper_surface_id(&id) {
                                need_wp_redraw = true;
                            }
                        }
                    }
                } else {
                    live.entered_outputs.retain(|&x| x != oid);
                    if live.output_id == Some(oid) {
                        live.output_id = live.entered_outputs.last().copied();
                        if let Some(fallback_oid) = live.output_id {
                            let fallback_scale = state
                                .outputs
                                .get(&fallback_oid)
                                .map(|o| o.info.scale.max(1))
                                .unwrap_or(1);
                            if live.fractional_scale_120.is_none() && live.scale != fallback_scale {
                                live.scale = fallback_scale;
                                if live.configured {
                                    if live.scene.is_some() {
                                        should_redraw = true;
                                    } else if is_wallpaper_surface_id(&id) {
                                        need_wp_redraw = true;
                                    }
                                }
                            }
                        }
                    }
                }
                if need_wp_redraw {
                    state.wallpaper_redraw_needed = true;
                }
                if should_redraw {
                    state.queue_redraw(&id);
                }
                return;
            }
            if id.starts_with("kaze-lockscreen") {
                let mut redraw_global = None;
                if let Some(lock) = state.lock_state.as_mut() {
                    if let Some((&global_name, live)) = lock
                        .surfaces
                        .iter_mut()
                        .find(|(_, s)| s.lock_id == id && s.surface == *surface)
                    {
                        if enter {
                            if !live.entered_outputs.contains(&oid) {
                                live.entered_outputs.push(oid);
                            }
                            live.output_id = oid;
                            if live.fractional_scale_120.is_none() && live.scale != out_scale {
                                live.scale = out_scale;
                                if live.configured {
                                    redraw_global = Some(global_name);
                                }
                            }
                        } else {
                            live.entered_outputs.retain(|&x| x != oid);
                            if let Some(&fallback_oid) = live.entered_outputs.last() {
                                live.output_id = fallback_oid;
                                let fallback_scale = state
                                    .outputs
                                    .get(&fallback_oid)
                                    .map(|o| o.info.scale.max(1))
                                    .unwrap_or(1);
                                if live.fractional_scale_120.is_none()
                                    && live.scale != fallback_scale
                                {
                                    live.scale = fallback_scale;
                                    if live.configured {
                                        redraw_global = Some(global_name);
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(global_name) = redraw_global {
                    state.queue_lock_redraw(global_name);
                }
            }
        }
    }
}

wayland_client::delegate_noop!(WaylandState: ignore ZwpIdleInhibitManagerV1);
wayland_client::delegate_noop!(WaylandState: ignore ZwpIdleInhibitorV1);
wayland_client::delegate_noop!(WaylandState: ignore WlCompositor);
wayland_client::delegate_noop!(WaylandState: ignore WlRegion);
wayland_client::delegate_noop!(WaylandState: ignore WlShm);
wayland_client::delegate_noop!(WaylandState: ignore WlShmPool);
wayland_client::delegate_noop!(WaylandState: ignore ZwlrLayerShellV1);
wayland_client::delegate_noop!(WaylandState: ignore XdgPositioner);
wayland_client::delegate_noop!(WaylandState: ignore WpViewporter);
wayland_client::delegate_noop!(WaylandState: ignore WpViewport);
wayland_client::delegate_noop!(WaylandState: ignore WpFractionalScaleManagerV1);
wayland_client::delegate_noop!(WaylandState: ignore ZxdgOutputManagerV1);
wayland_client::delegate_noop!(WaylandState: ignore WpCursorShapeManagerV1);
wayland_client::delegate_noop!(WaylandState: ignore WpCursorShapeDeviceV1);
wayland_client::delegate_noop!(WaylandState: ignore ZwpTextInputManagerV3);
wayland_client::delegate_noop!(WaylandState: ignore HyprlandFocusGrabManagerV1);
wayland_client::delegate_noop!(WaylandState: ignore ExtBackgroundEffectSurfaceV1);

fn clamp_surrounding_text(text: &str, cursor: usize, anchor: usize) -> (String, i32, i32) {
    const MAX_BYTES: usize = 4000;
    let len = text.len();
    let mut cur = cursor.min(len);
    while cur > 0 && !text.is_char_boundary(cur) {
        cur -= 1;
    }
    let mut anc = anchor.min(len);
    while anc > 0 && !text.is_char_boundary(anc) {
        anc -= 1;
    }
    if len <= MAX_BYTES {
        return (text.to_owned(), cur as i32, anc as i32);
    }
    let half = MAX_BYTES / 2;
    let mut start = cur.saturating_sub(half).min(len - MAX_BYTES);
    if cur.abs_diff(anc) <= MAX_BYTES {
        start = start
            .min(cur.min(anc))
            .max(cur.max(anc).saturating_sub(MAX_BYTES));
    }
    while start < len && !text.is_char_boundary(start) {
        start += 1;
    }
    let mut end = (start + MAX_BYTES).min(len);
    while end > start && !text.is_char_boundary(end) {
        end -= 1;
    }
    let slice = &text[start..end];
    let rel_cur = cur.saturating_sub(start).min(slice.len()) as i32;
    let rel_anc = anc.saturating_sub(start).min(slice.len()) as i32;
    (slice.to_owned(), rel_cur, rel_anc)
}

fn sync_text_input(state: &WaylandState) {
    let Some(ti) = state.text_input.as_ref() else {
        return;
    };
    if state.ime_surface.is_none() {
        return;
    }
    if state.ime_enabled && !state.ime_password {
        ti.enable();
        ti.set_surrounding_text(
            state.ime_surrounding_text.clone(),
            state.ime_surrounding_cursor,
            state.ime_surrounding_anchor,
        );
        ti.set_content_type(ContentHint::None, ContentPurpose::Normal);
        if let Some((x, y, w, h)) = state.ime_cursor_rect {
            ti.set_cursor_rectangle(x, y, w.max(1), h.max(1));
        }
    } else {
        ti.disable();
    }
    ti.commit();
}

impl Dispatch<ZwpTextInputV3, ()> for WaylandState {
    fn event(
        state: &mut Self,
        ti: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.text_input.as_ref() != Some(ti) {
            return;
        }
        match event {
            zwp_text_input_v3::Event::Enter { surface } => {
                let next_surface = state.surface_ids_by_object.get(&surface.id()).cloned();
                if state.ime_surface != next_surface && state.ime_active_preedit {
                    if let Some(prev_id) = state.ime_surface.clone() {
                        state.input_events.push((
                            prev_id,
                            InputEvent::TextInput(TextEvent::Preedit(String::new())),
                            None,
                        ));
                    }
                }
                state.ime_surface = next_surface;
                state.ime_active_preedit = false;
                state.ime_pending_preedit = None;
                state.ime_pending_commit = None;
                state.ime_pending_delete = None;
                sync_text_input(state);
            }
            zwp_text_input_v3::Event::Leave { surface } => {
                let leaving = state
                    .surface_ids_by_object
                    .get(&surface.id())
                    .map(String::as_str);
                if leaving.is_some() && state.ime_surface.as_deref() == leaving {
                    if let Some(id) = state.ime_surface.take() {
                        if state.ime_active_preedit {
                            state.ime_active_preedit = false;
                            state.input_events.push((
                                id,
                                InputEvent::TextInput(TextEvent::Preedit(String::new())),
                                None,
                            ));
                        }
                    }
                    state.ime_pending_preedit = None;
                    state.ime_pending_commit = None;
                    state.ime_pending_delete = None;
                }
            }
            zwp_text_input_v3::Event::PreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => {
                if state.ime_surface.is_some() {
                    state.ime_pending_preedit =
                        Some((text.unwrap_or_default(), cursor_begin, cursor_end));
                }
            }
            zwp_text_input_v3::Event::CommitString { text } => {
                if state.ime_surface.is_some() {
                    state.ime_pending_commit = text;
                }
            }
            zwp_text_input_v3::Event::DeleteSurroundingText {
                before_length,
                after_length,
            } => {
                if state.ime_surface.is_some() {
                    state.ime_pending_delete = Some((before_length, after_length));
                }
            }
            zwp_text_input_v3::Event::Done { .. } => {
                let delete = state.ime_pending_delete.take();
                let commit = state.ime_pending_commit.take();
                let preedit = state.ime_pending_preedit.take();
                if state.ime_password {
                    state.ime_active_preedit = false;
                    return;
                }
                let Some(id) = state.ime_surface.clone() else {
                    return;
                };
                let has_delete = delete.is_some_and(|(before, after)| before > 0 || after > 0);
                if state.ime_active_preedit && (has_delete || commit.is_some() || preedit.is_none())
                {
                    state.ime_active_preedit = false;
                    state.input_events.push((
                        id.clone(),
                        InputEvent::TextInput(TextEvent::Preedit(String::new())),
                        None,
                    ));
                }
                if let Some((before, after)) = delete {
                    if before > 0 || after > 0 {
                        state.input_events.push((
                            id.clone(),
                            InputEvent::TextInput(TextEvent::DeleteSurrounding {
                                before_bytes: before as usize,
                                after_bytes: after as usize,
                            }),
                            None,
                        ));
                    }
                }
                if let Some(text) = commit {
                    if !text.is_empty() {
                        state.input_events.push((
                            id.clone(),
                            InputEvent::TextInput(TextEvent::Commit(text)),
                            None,
                        ));
                    }
                }
                if let Some((text, cursor_begin, cursor_end)) = preedit {
                    state.ime_active_preedit = !text.is_empty();
                    let ev = if text.is_empty() {
                        TextEvent::Preedit(text)
                    } else {
                        TextEvent::PreeditRange {
                            text,
                            cursor_begin,
                            cursor_end,
                        }
                    };
                    state
                        .input_events
                        .push((id, InputEvent::TextInput(ev), None));
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<HyprlandFocusGrabV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &HyprlandFocusGrabV1,
        event: hyprland_focus_grab_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, hyprland_focus_grab_v1::Event::Cleared) {
            if state.focus_grab.as_ref() == Some(proxy) {
                state.focus_grab = None;
                state.focus_grab_ids.clear();
                state.focus_grab_objects.clear();
                state.focus_grab_cleared = true;
            }
            if proxy.is_alive() {
                proxy.destroy();
            }
        }
    }
}

impl Dispatch<ExtBackgroundEffectManagerV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &ExtBackgroundEffectManagerV1,
        event: ext_background_effect_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_background_effect_manager_v1::Event::Capabilities { flags } = event {
            state.supports_blur = u32::from(flags) & 1 != 0;
        }
    }
}

impl Dispatch<WlTouch, ()> for WaylandState {
    fn event(
        state: &mut Self,
        touch: &WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.touch.as_ref() != Some(touch) {
            return;
        }
        match event {
            wl_touch::Event::Down {
                serial,
                surface,
                id: touch_id,
                x,
                y,
                ..
            } => {
                if serial != 0 {
                    state.last_touch_down_serial = serial;
                    state.last_input_serial = serial;
                }
                if let Some(compose) = &mut state.compose_state {
                    compose.reset();
                }
                if state.compose_preedit_active {
                    state.compose_preedit_active = false;
                    if let Some(kb_id) = state.keyboard_focus.clone() {
                        state.input_events.push((
                            kb_id,
                            InputEvent::TextInput(TextEvent::Preedit(String::new())),
                            None,
                        ));
                    }
                }
                if state.active_touch.is_none() {
                    if let Some(surface_id) =
                        state.surface_ids_by_object.get(&surface.id()).cloned()
                    {
                        let pos = Point {
                            x: x as f32,
                            y: y as f32,
                        };
                        state.active_touch = Some((touch_id, surface_id.clone(), pos));
                        state.input_events.push((
                            surface_id.clone(),
                            InputEvent::Move(pos),
                            Some(InputMeta::Touch),
                        ));
                        state.input_events.push((
                            surface_id,
                            InputEvent::Press {
                                position: pos,
                                button: 0x110,
                            },
                            Some(InputMeta::Touch),
                        ));
                    }
                }
            }
            wl_touch::Event::Motion {
                id: touch_id, x, y, ..
            } => {
                if let Some((active_id, surface_id, pos)) = state.active_touch.as_mut() {
                    if *active_id == touch_id {
                        *pos = Point {
                            x: x as f32,
                            y: y as f32,
                        };
                        state.input_events.push((
                            surface_id.clone(),
                            InputEvent::Move(*pos),
                            Some(InputMeta::Touch),
                        ));
                    }
                }
            }
            wl_touch::Event::Up { id: touch_id, .. } => {
                if state
                    .active_touch
                    .as_ref()
                    .is_some_and(|(active_id, _, _)| *active_id == touch_id)
                {
                    if let Some((_, surface_id, pos)) = state.active_touch.take() {
                        state.input_events.push((
                            surface_id.clone(),
                            InputEvent::Release {
                                position: pos,
                                button: 0x110,
                            },
                            Some(InputMeta::Touch),
                        ));
                        state.input_events.push((
                            surface_id,
                            InputEvent::Leave,
                            Some(InputMeta::Touch),
                        ));
                    }
                }
            }
            wl_touch::Event::Cancel => {
                state.cancel_active_touch();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod keysym_tests {
    use super::xkb;

    #[test]
    fn xkb_keysym_names_have_no_xk_prefix() {
        assert_eq!(xkb::keysym_get_name(xkb::Keysym::Escape), "Escape");
        assert_eq!(xkb::keysym_get_name(xkb::Keysym::Return), "Return");
        assert_eq!(xkb::keysym_get_name(xkb::Keysym::BackSpace), "BackSpace");
        assert_eq!(xkb::keysym_get_name(xkb::Keysym::Tab), "Tab");
        assert_eq!(
            xkb::keysym_get_name(xkb::Keysym::ISO_Left_Tab),
            "ISO_Left_Tab"
        );
        assert_eq!(xkb::keysym_get_name(xkb::Keysym::Up), "Up");
        assert_eq!(xkb::keysym_get_name(xkb::Keysym::Down), "Down");
        assert_eq!(xkb::keysym_get_name(xkb::Keysym::_1), "1");
        assert_eq!(xkb::keysym_get_name(xkb::Keysym::f), "f");
    }

    #[test]
    fn gpu_surface_filter_and_size_eligibility() {
        let all = super::GpuSurfaceFilter::parse("all");
        assert!(all.allows("kaze-bar"));
        assert!(all.allows("kaze-panel"));
        assert!(all.allows("kaze-lockscreen:DP-1"));
        assert!(all.allows("kaze-tray-menu"));

        let subset = super::GpuSurfaceFilter::parse("lock,dock,popup");
        assert!(subset.allows("kaze-lockscreen"));
        assert!(subset.allows("kaze-dock:HDMI-A-1"));
        assert!(subset.allows("kaze-tooltip"));
        assert!(!subset.allows("kaze-bar"));

        assert!(!super::surface_eligible_for_gpu(1920, 1080, true));
        assert!(!super::surface_eligible_for_gpu(2, 2, false));
        assert!(!super::surface_eligible_for_gpu(16, 16, false));
        assert!(super::surface_eligible_for_gpu(1920, 44, false));
        assert!(super::surface_eligible_for_gpu(220, 48, false));
    }
}

#[test]
fn wave2b_surrounding_text_preserves_utf8_selection_under_byte_limit() {
    let text = "\u{20ac}".repeat(3100);
    let (s, cur, anchor) = clamp_surrounding_text(&text, 7801, 4052);
    assert!(s.len() <= 4000);
    assert_eq!(cur - anchor, 3750);
    assert!(s.is_char_boundary(cur as usize) && s.is_char_boundary(anchor as usize));
    let (s, cur, anchor) = clamp_surrounding_text(&text, 1, usize::MAX);
    assert!(s.len() <= 4000);
    assert_eq!(cur, 0);
    assert_eq!(anchor as usize, s.len());
}
