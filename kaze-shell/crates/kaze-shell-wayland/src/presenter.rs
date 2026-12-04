use crate::{
    draw_bridge::ui_draw_list_to_scene,
    layer_spec::{KeyboardMode, LayerRole, SurfaceSpec},
    shm_pool::ShmSlot,
};
use kaze_core::core::poll_source::{PollFd, PollSource};
use kaze_render::Scene;
use kaze_ui::{
    geometry::Point,
    input::{InputEvent, Modifiers, TextEvent},
    ThemeStyle, UiRoot,
};
use std::{
    collections::HashMap,
    os::fd::{AsRawFd, RawFd},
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
        wl_surface::WlSurface,
    },
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1::{self, ExtSessionLockManagerV1},
    ext_session_lock_surface_v1::{self, ExtSessionLockSurfaceV1},
    ext_session_lock_v1::{self, ExtSessionLockV1},
};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{self, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, ZwlrLayerSurfaceV1},
};
use xkbcommon::xkb;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutputInfo {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub scale: i32,
    pub x: i32,
    pub y: i32,
}

struct OutputState {
    info: OutputInfo,
    proxy: WlOutput,
    global_name: u32,
}
struct LockSurface {
    surface: WlSurface,
    lock_surface: ExtSessionLockSurfaceV1,
    width: u32,
    height: u32,
    configured: bool,
    scene: Scene,
    buffers: Vec<BufferSlot>,
}
struct LockState {
    lock: ExtSessionLockV1,
    confirmed: bool,
    surfaces: HashMap<u32, LockSurface>,
}

