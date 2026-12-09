use std::{
    collections::{HashSet, VecDeque},
    os::fd::IntoRawFd,
};

use wayland_client::{
    backend::ObjectId,
    protocol::{
        wl_callback, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_region, wl_registry,
        wl_seat, wl_shm, wl_subcompositor, wl_surface, wl_touch,
    },
    Dispatch, Proxy, QueueHandle,
};
use wayland_protocols::{
    wp::{
        cursor_shape::v1::client::wp_cursor_shape_device_v1,
        fractional_scale::v1::client::wp_fractional_scale_v1, viewporter::client::wp_viewport,
    },
    xdg::{
        activation::v1::client::xdg_activation_token_v1, shell::client::xdg_wm_base,
        xdg_output::zv1::client::zxdg_output_v1,
    },
};

use super::*;
mod roles;
mod text_input;
use crate::core_wl::{
    surface::{InputRect, SurfaceProtocolCommand},
    wayland_seat::{CursorRequest, SeatCapabilities},
};
pub use roles::RoleEvent;
pub use text_input::TextInputEvent;

#[derive(Default)]
pub struct LiveGlobals {
    pub compositor: Option<WlCompositor>,
    pub seat: Option<WlSeat>,
    pub shm: Option<WlShm>,
    pub subcompositor: Option<WlSubcompositor>,
    pub xdg_output_manager: Option<ZxdgOutputManagerV1>,
    pub xdg_shell: Option<XdgWmBase>,
    pub cursor_shape_manager: Option<WpCursorShapeManagerV1>,
    pub xdg_activation: Option<XdgActivationV1>,
    pub fractional_scale_manager: Option<WpFractionalScaleManagerV1>,
    pub viewporter: Option<WpViewporter>,
    pub text_input_manager: Option<ZwpTextInputManagerV3>,
}

struct Output {
    output: WlOutput,
    xdg: Option<zxdg_output_v1::ZxdgOutputV1>,
}

struct Surface {
    surface: wl_surface::WlSurface,
    viewport: Option<wp_viewport::WpViewport>,
    fractional: Option<wp_fractional_scale_v1::WpFractionalScaleV1>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceEvent {
    Enter(SurfaceId, OutputId),
    Leave(SurfaceId, OutputId),
    PreferredScale(SurfaceId, u32),
    FrameDone(SurfaceId, u64, u32),
}

#[derive(Default)]
pub(super) struct Wire {
    globals: LiveGlobals,
    registry: Option<wl_registry::WlRegistry>,
    output: HashMap<OutputId, Output>,
    surface: HashMap<SurfaceId, Surface>,
    surface_ids: HashMap<ObjectId, SurfaceId>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    touch: Option<wl_touch::WlTouch>,
    cursor: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    frames: HashSet<(SurfaceId, u64)>,
    events: VecDeque<SurfaceEvent>,
    seat_name: Option<u32>,
    roles: roles::Roles,
    text_input: text_input::TextInputWire,
    tokens: VecDeque<(String, String)>,
}

impl WaylandConnection {
    pub fn from_connection(connection: Connection, purpose: ConnectionPurpose) -> Self {
        let mut state = Self::new(purpose);
        state.install_connection(connection);
        state
    }

    pub(super) fn install_connection(&mut self, connection: Connection) {
        let queue = connection.new_event_queue();
        self.wire.registry = Some(connection.display().get_registry(&queue.handle(), ()));
        self.queue = Some(queue);
        self.live_connection = Some(connection);
        self.connected = true;
    }

    pub fn queue_handle(&self) -> Option<QueueHandle<Self>> {
        self.queue.as_ref().map(wayland_client::EventQueue::handle)
    }
    pub fn registry(&self) -> Option<&wl_registry::WlRegistry> {
        self.wire.registry.as_ref()
    }
    pub fn live_globals(&self) -> &LiveGlobals {
        &self.wire.globals
    }
    pub fn live_surface(&self, id: SurfaceId) -> Option<&wl_surface::WlSurface> {
        self.wire.surface.get(&id).map(|entry| &entry.surface)
    }
    pub fn live_output(&self, id: OutputId) -> Option<&WlOutput> {
        self.wire.output.get(&id).map(|entry| &entry.output)
    }
    pub fn live_pointer(&self) -> Option<&wl_pointer::WlPointer> {
        self.wire.pointer.as_ref()
    }
    pub fn take_surface_events(&mut self) -> impl Iterator<Item = SurfaceEvent> + '_ {
        self.wire.events.drain(..)
    }

