use std::fs::File;
use std::os::fd::RawFd;
use std::time::{Duration, Instant};

use bitflags::bitflags;
use kaze_core::core::input::key_modifiers::{ALT, CTRL, SHIFT, SUPER};
use kaze_core::core::input::shortcut_keysym::{latin_shortcut_keysym, Keymap as ShortcutKeymap};
use memmap2::MmapOptions;
use wayland_client::protocol::wl_keyboard::KeymapFormat;
use wayland_client::protocol::wl_pointer::AxisSource;
use wayland_client::protocol::wl_seat::Capability;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape as CursorShape;
use xkbcommon::xkb::{self, Keycode, Keysym};
use xkeysym::key;

use crate::core_wl::wayland_connection::{SeatId, SurfaceId};

pub const BTN_LEFT: u32 = 0x110;
pub const AXIS_VALUE120_PER_STEP: f32 = 120.0;
pub const LEGACY_WHEEL_AXIS_UNITS_PER_STEP: f64 = 15.0;
pub const WL_POINTER_BUTTON_RELEASED: u32 = 0;
pub const WL_POINTER_BUTTON_PRESSED: u32 = 1;
pub const WL_KEYBOARD_KEY_RELEASED: u32 = 0;
pub const WL_KEYBOARD_KEY_PRESSED: u32 = 1;