fn teardown_lock_surface(
    surface_ids_by_object: &mut HashMap<ObjectId, String>,
    pointer_focus: &mut Option<String>,
    keyboard_focus: &mut Option<String>,
    surface: LockSurface,
) {
    surface_ids_by_object.remove(&surface.surface.id());
    if pointer_focus.as_deref() == Some("kaze-lockscreen") {
        *pointer_focus = None;
    }
    if keyboard_focus.as_deref() == Some("kaze-lockscreen") {
        *keyboard_focus = None;
    }
    for slot in surface.buffers {
        slot.buffer.destroy();
    }
    surface.lock_surface.destroy();
    surface.surface.destroy();
}
struct BufferSlot {
    buffer: WlBuffer,
    storage: ShmSlot,
    in_use: bool,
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

struct LiveSurface {
    surface: WlSurface,
    role: SurfaceRole,
    configured: bool,
    configured_width: u32,
    configured_height: u32,
    scale: i32,
    output_id: Option<u32>,
    spec: SurfaceSpec,
    buffers: Vec<BufferSlot>,
    scene: Option<Scene>,
}

#[derive(Default)]
struct WaylandState {
    compositor: Option<WlCompositor>,
    shm: Option<WlShm>,
    layer_shell: Option<ZwlrLayerShellV1>,
    xdg_wm_base: Option<XdgWmBase>,
    lock_manager: Option<ExtSessionLockManagerV1>,
    lock_state: Option<LockState>,
    lock_finished: bool,
    outputs_changed: bool,
    seat: Option<WlSeat>,
    pointer: Option<WlPointer>,
    keyboard: Option<WlKeyboard>,
    outputs: HashMap<u32, OutputState>,
    surfaces: HashMap<String, LiveSurface>,
    surface_ids_by_object: HashMap<ObjectId, String>,
    closed_toplevels: Vec<String>,
    pointer_focus: Option<String>,
    pointer_pos: (f32, f32),
    keyboard_focus: Option<String>,
    input_events: Vec<(String, InputEvent)>,
    xkb_context: Option<xkb::Context>,
    xkb_keymap: Option<xkb::Keymap>,
    xkb_state: Option<xkb::State>,
    compose_table: Option<xkb::compose::Table>,
    compose_state: Option<xkb::compose::State>,
    repeat_rate: i32,
    repeat_delay: i32,
    modifiers: Modifiers,
    frame_pending: bool,
    frame_ready: bool,
    frame_callback: Option<WlCallback>,
}

pub struct WaylandPresenter {
    connection: Connection,
    queue: EventQueue<WaylandState>,
    state: WaylandState,
}

impl WaylandPresenter {
    pub fn connect() -> Result<Self, String> {
        let connection = Connection::connect_to_env().map_err(|error| error.to_string())?;
        let mut queue = connection.new_event_queue();
        let handle = queue.handle();
        let _registry = connection.display().get_registry(&handle, ());
        let mut state = WaylandState::default();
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
            queue,
            state,
        })
    }
    pub fn wayland_fd(&self) -> RawFd {
        self.connection.backend().poll_fd().as_raw_fd()
    }
    pub fn dispatch_pending(&mut self) -> Result<usize, String> {
        self.queue
            .dispatch_pending(&mut self.state)
            .map_err(|error| error.to_string())
    }
    pub fn read_and_dispatch(&mut self) -> Result<usize, String> {
        let _ = self.connection.flush();
        if let Some(guard) = self.connection.prepare_read() {
            let _ = guard.read();
        }
        let dispatched = self
            .queue
            .dispatch_pending(&mut self.state)
            .map_err(|error| error.to_string())?;
        let _ = self.connection.flush();
        Ok(dispatched)
    }
    pub fn flush(&mut self) -> Result<(), String> {
        self.connection.flush().map_err(|error| error.to_string())
    }
    pub fn outputs_changed(&mut self) -> bool {
        std::mem::take(&mut self.state.outputs_changed)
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
            .outputs
            .values()
            .map(|output| output.info.scale.max(1))
            .max()
            .unwrap_or(1) as f32
    }
    pub fn request_frame(&mut self) {
        if self.state.frame_pending {
            return;
        }
        let target = [
            "kaze-panel",
            "kaze-osd",
            "kaze-bar",
            "kaze-toast",
            "kaze-wallpaper",
        ]
        .into_iter()
        .find_map(|id| {
            self.state
                .surfaces
                .get(id)
                .filter(|s| s.configured)
                .map(|s| &s.surface)
        })
        .or_else(|| {
            self.state
                .surfaces
                .values()
                .find(|s| s.configured)
                .map(|s| &s.surface)
        })
        .or_else(|| {
            self.state
                .lock_state
                .as_ref()
                .and_then(|lock| lock.surfaces.values().find(|s| s.configured))
                .map(|s| &s.surface)
        });
        if let Some(surface) = target {
            let cb = surface.frame(&self.queue.handle(), ());
            surface.commit();
            self.state.frame_callback = Some(cb);
            self.state.frame_pending = true;
            let _ = self.connection.flush();
        }
    }
    pub fn take_frame_ready(&mut self) -> bool {
        std::mem::take(&mut self.state.frame_ready)
    }
    pub fn has_pending_frame(&self) -> bool {
        self.state.frame_pending
    }
    pub fn clear_pending_frame(&mut self) {
        self.state.frame_pending = false;
        self.state.frame_ready = false;
        self.state.frame_callback = None;
    }
    pub fn upsert_surface(&mut self, spec: SurfaceSpec, scene: &Scene) -> Result<(), String> {
        self.upsert_surface_on_output(spec, None, scene)
    }
    pub fn upsert_surface_on_output(
        &mut self,
        spec: SurfaceSpec,
        output_name: Option<&str>,
        scene: &Scene,
    ) -> Result<(), String> {
        spec.validate()
            .map_err(|error| format!("invalid layer surface: {error:?}"))?;
        let use_toplevel = spec.role == LayerRole::Toplevel && self.state.xdg_wm_base.is_some();
        let recreate = self.state.surfaces.get(&spec.id).is_some_and(|surface| {
            match (&surface.role, use_toplevel) {
                (SurfaceRole::Toplevel { .. }, true) => false,
                (SurfaceRole::Layer(_), false) => {
                    surface.spec.width != spec.width
                        || surface.spec.height != spec.height
                        || surface.spec.anchor != spec.anchor
                        || surface.spec.role != spec.role
                }
                _ => true,
            }
        });
        if recreate {
            self.remove_surface(&spec.id);
        }
        if let Some(surface) = self.state.surfaces.get_mut(&spec.id) {
            if let SurfaceRole::Layer(layer) = &surface.role {
                if surface.spec.margins != spec.margins {
                    layer.set_margin(
                        spec.margins.0,
                        spec.margins.1,
                        spec.margins.2,
                        spec.margins.3,
                    );
                }
                if surface.spec.keyboard_mode != spec.keyboard_mode {
                    layer.set_keyboard_interactivity(match spec.keyboard_mode {
                        KeyboardMode::None => zwlr_layer_surface_v1::KeyboardInteractivity::None,
                        KeyboardMode::Exclusive => {
                            zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive
                        }
                        KeyboardMode::OnDemand => {
                            zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand
                        }
                    });
                }
            }
            surface.spec = spec;
            surface.scene = Some(scene.clone());
            if surface.configured {
                render_surface(&self.state.shm, surface, scene, &self.queue.handle())?;
            }
            self.connection.flush().map_err(|error| error.to_string())?;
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
        let target_output = selected
            .and_then(|index| self.state.outputs.values().nth(index))
            .or_else(|| self.state.outputs.values().next());
        let scale = target_output.map_or(1, |output| output.info.scale.max(1));
        if target_output.is_some() {
            surface.set_buffer_scale(scale);
        }
        if spec.role == LayerRole::OverlayPassthrough {
            let empty_region = compositor.create_region(&self.queue.handle(), ());
            surface.set_input_region(Some(&empty_region));
            empty_region.destroy();
        }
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
                spec.width.max(1) as i32,
                spec.height.max(1) as i32,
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
            let layer = match spec.role {
                LayerRole::Background => zwlr_layer_shell_v1::Layer::Background,
                LayerRole::Bottom => zwlr_layer_shell_v1::Layer::Bottom,
                LayerRole::Top | LayerRole::Toplevel => zwlr_layer_shell_v1::Layer::Top,
                LayerRole::Overlay | LayerRole::OverlayPassthrough => {
                    zwlr_layer_shell_v1::Layer::Overlay
                }
            };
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
            layer_surface.set_keyboard_interactivity(match spec.keyboard_mode {
                KeyboardMode::None => zwlr_layer_surface_v1::KeyboardInteractivity::None,
                KeyboardMode::Exclusive => zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive,
                KeyboardMode::OnDemand => zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand,
            });
            SurfaceRole::Layer(layer_surface)
        };
        surface.commit();
        self.state
            .surface_ids_by_object
            .insert(surface.id(), spec.id.clone());
        self.state.surfaces.insert(
            spec.id.clone(),
            LiveSurface {
                surface,
                role,
                configured: false,
                configured_width: spec.width,
                configured_height: spec.height,
                scale,
                output_id: target_output.map(|output| output.proxy.id().protocol_id()),
                spec,
                buffers: Vec::new(),
                scene: Some(scene.clone()),
            },
        );
        self.queue
            .roundtrip(&mut self.state)
            .map_err(|error| error.to_string())?;
        self.connection.flush().map_err(|error| error.to_string())?;
        Ok(())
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
        self.state.lock_finished = false;
        let lock = manager.lock(&self.queue.handle(), ());
        let mut surfaces = HashMap::new();
        for output in self.state.outputs.values() {
            let Some((_, scene)) = initial_scenes
                .iter()
                .find(|(name, _)| !name.is_empty() && name == &output.info.name)
                .or_else(|| initial_scenes.first())
            else {
                return Err("lock scene required for each connected output".to_owned());
            };
            let surface = self
                .state
                .compositor
                .as_ref()
                .ok_or_else(|| "wl_compositor unavailable".to_owned())?
                .create_surface(&self.queue.handle(), ());
            let lock_surface = lock.get_lock_surface(
                &surface,
                &output.proxy,
                &self.queue.handle(),
                output.global_name,
            );
            self.state
                .surface_ids_by_object
                .insert(surface.id(), "kaze-lockscreen".to_owned());
            surfaces.insert(
                output.global_name,
                LockSurface {
                    surface,
                    lock_surface,
                    width: output.info.width.max(1),
                    height: output.info.height.max(1),
                    configured: false,
                    scene: scene.clone(),
                    buffers: Vec::new(),
                },
            );
        }
        self.state.lock_state = Some(LockState {
            lock,
            confirmed: false,
            surfaces,
        });
        self.queue
            .roundtrip(&mut self.state)
            .map_err(|error| error.to_string())?;
        self.connection.flush().map_err(|error| error.to_string())?;
        Ok(self.state.lock_state.is_some())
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
        for (global_name, surface) in &mut lock.surfaces {
            if output_name.is_empty() || target_globals.contains(global_name) {
                surface.scene = scene.clone();
                if surface.configured {
                    render_lock_surface(&self.state.shm, surface, scene, &self.queue.handle())?;
                }
            }
        }
        self.connection.flush().map_err(|error| error.to_string())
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
            let lock_surface = lock_state.lock.get_lock_surface(
                &surface,
                &output.proxy,
                &self.queue.handle(),
                output.global_name,
            );
            self.state
                .surface_ids_by_object
                .insert(surface.id(), "kaze-lockscreen".to_owned());
            lock_state.surfaces.insert(
                output.global_name,
                LockSurface {
                    surface,
                    lock_surface,
                    width: output.info.width.max(1),
                    height: output.info.height.max(1),
                    configured: false,
                    scene,
                    buffers: Vec::new(),
                },
            );
            added = true;
        }
        if added {
            self.connection.flush().map_err(|error| error.to_string())?;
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
                teardown_lock_surface(
                    &mut self.state.surface_ids_by_object,
                    &mut self.state.pointer_focus,
                    &mut self.state.keyboard_focus,
                    surface,
                );
            }
        }
        self.connection.flush().map_err(|error| error.to_string())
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
        if let Some(surface) = self.state.surfaces.remove(id) {
            self.state
                .surface_ids_by_object
                .remove(&surface.surface.id());
            if self.state.pointer_focus.as_deref() == Some(id) {
                self.state.pointer_focus = None;
            }
            if self.state.keyboard_focus.as_deref() == Some(id) {
                self.state.keyboard_focus = None;
            }
            self.state.frame_pending = false;
            self.state.frame_callback = None;
            for slot in surface.buffers {
                slot.buffer.destroy();
            }
            surface.role.destroy();
            surface.surface.destroy();
        }
    }
    pub fn drain_input_events(&mut self) -> Vec<(String, InputEvent)> {
        std::mem::take(&mut self.state.input_events)
    }
}

