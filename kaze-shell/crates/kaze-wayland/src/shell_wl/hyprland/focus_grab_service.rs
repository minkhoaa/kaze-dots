use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use wayland_client::{
    protocol::{wl_registry::WlRegistry, wl_surface::WlSurface},
    Connection, Dispatch, Proxy, QueueHandle,
};

use crate::{
    core_wl::{
        popup_grab_host::PopupGrabHost,
        wayland_connection::{SurfaceId, WaylandConnection},
        wayland_extension::AdvertisedGlobal,
    },
    shell_wl::protocols::focus_grab::{
        hyprland_focus_grab_manager_v1::HyprlandFocusGrabManagerV1,
        hyprland_focus_grab_v1::{Event, HyprlandFocusGrabV1},
    },
};

#[derive(Default)]
pub struct GrabEvents(Mutex<GrabState>);

#[derive(Default)]
struct GrabState {
    cleared: bool,
    callback: Option<Box<dyn FnOnce() + Send>>,
}

impl GrabEvents {
    fn clear(&self) {
        let callback = {
            let mut state = self.0.lock().expect("focus grab state");
            state.cleared = true;
            state.callback.take()
        };
        if let Some(callback) = callback {
            callback();
        }
    }
}

pub struct FocusGrab {
    proxy: HyprlandFocusGrabV1,
    events: Arc<GrabEvents>,
}

impl FocusGrab {
    pub fn is_cleared(&self) -> bool {
        self.events.0.lock().expect("focus grab state").cleared
    }

    pub fn set_on_cleared(&self, callback: impl FnOnce() + Send + 'static) {
        {
            let mut state = self.events.0.lock().expect("focus grab state");
            if !state.cleared {
                state.callback = Some(Box::new(callback));
                return;
            }
        }
        callback();
    }

    pub fn add_surface(&self, surface: &WlSurface) {
        if !self.is_cleared() && surface.is_alive() {
            self.proxy.add_surface(surface);
        }
    }

    pub fn remove_surface(&self, surface: &WlSurface) {
        if !self.is_cleared() && surface.is_alive() {
            self.proxy.remove_surface(surface);
        }
    }

    pub fn commit(&self) {
        if !self.is_cleared() {
            self.proxy.commit();
        }
    }
}

impl Drop for FocusGrab {
    fn drop(&mut self) {
        if self.proxy.is_alive() {
            self.proxy.destroy();
        }
    }
}

#[derive(Default)]
pub struct FocusGrabService {
    manager: Option<(u32, HyprlandFocusGrabManagerV1)>,
}

impl FocusGrabService {
    pub fn bind<S: Dispatch<HyprlandFocusGrabManagerV1, ()> + 'static>(
        &mut self,
        registry: &WlRegistry,
        globals: &[AdvertisedGlobal],
        queue: &QueueHandle<S>,
    ) {
        let interface = HyprlandFocusGrabManagerV1::interface().name;
        let advertised =
            |global: &&AdvertisedGlobal| global.interface == interface && global.version >= 1;
        if self.manager.as_ref().is_some_and(|(name, proxy)| {
            proxy.is_alive()
                && globals
                    .iter()
                    .filter(advertised)
                    .any(|global| global.name == *name)
        }) {
            return;
        }
        self.release_globals();
        self.manager = globals
            .iter()
            .find(advertised)
            .map(|global| (global.name, registry.bind(global.name, 1, queue, ())));
    }

    pub fn available(&self) -> bool {
        self.manager
            .as_ref()
            .is_some_and(|(_, manager)| manager.is_alive())
    }

    pub fn create_grab<S: Dispatch<HyprlandFocusGrabV1, Arc<GrabEvents>> + 'static>(
        &self,
        queue: &QueueHandle<S>,
    ) -> Option<FocusGrab> {
        let (_, manager) = self
            .manager
            .as_ref()
            .filter(|(_, manager)| manager.is_alive())?;
        let events = Arc::new(GrabEvents::default());
        let proxy = manager.create_grab(queue, Arc::clone(&events));
        proxy.is_alive().then_some(FocusGrab { proxy, events })
    }

    pub fn release_globals(&mut self) {
        if let Some((_, manager)) = self
            .manager
            .take()
            .filter(|(_, manager)| manager.is_alive())
        {
            manager.destroy();
        }
    }
}

pub struct PopupFocusGrab {
    grab: FocusGrab,
    requested: HashSet<SurfaceId>,
    installed: HashMap<SurfaceId, WlSurface>,
}

impl PopupFocusGrab {
    pub fn new(grab: FocusGrab) -> Self {
        Self {
            grab,
            requested: HashSet::new(),
            installed: HashMap::new(),
        }
    }

    pub fn grab(&self) -> &FocusGrab {
        &self.grab
    }

    pub fn reconcile(&mut self, connection: &WaylandConnection) {
        if self.grab.is_cleared() {
            self.installed.clear();
            return;
        }
        let mut dirty = false;
        self.installed.retain(|id, surface| {
            if self.requested.contains(id) && surface.is_alive() {
                return true;
            }
            if surface.is_alive() {
                self.grab.remove_surface(surface);
                dirty = true;
            }
            false
        });
        for id in &self.requested {
            if let std::collections::hash_map::Entry::Vacant(entry) = self.installed.entry(*id) {
                if let Some(surface) = connection
                    .live_surface(*id)
                    .filter(|surface| surface.is_alive())
                {
                    self.grab.add_surface(surface);
                    entry.insert(surface.clone());
                    dirty = true;
                }
            }
        }
        if dirty {
            self.grab.commit();
        }
    }
}

impl PopupGrabHost for PopupFocusGrab {
    fn register_popup_surface(&mut self, surface: SurfaceId) {
        self.requested.insert(surface);
    }
    fn unregister_popup_surface(&mut self, surface: SurfaceId) {
        self.requested.remove(&surface);
    }
}

impl Drop for FocusGrabService {
    fn drop(&mut self) {
        self.release_globals();
    }
}

impl<S: Dispatch<HyprlandFocusGrabManagerV1, ()>> Dispatch<HyprlandFocusGrabManagerV1, (), S>
    for FocusGrabService
{
    fn event(
        _: &mut S,
        _: &HyprlandFocusGrabManagerV1,
        _: <HyprlandFocusGrabManagerV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<S>,
    ) {
    }
}

impl<S: Dispatch<HyprlandFocusGrabV1, Arc<GrabEvents>>>
    Dispatch<HyprlandFocusGrabV1, Arc<GrabEvents>, S> for FocusGrabService
{
    fn event(
        _: &mut S,
        proxy: &HyprlandFocusGrabV1,
        event: Event,
        events: &Arc<GrabEvents>,
        _: &Connection,
        _: &QueueHandle<S>,
    ) {
        let Event::Cleared = event;
        if proxy.is_alive() {
            proxy.destroy();
        }
        events.clear();
    }
}

#[cfg(test)]
mod wire_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn cleared_is_terminal_and_notifies_once() {
        let events = GrabEvents::default();
        let count = Arc::new(AtomicUsize::new(0));
        let calls = Arc::clone(&count);
        events.0.lock().expect("grab state").callback = Some(Box::new(move || {
            calls.fetch_add(1, Ordering::Relaxed);
        }));
        events.clear();
        events.clear();
        assert!(events.0.lock().expect("grab state").cleared);
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }
}