bitflags! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct SeatCapabilities: u32 {
        const POINTER = Capability::Pointer.bits();
        const KEYBOARD = Capability::Keyboard.bits();
        const TOUCH = Capability::Touch.bits();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerEventType {
    Enter,
    Leave,
    Motion,
    Button,
    Axis,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointerEvent {
    pub event_type: PointerEventType,
    pub serial: u32,
    pub surface: Option<SurfaceId>,
    pub sx: f64,
    pub sy: f64,
    pub time: u32,
    pub button: u32,
    pub pressed: bool,
    pub axis: u32,
    pub axis_source: u32,
    pub axis_value: f64,
    pub axis_discrete: i32,
    pub axis_value120: i32,
    pub axis_lines: f32,
    pub axis_gesture_serial: u32,
    pub axis_stop: bool,
    pub touch: bool,
}

impl PointerEvent {
    pub fn new(event_type: PointerEventType) -> Self {
        Self {
            event_type,
            serial: 0,
            surface: None,
            sx: 0.0,
            sy: 0.0,
            time: 0,
            button: 0,
            pressed: false,
            axis: 0,
            axis_source: 0,
            axis_value: 0.0,
            axis_discrete: 0,
            axis_value120: 0,
            axis_lines: 0.0,
            axis_gesture_serial: 0,
            axis_stop: false,
            touch: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyboardEvent {
    pub sym: u32,
    pub utf32: u32,
    pub key: u32,
    pub modifiers: u32,
    pub pressed: bool,
    pub preedit: bool,
    pub repeat: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputSource {
    #[default]
    None,
    Pointer,
    Keyboard,
    Touch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LockKeysState {
    pub caps_lock: bool,
    pub num_lock: bool,
    pub scroll_lock: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorRequest {
    SetShape { serial: u32, shape: u32 },
    Hide { serial: u32 },
}

#[derive(Clone, Copy, Debug, Default)]
struct AxisDetent {
    valid: bool,
    discrete: i32,
    value120: i32,
    lines: f32,
}

struct XkbShortcutKeymap<'a>(&'a xkb::Keymap);

impl ShortcutKeymap for XkbShortcutKeymap<'_> {
    fn num_layouts_for_key(&self, keycode: u32) -> u32 {
        self.0.num_layouts_for_key(Keycode::new(keycode))
    }

    fn keysyms_by_level(&self, keycode: u32, layout: u32, level: u32) -> &[u32] {
        let syms = self
            .0
            .key_get_syms_by_level(Keycode::new(keycode), layout, level);
        let ptr = syms.as_ptr().cast::<u32>();
        unsafe { std::slice::from_raw_parts(ptr, syms.len()) }
    }
}

pub type PointerEventCallback = Box<dyn FnMut(&PointerEvent)>;
pub type KeyboardEventCallback = Box<dyn FnMut(&KeyboardEvent)>;
pub type KeyboardFocusCallback = Box<dyn FnMut(Option<SurfaceId>, bool)>;
pub type KeyboardModifiersCallback = Box<dyn FnMut(u32)>;
pub type LockKeysChangeCallback = Box<dyn FnMut()>;
pub type KeyboardLayoutChangeCallback = Box<dyn FnMut()>;

pub struct WaylandSeat {
    seat_id: Option<SeatId>,
    seat_name: String,
    capabilities: SeatCapabilities,
    pointer_bound: bool,
    keyboard_bound: bool,
    touch_bound: bool,
    cursor_shape_manager_available: bool,
    cursor_shape_device_bound: bool,
    cursor_requests: Vec<CursorRequest>,

    pointer_event_callback: Option<PointerEventCallback>,
    pending_pointer_events: Vec<PointerEvent>,
    pending_axis_source: u32,
    pending_axis_detents: [AxisDetent; 2],
    pending_axis_stop: [bool; 2],
    axis_gesture_serial: [u32; 2],
    last_pointer_surface: Option<SurfaceId>,
    pointer_enter_serial: u32,
    last_cursor_shape: u32,
    last_cursor_shape_serial: u32,
    last_pointer_x: f64,
    last_pointer_y: f64,
    has_pointer_position: bool,
    last_keyboard_surface: Option<SurfaceId>,

    active_touch_id: Option<i32>,
    touch_surface: Option<SurfaceId>,
    pending_touch_events: Vec<PointerEvent>,

    last_serial: u32,
    last_input_source: InputSource,

    xkb_context: Option<xkb::Context>,
    xkb_keymap: Option<xkb::Keymap>,
    xkb_state: Option<xkb::State>,
    xkb_keymap_data: Vec<u8>,
    compose_table: Option<xkb::compose::Table>,
    compose_state: Option<xkb::compose::State>,

    keyboard_event_callback: Option<KeyboardEventCallback>,
    keyboard_focus_callback: Option<KeyboardFocusCallback>,
    keyboard_modifiers_callback: Option<KeyboardModifiersCallback>,
    lock_keys_change_callback: Option<LockKeysChangeCallback>,
    last_lock_keys_state: LockKeysState,
    keyboard_layout_change_callback: Option<KeyboardLayoutChangeCallback>,
    last_layout_name: String,

    last_user_activity: Instant,
    repeat_rate: i32,
    repeat_delay_ms: i32,
    repeat_key: KeyboardEvent,
    repeat_active: bool,
    repeat_in_delay: bool,
    repeat_next_fire: Instant,
}

impl Default for WaylandSeat {
    fn default() -> Self {
        Self::new()
    }
}

impl WaylandSeat {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            seat_id: None,
            seat_name: String::new(),
            capabilities: SeatCapabilities::empty(),
            pointer_bound: false,
            keyboard_bound: false,
            touch_bound: false,
            cursor_shape_manager_available: false,
            cursor_shape_device_bound: false,
            cursor_requests: Vec::new(),
            pointer_event_callback: None,
            pending_pointer_events: Vec::new(),
            pending_axis_source: 0,
            pending_axis_detents: [AxisDetent::default(); 2],
            pending_axis_stop: [false; 2],
            axis_gesture_serial: [0; 2],
            last_pointer_surface: None,
            pointer_enter_serial: 0,
            last_cursor_shape: 0,
            last_cursor_shape_serial: 0,
            last_pointer_x: 0.0,
            last_pointer_y: 0.0,
            has_pointer_position: false,
            last_keyboard_surface: None,
            active_touch_id: None,
            touch_surface: None,
            pending_touch_events: Vec::new(),
            last_serial: 0,
            last_input_source: InputSource::None,
            xkb_context: None,
            xkb_keymap: None,
            xkb_state: None,
            xkb_keymap_data: Vec::new(),
            compose_table: None,
            compose_state: None,
            keyboard_event_callback: None,
            keyboard_focus_callback: None,
            keyboard_modifiers_callback: None,
            lock_keys_change_callback: None,
            last_lock_keys_state: LockKeysState::default(),
            keyboard_layout_change_callback: None,
            last_layout_name: String::new(),
            last_user_activity: now,
            repeat_rate: 0,
            repeat_delay_ms: 0,
            repeat_key: KeyboardEvent::default(),
            repeat_active: false,
            repeat_in_delay: false,
            repeat_next_fire: now,
        }
    }

    pub fn bind(&mut self, seat_id: SeatId) {
        self.seat_id = Some(seat_id);
        self.last_user_activity = Instant::now();
    }

    pub fn set_cursor_shape_manager(&mut self, available: bool) {
        self.cursor_shape_manager_available = available;
        if available && self.pointer_bound {
            self.cursor_shape_device_bound = true;
        } else if !available {
            self.cursor_shape_device_bound = false;
        }
    }

    pub fn set_pointer_event_callback(&mut self, callback: Option<PointerEventCallback>) {
        self.pointer_event_callback = callback;
    }

    pub fn set_keyboard_event_callback(&mut self, callback: Option<KeyboardEventCallback>) {
        self.keyboard_event_callback = callback;
    }

    pub fn set_keyboard_focus_callback(&mut self, callback: Option<KeyboardFocusCallback>) {
        self.keyboard_focus_callback = callback;
    }

    pub fn set_keyboard_modifiers_callback(&mut self, callback: Option<KeyboardModifiersCallback>) {
        self.keyboard_modifiers_callback = callback;
    }

    pub fn set_lock_keys_change_callback(&mut self, callback: Option<LockKeysChangeCallback>) {
        self.lock_keys_change_callback = callback;
    }

    pub fn set_keyboard_layout_change_callback(
        &mut self,
        callback: Option<KeyboardLayoutChangeCallback>,
    ) {
        self.keyboard_layout_change_callback = callback;
    }

    pub fn take_cursor_requests(&mut self) -> Vec<CursorRequest> {
        std::mem::take(&mut self.cursor_requests)
    }

    pub fn set_cursor_shape(&mut self, serial: u32, shape: u32) {
        if !self.cursor_shape_device_bound {
            return;
        }
        let effective_serial = if self.pointer_enter_serial != 0 {
            self.pointer_enter_serial
        } else {
            serial
        };
        if effective_serial == 0 {
            return;
        }
        if effective_serial == self.last_cursor_shape_serial && shape == self.last_cursor_shape {
            return;
        }
        self.last_cursor_shape_serial = effective_serial;
        self.last_cursor_shape = shape;
        self.cursor_requests.push(CursorRequest::SetShape {
            serial: effective_serial,
            shape,
        });
    }

    pub fn hide_cursor(&mut self, serial: u32) {
        if !self.pointer_bound {
            return;
        }
        let effective_serial = if self.pointer_enter_serial != 0 {
            self.pointer_enter_serial
        } else {
            serial
        };
        if effective_serial == 0 {
            return;
        }
        self.last_cursor_shape_serial = effective_serial;
        self.last_cursor_shape = 0;
        self.cursor_requests.push(CursorRequest::Hide {
            serial: effective_serial,
        });
    }

    pub fn forget_surface(&mut self, surface: SurfaceId) {
        if self.last_pointer_surface == Some(surface) {
            if self.cursor_shape_device_bound && self.pointer_enter_serial != 0 {
                self.cursor_requests.push(CursorRequest::SetShape {
                    serial: self.pointer_enter_serial,
                    shape: CursorShape::Default as u32,
                });
            }
            self.last_pointer_surface = None;
            self.pointer_enter_serial = 0;
            self.last_cursor_shape = 0;
            self.last_cursor_shape_serial = 0;
            self.has_pointer_position = false;
        }
        if self.last_keyboard_surface == Some(surface) {
            self.last_keyboard_surface = None;
            self.repeat_active = false;
        }
        self.pending_pointer_events
            .retain(|ev| ev.surface != Some(surface));
        if self.touch_surface == Some(surface) {
            self.touch_surface = None;
            self.active_touch_id = None;
        }
        self.pending_touch_events
            .retain(|ev| ev.surface != Some(surface));
    }

    pub fn cleanup(&mut self) {
        self.cursor_shape_device_bound = false;
        self.pointer_bound = false;
        self.cursor_shape_manager_available = false;
        self.touch_bound = false;
        self.active_touch_id = None;
        self.touch_surface = None;
        self.pending_touch_events.clear();
        self.pending_pointer_events.clear();
        self.compose_state = None;
        self.compose_table = None;
        self.xkb_state = None;
        self.xkb_keymap = None;
        self.xkb_keymap_data.clear();
        self.xkb_context = None;
        self.keyboard_bound = false;
        self.repeat_active = false;
        self.seat_id = None;
        self.capabilities = SeatCapabilities::empty();
    }

    pub fn seat_id(&self) -> Option<SeatId> {
        self.seat_id
    }

    pub fn seat_name(&self) -> &str {
        &self.seat_name
    }

    pub fn capabilities(&self) -> SeatCapabilities {
        self.capabilities
    }

    pub fn has_pointer(&self) -> bool {
        self.pointer_bound
    }

    pub fn has_keyboard(&self) -> bool {
        self.keyboard_bound
    }

    pub fn has_touch(&self) -> bool {
        self.touch_bound
    }

    pub fn last_serial(&self) -> u32 {
        self.last_serial
    }

    pub fn last_pointer_surface(&self) -> Option<SurfaceId> {
        self.last_pointer_surface
    }

    pub fn last_keyboard_surface(&self) -> Option<SurfaceId> {
        self.last_keyboard_surface
    }

    pub fn has_pointer_position(&self) -> bool {
        self.has_pointer_position
    }

    pub fn last_pointer_x(&self) -> f64 {
        self.last_pointer_x
    }

    pub fn last_pointer_y(&self) -> f64 {
        self.last_pointer_y
    }

    pub fn last_input_source(&self) -> InputSource {
        self.last_input_source
    }

    pub fn user_idle_seconds(&self) -> f64 {
        self.last_user_activity.elapsed().as_secs_f64().max(0.0)
    }

    pub fn handle_seat_capabilities(&mut self, caps: SeatCapabilities) {
        self.capabilities = caps;
        let has_keyboard = caps.contains(SeatCapabilities::KEYBOARD);
        if has_keyboard && !self.keyboard_bound {
            if self.xkb_context.is_none() {
                self.xkb_context = Some(xkb::Context::new(xkb::CONTEXT_NO_FLAGS));
            }
            self.keyboard_bound = true;
        } else if !has_keyboard && self.keyboard_bound {
            self.keyboard_bound = false;
            self.repeat_active = false;
        }

        let has_pointer = caps.contains(SeatCapabilities::POINTER);
        if has_pointer && !self.pointer_bound {
            self.pointer_bound = true;
            if self.cursor_shape_manager_available {
                self.cursor_shape_device_bound = true;
            }
        } else if !has_pointer && self.pointer_bound {
            self.cursor_shape_device_bound = false;
            self.pointer_bound = false;
        }

        let has_touch = caps.contains(SeatCapabilities::TOUCH);
        if has_touch && !self.touch_bound {
            self.touch_bound = true;
        } else if !has_touch && self.touch_bound {
            self.touch_bound = false;
            self.active_touch_id = None;
            self.touch_surface = None;
            self.pending_touch_events.clear();
        }
    }

    pub fn handle_seat_name(&mut self, name: &str) {
        self.seat_name = name.to_owned();
    }

    pub fn handle_pointer_enter(&mut self, serial: u32, surface: SurfaceId, sx: f64, sy: f64) {
        self.last_serial = serial;
        self.last_input_source = InputSource::Pointer;
        self.last_pointer_surface = Some(surface);
        self.pointer_enter_serial = serial;
        self.last_pointer_x = sx;
        self.last_pointer_y = sy;
        self.has_pointer_position = true;
        let mut ev = PointerEvent::new(PointerEventType::Enter);
        ev.serial = serial;
        ev.surface = Some(surface);
        ev.sx = sx;
        ev.sy = sy;
        self.pending_pointer_events.push(ev);
    }

    pub fn handle_pointer_leave(&mut self, serial: u32, surface: SurfaceId) {
        if self.cursor_shape_device_bound
            && self.pointer_enter_serial != 0
            && self.last_pointer_surface == Some(surface)
        {
            self.cursor_requests.push(CursorRequest::SetShape {
                serial: self.pointer_enter_serial,
                shape: CursorShape::Default as u32,
            });
        }
        self.last_serial = serial;
        self.last_input_source = InputSource::Pointer;
        self.last_pointer_surface = Some(surface);
        self.pointer_enter_serial = 0;
        self.last_cursor_shape = 0;
        self.last_cursor_shape_serial = 0;
        self.has_pointer_position = false;
        let mut ev = PointerEvent::new(PointerEventType::Leave);
        ev.serial = serial;
        ev.surface = Some(surface);
        self.pending_pointer_events.push(ev);
    }

    pub fn handle_pointer_motion(&mut self, time: u32, sx: f64, sy: f64) {
        self.last_pointer_x = sx;
        self.last_pointer_y = sy;
        self.has_pointer_position = true;
        let mut ev = PointerEvent::new(PointerEventType::Motion);
        ev.surface = self.last_pointer_surface;
        ev.sx = sx;
        ev.sy = sy;
        ev.time = time;
        self.pending_pointer_events.push(ev);
    }

    pub fn handle_pointer_button(&mut self, serial: u32, time: u32, button: u32, state: u32) {
        self.last_serial = serial;
        self.last_input_source = InputSource::Pointer;
        if state == WL_POINTER_BUTTON_PRESSED {
            if let Some(compose) = &mut self.compose_state {
                compose.reset();
            }
        }
        let mut ev = PointerEvent::new(PointerEventType::Button);
        ev.serial = serial;
        ev.surface = self.last_pointer_surface;
        ev.sx = if self.has_pointer_position {
            self.last_pointer_x
        } else {
            0.0
        };
        ev.sy = if self.has_pointer_position {
            self.last_pointer_y
        } else {
            0.0
        };
        ev.time = time;
        ev.button = button;
        ev.pressed = state == WL_POINTER_BUTTON_PRESSED;
        self.pending_pointer_events.push(ev);
    }

    pub fn handle_pointer_axis(&mut self, time: u32, axis: u32, value: f64) {
        let mut ev = PointerEvent::new(PointerEventType::Axis);
        ev.surface = self.last_pointer_surface;
        ev.sx = if self.has_pointer_position {
            self.last_pointer_x
        } else {
            0.0
        };
        ev.sy = if self.has_pointer_position {
            self.last_pointer_y
        } else {
            0.0
        };
        ev.time = time;
        ev.axis = axis;
        ev.axis_source = self.pending_axis_source;
        ev.axis_value = value;
        if let Some(&gesture) = self.axis_gesture_serial.get(axis as usize) {
            ev.axis_gesture_serial = gesture;
        }
        if let Some(detent) = self.pending_axis_detents.get_mut(axis as usize) {
            if detent.valid {
                ev.axis_discrete = detent.discrete;
                ev.axis_value120 = detent.value120;
                ev.axis_lines = detent.lines;
                *detent = AxisDetent::default();
            }
        }
        self.pending_pointer_events.push(ev);
    }

    pub fn handle_pointer_axis_source(&mut self, axis_source: u32) {
        self.pending_axis_source = axis_source;
    }

    pub fn handle_pointer_axis_stop(&mut self, _time: u32, axis: u32) {
        if let Some(slot) = self.axis_gesture_serial.get_mut(axis as usize) {
            *slot = slot.wrapping_add(1);
        }
        if let Some(stop) = self.pending_axis_stop.get_mut(axis as usize) {
            *stop = true;
        }
    }

    pub fn handle_pointer_axis_discrete(&mut self, axis: u32, discrete: i32) {
        if let Some(detent) = self.pending_axis_detents.get_mut(axis as usize) {
            detent.valid = true;
            detent.discrete = discrete;
            if detent.lines == 0.0 {
                detent.lines = discrete as f32;
            }
        }
    }

    pub fn handle_pointer_axis_value120(&mut self, axis: u32, value120: i32) {
        if let Some(detent) = self.pending_axis_detents.get_mut(axis as usize) {
            detent.valid = true;
            detent.value120 = value120;
            detent.lines = value120 as f32 / AXIS_VALUE120_PER_STEP;
        }
    }

    pub fn handle_pointer_frame(&mut self) {
        let mut events = std::mem::take(&mut self.pending_pointer_events);
        let axis_source = self.pending_axis_source;
        let axis_stop = self.pending_axis_stop;
        self.pending_axis_source = 0;
        self.pending_axis_detents = [AxisDetent::default(); 2];
        self.pending_axis_stop = [false; 2];

        for (axis_idx, stopped) in axis_stop.into_iter().enumerate() {
            if !stopped {
                continue;
            }
            let axis = axis_idx as u32;
            if let Some(last_ev) = events
                .iter_mut()
                .rev()
                .find(|ev| ev.event_type == PointerEventType::Axis && ev.axis == axis)
            {
                last_ev.axis_stop = true;
            } else {
                let mut ev = PointerEvent::new(PointerEventType::Axis);
                ev.surface = self.last_pointer_surface;
                ev.sx = if self.has_pointer_position {
                    self.last_pointer_x
                } else {
                    0.0
                };
                ev.sy = if self.has_pointer_position {
                    self.last_pointer_y
                } else {
                    0.0
                };
                ev.axis = axis;
                ev.axis_source = axis_source;
                ev.axis_gesture_serial =
                    self.axis_gesture_serial.get(axis_idx).copied().unwrap_or(0);
                ev.axis_stop = true;
                events.push(ev);
            }
        }

        let mut callback = self.pointer_event_callback.take();
        if let Some(cb) = &mut callback {
            for ev in &mut events {
                if ev.event_type == PointerEventType::Axis
                    && ev.axis_lines == 0.0
                    && (ev.axis_source == AxisSource::Wheel as u32
                        || ev.axis_source == AxisSource::WheelTilt as u32)
                    && ev.axis_value != 0.0
                {
                    ev.axis_lines = (ev.axis_value / LEGACY_WHEEL_AXIS_UNITS_PER_STEP) as f32;
                }
                if !matches!(ev.event_type, PointerEventType::Leave) {
                    self.bump_user_activity();
                }
                cb(ev);
            }
        }
        if self.pointer_event_callback.is_none() {
            self.pointer_event_callback = callback;
        }
    }

    pub fn handle_touch_down(
        &mut self,
        serial: u32,
        time: u32,
        surface: SurfaceId,
        id: i32,
        x: f64,
        y: f64,
    ) {
        if self.active_touch_id.is_some() {
            return;
        }
        if let Some(compose) = &mut self.compose_state {
            compose.reset();
        }
        self.active_touch_id = Some(id);
        self.touch_surface = Some(surface);
        self.last_pointer_surface = Some(surface);
        self.last_pointer_x = x;
        self.last_pointer_y = y;
        self.has_pointer_position = true;
        self.last_serial = serial;
        self.last_input_source = InputSource::Touch;

        let mut enter = PointerEvent::new(PointerEventType::Enter);
        enter.serial = serial;
        enter.surface = Some(surface);
        enter.sx = x;
        enter.sy = y;
        enter.time = time;
        enter.touch = true;
        self.pending_touch_events.push(enter);

        let mut down = PointerEvent::new(PointerEventType::Button);
        down.serial = serial;
        down.surface = Some(surface);
        down.sx = x;
        down.sy = y;
        down.time = time;
        down.button = BTN_LEFT;
        down.pressed = true;
        down.touch = true;
        self.pending_touch_events.push(down);
    }

    pub fn handle_touch_up(&mut self, serial: u32, time: u32, id: i32) {
        if self.active_touch_id != Some(id) {
            return;
        }
        self.last_serial = serial;
        let surface = self.touch_surface;

        let mut up = PointerEvent::new(PointerEventType::Button);
        up.serial = serial;
        up.surface = surface;
        up.sx = self.last_pointer_x;
        up.sy = self.last_pointer_y;
        up.time = time;
        up.button = BTN_LEFT;
        up.pressed = false;
        up.touch = true;
        self.pending_touch_events.push(up);

        let mut leave = PointerEvent::new(PointerEventType::Leave);
        leave.serial = serial;
        leave.surface = surface;
        leave.touch = true;
        self.pending_touch_events.push(leave);

        self.active_touch_id = None;
        self.touch_surface = None;
        self.last_pointer_surface = None;
        self.has_pointer_position = false;
    }

    pub fn handle_touch_motion(&mut self, time: u32, id: i32, x: f64, y: f64) {
        if self.active_touch_id != Some(id) {
            return;
        }
        self.last_pointer_x = x;
        self.last_pointer_y = y;
        let mut motion = PointerEvent::new(PointerEventType::Motion);
        motion.surface = self.touch_surface;
        motion.sx = x;
        motion.sy = y;
        motion.time = time;
        motion.touch = true;
        self.pending_touch_events.push(motion);
    }

    pub fn handle_touch_frame(&mut self) {
        let events = std::mem::take(&mut self.pending_touch_events);
        let mut callback = self.pointer_event_callback.take();
        if let Some(cb) = &mut callback {
            for ev in &events {
                if !matches!(ev.event_type, PointerEventType::Leave) {
                    self.bump_user_activity();
                }
                cb(ev);
            }
        }
        if self.pointer_event_callback.is_none() {
            self.pointer_event_callback = callback;
        }
    }

    pub fn handle_touch_cancel(&mut self) {
        if self.active_touch_id.is_none() {
            return;
        }
        let surface = self.touch_surface;
        self.active_touch_id = None;
        self.touch_surface = None;
        self.last_pointer_surface = None;
        self.has_pointer_position = false;
        self.pending_touch_events.clear();

        let mut callback = self.pointer_event_callback.take();
        if let Some(cb) = &mut callback {
            self.bump_user_activity();
            let mut leave = PointerEvent::new(PointerEventType::Leave);
            leave.surface = surface;
            leave.touch = true;
            cb(&leave);
        }
        if self.pointer_event_callback.is_none() {
            self.pointer_event_callback = callback;
        }
    }

    pub fn handle_keyboard_keymap_fd(&mut self, format: u32, fd: RawFd, size: usize) -> bool {
        if fd < 0 || format != KeymapFormat::XkbV1 as u32 || size == 0 || size > 16 * 1024 * 1024 {
            if fd >= 0 {
                unsafe {
                    libc::close(fd);
                }
            }
            return false;
        }
        let file = unsafe { <File as std::os::fd::FromRawFd>::from_raw_fd(fd) };
        let Ok(metadata) = file.metadata() else {
            return false;
        };
        if metadata.len() < size as u64 {
            return false;
        }
        let Ok(mmap) = (unsafe { MmapOptions::new().len(size).map_copy_read_only(&file) }) else {
            return false;
        };
        self.load_keymap_bytes(&mmap)
    }

    pub fn load_keymap_bytes(&mut self, bytes: &[u8]) -> bool {
        if bytes == self.xkb_keymap_data.as_slice() && self.xkb_keymap.is_some() {
            return true;
        }
        let trimmed = bytes.split(|&b| b == 0).next().unwrap_or(bytes);
        let Ok(text) = std::str::from_utf8(trimmed) else {
            return false;
        };
        if self.xkb_context.is_none() {
            self.xkb_context = Some(xkb::Context::new(xkb::CONTEXT_NO_FLAGS));
        }
        let Some(ctx) = &self.xkb_context else {
            return false;
        };
        let Some(keymap) = xkb::Keymap::new_from_string(
            ctx,
            text.to_owned(),
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        ) else {
            return false;
        };
        self.install_keymap(keymap, bytes.to_vec());
        true
    }

    pub fn load_keymap_from_names(
        &mut self,
        rules: &str,
        model: &str,
        layout: &str,
        variant: &str,
        options: Option<String>,
    ) -> bool {
        if self.xkb_context.is_none() {
            self.xkb_context = Some(xkb::Context::new(xkb::CONTEXT_NO_FLAGS));
        }
        let Some(ctx) = &self.xkb_context else {
            return false;
        };
        let Some(keymap) = xkb::Keymap::new_from_names(
            ctx,
            rules,
            model,
            layout,
            variant,
            options,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        ) else {
            return false;
        };
        let data = keymap
            .get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
            .into_bytes();
        self.install_keymap(keymap, data);
        true
    }

    pub fn load_compose_table_from_buffer(&mut self, buffer: &[u8], locale: &str) -> bool {
        if self.xkb_context.is_none() {
            self.xkb_context = Some(xkb::Context::new(xkb::CONTEXT_NO_FLAGS));
        }
        let Some(ctx) = &self.xkb_context else {
            return false;
        };
        let Ok(table) = xkb::compose::Table::new_from_buffer(
            ctx,
            buffer,
            locale,
            xkb::compose::FORMAT_TEXT_V1,
            xkb::compose::COMPILE_NO_FLAGS,
        ) else {
            return false;
        };
        let state = xkb::compose::State::new(&table, xkb::compose::STATE_NO_FLAGS);
        self.compose_table = Some(table);
        self.compose_state = Some(state);
        true
    }

    fn install_keymap(&mut self, keymap: xkb::Keymap, raw_data: Vec<u8>) {
        self.repeat_active = false;
        let state = xkb::State::new(&keymap);
        self.xkb_keymap = Some(keymap);
        self.xkb_state = Some(state);
        self.xkb_keymap_data = raw_data;
        self.compose_state = None;
        self.compose_table = None;
        if let Some(ctx) = &self.xkb_context {
            let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
                .into_iter()
                .find_map(|name| std::env::var_os(name).filter(|locale| !locale.is_empty()))
                .unwrap_or_else(|| std::ffi::OsString::from("C"));
            if let Ok(table) =
                xkb::compose::Table::new_from_locale(ctx, &locale, xkb::compose::COMPILE_NO_FLAGS)
            {
                let cstate = xkb::compose::State::new(&table, xkb::compose::STATE_NO_FLAGS);
                self.compose_table = Some(table);
                self.compose_state = Some(cstate);
            }
        }
        self.notify_layout_if_changed();
    }

    pub fn notify_layout_if_changed(&mut self) {
        let current = self.current_layout_name();
        if current == self.last_layout_name {
            return;
        }
        self.last_layout_name = current;
        let mut cb = self.keyboard_layout_change_callback.take();
        if let Some(f) = &mut cb {
            f();
        }
        if self.keyboard_layout_change_callback.is_none() {
            self.keyboard_layout_change_callback = cb;
        }
    }

    pub fn handle_keyboard_enter(&mut self, serial: u32, surface: SurfaceId) {
        self.repeat_active = false;
        self.last_serial = serial;
        self.last_keyboard_surface = Some(surface);
        let mut cb = self.keyboard_focus_callback.take();
        if let Some(f) = &mut cb {
            f(Some(surface), true);
        }
        if self.keyboard_focus_callback.is_none() {
            self.keyboard_focus_callback = cb;
        }
    }

    pub fn handle_keyboard_leave(&mut self, _serial: u32, surface: SurfaceId) {
        self.repeat_active = false;
        if let Some(compose) = &mut self.compose_state {
            compose.reset();
        }
        if self.last_keyboard_surface == Some(surface) {
            self.last_keyboard_surface = None;
        }
        let mut cb = self.keyboard_focus_callback.take();
        if let Some(f) = &mut cb {
            f(Some(surface), false);
        }
        if self.keyboard_focus_callback.is_none() {
            self.keyboard_focus_callback = cb;
        }
    }

    pub fn handle_keyboard_key(&mut self, serial: u32, _time: u32, key: u32, state: u32) {
        self.handle_keyboard_key_at(serial, key, state, Instant::now());
    }

    pub fn handle_keyboard_key_at(&mut self, serial: u32, key: u32, state: u32, now: Instant) {
        self.last_serial = serial;
        self.last_input_source = InputSource::Keyboard;
        let Some(xkb_state) = &self.xkb_state else {
            return;
        };
        if self.keyboard_event_callback.is_none() {
            return;
        }

        let xkb_keycode = key.saturating_add(8);
        let kc = Keycode::new(xkb_keycode);
        let mut sym = xkb_state.key_get_one_sym(kc).raw();
        let mut utf32 = xkb_state.key_get_utf32(kc);
        let mods = self.keyboard_modifiers();
        let pressed = state == WL_KEYBOARD_KEY_PRESSED;

        let has_shortcut_mod = (mods & (CTRL | ALT | SUPER)) != 0;

        if pressed {
            if has_shortcut_mod {
                if let Some(compose) = &mut self.compose_state {
                    compose.reset();
                }
            } else if let Some(compose) = &mut self.compose_state {
                compose.feed(Keysym::new(sym));
                match compose.status() {
                    xkb::compose::Status::Composed => {
                        if let Some(composed_sym) = compose.keysym() {
                            sym = composed_sym.raw();
                            utf32 = xkb::keysym_to_utf32(composed_sym);
                        }
                        compose.reset();
                    }
                    xkb::compose::Status::Composing => {
                        utf32 = xkb::keysym_to_utf32(Keysym::new(sym));
                        if utf32 == 0 {
                            let sym_name = xkb::keysym_get_name(Keysym::new(sym));
                            if let Some(base_name) = sym_name.strip_prefix("dead_") {
                                let base_sym =
                                    xkb::keysym_from_name(base_name, xkb::KEYSYM_NO_FLAGS);
                                if base_sym.raw() != key::NoSymbol {
                                    utf32 = xkb::keysym_to_utf32(base_sym);
                                }
                            }
                        }
                        if utf32 != 0 {
                            self.bump_user_activity();
                            let event = KeyboardEvent {
                                sym,
                                utf32,
                                key,
                                modifiers: mods,
                                pressed: true,
                                preedit: true,
                                repeat: false,
                            };
                            self.emit_keyboard_event(&event);
                        }
                        return;
                    }
                    xkb::compose::Status::Cancelled => {
                        compose.reset();
                    }
                    xkb::compose::Status::Nothing => {}
                }
            }
        }

        if has_shortcut_mod {
            if let Some(keymap) = &self.xkb_keymap {
                let adapter = XkbShortcutKeymap(keymap);
                if let Some(latin) = latin_shortcut_keysym(Some(&adapter), xkb_keycode) {
                    sym = latin;
                }
            }
        }

        let key_repeats = self.xkb_keymap.as_ref().is_none_or(|km| km.key_repeats(kc));

        if pressed && self.repeat_rate > 0 && key_repeats {
            self.repeat_key = KeyboardEvent {
                sym,
                utf32,
                key,
                modifiers: mods,
                pressed: true,
                preedit: false,
                repeat: true,
            };
            self.repeat_active = true;
            self.repeat_in_delay = true;
            let delay = self.repeat_delay_ms.max(0) as u64;
            self.repeat_next_fire = now + Duration::from_millis(delay);
        } else if !pressed && self.repeat_key.key == key {
            self.repeat_active = false;
        }

        self.bump_user_activity();
        let event = KeyboardEvent {
            sym,
            utf32,
            key,
            modifiers: mods,
            pressed,
            preedit: false,
            repeat: false,
        };
        self.emit_keyboard_event(&event);
    }

    pub fn handle_keyboard_modifiers(
        &mut self,
        _serial: u32,
        mods_depressed: u32,
        mods_latched: u32,
        mods_locked: u32,
        group: u32,
    ) {
        if let Some(state) = &mut self.xkb_state {
            state.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
            let mods = self.keyboard_modifiers();
            let mut cb = self.keyboard_modifiers_callback.take();
            if let Some(f) = &mut cb {
                f(mods);
            }
            if self.keyboard_modifiers_callback.is_none() {
                self.keyboard_modifiers_callback = cb;
            }
        }

        let current_locks = self.lock_keys_state();
        if current_locks != self.last_lock_keys_state {
            self.last_lock_keys_state = current_locks;
            let mut cb = self.lock_keys_change_callback.take();
            if let Some(f) = &mut cb {
                f();
            }
            if self.lock_keys_change_callback.is_none() {
                self.lock_keys_change_callback = cb;
            }
        }

        self.notify_layout_if_changed();
    }

    pub fn handle_keyboard_repeat_info(&mut self, rate: i32, delay: i32) {
        self.repeat_rate = rate;
        self.repeat_delay_ms = delay;
    }

    pub fn repeat_poll_timeout_ms(&self) -> i32 {
        self.repeat_poll_timeout_ms_at(Instant::now())
    }

    pub fn repeat_poll_timeout_ms_at(&self, now: Instant) -> i32 {
        if !self.repeat_active || self.repeat_rate <= 0 {
            return -1;
        }
        if now >= self.repeat_next_fire {
            return 0;
        }
        let rem = self.repeat_next_fire.saturating_duration_since(now);
        let ms = rem.as_millis();
        let ceil_ms = if !rem.subsec_nanos().is_multiple_of(1_000_000) {
            ms.saturating_add(1)
        } else {
            ms
        };
        ceil_ms.min(i32::MAX as u128) as i32
    }

    pub fn stop_key_repeat(&mut self) {
        self.repeat_active = false;
    }

    pub fn repeat_tick(&mut self) {
        self.repeat_tick_at(Instant::now());
    }

    pub fn repeat_tick_at(&mut self, now: Instant) {
        if !self.repeat_active || self.repeat_rate <= 0 || self.keyboard_event_callback.is_none() {
            return;
        }
        if now < self.repeat_next_fire {
            return;
        }
        self.bump_user_activity();
        let ev = self.repeat_key;
        self.emit_keyboard_event(&ev);
        self.repeat_in_delay = false;
        let interval_ms = (1000 / self.repeat_rate).max(1) as u64;
        self.repeat_next_fire = now + Duration::from_millis(interval_ms);
    }

    pub fn current_layout_name(&self) -> String {
        let (Some(state), Some(keymap)) = (&self.xkb_state, &self.xkb_keymap) else {
            return String::new();
        };
        let layout = state.serialize_layout(xkb::STATE_LAYOUT_EFFECTIVE);
        if layout >= keymap.num_layouts() {
            return String::new();
        }
        keymap.layout_get_name(layout).to_owned()
    }

    pub fn layout_names(&self) -> Vec<String> {
        let Some(keymap) = &self.xkb_keymap else {
            return Vec::new();
        };
        keymap
            .layouts()
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect()
    }

    pub fn keyboard_modifiers(&self) -> u32 {
        let Some(state) = &self.xkb_state else {
            return 0;
        };
        let mut mods = 0u32;
        if state.mod_name_is_active(xkb::MOD_NAME_SHIFT, xkb::STATE_MODS_EFFECTIVE) {
            mods |= SHIFT;
        }
        if state.mod_name_is_active(xkb::MOD_NAME_CTRL, xkb::STATE_MODS_EFFECTIVE) {
            mods |= CTRL;
        }
        if state.mod_name_is_active(xkb::MOD_NAME_ALT, xkb::STATE_MODS_EFFECTIVE) {
            mods |= ALT;
        }
        if state.mod_name_is_active(xkb::MOD_NAME_LOGO, xkb::STATE_MODS_EFFECTIVE) {
            mods |= SUPER;
        }
        mods
    }

    pub fn lock_keys_state(&self) -> LockKeysState {
        let Some(state) = &self.xkb_state else {
            return LockKeysState::default();
        };
        LockKeysState {
            caps_lock: state.led_name_is_active(xkb::LED_NAME_CAPS),
            num_lock: state.led_name_is_active(xkb::LED_NAME_NUM),
            scroll_lock: state.led_name_is_active(xkb::LED_NAME_SCROLL),
        }
    }

    pub fn is_repeat_active(&self) -> bool {
        self.repeat_active
    }

    fn bump_user_activity(&mut self) {
        self.last_user_activity = Instant::now();
    }

    fn emit_keyboard_event(&mut self, event: &KeyboardEvent) {
        let mut cb = self.keyboard_event_callback.take();
        if let Some(f) = &mut cb {
            f(event);
        }
        if self.keyboard_event_callback.is_none() {
            self.keyboard_event_callback = cb;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::Write;
    use std::os::fd::IntoRawFd;
    use std::rc::Rc;

    #[test]
    fn seat_tracks_capabilities_pointer_axis_and_cursor_dedup() {
        let mut seat = WaylandSeat::new();
        seat.bind(SeatId(1));
        seat.set_cursor_shape_manager(true);
        seat.handle_seat_capabilities(
            SeatCapabilities::POINTER | SeatCapabilities::KEYBOARD | SeatCapabilities::TOUCH,
        );
        assert!(seat.has_pointer());
        assert!(seat.has_keyboard());
        assert!(seat.has_touch());

        let events = Rc::new(RefCell::new(Vec::<PointerEvent>::new()));
        let sink = Rc::clone(&events);
        seat.set_pointer_event_callback(Some(Box::new(move |ev| {
            sink.borrow_mut().push(ev.clone())
        })));

        let s1 = SurfaceId(42);
        seat.handle_pointer_enter(100, s1, 12.5, 24.5);
        seat.set_cursor_shape(100, CursorShape::Pointer as u32);
        seat.set_cursor_shape(100, CursorShape::Pointer as u32);
        seat.hide_cursor(100);
        seat.set_cursor_shape(100, CursorShape::Pointer as u32);
        assert_eq!(
            seat.take_cursor_requests(),
            vec![
                CursorRequest::SetShape {
                    serial: 100,
                    shape: CursorShape::Pointer as u32,
                },
                CursorRequest::Hide { serial: 100 },
                CursorRequest::SetShape {
                    serial: 100,
                    shape: CursorShape::Pointer as u32,
                },
            ]
        );

        seat.handle_pointer_axis_source(AxisSource::Wheel as u32);
        seat.handle_pointer_axis_value120(0, 120);
        seat.handle_pointer_axis(10, 0, 15.0);
        seat.handle_pointer_axis_stop(11, 0);
        seat.handle_pointer_axis(12, 0, 30.0);
        seat.handle_pointer_frame();

        let captured = events.borrow();
        assert_eq!(captured.len(), 3);
        assert_eq!(captured[1].axis_lines, 1.0);
        assert_eq!(captured[1].axis_gesture_serial, 0);
        assert_eq!(captured[2].axis_lines, 2.0);
        assert_eq!(captured[2].axis_gesture_serial, 1);
    }

    #[test]
    fn touch_synthesizes_pointer_events_and_cancel_clears_state() {
        let mut seat = WaylandSeat::new();
        seat.bind(SeatId(1));
        seat.handle_seat_capabilities(SeatCapabilities::TOUCH);

        let events = Rc::new(RefCell::new(Vec::<PointerEvent>::new()));
        let sink = Rc::clone(&events);
        seat.set_pointer_event_callback(Some(Box::new(move |ev| {
            sink.borrow_mut().push(ev.clone())
        })));

        seat.handle_touch_down(5, 100, SurfaceId(9), 1, 50.0, 60.0);
        seat.handle_touch_down(6, 101, SurfaceId(9), 2, 70.0, 80.0);
        seat.handle_touch_motion(102, 1, 55.0, 65.0);
        seat.handle_touch_up(7, 103, 1);
        seat.handle_touch_frame();

        let list = events.borrow();
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].event_type, PointerEventType::Enter);
        assert_eq!(list[1].event_type, PointerEventType::Button);
        assert!(list[1].pressed && list[1].touch && list[1].button == BTN_LEFT);
        assert_eq!(list[2].event_type, PointerEventType::Motion);
        assert_eq!(list[3].event_type, PointerEventType::Button);
        assert!(!list[3].pressed);
        assert_eq!(list[4].event_type, PointerEventType::Leave);
        assert_eq!(seat.last_input_source(), InputSource::Touch);
    }

    #[test]
    fn xkb_keymap_modifiers_repeat_and_fd_loading_work() {
        let mut seat = WaylandSeat::new();
        seat.bind(SeatId(1));
        seat.handle_seat_capabilities(SeatCapabilities::KEYBOARD);
        assert!(seat.load_keymap_from_names("evdev", "pc105", "us", "", Some(String::new())));
        assert!(!seat.layout_names().is_empty());
        assert!(!seat.current_layout_name().is_empty());

        let keymap_str = seat.xkb_keymap_data.clone();
        let mut tmp = tempfile::tempfile().expect("temp keymap file");
        tmp.write_all(&keymap_str).expect("write keymap");
        let fd = tmp.into_raw_fd();
        let mut seat2 = WaylandSeat::new();
        seat2.bind(SeatId(2));
        seat2.handle_seat_capabilities(SeatCapabilities::KEYBOARD);
        assert!(seat2.handle_keyboard_keymap_fd(KeymapFormat::XkbV1 as u32, fd, keymap_str.len()));
        assert_eq!(seat2.current_layout_name(), seat.current_layout_name());

        let events = Rc::new(RefCell::new(Vec::<KeyboardEvent>::new()));
        let sink = Rc::clone(&events);
        seat.set_keyboard_event_callback(Some(Box::new(move |ev| sink.borrow_mut().push(*ev))));

        let mod_seen = Rc::new(RefCell::new(Vec::<u32>::new()));
        let msink = Rc::clone(&mod_seen);
        seat.set_keyboard_modifiers_callback(Some(Box::new(move |m| msink.borrow_mut().push(m))));

        let shift_idx = seat
            .xkb_keymap
            .as_ref()
            .expect("keymap")
            .mod_get_index(xkb::MOD_NAME_SHIFT);
        let caps_idx = seat
            .xkb_keymap
            .as_ref()
            .expect("keymap")
            .mod_get_index(xkb::MOD_NAME_CAPS);
        seat.handle_keyboard_modifiers(1, 1 << shift_idx, 0, 1 << caps_idx, 0);
        assert_eq!(seat.keyboard_modifiers() & SHIFT, SHIFT);
        assert!(seat.lock_keys_state().caps_lock);
        assert_eq!(*mod_seen.borrow(), vec![SHIFT]);

        seat.handle_keyboard_modifiers(2, 0, 0, 0, 0);
        assert_eq!(seat.keyboard_modifiers(), 0);
        assert!(!seat.lock_keys_state().caps_lock);

        seat.handle_keyboard_repeat_info(25, 200);
        let t0 = Instant::now();
        seat.handle_keyboard_key_at(10, 30, WL_KEYBOARD_KEY_PRESSED, t0);
        assert!(seat.is_repeat_active());
        assert!(seat.repeat_poll_timeout_ms_at(t0) >= 199);

        seat.repeat_tick_at(t0 + Duration::from_millis(100));
        assert_eq!(events.borrow().len(), 1);
        assert_eq!(events.borrow()[0].utf32, u32::from('a'));
        assert!(!events.borrow()[0].repeat);

        seat.repeat_tick_at(t0 + Duration::from_millis(200));
        assert_eq!(events.borrow().len(), 2);
        assert!(events.borrow()[1].repeat);

        seat.repeat_tick_at(t0 + Duration::from_millis(240));
        assert_eq!(events.borrow().len(), 3);

        seat.handle_keyboard_key_at(
            11,
            30,
            WL_KEYBOARD_KEY_RELEASED,
            t0 + Duration::from_millis(250),
        );
        assert!(!seat.is_repeat_active());
        assert_eq!(
            seat.repeat_poll_timeout_ms_at(t0 + Duration::from_millis(300)),
            -1
        );
    }

    #[test]
    fn compose_table_handles_dead_key_preedit_and_commit() {
        let mut seat = WaylandSeat::new();
        seat.bind(SeatId(1));
        seat.handle_seat_capabilities(SeatCapabilities::KEYBOARD);
        assert!(seat.load_keymap_from_names("evdev", "pc105", "us", "intl", Some(String::new())));
        let rules = b"<dead_acute> <a> : \"\\xc3\\xa1\" aacute\n";
        assert!(seat.load_compose_table_from_buffer(rules, "en_US.UTF-8"));

        let events = Rc::new(RefCell::new(Vec::<KeyboardEvent>::new()));
        let sink = Rc::clone(&events);
        seat.set_keyboard_event_callback(Some(Box::new(move |ev| sink.borrow_mut().push(*ev))));

        let t0 = Instant::now();
        seat.handle_keyboard_key_at(1, 40, WL_KEYBOARD_KEY_PRESSED, t0);
        seat.handle_keyboard_key_at(2, 30, WL_KEYBOARD_KEY_PRESSED, t0);

        let list = events.borrow();
        assert_eq!(list.len(), 2);
        assert!(list[0].preedit);
        assert!(!list[1].preedit);
        assert_eq!(list[1].sym, key::aacute);
    }

    #[test]
    fn modifier_shortcut_during_dead_key_skips_and_resets_compose() {
        let mut seat = WaylandSeat::new();
        seat.bind(SeatId(1));
        seat.handle_seat_capabilities(SeatCapabilities::KEYBOARD);
        assert!(seat.load_keymap_from_names("evdev", "pc105", "us", "intl", Some(String::new())));
        let rules =
            b"<dead_acute> <c> : \"\\xc4\\x87\" cacute\n<dead_acute> <a> : \"\\xc3\\xa1\" aacute\n";
        assert!(seat.load_compose_table_from_buffer(rules, "en_US.UTF-8"));

        let events = Rc::new(RefCell::new(Vec::<KeyboardEvent>::new()));
        let sink = Rc::clone(&events);
        seat.set_keyboard_event_callback(Some(Box::new(move |ev| sink.borrow_mut().push(*ev))));

        let ctrl_idx = seat
            .xkb_keymap
            .as_ref()
            .expect("keymap")
            .mod_get_index(xkb::MOD_NAME_CTRL);
        let t0 = Instant::now();
        seat.handle_keyboard_key_at(1, 40, WL_KEYBOARD_KEY_PRESSED, t0);
        seat.handle_keyboard_modifiers(2, 1 << ctrl_idx, 0, 0, 0);
        seat.handle_keyboard_key_at(3, 46, WL_KEYBOARD_KEY_PRESSED, t0);
        seat.handle_keyboard_modifiers(4, 0, 0, 0, 0);
        seat.handle_keyboard_key_at(5, 30, WL_KEYBOARD_KEY_PRESSED, t0);

        let list = events.borrow();
        assert_eq!(list.len(), 3);
        assert!(list[0].preedit);
        assert_eq!(list[1].sym, key::c);
        assert_eq!(list[1].modifiers & CTRL, CTRL);
        assert_eq!(list[2].sym, key::a);
        assert!(!list[2].preedit);
    }

    #[test]
    fn handle_keyboard_keymap_fd_uses_private_map_and_rejects_short_fd() {
        let mut seat = WaylandSeat::new();
        seat.bind(SeatId(1));
        seat.handle_seat_capabilities(SeatCapabilities::KEYBOARD);

        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &ctx,
            "evdev",
            "pc105",
            "us",
            "",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("us keymap");
        let mut bytes = keymap
            .get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
            .into_bytes();
        bytes.push(0);
        let valid_size = bytes.len();
        bytes.extend_from_slice(b"trailing_ignored_bytes");

        let name = std::ffi::CString::new("kaze-seat-keymap-test").expect("cstr");
        let fd = unsafe {
            libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING)
        };
        assert!(fd >= 0);
        let mut written = 0usize;
        while written < bytes.len() {
            let n =
                unsafe { libc::write(fd, bytes[written..].as_ptr().cast(), bytes.len() - written) };
            assert!(n > 0);
            written += n as usize;
        }
        assert_eq!(
            unsafe {
                libc::fcntl(
                    fd,
                    libc::F_ADD_SEALS,
                    libc::F_SEAL_WRITE | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW,
                )
            },
            0
        );
        assert!(seat.handle_keyboard_keymap_fd(KeymapFormat::XkbV1 as u32, fd, valid_size));

        let short_fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
        assert!(short_fd >= 0);
        let short_payload = b"xkb_keymap";
        let n =
            unsafe { libc::write(short_fd, short_payload.as_ptr().cast(), short_payload.len()) };
        assert_eq!(n as usize, short_payload.len());
        assert!(!seat.handle_keyboard_keymap_fd(
            KeymapFormat::XkbV1 as u32,
            short_fd,
            short_payload.len() + 64
        ));
    }
}