fn render_surface(
    shm: &Option<WlShm>,
    live: &mut LiveSurface,
    scene: &Scene,
    queue: &QueueHandle<WaylandState>,
) -> Result<(), String> {
    let (width, height) = scaled_buffer_size(
        live.configured_width.max(1),
        live.configured_height.max(1),
        live.scale,
    )
    .ok_or_else(|| "scaled buffer dimensions overflow".to_owned())?;
    let shm = shm
        .as_ref()
        .ok_or_else(|| "wl_shm unavailable".to_owned())?;
    let index = if let Some(index) = live.buffers.iter().position(|slot| {
        !slot.in_use && slot.storage.width == width && slot.storage.height == height
    }) {
        index
    } else {
        let storage = ShmSlot::new(width, height).map_err(|error| error.to_string())?;
        let pool = shm.create_pool(
            storage.borrowed_fd(),
            (width as i32)
                .saturating_mul(height as i32)
                .saturating_mul(4),
            queue,
            (),
        );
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
        live.buffers.push(BufferSlot {
            buffer,
            storage,
            in_use: false,
        });
        live.buffers.len() - 1
    };
    let slot = &mut live.buffers[index];
    slot.storage
        .render_fitted(scene, width as f32 / scene.width.max(1) as f32)
        .map_err(|error| error.to_string())?;
    slot.in_use = true;
    live.surface.attach(Some(&slot.buffer), 0, 0);
    live.surface
        .damage_buffer(0, 0, width as i32, height as i32);
    live.surface.commit();
    Ok(())
}

