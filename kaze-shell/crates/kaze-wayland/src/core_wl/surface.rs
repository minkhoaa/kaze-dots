use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::core_wl::output_scale::{scaled_extent_for_numerator, SCALE_NUMERATOR_BASE};
use crate::core_wl::wayland_connection::{OutputId, SurfaceId, WaylandConnection};

pub const FRACTIONAL_SCALE_DENOMINATOR: u32 = SCALE_NUMERATOR_BASE as u32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CornerShape {
    #[default]
    Convex,
    Concave,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CornerShapes {
    pub tl: CornerShape,
    pub tr: CornerShape,
    pub br: CornerShape,
    pub bl: CornerShape,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectInsets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Radii {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

impl Radii {
    pub const fn uniform(radius: f32) -> Self {
        Self {
            tl: radius,
            tr: radius,
            br: radius,
            bl: radius,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceIdleProfileEntry {
    pub label: String,
    pub request_update: u64,
    pub request_update_only: u64,
    pub request_layout: u64,
    pub request_redraw: u64,
    pub queued_frame_work: u64,
    pub processed_frame_work: u64,
    pub queued_renders: u64,
    pub processed_queued_renders: u64,
    pub prepare_callbacks: u64,
    pub frame_ticks: u64,
    pub animation_ticks: u64,
    pub update_callbacks: u64,
    pub renders: u64,
    pub prepare_ms: f64,
    pub frame_tick_ms: f64,
    pub animation_ms: f64,
    pub update_ms: f64,
    pub render_ms: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceIdleProfileSnapshot {
    pub total: SurfaceIdleProfileEntry,
    pub surfaces: Vec<SurfaceIdleProfileEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SurfaceProtocolCommand {
    CreateSurface(SurfaceId),
    SetBufferScale {
        surface: SurfaceId,
        scale: i32,
    },
    SetViewportDestination {
        surface: SurfaceId,
        width: i32,
        height: i32,
    },
    SetViewportSource {
        surface: SurfaceId,
        x_fixed: i32,
        y_fixed: i32,
        width_fixed: i32,
        height_fixed: i32,
    },
    ClearViewportSource {
        surface: SurfaceId,
    },
    SetInputRegion {
        surface: SurfaceId,
        rects: Vec<InputRect>,
    },
    ClearInputRegion {
        surface: SurfaceId,
    },
    SetOpaqueRegion {
        surface: SurfaceId,
        opaque: bool,
    },
    RequestFrameCallback {
        surface: SurfaceId,
        callback_id: u64,
    },
    DestroyFrameCallback {
        surface: SurfaceId,
        callback_id: u64,
    },
    Commit {
        surface: SurfaceId,
    },
    DestroySurface {
        surface: SurfaceId,
    },
}

pub fn wl_fixed_from_int(value: i32) -> i32 {
    value.saturating_mul(256)
}

pub fn wl_fixed_from_double(value: f64) -> i32 {
    let scaled = (value * 256.0).round();
    scaled.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

pub type ConfigureCallback = Box<dyn FnMut(u32, u32)>;
pub type PrepareFrameCallback = Box<dyn FnMut(bool, bool)>;
pub type UpdateCallback = Box<dyn FnMut()>;
pub type FrameTickCallback = Box<dyn FnMut(f32)>;
pub type ScaleChangedCallback = Box<dyn FnMut(f32)>;
pub type OutputChangedCallback = Box<dyn FnMut(Option<OutputId>)>;
pub type FirstFrameGate = Box<dyn FnMut() -> bool>;

pub struct Surface {
    surface_id: Option<SurfaceId>,
    debug_name: String,
    configure_callback: Option<ConfigureCallback>,
    prepare_frame_callback: Option<PrepareFrameCallback>,
    update_callback: Option<UpdateCallback>,
    frame_tick_callback: Option<FrameTickCallback>,
    scale_changed_callback: Option<ScaleChangedCallback>,
    output_changed_callback: Option<OutputChangedCallback>,
    first_frame_gate: Option<FirstFrameGate>,
    hold_first_frame_for_pending_content: bool,
    first_frame_rendered: bool,
    pending_content_deadline: Option<Instant>,
    frame_callback_id: Option<u64>,
    next_callback_id: u64,
    has_viewport: bool,
    has_fractional_scale: bool,
    viewport_source_width: i32,
    viewport_source_height: i32,
    last_frame_at: Option<Instant>,
    update_requested: bool,
    layout_requested: bool,
    redraw_requested: bool,
    running: bool,
    opaque: bool,
    configured: bool,
    in_frame_handler: bool,
    in_prepare_frame: bool,
    frame_work_queued: bool,
    frame_tick_pending: bool,
    frame_callback_should_tick: bool,
    next_frame_callback_should_tick: bool,
    render_queued: bool,
    pending_frame_delta_ms: f32,
    width: u32,
    height: u32,
    buffer_scale: i32,
    configured_scale_numerator: u32,
    preferred_scale_numerator: u32,
    input_region: Option<Vec<InputRect>>,
    profile: SurfaceIdleProfileEntry,
    commands: Vec<SurfaceProtocolCommand>,
}

impl Default for Surface {
    fn default() -> Self {
        Self::new()
    }
}

impl Surface {
    pub fn new() -> Self {
        Self {
            surface_id: None,
            debug_name: String::new(),
            configure_callback: None,
            prepare_frame_callback: None,
            update_callback: None,
            frame_tick_callback: None,
            scale_changed_callback: None,
            output_changed_callback: None,
            first_frame_gate: None,
            hold_first_frame_for_pending_content: true,
            first_frame_rendered: false,
            pending_content_deadline: None,
            frame_callback_id: None,
            next_callback_id: 1,
            has_viewport: false,
            has_fractional_scale: false,
            viewport_source_width: 0,
            viewport_source_height: 0,
            last_frame_at: None,
            update_requested: false,
            layout_requested: false,
            redraw_requested: false,
            running: false,
            opaque: false,
            configured: false,
            in_frame_handler: false,
            in_prepare_frame: false,
            frame_work_queued: false,
            frame_tick_pending: false,
            frame_callback_should_tick: false,
            next_frame_callback_should_tick: false,
            render_queued: false,
            pending_frame_delta_ms: 0.0,
            width: 0,
            height: 0,
            buffer_scale: 1,
            configured_scale_numerator: 0,
            preferred_scale_numerator: 0,
            input_region: None,
            profile: SurfaceIdleProfileEntry::default(),
            commands: Vec::new(),
        }
    }

    pub fn create_wl_surface(&mut self, connection: &mut WaylandConnection) -> bool {
        if !connection.has_compositor() {
            return false;
        }
        let id = connection.allocate_surface_id();
        self.surface_id = Some(id);
        self.commands
            .push(SurfaceProtocolCommand::CreateSurface(id));
        if connection.has_fractional_scale() {
            self.has_viewport = true;
            self.has_fractional_scale = true;
            self.commands.push(SurfaceProtocolCommand::SetBufferScale {
                surface: id,
                scale: 1,
            });
        }
        true
    }

    pub fn surface_id(&self) -> Option<SurfaceId> {
        self.surface_id
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn set_running(&mut self, running: bool) {
        self.running = running;
    }

    pub fn is_configured(&self) -> bool {
        self.configured
    }

    pub fn is_opaque(&self) -> bool {
        self.opaque
    }

    pub fn debug_name(&self) -> &str {
        &self.debug_name
    }

    pub fn set_debug_name(&mut self, name: impl Into<String>) {
        self.debug_name = name.into();
        self.profile.label = self.debug_name.clone();
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn buffer_scale(&self) -> i32 {
        self.buffer_scale
    }

    pub fn set_buffer_scale(&mut self, buffer_scale: i32) {
        self.buffer_scale = buffer_scale.max(1);
    }

    pub fn set_configured_scale_numerator(&mut self, numerator: u32) {
        if numerator == 0 || numerator == self.configured_scale_numerator {
            return;
        }
        self.configured_scale_numerator = numerator;
    }

    pub fn effective_scale_numerator(&self) -> u32 {
        let integer_numerator = (self.buffer_scale.max(1) as u32) * FRACTIONAL_SCALE_DENOMINATOR;
        if self.has_fractional_scale && self.has_viewport {
            if self.preferred_scale_numerator > 0 {
                return self
                    .preferred_scale_numerator
                    .max(FRACTIONAL_SCALE_DENOMINATOR);
            }
            if self.configured_scale_numerator > 0 {
                return self
                    .configured_scale_numerator
                    .max(FRACTIONAL_SCALE_DENOMINATOR);
            }
        }
        integer_numerator
    }

    pub fn effective_buffer_scale(&self) -> f32 {
        self.effective_scale_numerator() as f32 / FRACTIONAL_SCALE_DENOMINATOR as f32
    }

    pub fn buffer_width_for(&self, logical_width: u32) -> u32 {
        scaled_extent_for_numerator(logical_width, self.effective_scale_numerator())
    }

    pub fn buffer_height_for(&self, logical_height: u32) -> u32 {
        scaled_extent_for_numerator(logical_height, self.effective_scale_numerator())
    }

    pub fn set_configure_callback(&mut self, callback: Option<ConfigureCallback>) {
        self.configure_callback = callback;
    }

    pub fn set_prepare_frame_callback(&mut self, callback: Option<PrepareFrameCallback>) {
        self.prepare_frame_callback = callback;
    }

    pub fn set_update_callback(&mut self, callback: Option<UpdateCallback>) {
        self.update_callback = callback;
    }

    pub fn set_frame_tick_callback(&mut self, callback: Option<FrameTickCallback>) {
        self.frame_tick_callback = callback;
    }

    pub fn set_scale_changed_callback(&mut self, callback: Option<ScaleChangedCallback>) {
        self.scale_changed_callback = callback;
    }

    pub fn set_output_changed_callback(&mut self, callback: Option<OutputChangedCallback>) {
        self.output_changed_callback = callback;
    }

    pub fn hold_first_frame_until(&mut self, gate: Option<FirstFrameGate>) {
        self.first_frame_gate = gate;
    }

    pub fn set_hold_first_frame_for_pending_content(&mut self, hold: bool) {
        self.hold_first_frame_for_pending_content = hold;
    }

    pub fn take_commands(&mut self) -> Vec<SurfaceProtocolCommand> {
        std::mem::take(&mut self.commands)
    }

    pub fn input_region(&self) -> Option<&[InputRect]> {
        self.input_region.as_deref()
    }

    pub fn set_input_region(&mut self, rects: Vec<InputRect>) {
        let Some(surface) = self.surface_id else {
            return;
        };
        self.input_region = Some(rects.clone());
        self.commands
            .push(SurfaceProtocolCommand::SetInputRegion { surface, rects });
    }

    pub fn clear_input_region(&mut self) {
        let Some(surface) = self.surface_id else {
            return;
        };
        self.input_region = None;
        self.commands
            .push(SurfaceProtocolCommand::ClearInputRegion { surface });
    }

    pub fn set_opaque(&mut self, opaque: bool) {
        let Some(surface) = self.surface_id else {
            return;
        };
        if self.opaque == opaque {
            return;
        }
        self.opaque = opaque;
        self.commands
            .push(SurfaceProtocolCommand::SetOpaqueRegion { surface, opaque });
    }

    pub fn apply_surface_scale_state(&mut self) {
        let Some(surface) = self.surface_id else {
            return;
        };
        if self.has_fractional_scale && self.has_viewport {
            self.commands
                .push(SurfaceProtocolCommand::SetBufferScale { surface, scale: 1 });
            if self.width > 0
                && self.height > 0
                && self.width <= i32::MAX as u32
                && self.height <= i32::MAX as u32
            {
                self.commands
                    .push(SurfaceProtocolCommand::SetViewportDestination {
                        surface,
                        width: self.width as i32,
                        height: self.height as i32,
                    });
            }
            return;
        }
        self.commands.push(SurfaceProtocolCommand::SetBufferScale {
            surface,
            scale: self.buffer_scale.max(1),
        });
    }

    pub fn apply_viewport_source(&mut self, buffer_width: u32, buffer_height: u32) {
        let max_fixed_extent = (i32::MAX >> 8) as u32;
        if !self.has_viewport
            || !self.has_fractional_scale
            || self.width == 0
            || self.height == 0
            || buffer_width == 0
            || buffer_height == 0
            || buffer_width > max_fixed_extent
            || buffer_height > max_fixed_extent
        {
            self.clear_viewport_source();
            return;
        }
        let Some(surface) = self.surface_id else {
            return;
        };
        let exact_scale =
            f64::from(self.effective_scale_numerator()) / f64::from(FRACTIONAL_SCALE_DENOMINATOR);
        let max_src_w = f64::from(buffer_width);
        let max_src_h = f64::from(buffer_height);
        let src_w = wl_fixed_from_double((f64::from(self.width) * exact_scale).min(max_src_w))
            .clamp(wl_fixed_from_int(1), wl_fixed_from_int(buffer_width as i32));
        let src_h = wl_fixed_from_double((f64::from(self.height) * exact_scale).min(max_src_h))
            .clamp(
                wl_fixed_from_int(1),
                wl_fixed_from_int(buffer_height as i32),
            );
        if src_w == self.viewport_source_width && src_h == self.viewport_source_height {
            return;
        }
        self.viewport_source_width = src_w;
        self.viewport_source_height = src_h;
        self.commands
            .push(SurfaceProtocolCommand::SetViewportSource {
                surface,
                x_fixed: 0,
                y_fixed: 0,
                width_fixed: src_w,
                height_fixed: src_h,
            });
    }

    pub fn clear_viewport_source(&mut self) {
        if !self.has_viewport
            || (self.viewport_source_width == 0 && self.viewport_source_height == 0)
        {
            return;
        }
        self.viewport_source_width = 0;
        self.viewport_source_height = 0;
        if let Some(surface) = self.surface_id {
            self.commands
                .push(SurfaceProtocolCommand::ClearViewportSource { surface });
        }
    }

    pub fn on_configure(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
        self.configured = true;
        self.apply_surface_scale_state();

        let mut cb = self.configure_callback.take();
        if let Some(f) = &mut cb {
            f(width, height);
        }
        if self.configure_callback.is_none() {
            self.configure_callback = cb;
        }
        self.redraw_requested = true;
        self.queue_frame_work(false, 0.0);
    }

    pub fn on_preferred_fractional_scale(&mut self, numerator: u32) {
        if numerator == 0 || numerator == self.preferred_scale_numerator {
            return;
        }
        self.preferred_scale_numerator = numerator;
        if !self.configured {
            return;
        }
        self.on_scale_changed();
    }

    pub fn update_output_scale(&mut self, buffer_scale: i32, configured_scale_numerator: u32) {
        let next_buffer_scale = buffer_scale.max(1);
        let next_configured = configured_scale_numerator.max(1);
        if next_buffer_scale == self.buffer_scale
            && next_configured == self.configured_scale_numerator
        {
            return;
        }
        let previous = self.effective_buffer_scale();
        self.buffer_scale = next_buffer_scale;
        self.configured_scale_numerator = next_configured;
        if self.configured && (self.effective_buffer_scale() - previous).abs() > 0.0001 {
            self.on_scale_changed();
        }
    }

    fn on_scale_changed(&mut self) {
        self.apply_surface_scale_state();
        self.request_layout();
        self.request_redraw();
        let scale = self.effective_buffer_scale();
        let mut cb = self.scale_changed_callback.take();
        if let Some(f) = &mut cb {
            f(scale);
        }
        if self.scale_changed_callback.is_none() {
            self.scale_changed_callback = cb;
        }
    }

    pub fn on_surface_output_enter(
        &mut self,
        connection: &mut WaylandConnection,
        surface: SurfaceId,
        output: OutputId,
    ) {
        if self.surface_id != Some(surface) {
            return;
        }
        connection.notify_surface_output_enter(surface, output);
        let mut cb = self.output_changed_callback.take();
        if let Some(f) = &mut cb {
            f(Some(output));
        }
        if self.output_changed_callback.is_none() {
            self.output_changed_callback = cb;
        }
        if let Some(info) = connection.find_output(output) {
            let scale = info.scale;
            let num = info.configured_scale_numerator.max(1) as u32;
            self.update_output_scale(scale, num);
        }
    }

    pub fn on_surface_output_leave(
        &mut self,
        connection: &mut WaylandConnection,
        surface: SurfaceId,
        output: OutputId,
    ) {
        if self.surface_id != Some(surface) {
            return;
        }
        connection.notify_surface_output_leave(surface, output);
        let fallback = connection.output_for_surface(surface);
        let mut cb = self.output_changed_callback.take();
        if let Some(f) = &mut cb {
            f(fallback);
        }
        if self.output_changed_callback.is_none() {
            self.output_changed_callback = cb;
        }
    }

    pub fn request_update(&mut self) {
        self.profile.request_update += 1;
        self.update_requested = true;
        self.layout_requested = true;
        self.kick_frame_loop();
    }

    pub fn request_update_only(&mut self) {
        self.profile.request_update_only += 1;
        self.update_requested = true;
        self.kick_frame_loop();
    }

    pub fn request_layout(&mut self) {
        self.profile.request_layout += 1;
        self.layout_requested = true;
        self.kick_frame_loop();
    }

    pub fn request_redraw(&mut self) {
        self.profile.request_redraw += 1;
        if self.frame_tick_callback.is_some() {
            self.next_frame_callback_should_tick = true;
        }
        self.redraw_requested = true;
        self.kick_frame_loop();
    }

    pub fn request_frame_tick(&mut self) {
        if !self.running || !self.configured {
            return;
        }
        let now = Instant::now();
        let delta_ms = self.last_frame_at.map_or(0.0, |prev| {
            now.saturating_duration_since(prev).as_secs_f32() * 1000.0
        });
        if self.frame_callback_id.is_some() || self.in_frame_handler || self.in_prepare_frame {
            self.frame_tick_pending = true;
            self.pending_frame_delta_ms = delta_ms;
            return;
        }
        self.last_frame_at = Some(now);
        self.queue_frame_work(true, delta_ms);
    }

    pub fn discard_pending_frame_callback(&mut self) {
        if let Some(id) = self.frame_callback_id.take() {
            self.next_frame_callback_should_tick =
                self.next_frame_callback_should_tick || self.frame_callback_should_tick;
            self.frame_callback_should_tick = false;
            if let Some(surface) = self.surface_id {
                self.commands
                    .push(SurfaceProtocolCommand::DestroyFrameCallback {
                        surface,
                        callback_id: id,
                    });
            }
        }
    }

    pub fn handle_frame_done(&mut self, callback_id: u64, has_active_animations: bool) {
        if self.frame_callback_id == Some(callback_id) {
            self.frame_callback_id = None;
        }
        let now = Instant::now();
        let delta_ms = self.last_frame_at.map_or(0.0, |prev| {
            now.saturating_duration_since(prev).as_secs_f32() * 1000.0
        });
        self.last_frame_at = Some(now);

        let run_tick =
            self.frame_callback_should_tick || self.frame_tick_pending || has_active_animations;
        self.frame_callback_should_tick = false;
        let has_work =
            run_tick || self.update_requested || self.layout_requested || self.redraw_requested;
        if has_work {
            self.queue_frame_work(run_tick, delta_ms);
        }
    }

    pub fn process_queued_frame_work(&mut self, has_active_animations: bool) {
        if !self.frame_work_queued {
            return;
        }
        self.frame_work_queued = false;
        self.profile.processed_frame_work += 1;
        if self.surface_id.is_none() || !self.configured {
            self.frame_tick_pending = false;
            self.pending_frame_delta_ms = 0.0;
            return;
        }

        let run_tick = self.frame_tick_pending;
        let delta_ms = self.pending_frame_delta_ms;
        self.frame_tick_pending = false;
        self.pending_frame_delta_ms = 0.0;

        if run_tick {
            self.in_frame_handler = true;
            let mut tick_cb = self.frame_tick_callback.take();
            if let Some(f) = &mut tick_cb {
                self.profile.frame_ticks += 1;
                f(delta_ms);
            }
            if self.frame_tick_callback.is_none() {
                self.frame_tick_callback = tick_cb;
            }

            let mut update_cb = self.update_callback.take();
            if let Some(f) = &mut update_cb {
                self.profile.update_callbacks += 1;
                f();
            }
            if self.update_callback.is_none() {
                self.update_callback = update_cb;
            }
            self.in_frame_handler = false;
        }

        self.prepare_pending_frame();
        if self.redraw_requested {
            self.render_queued = true;
            self.profile.queued_renders += 1;
        } else if has_active_animations {
            self.continue_animation_frame_loop();
        }
    }

    pub fn should_render_now(&mut self, pending_content: bool) -> bool {
        if self.surface_id.is_none() || !self.running || !self.configured {
            return false;
        }
        if let Some(gate) = &mut self.first_frame_gate {
            if !gate() {
                return false;
            }
        }
        self.first_frame_gate = None;
        if !self.first_frame_rendered
            && self.hold_first_frame_for_pending_content
            && pending_content
        {
            let now = Instant::now();
            let deadline = *self
                .pending_content_deadline
                .get_or_insert_with(|| now + Duration::from_millis(50));
            if now < deadline {
                return false;
            }
        }
        self.first_frame_rendered = true;
        self.request_frame(false);
        self.render_queued = false;
        self.redraw_requested = false;
        self.profile.renders += 1;
        true
    }

    pub fn has_frame_work_queued(&self) -> bool {
        self.frame_work_queued
    }

    pub fn has_render_queued(&self) -> bool {
        self.render_queued
    }

    pub fn frame_callback_id(&self) -> Option<u64> {
        self.frame_callback_id
    }

    pub fn profile_entry(&self) -> &SurfaceIdleProfileEntry {
        &self.profile
    }

    pub fn commit(&mut self) {
        if let Some(surface) = self.surface_id {
            self.commands
                .push(SurfaceProtocolCommand::Commit { surface });
        }
    }

    pub fn destroy_surface(&mut self, connection: &mut WaylandConnection) {
        self.frame_work_queued = false;
        self.render_queued = false;
        if let Some((callback_id, surface)) = self.frame_callback_id.take().zip(self.surface_id) {
            self.commands
                .push(SurfaceProtocolCommand::DestroyFrameCallback {
                    surface,
                    callback_id,
                });
        }
        self.has_fractional_scale = false;
        self.preferred_scale_numerator = 0;
        self.has_viewport = false;
        self.viewport_source_width = 0;
        self.viewport_source_height = 0;
        if let Some(surface) = self.surface_id.take() {
            connection.unregister_surface(surface);
            self.commands
                .push(SurfaceProtocolCommand::DestroySurface { surface });
            self.opaque = false;
        }
        self.running = false;
        self.configured = false;
    }

    fn prepare_pending_frame(&mut self) {
        if self.prepare_frame_callback.is_none()
            || (!self.update_requested && !self.layout_requested)
        {
            return;
        }
        let needs_update = self.update_requested;
        let needs_layout = self.layout_requested;
        self.update_requested = false;
        self.layout_requested = false;
        self.in_prepare_frame = true;
        let mut cb = self.prepare_frame_callback.take();
        if let Some(f) = &mut cb {
            self.profile.prepare_callbacks += 1;
            f(needs_update, needs_layout);
        }
        if self.prepare_frame_callback.is_none() {
            self.prepare_frame_callback = cb;
        }
        self.in_prepare_frame = false;
    }

    fn kick_frame_loop(&mut self) {
        if !self.running
            || !self.configured
            || self.frame_callback_id.is_some()
            || self.in_frame_handler
            || self.in_prepare_frame
            || self.frame_work_queued
        {
            return;
        }
        self.last_frame_at = Some(Instant::now());
        if self.update_requested || self.layout_requested {
            self.queue_frame_work(false, 0.0);
            return;
        }
        if self.redraw_requested {
            self.render_queued = true;
            self.profile.queued_renders += 1;
        }
    }

    fn queue_frame_work(&mut self, run_frame_tick: bool, delta_ms: f32) {
        if run_frame_tick {
            self.frame_tick_pending = true;
            self.pending_frame_delta_ms = delta_ms;
        }
        if self.frame_work_queued {
            return;
        }
        self.frame_work_queued = true;
        self.profile.queued_frame_work += 1;
    }

    fn request_frame(&mut self, active_animations: bool) {
        if self.frame_callback_id.is_some() {
            self.frame_callback_should_tick =
                self.frame_callback_should_tick || self.next_frame_callback_should_tick;
            self.next_frame_callback_should_tick = false;
            return;
        }
        let Some(surface) = self.surface_id else {
            return;
        };
        self.frame_callback_should_tick = self.next_frame_callback_should_tick || active_animations;
        self.next_frame_callback_should_tick = false;
        let id = self.next_callback_id;
        self.next_callback_id = self.next_callback_id.wrapping_add(1).max(1);
        self.frame_callback_id = Some(id);
        self.commands
            .push(SurfaceProtocolCommand::RequestFrameCallback {
                surface,
                callback_id: id,
            });
    }

    fn continue_animation_frame_loop(&mut self) {
        if self.surface_id.is_none() || self.frame_callback_id.is_some() {
            return;
        }
        self.request_frame(true);
        if self.frame_callback_id.is_some() {
            self.commit();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn tessellate_rounded_rect(
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        tl_radius: f32,
        tr_radius: f32,
        br_radius: f32,
        bl_radius: f32,
        strip_px: i32,
    ) -> Vec<InputRect> {
        let mut out = Vec::new();
        if w <= 0 || h <= 0 {
            return out;
        }
        let strip_px = strip_px.max(1);
        let max_radius = (w as f32 * 0.5).min(h as f32 * 0.5);
        let clamp_r = |r: f32| r.clamp(0.0, max_radius);
        let tl = clamp_r(tl_radius);
        let tr = clamp_r(tr_radius);
        let br = clamp_r(br_radius);
        let bl = clamp_r(bl_radius);

        let top_band = tl.max(tr).ceil() as i32;
        let bottom_band = bl.max(br).ceil() as i32;
        let middle_y = y + top_band;
        let middle_h = h - top_band - bottom_band;

        let inset = |r: f32, dist: f32| -> f32 {
            if r <= 0.0 {
                return 0.0;
            }
            let dy = r - dist;
            if dy <= 0.0 {
                return 0.0;
            }
            r - (r * r - dy * dy).max(0.0).sqrt()
        };

        let mut row = 0;
        while row < top_band {
            let row_h = strip_px.min(top_band - row);
            let sample = (row + row_h) as f32;
            let left_inset = inset(tl, sample).ceil() as i32;
            let right_inset = inset(tr, sample).ceil() as i32;
            let rx = x + left_inset;
            let rw = w - left_inset - right_inset;
            if rw > 0 {
                out.push(InputRect {
                    x: rx,
                    y: y + row,
                    width: rw,
                    height: row_h,
                });
            }
            row += strip_px;
        }

        if middle_h > 0 {
            out.push(InputRect {
                x,
                y: middle_y,
                width: w,
                height: middle_h,
            });
        }

        let mut row = 0;
        while row < bottom_band {
            let row_h = strip_px.min(bottom_band - row);
            let sample = (bottom_band - row) as f32;
            let left_inset = inset(bl, sample).ceil() as i32;
            let right_inset = inset(br, sample).ceil() as i32;
            let rx = x + left_inset;
            let rw = w - left_inset - right_inset;
            if rw > 0 {
                out.push(InputRect {
                    x: rx,
                    y: middle_y + middle_h + row,
                    width: rw,
                    height: row_h,
                });
            }
            row += strip_px;
        }

        out
    }

    #[allow(clippy::too_many_arguments)]
    pub fn tessellate_shape(
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        corners: CornerShapes,
        logical_inset: RectInsets,
        radii: Radii,
        strip_px: i32,
    ) -> Vec<InputRect> {
        let mut out = Vec::new();
        if w <= 0 || h <= 0 {
            return out;
        }
        let strip_px = strip_px.max(1);
        let any_concave = corners.tl == CornerShape::Concave
            || corners.tr == CornerShape::Concave
            || corners.br == CornerShape::Concave
            || corners.bl == CornerShape::Concave;
        if !any_concave
            && logical_inset.left <= 0.0
            && logical_inset.top <= 0.0
            && logical_inset.right <= 0.0
            && logical_inset.bottom <= 0.0
        {
            return Self::tessellate_rounded_rect(
                x, y, w, h, radii.tl, radii.tr, radii.br, radii.bl, strip_px,
            );
        }

        let inset_l = logical_inset.left.max(0.0);
        let inset_t = logical_inset.top.max(0.0);
        let inset_r = logical_inset.right.max(0.0);
        let inset_b = logical_inset.bottom.max(0.0);
        let visual_x = x - inset_l.round() as i32;
        let visual_y = y - inset_t.round() as i32;
        let visual_w = w + inset_l.round() as i32 + inset_r.round() as i32;
        let visual_h = h + inset_t.round() as i32 + inset_b.round() as i32;

        let wf = visual_w as f32;
        let hf = visual_h as f32;
        let body_min_x = inset_l.clamp(0.0, wf);
        let body_max_x = (wf - inset_r).clamp(body_min_x, wf);
        let body_min_y = inset_t.clamp(0.0, hf);
        let body_max_y = (hf - inset_b).clamp(body_min_y, hf);
        let max_r = ((body_max_x - body_min_x).min(body_max_y - body_min_y) * 0.5).max(0.0);
        let r_tl = radii.tl.clamp(0.0, max_r);
        let r_tr = radii.tr.clamp(0.0, max_r);
        let r_br = radii.br.clamp(0.0, max_r);
        let r_bl = radii.bl.clamp(0.0, max_r);

        let extent = |r: f32, dy: f32| -> f32 {
            if r <= 0.0 {
                return 0.0;
            }
            let d2 = r * r - dy * dy;
            if d2 > 0.0 {
                d2.sqrt()
            } else {
                0.0
            }
        };

        let row_segments = |yf: f32| -> Vec<(f32, f32)> {
            let mut segs = Vec::new();
            let mut push_seg = |l: f32, r: f32| {
                let l = l.clamp(0.0, wf);
                let r = r.clamp(l, wf);
                if r > l {
                    segs.push((l, r));
                }
            };

            if yf < body_min_y {
                let dy = body_min_y - yf;
                if corners.tl == CornerShape::Concave && r_tl > 0.0 && dy <= r_tl {
                    let chord = (dy * (2.0 * r_tl - dy)).max(0.0).sqrt();
                    push_seg(body_min_x, body_min_x + r_tl - chord);
                }
                if corners.tr == CornerShape::Concave && r_tr > 0.0 && dy <= r_tr {
                    let chord = (dy * (2.0 * r_tr - dy)).max(0.0).sqrt();
                    push_seg(body_max_x - r_tr + chord, body_max_x);
                }
                return segs;
            }
            if yf > body_max_y {
                let dy = yf - body_max_y;
                if corners.bl == CornerShape::Concave && r_bl > 0.0 && dy <= r_bl {
                    let chord = (dy * (2.0 * r_bl - dy)).max(0.0).sqrt();
                    push_seg(body_min_x, body_min_x + r_bl - chord);
                }
                if corners.br == CornerShape::Concave && r_br > 0.0 && dy <= r_br {
                    let chord = (dy * (2.0 * r_br - dy)).max(0.0).sqrt();
                    push_seg(body_max_x - r_br + chord, body_max_x);
                }
                return segs;
            }

            let mut left = body_min_x;
            let mut right = body_max_x;
            if r_tl > 0.0 && yf < body_min_y + r_tl {
                let sy = yf.clamp(body_min_y, body_min_y + r_tl);
                let e = extent(r_tl, sy - (body_min_y + r_tl));
                if corners.tl == CornerShape::Concave {
                    left = left.min(body_min_x - r_tl + e);
                } else {
                    left = left.max(body_min_x + r_tl - e);
                }
            }
            if r_bl > 0.0 && yf > body_max_y - r_bl {
                let sy = yf.clamp(body_max_y - r_bl, body_max_y);
                let e = extent(r_bl, sy - (body_max_y - r_bl));
                if corners.bl == CornerShape::Concave {
                    left = left.min(body_min_x - r_bl + e);
                } else {
                    left = left.max(body_min_x + r_bl - e);
                }
            }
            if r_tr > 0.0 && yf < body_min_y + r_tr {
                let sy = yf.clamp(body_min_y, body_min_y + r_tr);
                let e = extent(r_tr, sy - (body_min_y + r_tr));
                if corners.tr == CornerShape::Concave {
                    right = right.max(body_max_x + r_tr - e);
                } else {
                    right = right.min(body_max_x - r_tr + e);
                }
            }
            if r_br > 0.0 && yf > body_max_y - r_br {
                let sy = yf.clamp(body_max_y - r_br, body_max_y);
                let e = extent(r_br, sy - (body_max_y - r_br));
                if corners.br == CornerShape::Concave {
                    right = right.max(body_max_x + r_br - e);
                } else {
                    right = right.min(body_max_x - r_br + e);
                }
            }
            push_seg(left, right);
            segs
        };

        let mut row = 0;
        while row < visual_h {
            let row_h = strip_px.min(visual_h - row);
            let segs_top = row_segments(row as f32);
            let segs_bot = row_segments((row + row_h) as f32);
            for &(al, ar) in &segs_top {
                for &(bl, br) in &segs_bot {
                    let left = al.max(bl);
                    let right = ar.min(br);
                    let rx = visual_x + left.ceil() as i32;
                    let r_right = visual_x + right.floor() as i32;
                    let rw = r_right - rx;
                    if rw <= 0 {
                        continue;
                    }
                    let ry = visual_y + row;
                    let mut merged = false;
                    for rect in out.iter_mut().rev() {
                        if rect.y + rect.height < ry {
                            break;
                        }
                        if rect.x == rx && rect.width == rw && rect.y + rect.height == ry {
                            rect.height += row_h;
                            merged = true;
                            break;
                        }
                    }
                    if !merged {
                        out.push(InputRect {
                            x: rx,
                            y: ry,
                            width: rw,
                            height: row_h,
                        });
                    }
                }
            }
            row += strip_px;
        }
        out
    }

    pub fn tessellate_rotated_rounded_rect(
        center_x: f32,
        center_y: f32,
        width: f32,
        height: f32,
        radius: f32,
        rotation_rad: f32,
        strip_px: i32,
    ) -> Vec<InputRect> {
        if rotation_rad.abs() < 0.001 {
            return Self::tessellate_rounded_rect(
                (center_x - width * 0.5).round() as i32,
                (center_y - height * 0.5).round() as i32,
                width.round() as i32,
                height.round() as i32,
                radius,
                radius,
                radius,
                radius,
                strip_px,
            );
        }

        let cos_a = rotation_rad.cos();
        let sin_a = rotation_rad.sin();
        let half_w = width * 0.5;
        let half_h = height * 0.5;
        let r = radius.clamp(0.0, half_w.min(half_h));

        let aabb_h = (width * sin_a).abs() + (height * cos_a).abs();
        let aabb_ih = aabb_h.ceil() as i32;
        let aabb_top = center_y - aabb_h * 0.5;
        let strip_px = strip_px.max(1);

        let corner_inset = |cr: f32, dist: f32| -> f32 {
            if cr <= 0.0 || dist >= cr {
                return 0.0;
            }
            let dy = cr - dist;
            cr - (cr * cr - dy * dy).max(0.0).sqrt()
        };

        let local_extents = |ly: f32| -> (f32, f32) {
            if ly < -half_h || ly > half_h {
                return (0.0, 0.0);
            }
            let mut left = -half_w;
            let mut right = half_w;
            let dist_top = ly + half_h;
            let dist_bottom = half_h - ly;
            if dist_top < r {
                let inset = corner_inset(r, dist_top);
                left += inset;
                right -= inset;
            }
            if dist_bottom < r {
                let inset = corner_inset(r, dist_bottom);
                left += inset;
                right -= inset;
            }
            if left >= right {
                (0.0, 0.0)
            } else {
                (left, right)
            }
        };

        let mut out: Vec<InputRect> = Vec::new();
        let mut row = 0;
        while row < aabb_ih {
            let row_h = strip_px.min(aabb_ih - row);
            let mut global_min_x = f32::MAX;
            let mut global_max_x = f32::MIN;
            let mut any_hit = false;

            for edge in 0..=1 {
                let surface_y = aabb_top + (row + edge * row_h) as f32;
                let dy = surface_y - center_y;
                const SAMPLES: i32 = 32;
                for s in 0..=SAMPLES {
                    let t = s as f32 / SAMPLES as f32;
                    let ly = -half_h + (2.0 * half_h) * t;
                    let (local_left, local_right) = local_extents(ly);
                    if local_left >= local_right {
                        continue;
                    }
                    let (sx_left, sx_right) = if sin_a.abs() > 1e-6 {
                        let lx_on_line = (dy - ly * cos_a) / sin_a;
                        if lx_on_line < local_left - 0.5 || lx_on_line > local_right + 0.5 {
                            continue;
                        }
                        let clamped = lx_on_line.clamp(local_left, local_right);
                        let sx = center_x + clamped * cos_a - ly * sin_a;
                        (sx, sx)
                    } else {
                        if (ly * cos_a - dy).abs() > 1.0 {
                            continue;
                        }
                        let a = center_x + local_left * cos_a - ly * sin_a;
                        let b = center_x + local_right * cos_a - ly * sin_a;
                        if a <= b {
                            (a, b)
                        } else {
                            (b, a)
                        }
                    };
                    global_min_x = global_min_x.min(sx_left);
                    global_max_x = global_max_x.max(sx_right);
                    any_hit = true;
                }
            }

            if any_hit && global_min_x < global_max_x {
                let rx = global_min_x.floor() as i32;
                let r_right = global_max_x.ceil() as i32;
                let rw = r_right - rx;
                let ry = aabb_top.round() as i32 + row;
                if rw > 0 {
                    if let Some(prev) = out.last_mut() {
                        if prev.x == rx && prev.width == rw && prev.y + prev.height == ry {
                            prev.height += row_h;
                            row += strip_px;
                            continue;
                        }
                    }
                    out.push(InputRect {
                        x: rx,
                        y: ry,
                        width: rw,
                        height: row_h,
                    });
                }
            }
            row += strip_px;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_wl::wayland_connection::ConnectionPurpose;
    use wayland_client::protocol::wl_compositor::WlCompositor;
    use wayland_client::Proxy;
    use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
    use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

    #[test]
    fn surface_fractional_scale_and_viewport_source_crop_work() {
        let mut conn = WaylandConnection::new(ConnectionPurpose::Primary);
        conn.handle_global(1, WlCompositor::interface().name, 4);
        conn.handle_global(2, WpFractionalScaleManagerV1::interface().name, 1);
        conn.handle_global(3, WpViewporter::interface().name, 1);

        let mut surface = Surface::new();
        surface.set_debug_name("bar");
        assert!(surface.create_wl_surface(&mut conn));
        surface.set_configured_scale_numerator(150);
        assert_eq!(surface.effective_scale_numerator(), 150);
        assert_eq!(surface.buffer_width_for(101), 127);

        surface.set_running(true);
        surface.on_configure(101, 40);
        surface.on_preferred_fractional_scale(180);
        assert_eq!(surface.effective_scale_numerator(), 180);
        assert_eq!(surface.buffer_width_for(101), 152);

        surface.apply_viewport_source(152, 60);
        let cmds = surface.take_commands();
        assert!(cmds.iter().any(|c| matches!(
            c,
            SurfaceProtocolCommand::SetViewportDestination {
                width: 101,
                height: 40,
                ..
            }
        )));
        assert!(cmds
            .iter()
            .any(|c| matches!(c, SurfaceProtocolCommand::SetViewportSource { .. })));

        surface.clear_viewport_source();
        let clear_cmds = surface.take_commands();
        assert!(clear_cmds
            .iter()
            .any(|c| matches!(c, SurfaceProtocolCommand::ClearViewportSource { .. })));
    }

    #[test]
    fn tessellation_produces_valid_rounded_concave_and_rotated_rects() {
        let rects = Surface::tessellate_rounded_rect(0, 0, 100, 50, 10.0, 10.0, 10.0, 10.0, 2);
        assert!(rects.len() >= 3);
        assert!(rects.iter().all(|r| r.width > 0 && r.height > 0));

        let concave = Surface::tessellate_shape(
            10,
            10,
            80,
            30,
            CornerShapes {
                tl: CornerShape::Concave,
                tr: CornerShape::Concave,
                br: CornerShape::Convex,
                bl: CornerShape::Convex,
            },
            RectInsets {
                left: 8.0,
                top: 8.0,
                right: 8.0,
                bottom: 0.0,
            },
            Radii::uniform(8.0),
            2,
        );
        assert!(!concave.is_empty());

        let rotated = Surface::tessellate_rotated_rounded_rect(50.0, 50.0, 60.0, 20.0, 4.0, 0.5, 2);
        assert!(!rotated.is_empty());
        assert!(rotated.iter().all(|r| r.width > 0 && r.height > 0));
    }

    #[test]
    fn frame_work_and_first_frame_gate_state_machine_work() {
        let mut conn = WaylandConnection::new(ConnectionPurpose::Primary);
        conn.handle_global(1, WlCompositor::interface().name, 4);

        let mut surface = Surface::new();
        assert!(surface.create_wl_surface(&mut conn));
        surface.set_running(true);
        surface.hold_first_frame_until(Some(Box::new(|| false)));
        surface.on_configure(200, 100);
        assert!(surface.has_frame_work_queued());

        surface.process_queued_frame_work(false);
        assert!(surface.has_render_queued());
        assert!(!surface.should_render_now(false));

        surface.hold_first_frame_until(Some(Box::new(|| true)));
        assert!(surface.should_render_now(false));
        let cb_id = surface.frame_callback_id().expect("frame callback");
        surface.handle_frame_done(cb_id, true);
        assert!(surface.has_frame_work_queued());
        surface.discard_pending_frame_callback();
        surface.destroy_surface(&mut conn);
        assert!(!surface.is_running());
    }
}