    pub fn dispatch_pending(&mut self) -> Result<usize, WaylandError> {
        let Some(mut queue) = self.queue.take() else {
            return Ok(0);
        };
        let result = queue
            .dispatch_pending(self)
            .map_err(|error| WaylandError::DispatchFailed(error.to_string()));
        self.queue = Some(queue);
        self.apply_cursor_requests();
        result
    }

    pub fn roundtrip(&mut self) -> Result<usize, WaylandError> {
        let Some(mut queue) = self.queue.take() else {
            return Err(WaylandError::ConnectFailed("no Wayland socket".into()));
        };
        let result = queue
            .roundtrip(self)
            .map_err(|error| WaylandError::DispatchFailed(error.to_string()));
        self.queue = Some(queue);
        self.apply_cursor_requests();
        result
    }

    fn wire_xdg_outputs(&mut self, queue: &QueueHandle<Self>) {
        let Some(manager) = &self.wire.globals.xdg_output_manager else {
            return;
        };
        for out in &mut self.outputs {
            let Some(output) = self.wire.output.get_mut(&out.id) else {
                continue;
            };
            if output.xdg.is_none() {
                let id = *out.xdg_output_id.get_or_insert_with(|| {
                    let id = self.next_id;
                    self.next_id = self.next_id.wrapping_add(1).max(1);
                    XdgOutputId(id)
                });
                output.xdg = Some(manager.get_xdg_output(&output.output, queue, id));
            }
        }
    }

