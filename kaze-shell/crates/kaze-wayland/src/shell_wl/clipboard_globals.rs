use wayland_client::{
    protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
    Dispatch, Proxy, QueueHandle,
};

use super::{
    bind,
    clipboard_service::ClipboardService,
    virtual_keyboard_service::{Manager as KeyboardManager, VirtualKeyboardService},
};
use crate::core_wl::wayland_extension::AdvertisedGlobal;

pub use wayland_protocols::ext::data_control::v1::client as ext;
pub use wayland_protocols_wlr::data_control::v1::client as wlr;

pub(crate) use ext::{
    ext_data_control_device_v1::ExtDataControlDeviceV1 as ExtDevice,
    ext_data_control_manager_v1::ExtDataControlManagerV1 as ExtManager,
};
pub(crate) use wlr::{
    zwlr_data_control_device_v1::ZwlrDataControlDeviceV1 as WlrDevice,
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1 as WlrManager,
};

#[derive(Default)]
pub struct ClipboardGlobals {
    pub ext: Option<ExtManager>,
    pub wlr: Option<WlrManager>,
    pub virtual_keyboard: Option<KeyboardManager>,
}

impl ClipboardGlobals {
    pub fn bind<S>(
        &mut self,
        registry: &WlRegistry,
        globals: &[AdvertisedGlobal],
        queue: &QueueHandle<S>,
    ) where
        S: Dispatch<ExtManager, ()>
            + Dispatch<WlrManager, ()>
            + Dispatch<KeyboardManager, ()>
            + 'static,
    {
        if !self.ext.as_ref().is_some_and(Proxy::is_alive) {
            self.ext = bind(registry, globals, queue, 1, 1);
        }
        if self.ext.is_none() && !self.wlr.as_ref().is_some_and(Proxy::is_alive) {
            self.wlr = bind(registry, globals, queue, 1, 2);
        }
        if !self.virtual_keyboard.as_ref().is_some_and(Proxy::is_alive) {
            self.virtual_keyboard = bind(registry, globals, queue, 1, 1);
        }
    }

    pub fn bind_services<S>(
        &self,
        clipboard: &mut ClipboardService,
        keyboard: &mut VirtualKeyboardService,
        seat: &WlSeat,
        queue: &QueueHandle<S>,
    ) where
        S: Dispatch<ExtDevice, ()> + Dispatch<WlrDevice, ()> + 'static,
    {
        clipboard.bind(self, seat, queue);
        keyboard.bind(self.virtual_keyboard.as_ref(), seat);
    }

    pub fn release_globals(&mut self) {
        if let Some(manager) = self.ext.take().filter(Proxy::is_alive) {
            manager.destroy();
        }
        if let Some(manager) = self.wlr.take().filter(Proxy::is_alive) {
            manager.destroy();
        }
        self.virtual_keyboard = None;
    }
}

impl Drop for ClipboardGlobals {
    fn drop(&mut self) {
        self.release_globals();
    }
}
