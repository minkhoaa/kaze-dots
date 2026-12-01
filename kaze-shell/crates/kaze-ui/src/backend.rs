#[path = "data_control.rs"]
pub mod data_control;
#[path = "dwl.rs"]
mod dwl;
#[path = "icons.rs"]
pub(super) mod icons;
#[path = "idle_power.rs"]
pub mod idle_power;
#[path = "render.rs"]
pub mod render;
#[path = "screencopy.rs"]
pub mod screencopy;
#[path = "toplevel.rs"]
mod toplevel;
#[path = "toplevel_capture.rs"]
pub mod toplevel_capture;
#[path = "wallpaper.rs"]
mod wallpaper;
#[path = "wm.rs"]
mod wm;

use wallpaper::WallpaperBackgrounds;

use data_control::{ClipboardPipeRead, ClipboardPipeWrite, DataControlState};
use idle_power::IdlePowerState;
use screencopy::{OutputTransform, ScreencopyFrameTag, ScreencopyState};
use toplevel::{SurfaceRole, XdgShell};
use toplevel_capture::ToplevelCaptureState;

use crate::buffer::BufferLayout;
use kaze_core::design::MotionTokens;
use kaze_core::surface::DesignPaint;
use kaze_core::{
    trim_glibc_heap, Anchor, DirtyFlags, HitTarget, ImeEvent, KeyEvent as CoreKeyEvent,
    KeyModifiers, KeyboardMode, Layer, OutputInfo, PaintCmd, PointerButton, PresenceSpring, Rect,
    SurfaceSpec, SystemEvent, SPRING_MAX_DT_SECS,
};
use render::Renderer;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, Region};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::client::backend::ObjectId;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_callback, wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface,
};
use smithay_client_toolkit::reexports::client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::keyboard::{
    KeyEvent as SctkKeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers,
};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor as LayerAnchor, KeyboardInteractivity, Layer as WlrLayer, LayerShell, LayerShellHandler,
    LayerSurface, LayerSurfaceConfigure, SurfaceKind,
};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer,
    delegate_registry, delegate_seat, delegate_shm, registry_handlers,
};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1;
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    self, ContentHint, ContentPurpose, ZwpTextInputV3,
};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1;
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_v1::{
    self, ZwlrGammaControlV1,
};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
const DEFAULT_REFRESH_MHZ: i32 = 60_000;
const RAW_KEYBOARD_MODALS: &[&str] = &["polkit:modal", "session:main"];

enum InputRelease {
    Lock,
    Switcher(String),
}

/// Per-surface frame clock driven exclusively by Wayland `wl_surface.frame()` callbacks.
/// Computes refresh-rate-accurate `dt` (clamped to `<= 33ms`) and cleans up all entries
/// immediately once animations converge so idle surfaces generate 0 wakeups.
#[derive(Default)]
pub struct AnimationClock {
    last_frame_ms: HashMap<String, u32>,
}

impl AnimationClock {
    pub fn tick(&mut self, surface_id: &str, time_ms: u32, refresh_mhz: i32) -> f32 {
        let fallback_dt = if refresh_mhz > 0 {
            (1000.0 / (refresh_mhz as f32)).clamp(0.004, SPRING_MAX_DT_SECS)
        } else {
            1.0 / 60.0
        };
        match self.last_frame_ms.insert(surface_id.to_string(), time_ms) {
            Some(prev_ms) => {
                let delta_ms = time_ms.wrapping_sub(prev_ms);
                if delta_ms == 0 {
                    fallback_dt
                } else {
                    (delta_ms as f32 / 1000.0).clamp(0.001, SPRING_MAX_DT_SECS)
                }
            }
            None => fallback_dt,
        }
    }

    pub fn stop(&mut self, surface_id: &str) {
        self.last_frame_ms.remove(surface_id);
    }

    pub fn active_count(&self) -> usize {
        self.last_frame_ms.len()
    }
}

struct TrackedOutput {
    wl_output: wl_output::WlOutput,
    info: Option<OutputInfo>,
    refresh_mhz: i32,
}

use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(crate) struct OverlayFrame {
    scale: f32,
    shift_y: f32,
    opacity: f32,
}

impl OverlayFrame {
    fn new(presence: PresenceSpring, anchor: Anchor) -> Self {
        let travel = 1.0 - presence.spatial().clamp(0.0, 1.0);
        Self {
            scale: 1.0 - 0.035 * travel,
            shift_y: (if anchor.contains(Anchor::BOTTOM) {
                12.0
            } else {
                -12.0
            }) * travel,
            opacity: presence.opacity(),
        }
    }

    fn input(self, position: (f32, f32), w: f32, h: f32) -> (f32, f32) {
        let inset = (1.0 - self.scale) * 0.5;
        (
            (position.0 - inset * w) / self.scale,
            (position.1 - inset * h - self.shift_y) / self.scale,
        )
    }

    fn position_rect(self, rect: Rect, (w, h): (u32, u32)) -> Rect {
        let inset = (1.0 - self.scale) * 0.5;
        Rect::new(
            rect.x * self.scale + inset * w as f32,
            rect.y * self.scale + inset * h as f32 + self.shift_y,
            rect.w * self.scale,
            rect.h * self.scale,
        )
    }
}

fn overlay_presence(namespace: &str, reduced_motion: bool) -> Option<PresenceSpring> {
    let motion = match namespace {
        "kaze-cc" => MotionTokens::DEFAULT.fluid,
        "kaze-launcher" | "kaze-osd" | "kaze-notify" | "kaze-notify-group"
        | "kaze-session-menu" | "kaze-switcher" | "kaze-clipboard" | "kaze-tray-menu"
        | "kaze-polkit" => MotionTokens::DEFAULT.snappy,
        _ => return None,
    };
    let mut presence = PresenceSpring::new(motion);
    if reduced_motion {
        presence.snap_open();
    } else {
        presence.open();
    }
    Some(presence)
}

fn can_retain_overlay(spec: &SurfaceSpec) -> bool {
    // Do not retain authentication prompts, including CC Wi-Fi credentials or echoing PAM prompts.
    spec.namespace != "kaze-polkit" && !spec.commands.iter().any(is_password_paint)
}

fn is_password_paint(cmd: &PaintCmd) -> bool {
    match cmd {
        PaintCmd::TextInputField { password_mode, .. } => *password_mode,
        PaintCmd::Design(DesignPaint::Input(input)) => input.password,
        PaintCmd::TransformedGroup { commands, .. } => commands.iter().any(is_password_paint),
        _ => false,
    }
}

struct FractionalSurface {
    viewport: WpViewport,
    scale: WpFractionalScaleV1,
    preferred_units: Option<u32>,
}

impl Drop for FractionalSurface {
    fn drop(&mut self) {
        self.scale.destroy();
        self.viewport.destroy();
    }
}

struct ManagedSurface {
    spec: SurfaceSpec,
    presented_hits: Vec<HitTarget>,
    presented_motion: Option<OverlayFrame>,
    presented_ime_caret: Option<Rect>,
    presence: Option<PresenceSpring>,
    close_deadline: Option<Instant>,
    hover: Option<(HitTarget, kaze_core::Spring)>,
    layer_geometry_dirty: bool,
    fractional: Option<FractionalSurface>,
    role: SurfaceRole,
    pool: Option<SlotPool>,
    configured: bool,
    awaiting_relayout: bool,
    logical_width: u32,
    logical_height: u32,
    scale: i32,
    dirty: bool,
    frame_in_flight: bool,
}

impl ManagedSurface {
    fn logical_extent(&self) -> (u32, u32) {
        match self.role {
            SurfaceRole::Layer(_) => (
                layer_extent(self.spec.width, self.logical_width),
                layer_extent(self.spec.height, self.logical_height),
            ),
            SurfaceRole::Window(..) => (self.logical_width.max(1), self.logical_height.max(1)),
        }
    }

    fn buffer_layout(&self) -> Option<BufferLayout> {
        let logical = self.logical_extent();
        match &self.fractional {
            Some(fractional) => {
                BufferLayout::viewport(logical, self.scale, fractional.preferred_units)
            }
            None => BufferLayout::integer(logical, self.scale),
        }
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        self.presented_ime_caret.or(self.spec.ime_cursor_rect)
    }

    fn animating(&self) -> bool {
        self.spec.animating
            || self
                .presence
                .is_some_and(|presence| presence.is_animating())
            || self.hover_animating()
    }

    fn hover_animating(&self) -> bool {
        self.hover
            .as_ref()
            .is_some_and(|(_, spring)| !spring.is_settled())
    }

    fn hover_paint(&self) -> Option<PaintCmd> {
        let (target, spring) = self.hover.as_ref()?;
        let rect = self
            .presented_hits
            .iter()
            .find(|hit| hit.id == target.id)?
            .rect;
        let mut frame = None;
        let mut target_frame = None;
        for command in &self.spec.commands {
            if let PaintCmd::Design(DesignPaint::Frame {
                rect: frame_rect,
                radii,
                fill,
                ..
            }) = command
            {
                if fill.a != 0 {
                    frame.get_or_insert((*fill, radii.tl));
                    if *frame_rect == rect {
                        target_frame = Some((*fill, radii.tl));
                    }
                }
            }
        }
        let (backing, radius) = target_frame.or(frame).unwrap_or((
            self.spec.background,
            kaze_core::design::RadiusTokens::DEFAULT.md.0,
        ));
        (spring.value > 0.0)
            .then(|| crate::primitives::hover_feedback(rect, radius, backing, spring.value))
    }

    fn surface_id_obj(&self) -> ObjectId {
        self.role.wl_surface().id()
    }
}

#[derive(Default)]
struct PendingIme {
    preedit: Option<(String, i32, i32)>,
    commit: Option<String>,
    delete_surrounding: Option<(u32, u32)>,
}

struct GammaEntry {
    control: ZwlrGammaControlV1,
    ramp_size: Option<u32>,
}