    pub fn take_activation_tokens(&mut self) -> impl Iterator<Item = (String, String)> + '_ {
        self.wire.tokens.drain(..)
    }

    pub(super) fn wire_activation_request(
        &self,
        request: String,
        surface: Option<SurfaceId>,
        activate: bool,
    ) {
        let (Some(manager), Some(queue)) = (&self.wire.globals.xdg_activation, self.queue_handle())
        else {
            return;
        };
        let token = manager.get_activation_token(&queue, (request, surface.filter(|_| activate)));
        if self.seat.last_serial() != 0 {
            if let Some(seat) = &self.wire.globals.seat {
                token.set_serial(self.seat.last_serial(), seat);
            }
        }
        if let Some(surface) = surface.and_then(|id| self.live_surface(id)) {
            token.set_surface(surface);
        }
        token.commit();
    }

    fn apply_cursor_requests(&mut self) {
        for request in self.seat.take_cursor_requests() {
            match request {
                CursorRequest::SetShape { serial, shape } => {
                    if let (Some(cursor), Ok(shape)) = (
                        &self.wire.cursor,
                        wp_cursor_shape_device_v1::Shape::try_from(shape),
                    ) {
                        cursor.set_shape(serial, shape);
                    }
                }
                CursorRequest::Hide { serial } => {
                    if let Some(pointer) = &self.wire.pointer {
                        pointer.set_cursor(serial, None, 0, 0);
                    }
                }
            }
        }
    }

    pub fn wire_surface_commands(
        &mut self,
        commands: impl IntoIterator<Item = SurfaceProtocolCommand>,
    ) -> Result<(), WaylandError> {
        use SurfaceProtocolCommand::*;
        let queue = self
            .queue_handle()
            .ok_or_else(|| WaylandError::ConnectFailed("no Wayland queue".into()))?;
        for command in commands {
            let id = match &command {
                CreateSurface(id)
                | SetBufferScale { surface: id, .. }
                | SetViewportDestination { surface: id, .. }
                | SetViewportSource { surface: id, .. }
                | ClearViewportSource { surface: id }
                | SetInputRegion { surface: id, .. }
                | ClearInputRegion { surface: id }
                | SetOpaqueRegion { surface: id, .. }
                | RequestFrameCallback { surface: id, .. }
                | Commit { surface: id }
                | DestroySurface { surface: id } => *id,
                DestroyFrameCallback {
                    surface,
                    callback_id,
                } => {
                    self.wire.frames.remove(&(*surface, *callback_id));
                    continue;
                }
            };
            if let CreateSurface(_) = command {
                if self.wire.surface.contains_key(&id) {
                    continue;
                }
                let compositor =
                    self.wire.globals.compositor.as_ref().ok_or_else(|| {
                        WaylandError::DispatchFailed("no compositor global".into())
                    })?;
                let surface = compositor.create_surface(&queue, id);
                let viewport = self
                    .wire
                    .globals
                    .viewporter
                    .as_ref()
                    .map(|v| v.get_viewport(&surface, &queue, ()));
                let fractional = self
                    .wire
                    .globals
                    .fractional_scale_manager
                    .as_ref()
                    .map(|f| f.get_fractional_scale(&surface, &queue, id));
                self.wire.surface_ids.insert(surface.id(), id);
                self.wire.surface.insert(
                    id,
                    Surface {
                        surface,
                        viewport,
                        fractional,
                    },
                );
                continue;
            }
            if let DestroySurface { .. } = command {
                if let Some(entry) = self.wire.surface.remove(&id) {
                    self.wire.surface_ids.remove(&entry.surface.id());
                    self.wire.frames.retain(|(surface, _)| *surface != id);
                    if let Some(fractional) = entry.fractional {
                        fractional.destroy();
                    }
                    if let Some(viewport) = entry.viewport {
                        viewport.destroy();
                    }
                    entry.surface.destroy();
                }
                continue;
            }
            let entry =
                self.wire.surface.get(&id).ok_or_else(|| {
                    WaylandError::DispatchFailed(format!("missing surface {}", id.0))
                })?;
            let surface = &entry.surface;
            match command {
                SetBufferScale { scale, .. } if surface.version() >= 3 => {
                    surface.set_buffer_scale(scale.max(1))
                }
                SetViewportDestination { width, height, .. } => {
                    if let Some(viewport) = &entry.viewport {
                        viewport.set_destination(width, height);
                    }
                }
                SetViewportSource {
                    x_fixed,
                    y_fixed,
                    width_fixed,
                    height_fixed,
                    ..
                } => {
                    if let Some(viewport) = &entry.viewport {
                        viewport.set_source(
                            f64::from(x_fixed) / 256.0,
                            f64::from(y_fixed) / 256.0,
                            f64::from(width_fixed) / 256.0,
                            f64::from(height_fixed) / 256.0,
                        );
                    }
                }
                ClearViewportSource { .. } => {
                    if let Some(viewport) = &entry.viewport {
                        viewport.set_source(-1.0, -1.0, -1.0, -1.0);
                    }
                }
                SetInputRegion { rects, .. } => {
                    if let Some(region) = self.make_region(rects, &queue) {
                        surface.set_input_region(Some(&region));
                        region.destroy();
                    }
                }
                ClearInputRegion { .. } => surface.set_input_region(None),
                SetOpaqueRegion { opaque, .. } => {
                    let region = opaque
                        .then(|| {
                            self.make_region(
                                [InputRect {
                                    x: 0,
                                    y: 0,
                                    width: i32::MAX,
                                    height: i32::MAX,
                                }],
                                &queue,
                            )
                        })
                        .flatten();
                    surface.set_opaque_region(region.as_ref());
                    if let Some(region) = region {
                        region.destroy();
                    }
                }
                RequestFrameCallback { callback_id, .. } => {
                    self.wire.frames.insert((id, callback_id));
                    surface.frame(&queue, (id, callback_id));
                }
                Commit { .. } => surface.commit(),
                _ => {}
            }
        }
        self.apply_cursor_requests();
        Ok(())
    }

    fn make_region(
        &self,
        rects: impl IntoIterator<Item = InputRect>,
        queue: &QueueHandle<Self>,
    ) -> Option<wl_region::WlRegion> {
        let region = self
            .wire
            .globals
            .compositor
            .as_ref()?
            .create_region(queue, ());
        for rect in rects
            .into_iter()
            .filter(|rect| rect.width > 0 && rect.height > 0)
        {
            region.add(rect.x, rect.y, rect.width, rect.height);
        }
        Some(region)
    }
}