fn render_lock_surface(
    shm: &Option<WlShm>,
    live: &mut LockSurface,
    scene: &Scene,
    queue: &QueueHandle<WaylandState>,
) -> Result<(), String> {
    let width = live.width.max(1);
    let height = live.height.max(1);
    let shm = shm
        .as_ref()
        .ok_or_else(|| "wl_shm unavailable".to_owned())?;
    let index = if let Some(index) = live.buffers.iter().position(|slot| {
        !slot.in_use && slot.storage.width == width && slot.storage.height == height
    }) {
        index
    } else {
        let storage = ShmSlot::new(width, height).map_err(|error| error.to_string())?;
        let pool = shm.create_pool(
            storage.borrowed_fd(),
            (width as i32)
                .saturating_mul(height as i32)
                .saturating_mul(4),
            queue,
            (),
        );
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
        live.buffers.push(BufferSlot {
            buffer,
            storage,
            in_use: false,
        });
        live.buffers.len() - 1
    };
    let slot = &mut live.buffers[index];
    slot.storage
        .render_fitted(scene, width as f32 / scene.width.max(1) as f32)
        .map_err(|error| error.to_string())?;
    slot.in_use = true;
    live.surface.attach(Some(&slot.buffer), 0, 0);
    live.surface
        .damage_buffer(0, 0, width as i32, height as i32);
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
impl Dispatch<WlCallback, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. }) {
            state.frame_pending = false;
            state.frame_ready = true;
            state.frame_callback = None;
        }
    }
}