pub struct UiState {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    compositor_state: CompositorState,
    shm: Shm,
    layer_shell: Option<LayerShell>,
    xdg_shell: Option<XdgShell>,
    fractional_manager: Option<WpFractionalScaleManagerV1>,
    text_input_manager: Option<ZwpTextInputManagerV3>,
    text_input: Option<ZwpTextInputV3>,
    idle_inhibit_manager: Option<ZwpIdleInhibitManagerV1>,
    idle_inhibitor: Option<ZwpIdleInhibitorV1>,
    idle_anchor_surface: Option<LayerSurface>,
    gamma_manager: Option<ZwlrGammaControlManagerV1>,
    gamma_controls: HashMap<String, GammaEntry>,
    nightlight_enabled: bool,
    nightlight_temp_k: u32,
    ime_surface: Option<ObjectId>,
    ime_pending: PendingIme,
    last_ime_cursor_rect: Option<(i32, i32, i32, i32)>,
    qh: QueueHandle<Self>,
    pointer: Option<wl_pointer::WlPointer>,
    pointer_surface: Option<ObjectId>,
    pointer_pos: (f64, f64),
    pointer_drag: Option<(String, String)>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    keyboard_surface: Option<ObjectId>,
    modifiers: KeyModifiers,
    outputs_by_obj: HashMap<ObjectId, TrackedOutput>,
    output_obj_by_name: HashMap<String, ObjectId>,
    surfaces: HashMap<String, ManagedSurface>,
    surface_key_by_obj: HashMap<ObjectId, String>,
    // ponytail: share one tiny (<2 MiB) SHM pool across multi-output bars so adding an output adds 0 bar memfds.
    bar_pool: Option<SlotPool>,
    wallpapers: WallpaperBackgrounds,
    anim_clock: AnimationClock,
    reduced_motion: bool,
    renderer: Renderer,
    data_control: DataControlState,
    idle_power: IdlePowerState,
    screencopy: ScreencopyState,
    toplevel_capture: ToplevelCaptureState,
    wm: wm::WaylandWm,
    pending_events: Vec<SystemEvent>,
}

impl UiState {
    pub fn connect(
        font_hint: &str,
        sans_hint: &str,
        clock_hint: &str,
    ) -> Result<(Connection, EventQueue<Self>, Self), String> {
        Self::connect_mode(font_hint, sans_hint, clock_hint, false)
    }

    pub fn connect_greeter(
        font_hint: &str,
        sans_hint: &str,
        clock_hint: &str,
    ) -> Result<(Connection, EventQueue<Self>, Self), String> {
        Self::connect_mode(font_hint, sans_hint, clock_hint, true)
    }

    fn connect_mode(
        font_hint: &str,
        sans_hint: &str,
        clock_hint: &str,
        greeter: bool,
    ) -> Result<(Connection, EventQueue<Self>, Self), String> {
        let conn = Connection::connect_to_env()
            .map_err(|e| format!("failed to connect to Wayland display: {e}"))?;
        let (globals, event_queue) = registry_queue_init::<Self>(&conn)
            .map_err(|e| format!("failed to initialize Wayland registry: {e}"))?;
        let qh = event_queue.handle();

        let compositor_state = CompositorState::bind(&globals, &qh)
            .map_err(|e| format!("wl_compositor unavailable: {e}"))?;
        let layer_shell = if greeter {
            None
        } else {
            Some(
                LayerShell::bind(&globals, &qh)
                    .map_err(|e| format!("zwlr_layer_shell_v1 unavailable: {e}"))?,
            )
        };
        let shm = Shm::bind(&globals, &qh).map_err(|e| format!("wl_shm unavailable: {e}"))?;
        let text_input_manager = if greeter {
            None
        } else {
            globals
                .bind::<ZwpTextInputManagerV3, _, _>(&qh, 1..=1, ())
                .ok()
        };
        let idle_inhibit_manager = globals
            .bind::<ZwpIdleInhibitManagerV1, _, _>(&qh, 1..=1, ())
            .ok();
        let gamma_manager = globals
            .bind::<ZwlrGammaControlManagerV1, _, _>(&qh, 1..=1, ())
            .ok();
        let data_control = if greeter {
            DataControlState::default()
        } else {
            DataControlState::bind_globals(&globals, &qh)
        };
        let idle_power = IdlePowerState::bind_globals(&globals, &qh);
        let (screencopy, toplevel_capture, wm) = if greeter {
            Default::default()
        } else {
            (
                ScreencopyState::bind_globals(&globals, &qh),
                ToplevelCaptureState::bind_globals(&globals, &qh),
                wm::WaylandWm::bind(&globals, &qh),
            )
        };

        let viewporter = globals.bind(&qh, 1..=1, ()).ok();
        let fractional_manager = if viewporter.is_some() {
            globals.bind(&qh, 1..=1, ()).ok()
        } else {
            None
        };
        let state = Self {
            registry_state: RegistryState::new(&globals),
            seat_state: SeatState::new(&globals, &qh),
            output_state: OutputState::new(&globals, &qh),
            compositor_state,
            shm,
            layer_shell,
            xdg_shell: XdgShell::bind(&globals, &qh).ok(),
            fractional_manager,
            text_input_manager,
            text_input: None,
            idle_inhibit_manager,
            idle_inhibitor: None,
            idle_anchor_surface: None,
            gamma_manager,
            gamma_controls: HashMap::new(),
            nightlight_enabled: false,
            nightlight_temp_k: 4000,
            ime_surface: None,
            ime_pending: PendingIme::default(),
            last_ime_cursor_rect: None,
            qh,
            pointer: None,
            pointer_surface: None,
            pointer_pos: (0.0, 0.0),
            pointer_drag: None,
            keyboard: None,
            keyboard_surface: None,
            modifiers: KeyModifiers::default(),
            outputs_by_obj: HashMap::new(),
            output_obj_by_name: HashMap::new(),
            surfaces: HashMap::new(),
            surface_key_by_obj: HashMap::new(),
            bar_pool: None,
            wallpapers: WallpaperBackgrounds::new(viewporter),
            anim_clock: AnimationClock::default(),
            reduced_motion: false,
            renderer: Renderer::with_fonts(font_hint, sans_hint, clock_hint),
            data_control,
            idle_power,
            screencopy,
            toplevel_capture,
            wm,
            pending_events: Vec::new(),
        };

        Ok((conn, event_queue, state))
    }

    pub fn set_fonts(&mut self, font_hint: &str, sans_hint: &str, clock_hint: &str) {
        if self
            .renderer
            .reload_fonts_if_needed(font_hint, sans_hint, clock_hint)
        {
            for surface in self.surfaces.values_mut() {
                if let SurfaceRole::Window(_, renderer) = &mut surface.role {
                    renderer.reload_fonts_if_needed(font_hint, sans_hint, clock_hint);
                }
                surface.dirty = true;
            }
        }
    }

    pub fn set_accessibility(&mut self, font_scale: f32, high_contrast: bool) {
        if self.renderer.set_accessibility(font_scale, high_contrast) {
            for surface in self.surfaces.values_mut() {
                if let SurfaceRole::Window(_, renderer) = &mut surface.role {
                    renderer.set_accessibility(font_scale, high_contrast);
                }
                surface.dirty = true;
            }
        }
    }

    pub fn set_reduced_motion(&mut self, enabled: bool) {
        let was_enabled = std::mem::replace(&mut self.reduced_motion, enabled);
        if !enabled || was_enabled {
            return;
        }
        let mut closing = Vec::new();
        for (id, surface) in &mut self.surfaces {
            if surface.close_deadline.is_some() {
                closing.push(id.clone());
            } else if let Some(presence) = surface
                .presence
                .as_mut()
                .filter(|presence| presence.is_animating())
            {
                presence.snap_open();
                surface.dirty = true;
                if !surface.animating() {
                    self.anim_clock.stop(id);
                }
            }
        }
        for id in closing {
            self.remove_surface(&id);
        }
    }

    pub fn drain_events(&mut self) -> Vec<SystemEvent> {
        std::mem::take(&mut self.pending_events)
    }

    pub fn surface_count(&self) -> usize {
        self.surfaces.len() + self.wallpapers.count()
    }

    pub fn animating_surface_count(&self) -> usize {
        self.surfaces.values().filter(|s| s.animating()).count()
            + self.wallpapers.transition_count()
    }

    pub fn has_idle_inhibit(&self) -> bool {
        self.idle_inhibit_manager.is_some()
    }

    pub fn has_gamma_control(&self) -> bool {
        self.gamma_manager.is_some()
    }

    pub fn has_data_control(&self) -> bool {
        self.data_control.has_protocol()
    }

    pub fn has_idle_notify(&self) -> bool {
        self.idle_power.has_idle_notify()
    }

    pub fn has_output_power(&self) -> bool {
        self.idle_power.has_output_power()
    }

    pub fn has_screencopy(&self) -> bool {
        self.screencopy.has_screencopy()
    }

    pub fn has_toplevel_capture(&self) -> bool {
        self.toplevel_capture.is_available()
    }

    pub fn request_window_previews(
        &mut self,
        request_id: u64,
        windows: &[(String, String, String)],
        max_width: u32,
    ) {
        self.toplevel_capture
            .request_previews(request_id, windows, max_width, &self.qh);
    }

    pub fn request_screencopy(
        &mut self,
        request_id: u64,
        output: Option<&str>,
        native_monitors: &[kaze_core::MonitorState],
    ) -> Result<(), String> {
        let targets = self.outputs_by_obj.values().filter_map(|tracked| {
            let parsed = tracked.info.as_ref()?;
            if output.is_some_and(|name| parsed.name != name) {
                return None;
            }
            let wl_info = self.output_state.info(&tracked.wl_output)?;
            let wl_mode = wl_info.modes.iter().find(|mode| mode.current);
            let native = native_monitors
                .iter()
                .find(|monitor| monitor.name == parsed.name && !monitor.disabled);
            Some((
                ScreencopyFrameTag::new(
                    request_id,
                    parsed,
                    (wl_info.transform, wl_mode.map(|mode| mode.dimensions)),
                    native,
                ),
                &tracked.wl_output,
            ))
        });
        self.screencopy
            .capture_outputs(request_id, targets, &self.qh)
    }

    pub fn cancel_screencopy(&mut self) -> Option<u64> {
        self.screencopy.cancel_capture()
    }