macro_rules! globals {
    ($($field:ident: $ty:ty => $version:ident),+ $(,)?) => {
        fn bind_one(state: &mut WaylandConnection, registry: &wl_registry::WlRegistry, name: u32, interface: &str, version: u32, queue: &QueueHandle<WaylandConnection>) {
            $(if interface == <$ty>::interface().name {
                if state.wire.globals.$field.is_none() { state.wire.globals.$field = Some(registry.bind::<$ty, _, _>(name, version.min($version).min(<$ty>::interface().version), queue, ())); }
                return;
            })+
        }
    };
}

globals! {
    compositor: WlCompositor => COMPOSITOR_VERSION, shm: WlShm => SHM_VERSION,
    subcompositor: WlSubcompositor => SUBCOMPOSITOR_VERSION, xdg_output_manager: ZxdgOutputManagerV1 => XDG_OUTPUT_MANAGER_VERSION,
    xdg_shell: XdgWmBase => XDG_WM_BASE_VERSION, cursor_shape_manager: WpCursorShapeManagerV1 => CURSOR_SHAPE_MANAGER_VERSION,
    xdg_activation: XdgActivationV1 => XDG_ACTIVATION_VERSION, fractional_scale_manager: WpFractionalScaleManagerV1 => FRACTIONAL_SCALE_MANAGER_VERSION,
    viewporter: WpViewporter => VIEWPORTER_VERSION, text_input_manager: ZwpTextInputManagerV3 => TEXT_INPUT_MANAGER_VERSION,
}

