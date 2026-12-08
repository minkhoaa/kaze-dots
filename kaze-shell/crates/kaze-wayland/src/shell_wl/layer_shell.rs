use std::collections::HashMap;

use wayland_client::{backend::ObjectId, protocol::wl_surface::WlSurface, Proxy};
use wayland_protocols::xdg::shell::client::xdg_popup::XdgPopup;
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::ZwlrLayerShellV1,
    zwlr_layer_surface_v1::{KeyboardInteractivity, ZwlrLayerSurfaceV1},
};

use super::layer_surface::LayerSurface;

super::global_group!(LayerShellGlobals {
    manager: ZwlrLayerShellV1 => 1..=4, |proxy: &ZwlrLayerShellV1| { if proxy.version() >= 3 { proxy.destroy(); } };
});

#[derive(Default)]
pub struct LayerShell {
    pub globals: LayerShellGlobals,
    surfaces: HashMap<ObjectId, ZwlrLayerSurfaceV1>,
}

impl LayerShell {
    pub fn register_surface(&mut self, surface: &LayerSurface) {
        self.surfaces.retain(|_, role| role.is_alive());
        self.surfaces
            .insert(surface.surface().id(), surface.role().clone());
    }

    pub fn unregister_surface(&mut self, surface: &WlSurface) {
        self.surfaces.remove(&surface.id());
    }

    pub fn layer_surface_for(&self, surface: &WlSurface) -> Option<&ZwlrLayerSurfaceV1> {
        self.surfaces
            .get(&surface.id())
            .filter(|role| role.is_alive())
    }

    pub fn attach_popup(&self, surface: &WlSurface, popup: &XdgPopup) -> bool {
        let Some(role) = self.layer_surface_for(surface) else {
            return false;
        };
        if !popup.is_alive() {
            return false;
        }
        role.get_popup(popup);
        true
    }

    pub fn popup_keyboard_grab(&self, parent: &LayerSurface) -> Option<PopupKeyboardGrab> {
        let surface = parent.surface();
        let role = self.layer_surface_for(surface)?;
        if role.version() < 4 || parent.is_closed() {
            return None;
        }
        role.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
        surface.commit();
        Some(PopupKeyboardGrab {
            surface: surface.clone(),
            role: role.clone(),
            previous: parent.config().keyboard,
        })
    }
}

pub struct PopupKeyboardGrab {
    surface: WlSurface,
    role: ZwlrLayerSurfaceV1,
    previous: KeyboardInteractivity,
}

impl Drop for PopupKeyboardGrab {
    fn drop(&mut self) {
        if self.surface.is_alive() && self.role.is_alive() {
            self.role.set_keyboard_interactivity(self.previous);
            self.surface.commit();
        }
    }
}