impl Dispatch<ExtSessionLockV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &ExtSessionLockV1,
        event: ext_session_lock_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_session_lock_v1::Event::Locked => {
                if let Some(lock) = &mut state.lock_state {
                    apply_lock_transition(&mut lock.confirmed, LockTransition::Locked);
                }
            }
            ext_session_lock_v1::Event::Finished => {
                if let Some(mut lock) = state.lock_state.take() {
                    let was_confirmed = lock.confirmed;
                    let _ = apply_lock_transition(&mut lock.confirmed, LockTransition::Finished);
                    for surface in lock.surfaces.into_values() {
                        teardown_lock_surface(
                            &mut state.surface_ids_by_object,
                            &mut state.pointer_focus,
                            &mut state.keyboard_focus,
                            surface,
                        );
                    }
                    if was_confirmed {
                        lock.lock.unlock_and_destroy();
                    } else {
                        lock.lock.destroy();
                    }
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
        queue: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            surface.ack_configure(serial);
            if let Some(lock) = &mut state.lock_state {
                if let Some(live) = lock.surfaces.get_mut(global_name) {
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
                    live.configured = true;
                    let scene = live.scene.clone();
                    let _ = render_lock_surface(&state.shm, live, &scene, queue);
                }
            }
        }
    }
}
impl PollSource for WaylandPresenter {
    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        fds.push(kaze_core::core::poll_source::readable(self.wayland_fd()));
    }
    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        if fds.get(start).is_some_and(|fd| fd.revents != 0) {
            let _ = self.read_and_dispatch();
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
            let removed = state
                .outputs
                .iter()
                .find_map(|(id, output)| (output.global_name == name).then_some(*id));
            if let Some(id) = removed {
                state.outputs.remove(&id);
                state.outputs_changed = true;
            }
            if let Some(lock) = &mut state.lock_state {
                if let Some(surface) = lock.surfaces.remove(&name) {
                    teardown_lock_surface(
                        &mut state.surface_ids_by_object,
                        &mut state.pointer_focus,
                        &mut state.keyboard_focus,
                        surface,
                    );
                }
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
                "ext_session_lock_manager_v1" => {
                    state.lock_manager = Some(registry.bind(name, version.min(1), queue, ()))
                }
                "wl_seat" if version >= 5 => {
                    state.seat = Some(registry.bind(name, version.min(9), queue, ()))
                }
                "zwlr_layer_shell_v1" => {
                    state.layer_shell = Some(registry.bind(name, version.clamp(1, 4), queue, ()))
                }
                "xdg_wm_base" => {
                    state.xdg_wm_base = Some(registry.bind(name, version.clamp(1, 6), queue, ()))
                }
                "wl_output" if version >= 2 => {
                    let output: WlOutput = registry.bind(name, version.min(4), queue, ());
                    state.outputs_changed = true;
                    state.outputs.insert(
                        output.id().protocol_id(),
                        OutputState {
                            global_name: name,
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
        queue: &QueueHandle<Self>,
    ) {
        if let Some(info) = state.outputs.get_mut(&output.id().protocol_id()) {
            match event {
                wl_output::Event::Geometry { x, y, .. } => {
                    info.info.x = x;
                    info.info.y = y;
                    state.outputs_changed = true;
                }
                wl_output::Event::Mode { width, height, .. } => {
                    info.info.width = width.max(0) as u32;
                    info.info.height = height.max(0) as u32;
                    state.outputs_changed = true;
                }
                wl_output::Event::Scale { factor } => {
                    info.info.scale = factor.max(1);
                    for live in state.surfaces.values_mut() {
                        if live.output_id == Some(output.id().protocol_id()) {
                            live.scale = factor.max(1);
                            live.surface.set_buffer_scale(live.scale);
                            if live.configured {
                                if let Some(scene) = live.scene.clone() {
                                    let _ = render_surface(&state.shm, live, &scene, queue);
                                }
                            }
                        }
                    }
                }
                wl_output::Event::Name { name } => {
                    info.info.name = name;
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
        if let wl_seat::Event::Capabilities {
            capabilities: wayland_client::WEnum::Value(capabilities),
        } = event
        {
            let pointer_capable = capabilities.contains(wl_seat::Capability::Pointer);
            let keyboard_capable = capabilities.contains(wl_seat::Capability::Keyboard);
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
                if let Some(pointer) = state.pointer.take() {
                    pointer.release();
                }
                state.pointer_focus = None;
            }
            if keyboard_lost {
                if let Some(keyboard) = state.keyboard.take() {
                    keyboard.release();
                }
                if let Some(compose) = &mut state.compose_state {
                    compose.reset();
                }
            }
            if capabilities.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(queue, ()));
            }
            if capabilities.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(queue, ()));
            }
        }
    }
}
impl Dispatch<WlPointer, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface,
                surface_x,
                surface_y,
                ..
            } => {
                let id = state.surface_ids_by_object.get(&surface.id()).cloned();
                state.pointer_focus = id.clone();
                state.pointer_pos = (surface_x as f32, surface_y as f32);
                if let Some(id) = id {
                    state.input_events.push((
                        id,
                        InputEvent::Move(Point {
                            x: surface_x as f32,
                            y: surface_y as f32,
                        }),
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
                    ));
                }
            }
            wl_pointer::Event::Button {
                button,
                state: pressed,
                ..
            } if matches!(button, 0x110..=0x116) => {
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
                        state.input_events.push((id, event));
                    }
                }
            }
            wl_pointer::Event::Axis {
                axis: wayland_client::WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value,
                ..
            } => {
                if let Some(id) = state.pointer_focus.clone() {
                    state.input_events.push((
                        id,
                        InputEvent::Scroll {
                            position: Point {
                                x: state.pointer_pos.0,
                                y: state.pointer_pos.1,
                            },
                            dx: 0.0,
                            dy: value as f32,
                        },
                    ));
                }
            }
            wl_pointer::Event::Leave { .. } => {
                if let Some(id) = state.pointer_focus.take() {
                    state.input_events.push((id, InputEvent::Leave));
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<WlKeyboard, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap {
                format: wayland_client::WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
                fd,
                size,
            } => {
                let context = state
                    .xkb_context
                    .get_or_insert_with(|| xkb::Context::new(xkb::CONTEXT_NO_FLAGS));
                let keymap = unsafe {
                    xkb::Keymap::new_from_fd(
                        context,
                        fd,
                        size as usize,
                        xkb::KEYMAP_FORMAT_TEXT_V1,
                        xkb::KEYMAP_COMPILE_NO_FLAGS,
                    )
                };
                if let Ok(Some(keymap)) = keymap {
                    state.xkb_state = Some(xkb::State::new(&keymap));
                    if let Some(context) = &state.xkb_context {
                        let locale = std::env::var("LC_ALL")
                            .or_else(|_| std::env::var("LC_CTYPE"))
                            .or_else(|_| std::env::var("LANG"))
                            .unwrap_or_else(|_| "C".to_owned());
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
                state.keyboard_focus = state.surface_ids_by_object.get(&surface.id()).cloned()
            }
            wl_keyboard::Event::Leave { .. } => {
                state.keyboard_focus = None;
                if let Some(compose) = &mut state.compose_state {
                    compose.reset();
                }
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                state.repeat_rate = rate;
                state.repeat_delay = delay;
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                ..
            } => {
                if let (Some(keymap), Some(xkb_state)) = (&state.xkb_keymap, &mut state.xkb_state) {
                    xkb_state.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, 0);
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
                }
            }
            wl_keyboard::Event::Key {
                key,
                state: key_state,
                ..
            } => {
                if let (Some(id), Some(xkb_state)) =
                    (state.keyboard_focus.clone(), state.xkb_state.as_mut())
                {
                    let code = xkb::Keycode::new(key + 8);
                    xkb_state.update_key(
                        code,
                        if key_state == wayland_client::WEnum::Value(wl_keyboard::KeyState::Pressed)
                        {
                            xkb::KeyDirection::Down
                        } else {
                            xkb::KeyDirection::Up
                        },
                    );
                    let sym = xkb_state.key_get_one_sym(code);
                    let name = sym.name().unwrap_or("Unknown").to_owned();
                    let event = if key_state
                        == wayland_client::WEnum::Value(wl_keyboard::KeyState::Pressed)
                    {
                        let sym = xkb_state.key_get_one_sym(code);
                        let mut text = xkb_state.key_get_utf8(code);
                        if let Some(compose) = &mut state.compose_state {
                            compose.feed(sym);
                            match compose.status() {
                                xkb::compose::Status::Composed => {
                                    if let Some(composed) = compose.utf8() {
                                        text = composed;
                                    }
                                    compose.reset();
                                }
                                xkb::compose::Status::Composing => text.clear(),
                                xkb::compose::Status::Cancelled => compose.reset(),
                                xkb::compose::Status::Nothing => {}
                            }
                        }
                        if !text.is_empty() && !text.chars().all(char::is_control) {
                            state
                                .input_events
                                .push((id.clone(), InputEvent::TextInput(TextEvent::Commit(text))));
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
                    state.input_events.push((id, event));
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
                layer.ack_configure(serial);
                if let Some(live) = state.surfaces.get_mut(id) {
                    (live.configured_width, live.configured_height) =
                        resolve_configure_size(width, height, live.spec.width, live.spec.height);
                    live.configured = true;
                    if let Some(scene) = live.scene.clone() {
                        let _ = render_surface(&state.shm, live, &scene, queue);
                    }
                }
            }
            zwlr_layer_surface_v1::Event::Closed => {
                if let Some(live) = state.surfaces.remove(id) {
                    state.surface_ids_by_object.remove(&live.surface.id());
                    live.role.destroy();
                    live.surface.destroy();
                }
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
            xdg_surface.ack_configure(serial);
            if let Some(live) = state.surfaces.get_mut(id) {
                if let SurfaceRole::Toplevel {
                    pending_width,
                    pending_height,
                    ..
                } = live.role
                {
                    (live.configured_width, live.configured_height) = resolve_configure_size(
                        pending_width,
                        pending_height,
                        live.spec.width,
                        live.spec.height,
                    );
                }
                xdg_surface.set_window_geometry(
                    0,
                    0,
                    live.configured_width.max(1) as i32,
                    live.configured_height.max(1) as i32,
                );
                live.configured = true;
                if let Some(scene) = live.scene.clone() {
                    let _ = render_surface(&state.shm, live, &scene, queue);
                }
            }
        }
    }
}
impl Dispatch<XdgToplevel, String> for WaylandState {
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        id: &String,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                if let Some(live) = state.surfaces.get_mut(id) {
                    if let SurfaceRole::Toplevel {
                        pending_width,
                        pending_height,
                        ..
                    } = &mut live.role
                    {
                        *pending_width = width.max(0) as u32;
                        *pending_height = height.max(0) as u32;
                    }
                }
            }
            xdg_toplevel::Event::Close => {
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
                        break;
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
                    break;
                }
            }
        }
    }
}
#[cfg(test)]
mod unit_tests {
    use super::{apply_lock_transition, output_index_by_name, LockTransition, OutputInfo};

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
}

wayland_client::delegate_noop!(WaylandState: ignore WlCompositor);
wayland_client::delegate_noop!(WaylandState: ignore WlRegion);
wayland_client::delegate_noop!(WaylandState: ignore WlShm);
wayland_client::delegate_noop!(WaylandState: ignore WlShmPool);
wayland_client::delegate_noop!(WaylandState: ignore WlSurface);
wayland_client::delegate_noop!(WaylandState: ignore ZwlrLayerShellV1);