impl Dispatch<wl_registry::WlRegistry, ()> for WaylandConnection {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if version > 0 => {
                if interface == WlSeat::interface().name && state.wire.seat_name.is_some() {
                    return;
                }
                state.handle_global(name, &interface, version);
                if interface == WlOutput::interface().name {
                    if let Some(out) = state.outputs.iter().find(|out| out.name == name) {
                        let output =
                            registry.bind(name, version.min(OUTPUT_VERSION), queue, out.id);
                        state
                            .wire
                            .output
                            .insert(out.id, Output { output, xdg: None });
                    }
                } else if state.purpose == ConnectionPurpose::Primary
                    || interface == WlShm::interface().name
                {
                    if interface == WlSeat::interface().name {
                        state.wire.globals.seat =
                            Some(registry.bind(name, version.min(SEAT_VERSION), queue, ()));
                        state.wire.seat_name = Some(name);
                    } else {
                        bind_one(state, registry, name, &interface, version, queue);
                    }
                }
                state.wire_xdg_outputs(queue);
                if state.wire.cursor.is_none() {
                    if let (Some(manager), Some(pointer)) = (
                        &state.wire.globals.cursor_shape_manager,
                        &state.wire.pointer,
                    ) {
                        state.wire.cursor = Some(manager.get_pointer(pointer, queue, ()));
                    }
                }
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(id) = state
                    .outputs
                    .iter()
                    .find(|out| out.name == name)
                    .map(|out| out.id)
                {
                    if let Some(output) = state.wire.output.remove(&id) {
                        if let Some(xdg) = output.xdg {
                            xdg.destroy();
                        }
                        if output.output.version() >= 3 {
                            output.output.release();
                        }
                    }
                }
                if state.wire.seat_name == Some(name) {
                    state.wire.text_input.release();
                    state.release_input();
                    if let Some(seat) = state
                        .wire
                        .globals
                        .seat
                        .take()
                        .filter(|seat| seat.version() >= 5)
                    {
                        seat.release();
                    }
                    state.wire.seat_name = None;
                    state.globals.seat = None;
                    state.seat.cleanup();
                }
                state.handle_global_remove(name);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, OutputId> for WaylandConnection {
    fn event(
        state: &mut Self,
        proxy: &WlOutput,
        event: wl_output::Event,
        id: &OutputId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !state
            .wire
            .output
            .get(id)
            .is_some_and(|out| out.output == *proxy)
        {
            return;
        }
        match event {
            wl_output::Event::Geometry {
                physical_width,
                physical_height,
                make,
                model,
                transform,
                ..
            } => {
                state.handle_output_geometry(*id, u32::from(transform) as i32);
                state.handle_output_physical_size(*id, physical_width, physical_height);
                if let Some(out) = state.find_output_mut(*id) {
                    out.make = make;
                    out.model = model;
                }
            }
            wl_output::Event::Mode {
                flags,
                width,
                height,
                ..
            } => {
                state.handle_output_mode(*id, flags.into(), width, height);
                if proxy.version() < 2 {
                    state.handle_output_done(*id);
                }
            }
            wl_output::Event::Scale { factor } => state.handle_output_scale(*id, factor),
            wl_output::Event::Done => state.handle_output_done(*id),
            wl_output::Event::Name { name } => state.handle_output_name(*id, &name),
            wl_output::Event::Description { description } => {
                state.handle_output_description(*id, &description)
            }
            _ => {}
        }
    }
}

impl Dispatch<zxdg_output_v1::ZxdgOutputV1, XdgOutputId> for WaylandConnection {
    fn event(
        state: &mut Self,
        proxy: &zxdg_output_v1::ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        id: &XdgOutputId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !state
            .wire
            .output
            .values()
            .any(|out| out.xdg.as_ref() == Some(proxy))
        {
            return;
        }
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => {
                state.handle_xdg_output_logical_position(*id, x, y)
            }
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                state.handle_xdg_output_logical_size(*id, width, height)
            }
            zxdg_output_v1::Event::Done => state.handle_xdg_output_done(*id),
            zxdg_output_v1::Event::Name { name } => {
                if let Some(id) = state.find_output_by_xdg(*id).map(|out| out.id) {
                    state.handle_output_name(id, &name);
                }
            }
            zxdg_output_v1::Event::Description { description } => {
                if let Some(id) = state.find_output_by_xdg(*id).map(|out| out.id) {
                    state.handle_output_description(id, &description);
                }
            }
            _ => {}
        }
    }
}

impl WaylandConnection {
    fn release_input(&mut self) {
        self.set_live_capabilities(SeatCapabilities::empty(), None);
    }

    fn set_live_capabilities(
        &mut self,
        caps: SeatCapabilities,
        create: Option<(&WlSeat, &QueueHandle<Self>)>,
    ) {
        self.seat.handle_seat_capabilities(caps);
        if !self.seat.has_pointer() {
            if let Some(cursor) = self.wire.cursor.take() {
                cursor.destroy();
            }
            if let Some(pointer) = self.wire.pointer.take().filter(|p| p.version() >= 3) {
                pointer.release();
            }
        } else if let Some((seat, queue)) = create {
            let pointer = self
                .wire
                .pointer
                .get_or_insert_with(|| seat.get_pointer(queue, ()));
            if let Some(manager) = &self.wire.globals.cursor_shape_manager {
                self.wire
                    .cursor
                    .get_or_insert_with(|| manager.get_pointer(pointer, queue, ()));
            }
        }
        if !self.seat.has_keyboard() {
            if let Some(keyboard) = self.wire.keyboard.take().filter(|p| p.version() >= 3) {
                keyboard.release();
            }
        } else if let Some((seat, queue)) = create {
            self.wire
                .keyboard
                .get_or_insert_with(|| seat.get_keyboard(queue, ()));
        }
        if !self.seat.has_touch() {
            if let Some(touch) = self.wire.touch.take().filter(|p| p.version() >= 3) {
                touch.release();
            }
        } else if let Some((seat, queue)) = create {
            self.wire
                .touch
                .get_or_insert_with(|| seat.get_touch(queue, ()));
        }
    }
}