    pub fn configure_idle_timeouts(&mut self, stages: &[(String, u64)]) -> bool {
        let Some(seat) = self.seat_state.seats().next() else {
            self.idle_power.set_pending_stages(stages);
            return false;
        };
        self.idle_power.configure_timeouts(stages, &seat, &self.qh)
    }

    pub fn set_outputs_dpms(&mut self, on: bool) -> bool {
        let iter = self
            .output_obj_by_name
            .iter()
            .filter_map(|(name, oid)| self.outputs_by_obj.get(oid).map(|t| (name, &t.wl_output)));
        self.idle_power.set_dpms(on, iter, &self.qh)
    }

    pub fn configure_clipboard(
        &mut self,
        ignore_mimes: Vec<String>,
        max_item_bytes: usize,
        persist: bool,
    ) {
        self.data_control
            .configure(ignore_mimes, max_item_bytes, persist);
    }

    pub fn set_clipboard_selection(&mut self, mime: String, bytes: Vec<u8>) -> bool {
        self.data_control.set_selection(mime, bytes, &self.qh)
    }

    pub fn note_clipboard_captured(&mut self, mime: &str, bytes: &[u8]) {
        self.data_control.note_captured(mime, bytes);
    }

    pub fn request_clipboard_paste_text(&mut self, surface_id: &str) -> Option<String> {
        self.data_control.request_paste_text(surface_id)
    }

    pub fn drain_clipboard_pipe_reads(&mut self) -> Vec<ClipboardPipeRead> {
        std::mem::take(&mut self.data_control.pending_reads)
    }

    pub fn drain_clipboard_pipe_writes(&mut self) -> Vec<ClipboardPipeWrite> {
        std::mem::take(&mut self.data_control.pending_writes)
    }

    /// Ensures `zwp_text_input_v3` and `data_control` are bound for the active seat even if
    /// `wl_seat` was already present in the initial registry snapshot before `SeatHandler::new_seat`.
    pub fn ensure_text_input(&mut self) {
        if let Some(seat) = self.seat_state.seats().next() {
            if self.text_input.is_none() {
                if let Some(ref mgr) = self.text_input_manager {
                    self.text_input = Some(mgr.get_text_input(&seat, &self.qh, ()));
                }
            }
            self.data_control.ensure_device(&seat, &self.qh);
        }
    }

    pub fn wallpaper_count(&self) -> usize {
        self.wallpapers.surfaces.len()
    }

    /// Enables or disables Wayland idle inhibition (`zwp_idle_inhibit_manager_v1`) for Caffeine.
    pub fn set_caffeine(&mut self, enabled: bool) -> bool {
        if !enabled {
            if let Some(inh) = self.idle_inhibitor.take() {
                inh.destroy();
            }
            self.idle_anchor_surface = None;
            return true;
        }
        if self.idle_inhibitor.is_some() {
            return true;
        }
        let Some(ref mgr) = self.idle_inhibit_manager else {
            return false;
        };
        let target_surface = if let Some(s) = self.surfaces.values().next() {
            s.role.wl_surface().clone()
        } else {
            // In Ghost preset with 0 visible surfaces, bind a tiny 1x1 transparent anchor
            // strictly while Caffeine is enabled, and drop it immediately when disabled.
            let Some(shell) = &self.layer_shell else {
                return false;
            };
            let wl = self.compositor_state.create_surface(&self.qh);
            let layer = shell.create_layer_surface(
                &self.qh,
                wl,
                WlrLayer::Background,
                Some("kaze-caffeine-anchor".to_string()),
                None,
            );
            layer.set_size(1, 1);
            layer.set_exclusive_zone(0);
            layer.commit();
            let s = layer.wl_surface().clone();
            self.idle_anchor_surface = Some(layer);
            s
        };
        self.idle_inhibitor = Some(mgr.create_inhibitor(&target_surface, &self.qh, ()));
        true
    }

    /// Applies color temperature via `zwlr_gamma_control_manager_v1` across physical outputs.
    /// Returns `false` if the protocol is unavailable so the daemon can invoke `hyprsunset` fallback.
    pub fn set_nightlight(&mut self, enabled: bool, temp_k: u32) -> bool {
        self.nightlight_enabled = enabled;
        self.nightlight_temp_k = temp_k.clamp(2500, 6500);
        if !enabled {
            for (_, entry) in self.gamma_controls.drain() {
                entry.control.destroy();
            }
            return true;
        }
        let Some(ref mgr) = self.gamma_manager else {
            return false;
        };
        let targets: Vec<(String, wl_output::WlOutput)> = self
            .outputs_by_obj
            .values()
            .filter_map(|t| {
                let info = t.info.as_ref()?;
                if info.name == "kaze-share" {
                    return None;
                }
                Some((info.name.clone(), t.wl_output.clone()))
            })
            .collect();
        for (name, wl_out) in targets {
            if let Some(existing) = self.gamma_controls.get(&name) {
                if let Some(size) = existing.ramp_size {
                    apply_gamma_ramp(&existing.control, size, self.nightlight_temp_k);
                }
            } else {
                let control = mgr.get_gamma_control(&wl_out, &self.qh, name.clone());
                self.gamma_controls.insert(
                    name,
                    GammaEntry {
                        control,
                        ramp_size: None,
                    },
                );
            }
        }
        true
    }

