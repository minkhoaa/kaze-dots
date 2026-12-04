use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use wayland_client::{protocol::wl_registry::WlRegistry, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::{
    Event, ExtBackgroundEffectManagerV1,
};

use crate::core_wl::wayland_extension::AdvertisedGlobal;

#[derive(Default)]
pub struct BackgroundEffectGlobals {
    manager: Option<ExtBackgroundEffectManagerV1>,
    blur: Arc<AtomicBool>,
}

impl BackgroundEffectGlobals {
    pub fn bind<S: Dispatch<ExtBackgroundEffectManagerV1, Arc<AtomicBool>> + 'static>(
        &mut self,
        registry: &WlRegistry,
        globals: &[AdvertisedGlobal],
        queue: &QueueHandle<S>,
    ) {
        if self.manager().is_some() {
            return;
        }
        if let Some(global) = globals.iter().find(|global| {
            global.interface == ExtBackgroundEffectManagerV1::interface().name
                && global.version >= 1
        }) {
            self.blur = Arc::default();
            self.manager = Some(registry.bind(global.name, 1, queue, Arc::clone(&self.blur)));
        }
    }

    pub fn manager(&self) -> Option<&ExtBackgroundEffectManagerV1> {
        self.manager.as_ref().filter(|proxy| proxy.is_alive())
    }

    pub fn has_blur(&self) -> bool {
        self.manager().is_some() && self.blur.load(Ordering::Relaxed)
    }

    pub fn release_globals(&mut self) {
        if let Some(manager) = self.manager.take().filter(Proxy::is_alive) {
            manager.destroy();
        }
        self.blur.store(false, Ordering::Relaxed);
    }
}

impl Drop for BackgroundEffectGlobals {
    fn drop(&mut self) {
        self.release_globals();
    }
}

impl<S: Dispatch<ExtBackgroundEffectManagerV1, Arc<AtomicBool>>>
    Dispatch<ExtBackgroundEffectManagerV1, Arc<AtomicBool>, S> for BackgroundEffectGlobals
{
    fn event(
        _: &mut S,
        _: &ExtBackgroundEffectManagerV1,
        event: Event,
        blur: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<S>,
    ) {
        if let Event::Capabilities {
            flags: capabilities,
        } = event
        {
            blur.store(u32::from(capabilities) & 1 != 0, Ordering::Relaxed);
        }
    }
}
