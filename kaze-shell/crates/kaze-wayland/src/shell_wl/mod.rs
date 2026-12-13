use wayland_client::{protocol::wl_registry::WlRegistry, Dispatch, Proxy, QueueHandle};

use crate::core_wl::wayland_extension::AdvertisedGlobal;

pub mod background_effect_globals;
pub mod capture_globals;
pub mod clipboard_globals;
pub mod clipboard_poll_source;
pub mod clipboard_service;
pub mod clipboard_thumbnailer;
pub mod compositor_globals;
pub mod ext_foreign_toplevels;
pub mod foreign_toplevels;
pub mod hyprland;
pub mod layer_shell;
pub mod layer_surface;
pub mod output_management_globals;
pub mod output_power_globals;
pub mod output_probe;
pub mod protocols;
pub mod shell_globals;
pub mod state;
pub mod virtual_keyboard_service;
pub mod wayland_protocol_policy;
pub mod wayland_toplevels;
pub mod workspace_protocols;

macro_rules! global_group {
    ($name:ident { $($field:ident: $proxy:ty => $min:literal..=$max:literal, $release:expr;)+ }) => {
        #[derive(Default)]
        pub struct $name {
            $(pub $field: Option<$proxy>,)+
        }

        impl $name {
            pub fn bind<S>(&mut self, registry: &wayland_client::protocol::wl_registry::WlRegistry, globals: &[crate::core_wl::wayland_extension::AdvertisedGlobal], queue: &wayland_client::QueueHandle<S>)
            where S: 'static $(+ wayland_client::Dispatch<$proxy, ()>)+ {
                $(if !self.$field.as_ref().is_some_and(wayland_client::Proxy::is_alive) {
                    self.$field = super::bind(registry, globals, queue, $min, $max);
                })+
            }

            pub fn release_globals(&mut self) {
                $(if let Some(proxy) = self.$field.take().filter(wayland_client::Proxy::is_alive) {
                    ($release)(&proxy);
                })+
            }
        }

        impl Drop for $name {
            fn drop(&mut self) { self.release_globals(); }
        }
    };
}

use global_group;

pub fn bind<P, S>(
    registry: &WlRegistry,
    globals: &[AdvertisedGlobal],
    queue: &QueueHandle<S>,
    min: u32,
    max: u32,
) -> Option<P>
where
    P: Proxy + 'static,
    S: Dispatch<P, ()> + 'static,
{
    let interface = P::interface();
    let global = globals.iter().find(|global| {
        global.interface == interface.name
            && global.version >= min
            && min <= max.min(interface.version)
    })?;
    Some(registry.bind(
        global.name,
        global.version.min(max).min(interface.version),
        queue,
        (),
    ))
}