    pub fn release_keyboard_layers_for_lock(&mut self, conn: &Connection) {
        let ids: Vec<_> = self
            .surfaces
            .iter()
            .filter(|(_, surface)| {
                matches!(surface.role, SurfaceRole::Layer(_))
                    && (surface.spec.keyboard_interactivity != KeyboardMode::None
                        || surface.presence.is_some())
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.remove_surface(&id);
            self.pending_events
                .push(SystemEvent::SurfaceClosed { surface_id: id });
        }
        // Also fence layers destroyed earlier in this dispatch (e.g. the session menu).
        conn.display().sync(&self.qh, InputRelease::Lock);
    }

    pub fn wait_for_switcher_release(&mut self, conn: &Connection, address: String) {
        // Activation relies on the exclusive switcher role being gone, not just faded.
        self.remove_surface("switcher");
        conn.display()
            .sync(&self.qh, InputRelease::Switcher(address));
    }

    pub fn active_namespaces(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .surfaces
            .values()
            .map(|s| s.spec.namespace.clone())
            .chain(self.wallpapers.namespaces())
            .collect();
        names.sort();
        names
    }

    pub fn sync_surfaces(
        &mut self,
        specs: Vec<SurfaceSpec>,
        dirty: DirtyFlags,
        allow_presence: bool,
    ) {
        let desired_ids: HashSet<String> = specs.iter().map(|s| s.id.clone()).collect();

        // Destroy any surface no longer requested (e.g. bar-hide, OSD auto-hide, output removed).
        let stale_ids: Vec<String> = self
            .surfaces
            .keys()
            .filter(|id| !desired_ids.contains(*id))
            .cloned()
            .collect();
        for id in stale_ids {
            if !allow_presence || !self.begin_overlay_close(&id) {
                self.remove_surface(&id);
            }
        }

        // Create new surfaces or update existing ones selectively.
        let mut animation_shrank = false;
        for spec in specs {
            let id_key = spec.id.clone();
            if let Some(existing) = self.surfaces.get_mut(&id_key) {
                if existing.close_deadline.take().is_some() {
                    if let Some(presence) = existing.presence.as_mut() {
                        presence.open();
                    }
                    existing.dirty = true;
                }
                animation_shrank |= existing.spec.animating
                    && !spec.animating
                    && (spec.width < existing.spec.width || spec.height < existing.spec.height);
                let geom_changed = !existing.spec.geometry_eq(&spec);
                let content_changed = existing.spec != spec;
                let force_redraw = dirty.contains(DirtyFlags::THEME);

                let layer_changed = existing.spec.layer != spec.layer;
                let recreate = existing.spec.namespace != spec.namespace
                    || existing.spec.output != spec.output
                    || (layer_changed
                        && matches!(&existing.role, SurfaceRole::Layer(layer) if !can_set_layer(layer)));
                if recreate {
                    let id = spec.id.clone();
                    self.remove_surface(&id);
                    self.create_surface(spec, allow_presence);
                    continue;
                }
                existing.awaiting_relayout = false;

                if geom_changed {
                    let layer_geom_changed = existing.spec.keyboard_interactivity
                        != spec.keyboard_interactivity
                        || existing.spec.anchor != spec.anchor
                        || existing.spec.exclusive_zone != spec.exclusive_zone
                        || existing.spec.width != spec.width
                        || existing.spec.height != spec.height
                        || existing.spec.margin != spec.margin;
                    let input_changed = existing.spec.input_regions != spec.input_regions;
                    if let SurfaceRole::Layer(layer) = &existing.role {
                        if layer_changed {
                            // Elevate even if a covered layer is still waiting for a frame.
                            layer.set_layer(to_wlr_layer(spec.layer));
                            layer.commit();
                        }
                        existing.layer_geometry_dirty |= layer_geom_changed || input_changed;
                    }
                    existing.spec = spec;
                    existing.dirty = true;
                } else if content_changed || force_redraw || spec.animating {
                    existing.spec = spec;
                    existing.dirty = true;
                }
                if let Some(s) = self.surfaces.get(&id_key) {
                    if !s.animating() {
                        self.anim_clock.stop(&id_key);
                    }
                }
            } else {
                self.create_surface(spec, allow_presence);
            }
        }

        if animation_shrank {
            self.trim_render_memory();
        }

        // A covered layer can be waiting for a frame; explicit renderer changes must still commit.
        let force_redraw = dirty.contains(DirtyFlags::THEME);
        let ids_to_draw: Vec<String> = self
            .surfaces
            .iter()
            .filter(|(_, s)| {
                s.configured && s.dirty && (force_redraw || !s.animating() || !s.frame_in_flight)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids_to_draw {
            self.draw_surface(&id);
        }
        self.update_ime_cursor_rect_for_focused();
    }

    fn begin_overlay_close(&mut self, id: &str) -> bool {
        if self.reduced_motion {
            return false;
        }
        let Some(surface) = self.surfaces.get_mut(id) else {
            return false;
        };
        let SurfaceRole::Layer(layer) = &surface.role else {
            return false;
        };
        let Some(presence) = surface
            .presence
            .as_mut()
            .filter(|_| surface.configured && can_retain_overlay(&surface.spec))
        else {
            return false;
        };
        if surface.close_deadline.is_some() {
            return true;
        }
        if presence.opacity() < 0.02 {
            return false;
        }
        presence.close();
        surface.close_deadline = Some(Instant::now() + Duration::from_millis(190));
        surface.spec.keyboard_interactivity = KeyboardMode::None;
        surface.spec.input_regions = Some(Vec::new());
        surface.spec.animating = false;
        surface.spec.track_pointer_motion = false;
        surface.spec.ime_cursor_rect = None;
        surface.presented_ime_caret = None;
        surface.spec.hit_targets.clear();
        surface.presented_hits.clear();
        surface.hover = None;
        surface.dirty = true;
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        apply_input_regions(&self.compositor_state, layer.wl_surface(), Some(&[]));
        layer.commit();
        if self
            .pointer_drag
            .as_ref()
            .is_some_and(|(surface, _)| surface == id)
        {
            self.pointer_drag = None;
        }
        let obj = layer.wl_surface().id();
        if self.keyboard_surface.as_ref() == Some(&obj) {
            self.keyboard_surface = None;
        }
        if self.pointer_surface.as_ref() == Some(&obj) {
            self.pointer_surface = None;
        }
        if self.ime_surface.as_ref() == Some(&obj) {
            self.ime_surface = None;
            self.disable_ime();
        }
        true
    }

    pub fn overlay_deadline(&self) -> Option<Instant> {
        self.surfaces
            .values()
            .filter_map(|s| s.close_deadline)
            .min()
    }

    pub fn expire_closing_overlays(&mut self) {
        // A covered surface may never receive its last frame callback.
        let now = Instant::now();
        let expired: Vec<_> = self
            .surfaces
            .iter()
            .filter(|(_, s)| s.close_deadline.is_some_and(|d| d <= now))
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.remove_surface(&id);
        }
    }

    fn create_surface(&mut self, spec: SurfaceSpec, allow_presence: bool) {
        let presence = if allow_presence {
            overlay_presence(&spec.namespace, self.reduced_motion)
        } else {
            None
        };
        let target_output = spec.output.as_deref().and_then(|name| {
            self.output_obj_by_name
                .get(name)
                .and_then(|obj_id| self.outputs_by_obj.get(obj_id))
                .map(|o| (o.wl_output.clone(), o.info.as_ref().map_or(1, |i| i.scale)))
        });

        // If the spec targets a specific output that does not exist yet, defer creation safely.
        if spec.output.is_some() && target_output.is_none() {
            return;
        }

        let (wl_out, scale) = match target_output {
            Some((o, s)) => (Some(o), s.max(1)),
            None => (None, 1),
        };

        let wl_surface = self.compositor_state.create_surface(&self.qh);
        let obj_id = wl_surface.id();
        let role = if matches!(
            spec.id.as_str(),
            kaze_core::surface::SETTINGS_SURFACE | kaze_core::surface::GREETER_SURFACE
        ) {
            let Some(window) = self.create_toplevel(wl_surface, &spec.id) else {
                return;
            };
            SurfaceRole::Window(window, Box::new(self.renderer.for_settings()))
        } else {
            let Some(shell) = &self.layer_shell else {
                wl_surface.destroy();
                return;
            };
            let layer = shell.create_layer_surface(
                &self.qh,
                wl_surface,
                to_wlr_layer(spec.layer),
                Some(spec.namespace.clone()),
                wl_out.as_ref(),
            );
            apply_layer_geometry(&layer, &spec);
            apply_input_regions(
                &self.compositor_state,
                layer.wl_surface(),
                spec.input_regions.as_deref(),
            );
            layer.commit();
            SurfaceRole::Layer(layer)
        };
        let fractional = self
            .fractional_manager
            .as_ref()
            .zip(self.wallpapers.viewporter.as_ref())
            .map(|(manager, viewporter)| FractionalSurface {
                viewport: viewporter.get_viewport(role.wl_surface(), &self.qh, ()),
                scale: manager.get_fractional_scale(role.wl_surface(), &self.qh, obj_id.clone()),
                preferred_units: None,
            });

        let pool = if spec.id.starts_with("bar:") {
            None
        } else {
            let init_w = spec.width.max(42);
            let init_h = spec.height.max(42);
            let initial_bytes = (init_w as usize)
                .saturating_mul(init_h as usize)
                .saturating_mul(4)
                .saturating_mul(2)
                .max(16 * 1024);
            let Ok(pool) = SlotPool::new(initial_bytes, &self.shm) else {
                eprintln!("kaze-ui: failed to allocate SHM pool for {}", spec.id);
                return;
            };
            Some(pool)
        };

        let id = spec.id.clone();
        self.surface_key_by_obj.insert(obj_id, id.clone());
        self.surfaces.insert(
            id,
            ManagedSurface {
                logical_width: spec.width,
                logical_height: spec.height,
                spec,
                presented_hits: Vec::new(),
                presented_motion: None,
                presented_ime_caret: None,
                presence,
                close_deadline: None,
                hover: None,
                layer_geometry_dirty: false,
                fractional,
                role,
                pool,
                configured: false,
                awaiting_relayout: false,
                scale,
                dirty: true,
                frame_in_flight: false,
            },
        );
    }

    fn remove_surface(&mut self, id: &str) {
        if id == "switcher" {
            self.toplevel_capture.clear_in_flight();
        }
        self.anim_clock.stop(id);
        if let Some(surface) = self.surfaces.remove(id) {
            let obj_id = surface.surface_id_obj();
            self.surface_key_by_obj.remove(&obj_id);
            if self.pointer_surface.as_ref() == Some(&obj_id) {
                self.pointer_surface = None;
            }
            if self
                .pointer_drag
                .as_ref()
                .is_some_and(|(surface, _)| surface == id)
            {
                self.pointer_drag = None;
            }
            if self.keyboard_surface.as_ref() == Some(&obj_id) {
                self.keyboard_surface = None;
                self.disable_ime();
            }
            if self.ime_surface.as_ref() == Some(&obj_id) {
                self.ime_surface = None;
                self.disable_ime();
            }
            // Drop the shell role, wl_surface and its SHM pool together.
            drop(surface);
            if id.starts_with("bar:") || !self.surfaces.keys().any(|k| k.starts_with("bar:")) {
                self.bar_pool = None;
            }
            self.trim_render_memory();
        }
    }

    pub fn trim_render_memory(&mut self) {
        let mut rich_text_active = false;
        let mut active_theme_icons = std::collections::HashSet::new();
        for s in self.surfaces.values() {
            collect_surface_cache_refs(
                &s.spec.commands,
                &mut rich_text_active,
                &mut active_theme_icons,
            );
        }
        self.renderer
            .trim_caches(!rich_text_active, &active_theme_icons);
        trim_glibc_heap();
    }

    fn remove_surfaces_for_output(&mut self, output_name: &str) {
        self.remove_wallpaper_for_output(output_name);
        if let Some(entry) = self.gamma_controls.remove(output_name) {
            entry.control.destroy();
        }
        let matching: Vec<String> = self
            .surfaces
            .iter()
            .filter(|(_, s)| s.spec.output.as_deref() == Some(output_name))
            .map(|(id, _)| id.clone())
            .collect();
        for id in matching {
            self.remove_surface(&id);
        }
        self.trim_render_memory();
    }

    fn draw_surface(&mut self, id: &str) {
        let Some(surface) = self.surfaces.get_mut(id) else {
            return;
        };
        if !surface.configured || surface.awaiting_relayout || !surface.dirty {
            return;
        }
        let Some(layout) = surface.buffer_layout() else {
            eprintln!("kaze-ui: invalid SHM buffer layout for {id}");
            return;
        };
        if surface.pool.is_none() && self.bar_pool.is_none() {
            let initial_bytes = layout
                .bytes
                .saturating_mul(2)
                .clamp(16 * 1024, i32::MAX as usize);
            let Ok(shared) = SlotPool::new(initial_bytes, &self.shm) else {
                eprintln!("kaze-ui: failed to allocate shared bar SHM pool");
                return;
            };
            self.bar_pool = Some(shared);
        }
        let (px_w, px_h) = layout.pixels;
        let logical = surface.logical_extent();
        let hover = surface.hover_paint();
        let Some(pool) = surface.pool.as_mut().or(self.bar_pool.as_mut()) else {
            eprintln!("kaze-ui: missing SHM pool for {id}");
            return;
        };
        let Ok((buffer, canvas)) = pool.create_buffer(
            px_w as i32,
            px_h as i32,
            layout.stride,
            wl_shm::Format::Argb8888,
        ) else {
            eprintln!("kaze-ui: failed creating SHM buffer for {id} ({px_w}x{px_h})");
            return;
        };

        let renderer = match &mut surface.role {
            SurfaceRole::Layer(_) => &mut self.renderer,
            SurfaceRole::Window(_, renderer) => renderer,
        };
        let motion = surface
            .presence
            .filter(|p| p.is_animating())
            .map(|p| OverlayFrame::new(p, surface.spec.anchor));
        renderer.render_layer_layout(&surface.spec, layout, canvas, motion, hover);
        let caret = renderer.take_design_caret();

        let wl_surface = surface.role.wl_surface();
        if let Err(err) = buffer.attach_to(wl_surface) {
            eprintln!("kaze-ui: buffer attach failed for {id}: {err}");
            return;
        }
        if let Some((fractional, (w, h))) = surface.fractional.as_ref().zip(layout.destination) {
            fractional.viewport.set_destination(w, h);
        }
        wl_surface.set_buffer_scale(layout.buffer_scale);
        // During a morph, geometry, input region and hit targets must describe the same buffer.
        if surface.layer_geometry_dirty {
            if let SurfaceRole::Layer(layer) = &surface.role {
                apply_layer_geometry(layer, &surface.spec);
                apply_input_regions(
                    &self.compositor_state,
                    wl_surface,
                    surface.spec.input_regions.as_deref(),
                );
            }
            surface.layer_geometry_dirty = false;
        }
        surface.presented_motion = motion;
        surface.presented_ime_caret =
            caret.map(|rect| motion.map_or(rect, |frame| frame.position_rect(rect, logical)));
        if surface.presented_hits != surface.spec.hit_targets {
            surface.presented_hits.clone_from(&surface.spec.hit_targets);
        }
        wl_surface.damage_buffer(0, 0, px_w as i32, px_h as i32);
        if surface.animating() && !surface.frame_in_flight {
            wl_surface.frame(&self.qh, wl_surface.clone());
            surface.frame_in_flight = true;
        }
        wl_surface.commit();

        surface.dirty = false;
        self.update_ime_cursor_rect_for_focused();
    }

    fn extract_output_info(&self, output: &wl_output::WlOutput) -> Option<(OutputInfo, i32)> {
        let info = self.output_state.info(output)?;
        let name = info.name.clone()?;
        let scale = info.scale_factor.max(1);
        let current_mode = info
            .modes
            .iter()
            .find(|m| m.current)
            .or_else(|| info.modes.first());
        let refresh_mhz = current_mode
            .map(|m| m.refresh_rate)
            .filter(|&r| r > 0)
            .unwrap_or(DEFAULT_REFRESH_MHZ);
        let (width, height) = if let Some((w, h)) = info.logical_size {
            (w.max(1), h.max(1))
        } else if let Some(mode) = current_mode {
            let (w, h) = mode.dimensions;
            let (w, h) = if OutputTransform::from_wl(info.transform).swaps_axes() {
                (h, w)
            } else {
                (w, h)
            };
            ((w / scale).max(1), (h / scale).max(1))
        } else {
            (1920, 1080)
        };
        let (x, y) = info.logical_position.unwrap_or(info.location);
        Some((
            OutputInfo {
                name,
                width,
                height,
                scale,
                x,
                y,
                make: info.make,
                model: info.model,
                serial: String::new(),
            },
            refresh_mhz,
        ))
    }

    fn refresh_mhz_for_surface(&self, output_name: Option<&str>) -> i32 {
        if let Some(name) = output_name {
            if let Some(obj_id) = self.output_obj_by_name.get(name) {
                if let Some(tracked) = self.outputs_by_obj.get(obj_id) {
                    return tracked.refresh_mhz;
                }
            }
        }
        self.outputs_by_obj
            .values()
            .map(|o| o.refresh_mhz)
            .max()
            .unwrap_or(DEFAULT_REFRESH_MHZ)
    }

    pub fn has_keyboard_focus(&self) -> bool {
        self.keyboard_surface.is_some()
    }

    fn surface_accepts_keyboard(&self, obj_id: &ObjectId) -> bool {
        self.surface_key_by_obj
            .get(obj_id)
            .and_then(|k| self.surfaces.get(k))
            .is_some_and(|s| s.spec.keyboard_interactivity != KeyboardMode::None)
    }

    fn surface_accepts_ime(&self, obj_id: &ObjectId) -> bool {
        self.surface_accepts_keyboard(obj_id)
            && self
                .surface_key_by_obj
                .get(obj_id)
                .is_some_and(|id| !RAW_KEYBOARD_MODALS.contains(&id.as_str()))
    }

    fn enable_ime(&self) {
        if let Some(ref ti) = self.text_input {
            let (rx, ry, rw, rh) = self
                .ime_surface
                .as_ref()
                .and_then(|obj| self.surface_key_by_obj.get(obj))
                .and_then(|key| self.surfaces.get(key))
                .and_then(ManagedSurface::ime_cursor_rect)
                .map(|r| {
                    (
                        r.x.round() as i32,
                        r.y.round() as i32,
                        (r.w.round() as i32).max(2),
                        (r.h.round() as i32).max(16),
                    )
                })
                .unwrap_or((120, 14, 2, 20));
            ti.enable();
            ti.set_content_type(ContentHint::None, ContentPurpose::Normal);
            ti.set_cursor_rectangle(rx, ry, rw, rh);
            ti.commit();
        }
    }

    fn update_ime_cursor_rect_for_focused(&mut self) {
        let Some(ref ti) = self.text_input else {
            return;
        };
        let Some(ref obj) = self.ime_surface else {
            return;
        };
        let Some(key) = self.surface_key_by_obj.get(obj) else {
            return;
        };
        let Some(managed) = self.surfaces.get(key) else {
            return;
        };
        if !self.surface_accepts_ime(obj) {
            return;
        }
        let Some(r) = managed.ime_cursor_rect() else {
            return;
        };
        let rect_tuple = (
            r.x.round() as i32,
            r.y.round() as i32,
            (r.w.round() as i32).max(2),
            (r.h.round() as i32).max(16),
        );
        if self.last_ime_cursor_rect != Some(rect_tuple) {
            self.last_ime_cursor_rect = Some(rect_tuple);
            ti.set_cursor_rectangle(rect_tuple.0, rect_tuple.1, rect_tuple.2, rect_tuple.3);
            ti.commit();
        }
    }

    fn disable_ime(&mut self) {
        self.last_ime_cursor_rect = None;
        if let Some(ref ti) = self.text_input {
            ti.disable();
            ti.commit();
        }
    }

    fn emit_key(&mut self, event: SctkKeyEvent, pressed: bool) {
        let surface_id = self
            .keyboard_surface
            .as_ref()
            .and_then(|id| self.surface_key_by_obj.get(id));
        // During a focus handoff, allow Escape (but never text) to dismiss a new modal.
        let surface_id = if pressed && event.keysym == Keysym::Escape {
            surface_id.or_else(|| {
                RAW_KEYBOARD_MODALS.iter().find_map(|id| {
                    self.surfaces
                        .get(*id)
                        .filter(|s| s.close_deadline.is_none())
                        .map(|s| &s.spec.id)
                })
            })
        } else {
            surface_id
        };
        let Some(surface_id) = surface_id.cloned() else {
            return;
        };
        if pressed && surface_id == "polkit:modal" && event.keysym == Keysym::Escape {
            // Keep buffered keystrokes for this cookie from reaching the next queued prompt.
            self.pending_events.retain(|pending| {
                !matches!(pending, SystemEvent::KeyInput { surface_id: id, .. } if *id == surface_id)
            });
        }
        self.pending_events.push(SystemEvent::KeyInput {
            surface_id,
            key: CoreKeyEvent {
                keysym: event.keysym.raw(),
                utf8: event.utf8,
                modifiers: self.modifiers,
                pressed,
            },
        });
    }
}

fn to_wlr_layer(layer: Layer) -> WlrLayer {
    match layer {
        Layer::Background => WlrLayer::Background,
        Layer::Bottom => WlrLayer::Bottom,
        Layer::Top => WlrLayer::Top,
        Layer::Overlay => WlrLayer::Overlay,
    }
}

fn to_keyboard_interactivity(mode: KeyboardMode) -> KeyboardInteractivity {
    match mode {
        KeyboardMode::None => KeyboardInteractivity::None,
        KeyboardMode::OnDemand => KeyboardInteractivity::OnDemand,
        KeyboardMode::Exclusive => KeyboardInteractivity::Exclusive,
    }
}

fn to_layer_anchor(anchor: Anchor) -> LayerAnchor {
    let mut out = LayerAnchor::empty();
    if anchor.contains(Anchor::TOP) {
        out |= LayerAnchor::TOP;
    }
    if anchor.contains(Anchor::BOTTOM) {
        out |= LayerAnchor::BOTTOM;
    }
    if anchor.contains(Anchor::LEFT) {
        out |= LayerAnchor::LEFT;
    }
    if anchor.contains(Anchor::RIGHT) {
        out |= LayerAnchor::RIGHT;
    }
    out
}

fn apply_input_regions(
    compositor: &CompositorState,
    wl_surface: &wl_surface::WlSurface,
    regions: Option<&[Rect]>,
) {
    match regions {
        Some(rects) => {
            if let Ok(region) = Region::new(compositor) {
                for r in rects {
                    let x = r.x.floor() as i32;
                    let y = r.y.floor() as i32;
                    let w = r.w.ceil().max(0.0) as i32;
                    let h = r.h.ceil().max(0.0) as i32;
                    if w > 0 && h > 0 {
                        region.add(x, y, w, h);
                    }
                }
                wl_surface.set_input_region(Some(region.wl_region()));
            }
        }
        None => {
            wl_surface.set_input_region(None);
        }
    }
}

fn hit_target_at(targets: &[HitTarget], x: f32, y: f32) -> Option<&HitTarget> {
    targets.iter().find(|target| target.rect.contains(x, y))
}

fn layer_extent(requested: u32, configured: u32) -> u32 {
    if requested == 0 {
        configured.max(1)
    } else {
        requested
    }
}

fn can_set_layer(layer: &LayerSurface) -> bool {
    matches!(layer.kind(), SurfaceKind::Wlr(proxy) if proxy.version() >= 2)
}

fn apply_layer_geometry(layer: &LayerSurface, spec: &SurfaceSpec) {
    layer.set_anchor(to_layer_anchor(spec.anchor));
    layer.set_size(spec.width, spec.height);
    layer.set_exclusive_zone(spec.exclusive_zone);
    layer.set_margin(
        spec.margin.top,
        spec.margin.right,
        spec.margin.bottom,
        spec.margin.left,
    );
    layer.set_keyboard_interactivity(to_keyboard_interactivity(spec.keyboard_interactivity));
}

impl CompositorHandler for UiState {
    fn scale_factor_changed(
        &mut self,
        conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        let obj_id = surface.id();
        if let Some(id) = self.surface_key_by_obj.get(&obj_id).cloned() {
            if let Some(managed) = self.surfaces.get_mut(&id) {
                let factor = new_factor.max(1);
                if managed.scale != factor {
                    managed.scale = factor;
                    if managed
                        .fractional
                        .as_ref()
                        .and_then(|fractional| fractional.preferred_units)
                        .is_none()
                    {
                        managed.dirty = true;
                        if managed.configured && !managed.frame_in_flight {
                            self.draw_surface(&id);
                            let _ = conn.flush();
                        }
                    }
                }
            }
        }
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        time: u32,
    ) {
        let obj_id = surface.id();
        if self.wallpaper_frame(&obj_id) {
            return;
        }
        if let Some(id) = self.surface_key_by_obj.get(&obj_id).cloned() {
            let (animating, should_redraw, output_name) =
                if let Some(managed) = self.surfaces.get_mut(&id) {
                    managed.frame_in_flight = false;
                    (
                        managed.animating(),
                        managed.configured && managed.dirty,
                        managed.spec.output.clone(),
                    )
                } else {
                    (false, false, None)
                };

            if animating {
                let refresh_mhz = self.refresh_mhz_for_surface(output_name.as_deref());
                let dt_secs = self.anim_clock.tick(&id, time, refresh_mhz);
                let Some(managed) = self.surfaces.get_mut(&id) else {
                    return;
                };
                let had_presence = managed
                    .presence
                    .is_some_and(|presence| presence.is_animating());
                if let Some(presence) = managed.presence.as_mut().filter(|_| had_presence) {
                    presence.step(dt_secs);
                    if !presence.is_interactive() && presence.opacity() == 0.0 {
                        self.remove_surface(&id);
                        let _ = _conn.flush();
                        return;
                    }
                    managed.dirty = true;
                }
                let had_hover = managed.hover_animating();
                if let Some((_, spring)) = managed.hover.as_mut().filter(|_| had_hover) {
                    spring.step(dt_secs);
                    if spring.is_settled() && spring.value == 0.0 {
                        managed.hover = None;
                    }
                    managed.dirty = true;
                }
                if managed.spec.animating {
                    self.pending_events.push(SystemEvent::FrameTick {
                        surface_id: id.clone(),
                        dt_secs,
                    });
                }
                if had_presence || had_hover {
                    if !managed.animating() {
                        self.anim_clock.stop(&id);
                    }
                    self.draw_surface(&id);
                    let _ = _conn.flush();
                }
            } else {
                self.anim_clock.stop(&id);
                if should_redraw {
                    self.draw_surface(&id);
                    let _ = _conn.flush();
                }
            }
        }
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for UiState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.wm.dwl.add(qh, output.clone());
        let obj_id = output.id();
        let extracted = self.extract_output_info(&output);
        let (info, refresh_mhz) = match extracted {
            Some((i, r)) => (Some(i), r),
            None => (None, DEFAULT_REFRESH_MHZ),
        };
        if let Some(ref parsed) = info {
            self.output_obj_by_name
                .insert(parsed.name.clone(), obj_id.clone());
            self.pending_events
                .push(SystemEvent::OutputAdded(parsed.clone()));
        }
        self.outputs_by_obj.insert(
            obj_id,
            TrackedOutput {
                wl_output: output,
                info,
                refresh_mhz,
            },
        );
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        let obj_id = output.id();
        let Some((new_info, refresh_mhz)) = self.extract_output_info(&output) else {
            return;
        };

        let prev_info = self
            .outputs_by_obj
            .get(&obj_id)
            .and_then(|t| t.info.clone());

        self.output_obj_by_name
            .insert(new_info.name.clone(), obj_id.clone());

        if let Some(tracked) = self.outputs_by_obj.get_mut(&obj_id) {
            tracked.info = Some(new_info.clone());
            tracked.refresh_mhz = refresh_mhz;
        } else {
            self.outputs_by_obj.insert(
                obj_id,
                TrackedOutput {
                    wl_output: output,
                    info: Some(new_info.clone()),
                    refresh_mhz,
                },
            );
        }

        match prev_info {
            None => self.pending_events.push(SystemEvent::OutputAdded(new_info)),
            Some(old) if old != new_info => self
                .pending_events
                .push(SystemEvent::OutputUpdated(new_info)),
            Some(_) => {}
        }
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        let obj_id = output.id();
        self.wm.dwl.remove(&obj_id);
        if let Some(tracked) = self.outputs_by_obj.remove(&obj_id) {
            if let Some(info) = tracked.info {
                let is_current = self
                    .output_obj_by_name
                    .get(&info.name)
                    .is_some_and(|id| id == &obj_id);
                if is_current {
                    self.output_obj_by_name.remove(&info.name);
                    self.idle_power.remove_output(&info.name);
                    self.remove_surfaces_for_output(&info.name);
                    self.pending_events
                        .push(SystemEvent::OutputRemoved { name: info.name });
                }
            }
        }
    }
}

impl LayerShellHandler for UiState {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, layer: &LayerSurface) {
        let obj_id = layer.wl_surface().id();
        if self.wallpaper_closed(&obj_id) {
            return;
        }
        if let Some(id) = self.surface_key_by_obj.get(&obj_id).cloned() {
            self.remove_surface(&id);
            self.pending_events
                .push(SystemEvent::SurfaceClosed { surface_id: id });
        }
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let obj_id = layer.wl_surface().id();
        if self.wallpaper_configure(&obj_id, &configure) {
            return;
        }
        let Some(id) = self.surface_key_by_obj.get(&obj_id).cloned() else {
            return;
        };
        let should_draw = if let Some(managed) = self.surfaces.get_mut(&id) {
            let changed = !managed.configured
                || (managed.logical_width, managed.logical_height) != configure.new_size;
            (managed.logical_width, managed.logical_height) = configure.new_size;
            managed.configured = true;
            managed.dirty = true;
            let stretched_bar =
                id.starts_with("bar:") && (managed.spec.width == 0 || managed.spec.height == 0);
            if changed && (stretched_bar || id.starts_with(kaze_core::surface::CANVAS_EDIT_PREFIX))
            {
                managed.awaiting_relayout = true;
                self.pending_events.push(SystemEvent::SurfaceResized {
                    surface_id: id,
                    width: layer_extent(managed.spec.width, managed.logical_width),
                    height: layer_extent(managed.spec.height, managed.logical_height),
                });
                return; // Re-layout paint and hit regions before drawing the configured size.
            }
            !managed.animating() || !managed.frame_in_flight
        } else {
            false
        };
        if should_draw {
            self.draw_surface(&id);
            let _ = _conn.flush();
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ObjectId> for UiState {
    fn event(
        state: &mut Self,
        _proxy: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        obj_id: &ObjectId,
        conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let wp_fractional_scale_v1::Event::PreferredScale { scale } = event else {
            return;
        };
        let Some(id) = state.surface_key_by_obj.get(obj_id).cloned() else {
            return;
        };
        let Some(surface) = state.surfaces.get_mut(&id) else {
            return;
        };
        let previous = surface.buffer_layout();
        let Some(fractional) = surface.fractional.as_mut() else {
            return;
        };
        if scale == 0 || fractional.preferred_units == Some(scale) {
            return;
        }
        let old_preference = fractional.preferred_units.replace(scale);
        let next = surface.buffer_layout();
        if next.is_none() {
            if let Some(fractional) = surface.fractional.as_mut() {
                fractional.preferred_units = old_preference;
            }
            return;
        }
        if previous == next {
            return;
        }
        surface.dirty = true;
        state.draw_surface(&id);
        let _ = conn.flush();
    }
}

smithay_client_toolkit::reexports::client::delegate_noop!(UiState: ignore WpFractionalScaleManagerV1);

impl ShmHandler for UiState {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl SeatHandler for UiState {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, conn: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        self.data_control.ensure_device(&seat, qh);
        self.idle_power.on_seat(&seat, qh);
        if self.text_input.is_none() {
            if let Some(ref mgr) = self.text_input_manager {
                self.text_input = Some(mgr.get_text_input(&seat, qh, ()));
            }
        }
        let _ = conn.flush();
    }

    fn new_capability(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if self.text_input.is_none() {
            if let Some(ref mgr) = self.text_input_manager {
                self.text_input = Some(mgr.get_text_input(&seat, qh, ()));
                let _ = conn.flush();
            }
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            if let Ok(pointer) = self.seat_state.get_pointer(qh, &seat) {
                self.pointer = Some(pointer);
            }
        }
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            if let Ok(keyboard) = self.seat_state.get_keyboard(qh, &seat, None) {
                self.keyboard = Some(keyboard);
            }
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            if let Some(pointer) = self.pointer.take() {
                pointer.release();
            }
            self.pointer_surface = None;
        }
        if capability == Capability::Keyboard {
            if let Some(keyboard) = self.keyboard.take() {
                keyboard.release();
            }
            self.keyboard_surface = None;
            self.modifiers = KeyModifiers::default();
            self.disable_ime();
        }
    }

    fn remove_seat(&mut self, _conn: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        if self.idle_power.remove_seat(&seat) {
            if let Some(next) = self.seat_state.seats().find(|candidate| *candidate != seat) {
                self.idle_power.on_seat(&next, qh);
            }
        }
        if let Some(ti) = self.text_input.take() {
            ti.destroy();
        }
        self.ime_surface = None;
    }
}

fn focus_entry_key(surface_id: &str, held: &[Keysym]) -> Option<Keysym> {
    held.iter().copied().find(|key| {
        *key == Keysym::Escape
            || (surface_id.starts_with(kaze_core::surface::CANVAS_EDIT_PREFIX)
                && matches!(*key, Keysym::Return | Keysym::KP_Enter))
    })
}

impl KeyboardHandler for UiState {
    fn enter(
        &mut self,
        conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _serial: u32,
        _raw: &[u32],
        keysyms: &[Keysym],
    ) {
        let obj_id = surface.id();
        self.keyboard_surface = Some(obj_id.clone());
        let accepts_kb = self.surface_accepts_keyboard(&obj_id);
        // Only enable zwp_text_input_v3 once the compositor has sent text_input.enter on this surface.
        if self.ime_surface.as_ref() == Some(&obj_id) && self.surface_accepts_ime(&obj_id) {
            self.enable_ime();
            let _ = conn.flush();
        }
        // A key already held when the layer gains focus arrives only in wl_keyboard.enter.
        if accepts_kb {
            if let Some(surface_id) = self.surface_key_by_obj.get(&obj_id).cloned() {
                if let Some(keysym) = focus_entry_key(&surface_id, keysyms) {
                    self.pending_events.push(SystemEvent::KeyInput {
                        surface_id,
                        key: CoreKeyEvent {
                            keysym: keysym.raw(),
                            utf8: None,
                            modifiers: self.modifiers,
                            pressed: true,
                        },
                    });
                }
            }
        }
    }

    fn leave(
        &mut self,
        conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _serial: u32,
    ) {
        let obj_id = surface.id();
        if self.keyboard_surface.as_ref() == Some(&obj_id) {
            self.keyboard_surface = None;
            self.disable_ime();
            let _ = conn.flush();
            if self.surface_accepts_keyboard(&obj_id) {
                if let Some(surface_id) = self.surface_key_by_obj.get(&obj_id).cloned() {
                    self.pending_events
                        .push(SystemEvent::KeyboardFocusLost { surface_id });
                }
            }
        }
    }

    fn press_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: SctkKeyEvent,
    ) {
        self.emit_key(event, true);
    }

    fn repeat_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: SctkKeyEvent,
    ) {
        if event.keysym != Keysym::Escape
            || !RAW_KEYBOARD_MODALS
                .iter()
                .any(|id| self.surfaces.contains_key(*id))
        {
            self.emit_key(event, true);
        }
    }

    fn release_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: SctkKeyEvent,
    ) {
        self.emit_key(event, false);
    }

