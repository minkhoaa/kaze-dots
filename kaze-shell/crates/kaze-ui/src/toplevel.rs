use super::UiState;
use kaze_core::{
    surface::{GREETER_SURFACE, SETTINGS_SURFACE},
    SystemEvent,
};
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;
use smithay_client_toolkit::reexports::client::{Connection, Proxy, QueueHandle};
use smithay_client_toolkit::shell::wlr_layer::LayerSurface;
use smithay_client_toolkit::shell::xdg::window::{
    Window, WindowConfigure, WindowDecorations, WindowHandler,
};
pub(crate) use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::{delegate_xdg_shell, delegate_xdg_window, shell::WaylandSurface};

pub(crate) enum SurfaceRole {
    Layer(LayerSurface),
    Window(Window, Box<super::Renderer>),
}

impl SurfaceRole {
    pub(crate) fn wl_surface(&self) -> &WlSurface {
        match self {
            Self::Layer(layer) => layer.wl_surface(),
            Self::Window(window, _) => window.wl_surface(),
        }
    }
}

impl UiState {
    pub fn has_xdg_shell(&self) -> bool {
        self.xdg_shell.is_some()
    }

    pub fn has_settings_window(&self) -> bool {
        self.surfaces.contains_key(SETTINGS_SURFACE)
    }

    pub(crate) fn create_toplevel(&self, surface: WlSurface, id: &str) -> Option<Window> {
        let Some(shell) = &self.xdg_shell else {
            surface.destroy();
            return None;
        };
        let window = shell.create_window(surface, WindowDecorations::RequestServer, &self.qh);
        window.set_app_id(id);
        if id == GREETER_SURFACE {
            window.set_title("Kaze Login");
            window.set_fullscreen(None);
        } else {
            window.set_title("Kaze Settings");
            window.set_min_size(Some((650, 460)));
        }
        window.commit();
        Some(window)
    }
}

impl WindowHandler for UiState {
    fn request_close(&mut self, conn: &Connection, _: &QueueHandle<Self>, window: &Window) {
        if let Some(id) = self
            .surface_key_by_obj
            .get(&window.wl_surface().id())
            .cloned()
        {
            self.remove_surface(&id);
            self.pending_events
                .push(SystemEvent::SurfaceClosed { surface_id: id });
            let _ = conn.flush();
        }
    }

    fn configure(
        &mut self,
        conn: &Connection,
        _: &QueueHandle<Self>,
        window: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        let Some(id) = self
            .surface_key_by_obj
            .get(&window.wl_surface().id())
            .cloned()
        else {
            return;
        };
        let Some(surface) = self.surfaces.get_mut(&id) else {
            return;
        };
        surface.configured = true;
        let (w, h) = configure.new_size;
        let width = w.map_or(surface.logical_width, |w| w.get().min(8192));
        let height = h.map_or(surface.logical_height, |h| h.get().min(8192));
        if (width, height) != (surface.logical_width, surface.logical_height) {
            surface.logical_width = width;
            surface.logical_height = height;
            surface.dirty = true;
            surface.awaiting_relayout = true;
            self.pending_events.push(SystemEvent::SurfaceResized {
                surface_id: id,
                width,
                height,
            });
            if surface.frame_in_flight {
                // XDG resize/reconfigure can arrive without a callback for the previous size.
                surface.frame_in_flight = false;
            }
        } else if surface.dirty && !surface.frame_in_flight {
            self.draw_surface(&id);
            let _ = conn.flush();
        }
    }
}

delegate_xdg_shell!(UiState);
delegate_xdg_window!(UiState);