impl Dispatch<WlSeat, ()> for WaylandConnection {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if state.wire.globals.seat.as_ref() != Some(seat) {
            return;
        }
        match event {
            wl_seat::Event::Capabilities { capabilities } => state.set_live_capabilities(
                SeatCapabilities::from_bits_truncate(capabilities.into()),
                Some((seat, queue)),
            ),
            wl_seat::Event::Name { name } => state.seat.handle_seat_name(&name),
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for WaylandConnection {
    fn event(
        state: &mut Self,
        pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.wire.pointer.as_ref() != Some(pointer) {
            return;
        }
        use wl_pointer::Event::*;
        match event {
            Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                if let Some(id) = state.wire.surface_ids.get(&surface.id()) {
                    state
                        .seat
                        .handle_pointer_enter(serial, *id, surface_x, surface_y);
                }
            }
            Leave { serial, surface } => {
                if let Some(id) = state.wire.surface_ids.get(&surface.id()) {
                    state.seat.handle_pointer_leave(serial, *id);
                }
            }
            Motion {
                time,
                surface_x,
                surface_y,
            } => state.seat.handle_pointer_motion(time, surface_x, surface_y),
            Button {
                serial,
                time,
                button,
                state: button_state,
            } => state
                .seat
                .handle_pointer_button(serial, time, button, button_state.into()),
            Axis { time, axis, value } => {
                state.seat.handle_pointer_axis(time, axis.into(), value);
                if pointer.version() < 5 {
                    state.seat.handle_pointer_frame();
                }
            }
            AxisSource { axis_source } => state.seat.handle_pointer_axis_source(axis_source.into()),
            AxisStop { time, axis } => state.seat.handle_pointer_axis_stop(time, axis.into()),
            AxisDiscrete { axis, discrete } => state
                .seat
                .handle_pointer_axis_discrete(axis.into(), discrete),
            AxisValue120 { axis, value120 } => state
                .seat
                .handle_pointer_axis_value120(axis.into(), value120),
            Frame => state.seat.handle_pointer_frame(),
            _ => {}
        }
        if let Some(output) = state
            .seat
            .last_pointer_surface()
            .and_then(|surface| state.output_for_surface(surface))
        {
            state.last_pointer_output = Some(output);
            state.last_pointer_output_at = Some(Instant::now());
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for WaylandConnection {
    fn event(
        state: &mut Self,
        proxy: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.wire.keyboard.as_ref() != Some(proxy) {
            return;
        }
        use wl_keyboard::Event::*;
        match event {
            Keymap { format, fd, size } => {
                state.seat.handle_keyboard_keymap_fd(
                    format.into(),
                    fd.into_raw_fd(),
                    size as usize,
                );
            }
            Enter {
                serial, surface, ..
            } => {
                if let Some(id) = state.wire.surface_ids.get(&surface.id()) {
                    state.seat.handle_keyboard_enter(serial, *id);
                }
            }
            Leave { serial, surface } => {
                if let Some(id) = state.wire.surface_ids.get(&surface.id()) {
                    state.seat.handle_keyboard_leave(serial, *id);
                }
            }
            Key {
                serial,
                time,
                key,
                state: key_state,
            } => state
                .seat
                .handle_keyboard_key(serial, time, key, key_state.into()),
            Modifiers {
                serial,
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            } => state.seat.handle_keyboard_modifiers(
                serial,
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            ),
            RepeatInfo { rate, delay } => state.seat.handle_keyboard_repeat_info(rate, delay),
            _ => {}
        }
    }
}

impl Dispatch<wl_touch::WlTouch, ()> for WaylandConnection {
    fn event(
        state: &mut Self,
        proxy: &wl_touch::WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.wire.touch.as_ref() != Some(proxy) {
            return;
        }
        use wl_touch::Event::*;
        match event {
            Down {
                serial,
                time,
                surface,
                id,
                x,
                y,
            } => {
                if let Some(surface) = state.wire.surface_ids.get(&surface.id()) {
                    state
                        .seat
                        .handle_touch_down(serial, time, *surface, id, x, y);
                }
            }
            Up { serial, time, id } => state.seat.handle_touch_up(serial, time, id),
            Motion { time, id, x, y } => state.seat.handle_touch_motion(time, id, x, y),
            Frame => state.seat.handle_touch_frame(),
            Cancel => state.seat.handle_touch_cancel(),
            _ => {}
        }
    }
}

impl Dispatch<wl_surface::WlSurface, SurfaceId> for WaylandConnection {
    fn event(
        state: &mut Self,
        surface: &wl_surface::WlSurface,
        event: wl_surface::Event,
        id: &SurfaceId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !state
            .wire
            .surface
            .get(id)
            .is_some_and(|entry| entry.surface == *surface)
        {
            return;
        }
        let (output, enter) = match event {
            wl_surface::Event::Enter { output } => (output, true),
            wl_surface::Event::Leave { output } => (output, false),
            _ => return,
        };
        if let Some(out) = state
            .wire
            .output
            .iter()
            .find_map(|(id, data)| (data.output == output).then_some(*id))
        {
            if enter {
                state.notify_surface_output_enter(*id, out);
                state.wire.events.push_back(SurfaceEvent::Enter(*id, out));
            } else {
                state.notify_surface_output_leave(*id, out);
                state.wire.events.push_back(SurfaceEvent::Leave(*id, out));
            }
        }
    }
}

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, SurfaceId> for WaylandConnection {
    fn event(
        state: &mut Self,
        proxy: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        id: &SurfaceId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !state
            .wire
            .surface
            .get(id)
            .is_some_and(|entry| entry.fractional.as_ref() == Some(proxy))
        {
            return;
        }
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            if scale == 0 {
                return;
            }
            state
                .wire
                .events
                .push_back(SurfaceEvent::PreferredScale(*id, scale));
        }
    }
}

impl Dispatch<wl_callback::WlCallback, (SurfaceId, u64)> for WaylandConnection {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        data: &(SurfaceId, u64),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { callback_data } = event {
            if state.wire.frames.remove(data) {
                state
                    .wire
                    .events
                    .push_back(SurfaceEvent::FrameDone(data.0, data.1, callback_data));
            }
        }
    }
}

impl Dispatch<XdgWmBase, ()> for WaylandConnection {
    fn event(
        _: &mut Self,
        proxy: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            proxy.pong(serial);
        }
    }
}

impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, (String, Option<SurfaceId>)>
    for WaylandConnection
{
    fn event(
        state: &mut Self,
        proxy: &xdg_activation_token_v1::XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        data: &(String, Option<SurfaceId>),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            proxy.destroy();
            if let Some((manager, surface)) = state
                .wire
                .globals
                .xdg_activation
                .as_ref()
                .zip(data.1.and_then(|id| state.live_surface(id)))
            {
                manager.activate(token, surface);
            } else if data.1.is_none() {
                state.wire.tokens.push_back((data.0.clone(), token));
            }
        }
    }
}

wayland_client::delegate_noop!(WaylandConnection: ignore wl_compositor::WlCompositor);
wayland_client::delegate_noop!(WaylandConnection: ignore wl_shm::WlShm);
wayland_client::delegate_noop!(WaylandConnection: ignore wl_subcompositor::WlSubcompositor);
wayland_client::delegate_noop!(WaylandConnection: ignore wl_region::WlRegion);
wayland_client::delegate_noop!(WaylandConnection: ignore ZxdgOutputManagerV1);
wayland_client::delegate_noop!(WaylandConnection: ignore WpCursorShapeManagerV1);
wayland_client::delegate_noop!(WaylandConnection: ignore wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);
wayland_client::delegate_noop!(WaylandConnection: ignore WpFractionalScaleManagerV1);
wayland_client::delegate_noop!(WaylandConnection: ignore WpViewporter);
wayland_client::delegate_noop!(WaylandConnection: ignore wp_viewport::WpViewport);
wayland_client::delegate_noop!(WaylandConnection: ignore XdgActivationV1);
wayland_client::delegate_noop!(WaylandConnection: ignore ZwpTextInputManagerV3);