    fn update_modifiers(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        modifiers: Modifiers,
        _raw_modifiers: RawModifiers,
        layout: u32,
    ) {
        self.modifiers = KeyModifiers {
            ctrl: modifiers.ctrl,
            alt: modifiers.alt,
            shift: modifiers.shift,
            logo: modifiers.logo,
        };
        let surface_id = self
            .keyboard_surface
            .as_ref()
            .and_then(|id| self.surface_key_by_obj.get(id).cloned())
            .unwrap_or_default();
        self.pending_events.push(SystemEvent::ModifiersChanged {
            surface_id,
            modifiers: self.modifiers,
            caps_lock: modifiers.caps_lock,
            num_lock: modifiers.num_lock,
            scroll_lock: false,
            layout_idx: layout,
        });
    }
}

impl UiState {
    fn update_overlay_hover(&mut self, obj: &ObjectId, position: Option<(f32, f32)>) {
        let Some(id) = self.surface_key_by_obj.get(obj) else {
            return;
        };
        let Some(surface) = self.surfaces.get_mut(id).filter(|s| {
            matches!(
                s.spec.namespace.as_str(),
                "kaze-session-menu" | "kaze-switcher" | "kaze-polkit"
            )
        }) else {
            return;
        };
        let hit = position.and_then(|(x, y)| hit_target_at(&surface.presented_hits, x, y));
        match (hit, surface.hover.as_mut()) {
            (Some(next), Some((current, spring))) if current.id == next.id => {
                if spring.target == 1.0 {
                    return;
                }
                spring.set_target(1.0);
            }
            (Some(next), _) => {
                let mut spring = kaze_core::Spring::effects_fast(0.0);
                spring.set_target(1.0);
                surface.hover = Some((next.clone(), spring));
            }
            (None, Some((_, spring))) if spring.target != 0.0 => {
                spring.set_target(0.0);
            }
            _ => return,
        }
        if surface.configured && !surface.frame_in_flight {
            let id = id.clone();
            self.draw_surface(&id);
        }
    }
}

impl PointerHandler for UiState {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let (px, py) = self
                .surface_key_by_obj
                .get(&event.surface.id())
                .and_then(|id| self.surfaces.get(id))
                .map_or_else(
                    || (event.position.0 as f32, event.position.1 as f32),
                    |s| {
                        let pos = (event.position.0 as f32, event.position.1 as f32);
                        s.presented_motion.map_or(pos, |f| {
                            f.input(
                                pos,
                                layer_extent(s.spec.width, s.logical_width) as f32,
                                layer_extent(s.spec.height, s.logical_height) as f32,
                            )
                        })
                    },
                );
            if self
                .surface_key_by_obj
                .get(&event.surface.id())
                .and_then(|id| self.surfaces.get(id))
                .is_some_and(|s| s.close_deadline.is_some())
            {
                continue;
            }
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. }
                    if self.pointer_drag.is_none() =>
                {
                    self.update_overlay_hover(&event.surface.id(), Some((px, py)))
                }
                PointerEventKind::Leave { .. } => {
                    self.update_overlay_hover(&event.surface.id(), None)
                }
                _ => {}
            }
            match event.kind {
                PointerEventKind::Enter { serial } => {
                    let obj = event.surface.id();
                    self.pointer_surface = Some(obj.clone());
                    self.pointer_pos = event.position;
                    if let Some(surf_id) = self.surface_key_by_obj.get(&obj) {
                        if surf_id.starts_with(kaze_core::surface::PICKER_CURSOR_GUARD_PREFIX) {
                            // Hide software cursors before the daemon sends the screencopy request.
                            pointer.set_cursor(serial, None, 0, 0);
                        }
                        self.pending_events.push(SystemEvent::PointerEnter {
                            surface_id: surf_id.clone(),
                            x: px,
                            y: py,
                        });
                    }
                }
                PointerEventKind::Leave { .. } => {
                    let obj = event.surface.id();
                    if self.pointer_surface.as_ref() == Some(&obj) {
                        if let Some(surf_id) = self.surface_key_by_obj.get(&obj) {
                            self.pending_events.push(SystemEvent::PointerLeave {
                                surface_id: surf_id.clone(),
                            });
                        }
                        self.pointer_surface = None;
                        self.pointer_drag = None;
                    }
                }
                PointerEventKind::Motion { .. } => {
                    self.pointer_surface = Some(event.surface.id());
                    self.pointer_pos = event.position;
                    if let Some((ref surf_id, ref target_id)) = self.pointer_drag {
                        self.pending_events.push(SystemEvent::PointerDrag {
                            surface_id: surf_id.clone(),
                            target_id: target_id.clone(),
                            x: px,
                            y: py,
                        });
                    } else if let Some(surf_id) = self.surface_key_by_obj.get(&event.surface.id()) {
                        let wants_motion = surf_id.starts_with("capture:")
                            || surf_id.starts_with("picker:")
                            || self
                                .surfaces
                                .get(surf_id)
                                .is_some_and(|s| s.spec.track_pointer_motion);
                        if wants_motion {
                            self.pending_events.push(SystemEvent::PointerMotion {
                                surface_id: surf_id.clone(),
                                x: px,
                                y: py,
                            });
                        }
                    }
                }
                PointerEventKind::Release { .. } => {
                    if let Some((surf_id, target_id)) = self.pointer_drag.take() {
                        self.pending_events.push(SystemEvent::PointerRelease {
                            surface_id: surf_id,
                            target_id,
                            x: px,
                            y: py,
                        });
                    }
                }
                PointerEventKind::Press { button, .. } => {
                    let btn = match button {
                        BTN_LEFT => PointerButton::Left,
                        BTN_RIGHT => PointerButton::Right,
                        BTN_MIDDLE => PointerButton::Middle,
                        _ => continue,
                    };
                    let surf_obj = event.surface.id();
                    if let Some(surface_id) = self.surface_key_by_obj.get(&surf_obj) {
                        if let Some(managed) = self.surfaces.get(surface_id) {
                            if let Some(target) = hit_target_at(&managed.presented_hits, px, py) {
                                if btn == PointerButton::Left
                                    && (target.id.contains(":slider:")
                                        || target.id.contains(":canvas")
                                        || target.id.starts_with("dock:item:")
                                        || target.id.starts_with("canvas:")
                                        || (surface_id
                                            .starts_with(kaze_core::surface::CANVAS_EDIT_PREFIX)
                                            && !target.id.starts_with("edit:tb:"))
                                        || target.id.starts_with("settings:reorder:"))
                                {
                                    self.pointer_drag =
                                        Some((surface_id.clone(), target.id.clone()));
                                }
                                self.pending_events.push(SystemEvent::PointerClick {
                                    surface_id: surface_id.clone(),
                                    target_id: target.id.clone(),
                                    button: btn,
                                });
                                self.pending_events.push(SystemEvent::PointerClickAt {
                                    surface_id: surface_id.clone(),
                                    target_id: target.id.clone(),
                                    button: btn,
                                    x: px,
                                    y: py,
                                });
                            }
                        }
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let delta = if vertical.discrete != 0 {
                        f64::from(vertical.discrete)
                    } else {
                        vertical.absolute
                    };
                    if delta.abs() < 0.01 {
                        continue;
                    }
                    let surf_obj = event.surface.id();
                    if let Some(surface_id) = self.surface_key_by_obj.get(&surf_obj) {
                        if let Some(managed) = self.surfaces.get(surface_id) {
                            if let Some(target) = hit_target_at(&managed.presented_hits, px, py) {
                                self.pending_events.push(SystemEvent::PointerScroll {
                                    surface_id: surface_id.clone(),
                                    target_id: target.id.clone(),
                                    delta_y: delta,
                                    modifiers: self.modifiers,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Computes normalized RGB multipliers for color temperature `temp_k` (Tanner approximation).
pub fn kelvin_to_rgb_multipliers(temp_k: u32) -> (f64, f64, f64) {
    let t = (f64::from(temp_k.clamp(2000, 6500))) / 100.0;
    let r = 1.0;
    let g = ((99.470_802_586_1 * t.ln() - 161.119_568_166_1) / 255.0).clamp(0.35, 1.0);
    let b = if t >= 65.0 {
        1.0
    } else {
        ((138.517_731_223_1 * (t - 10.0).max(1.0).ln() - 305.044_792_730_7) / 255.0)
            .clamp(0.15, 1.0)
    };
    (r, g, b)
}

fn apply_gamma_ramp(control: &ZwlrGammaControlV1, size: u32, temp_k: u32) {
    let n = size as usize;
    if n == 0 || n > 65_536 {
        return;
    }
    let (rm, gm, bm) = kelvin_to_rgb_multipliers(temp_k);
    let mut bytes = Vec::with_capacity(n * 3 * 2);
    for mult in [rm, gm, bm] {
        for i in 0..n {
            let frac = if n > 1 {
                i as f64 / (n - 1) as f64
            } else {
                1.0
            };
            let v = (frac * mult * 65_535.0).round().clamp(0.0, 65_535.0) as u16;
            bytes.extend_from_slice(&v.to_ne_bytes());
        }
    }
    let name = c"kaze-gamma-ramp";
    // SAFETY: valid C string pointer, MFD_CLOEXEC flag.
    let raw_fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
    if raw_fd < 0 {
        return;
    }
    // SAFETY: `raw_fd` is a fresh owned file descriptor from `memfd_create`.
    let owned = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    let mut file = std::fs::File::from(owned);
    if file.write_all(&bytes).is_ok() {
        let _ = file.flush();
        control.set_gamma(file.as_fd());
    }
}

impl Dispatch<wl_callback::WlCallback, InputRelease> for UiState {
    fn event(
        state: &mut Self,
        _proxy: &wl_callback::WlCallback,
        _event: wl_callback::Event,
        data: &InputRelease,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        state.pending_events.push(match data {
            InputRelease::Lock => SystemEvent::LockInputReleased,
            InputRelease::Switcher(address) => SystemEvent::SwitcherInputReleased(address.clone()),
        });
    }
}

impl Dispatch<ZwpIdleInhibitManagerV1, ()> for UiState {
    fn event(
        _state: &mut Self,
        _proxy: &ZwpIdleInhibitManagerV1,
        _event: <ZwpIdleInhibitManagerV1 as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpIdleInhibitorV1, ()> for UiState {
    fn event(
        _state: &mut Self,
        _proxy: &ZwpIdleInhibitorV1,
        _event: <ZwpIdleInhibitorV1 as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrGammaControlManagerV1, ()> for UiState {
    fn event(
        _state: &mut Self,
        _proxy: &ZwlrGammaControlManagerV1,
        _event: <ZwlrGammaControlManagerV1 as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrGammaControlV1, String> for UiState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrGammaControlV1,
        event: zwlr_gamma_control_v1::Event,
        output_name: &String,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_gamma_control_v1::Event::GammaSize { size } => {
                if let Some(entry) = state.gamma_controls.get_mut(output_name) {
                    entry.ramp_size = Some(size);
                }
                if state.nightlight_enabled {
                    apply_gamma_ramp(proxy, size, state.nightlight_temp_k);
                }
            }
            zwlr_gamma_control_v1::Event::Failed => {
                if let Some(entry) = state.gamma_controls.remove(output_name) {
                    entry.control.destroy();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for UiState {
    fn event(
        _state: &mut Self,
        _proxy: &ZwpTextInputManagerV3,
        _event: <ZwpTextInputManagerV3 as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpTextInputV3, ()> for UiState {
    fn event(
        state: &mut Self,
        _proxy: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        _data: &(),
        conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwp_text_input_v3::Event::Enter { surface } => {
                let obj_id = surface.id();
                state.ime_surface = Some(obj_id.clone());
                if state.surface_accepts_ime(&obj_id) {
                    state.enable_ime();
                    let _ = conn.flush();
                }
            }
            zwp_text_input_v3::Event::Leave { surface } => {
                if state.ime_surface.as_ref() == Some(&surface.id()) {
                    state.ime_surface = None;
                    state.ime_pending = PendingIme::default();
                    state.disable_ime();
                    let _ = conn.flush();
                }
            }
            zwp_text_input_v3::Event::PreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => {
                state.ime_pending.preedit =
                    Some((text.unwrap_or_default(), cursor_begin, cursor_end));
            }
            zwp_text_input_v3::Event::CommitString { text: Some(t) } => {
                state.ime_pending.commit = Some(t);
            }
            zwp_text_input_v3::Event::DeleteSurroundingText {
                before_length,
                after_length,
            } => {
                state.ime_pending.delete_surrounding = Some((before_length, after_length));
            }
            zwp_text_input_v3::Event::Done { .. } => {
                let pending = std::mem::take(&mut state.ime_pending);
                let Some(ref obj_id) = state.ime_surface else {
                    return;
                };
                let Some(surface_id) = state.surface_key_by_obj.get(obj_id).cloned() else {
                    return;
                };
                if let Some((before, after)) = pending.delete_surrounding {
                    state.pending_events.push(SystemEvent::ImeInput {
                        surface_id: surface_id.clone(),
                        ime: ImeEvent::DeleteSurrounding { before, after },
                    });
                }
                let had_commit = pending.commit.is_some();
                if let Some(text) = pending.commit {
                    state.pending_events.push(SystemEvent::ImeInput {
                        surface_id: surface_id.clone(),
                        ime: ImeEvent::Commit(text),
                    });
                }
                if let Some((text, cursor_begin, cursor_end)) = pending.preedit {
                    state.pending_events.push(SystemEvent::ImeInput {
                        surface_id,
                        ime: ImeEvent::Preedit {
                            text,
                            cursor_begin,
                            cursor_end,
                        },
                    });
                } else if !had_commit {
                    // Per zwp_text_input_v3 spec, omitted preedit_string before done clears preedit.
                    state.pending_events.push(SystemEvent::ImeInput {
                        surface_id,
                        ime: ImeEvent::Preedit {
                            text: String::new(),
                            cursor_begin: 0,
                            cursor_end: 0,
                        },
                    });
                }
            }
            _ => {}
        }
    }
}

impl ProvidesRegistryState for UiState {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(UiState);
delegate_output!(UiState);
delegate_shm!(UiState);
delegate_seat!(UiState);
delegate_keyboard!(UiState);
delegate_pointer!(UiState);
delegate_layer!(UiState);
delegate_registry!(UiState);

fn collect_surface_cache_refs(
    commands: &[PaintCmd],
    rich_text_active: &mut bool,
    active_theme_icons: &mut std::collections::HashSet<String>,
) {
    for cmd in commands {
        match cmd {
            PaintCmd::RichText { .. }
            | PaintCmd::TextInputField { .. }
            | PaintCmd::Design(DesignPaint::Input(_)) => {
                *rich_text_active = true;
            }
            PaintCmd::UiText {
                text, max_lines, ..
            }
            | PaintCmd::Design(DesignPaint::Text {
                text, max_lines, ..
            }) if !render::ui_text_fast(text, *max_lines) => {
                *rich_text_active = true;
            }
            PaintCmd::ThemeIcon { name, .. } => {
                let key = name.trim();
                if !key.is_empty() && kaze_core::system_icon_kind(key).is_none() {
                    active_theme_icons.insert(key.to_string());
                }
            }
            PaintCmd::TransformedGroup {
                commands: inner, ..
            } => {
                collect_surface_cache_refs(inner, rich_text_active, active_theme_icons);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_transform_maps_pointer_back_to_the_painted_control() {
        let frame = OverlayFrame::new(PresenceSpring::default(), Anchor::TOP);
        let (w, h) = (480.0, 560.0);
        let (x, y) = (20.0, 45.0);
        let inset = (1.0 - frame.scale) * 0.5;
        let pointer = (
            x * frame.scale + w * inset,
            y * frame.scale + h * inset + frame.shift_y,
        );
        let (hit_x, hit_y) = frame.input(pointer, w, h);
        assert!((hit_x - x).abs() < 0.001 && (hit_y - y).abs() < 0.001);
        assert!(OverlayFrame::new(PresenceSpring::default(), Anchor::BOTTOM).shift_y > 0.0);
    }

    #[test]
    fn reduced_motion_popup_starts_with_final_paint_and_hit_geometry() {
        for namespace in ["kaze-cc", "kaze-launcher", "kaze-notify"] {
            let animated = overlay_presence(namespace, false).expect("animated popup");
            assert!(animated.is_animating());
            let snapped = overlay_presence(namespace, true).expect("reduced motion popup");
            assert!(!snapped.is_animating());
            let frame = OverlayFrame::new(snapped, Anchor::BOTTOM);
            assert_eq!(frame.opacity, 1.0);
            assert_eq!(frame.scale, 1.0);
            assert_eq!(frame.shift_y, 0.0);
            assert_eq!(frame.input((20.0, 45.0), 480.0, 560.0), (20.0, 45.0));
        }
        assert!(overlay_presence("kaze-greeter", true).is_none());
    }

    #[test]
    fn layer_sizes_follow_client_layout_unless_the_axis_is_stretched() {
        assert_eq!(layer_extent(420, 600), 420); // queued configure for the old animation canvas
        assert_eq!(layer_extent(0, 1920), 1920);
        assert_eq!(layer_extent(0, 0), 1);
    }

    #[test]
    fn canvas_can_close_with_enter_held_during_wayland_keyboard_focus() {
        for key in [Keysym::Return, Keysym::KP_Enter] {
            assert_eq!(focus_entry_key("canvas:edit:DP-1", &[key]), Some(key));
            assert_eq!(focus_entry_key("launcher", &[key]), None);
        }
        assert_eq!(
            focus_entry_key("launcher", &[Keysym::Escape]),
            Some(Keysym::Escape)
        );
    }

    #[test]
    fn nested_hit_targets_win_before_the_card_or_bar_background() {
        let targets = [
            HitTarget {
                rect: Rect::new(8.0, 8.0, 18.0, 18.0),
                id: "button".into(),
            },
            HitTarget {
                rect: Rect::new(0.0, 0.0, 100.0, 80.0),
                id: "background".into(),
            },
        ];
        assert_eq!(
            hit_target_at(&targets, 10.0, 10.0).map(|hit| hit.id.as_str()),
            Some("button")
        );
        assert_eq!(
            hit_target_at(&targets, 60.0, 50.0).map(|hit| hit.id.as_str()),
            Some("background")
        );
        assert!(hit_target_at(&targets, 100.0, 100.0).is_none());
    }

    #[test]
    fn animation_clock_paces_60_to_144hz_clamps_33ms_and_stops_cleanly() {
        let mut clock = AnimationClock::default();
        let dt_first_144 = clock.tick("island:main", 1000, 144_000);
        assert!((dt_first_144 - (1.0 / 144.0)).abs() < 0.001);

        let dt_next = clock.tick("island:main", 1007, 144_000);
        assert!((dt_next - 0.007).abs() < 0.0005);

        let dt_clamped = clock.tick("island:main", 1500, 60_000);
        assert_eq!(dt_clamped, SPRING_MAX_DT_SECS);

        // u32 wraparound handling
        clock.tick("wrap", u32::MAX - 5, 60_000);
        let dt_wrap = clock.tick("wrap", 10, 60_000);
        assert!((dt_wrap - 0.016).abs() < 0.001);

        clock.stop("island:main");
        clock.stop("wrap");
        assert_eq!(clock.active_count(), 0);
    }
}
