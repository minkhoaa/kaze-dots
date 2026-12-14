use crate::idle_inhibitor::InhibitBackend;
use crate::{IdleNotifier, Notification};
use libc::c_void;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::os::fd::OwnedFd;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};

unsafe extern "C" {
    fn nt_idle_arm(
        notifier: *mut c_void,
        seat: *mut c_void,
        timeout: u32,
        input_only: bool,
        event: unsafe extern "C" fn(*mut c_void, bool),
        user: *mut c_void,
    ) -> *mut c_void;
    fn nt_idle_disarm(watch: *mut c_void);
    fn nt_idle_inhibit(manager: *mut c_void, surface: *mut c_void) -> *mut c_void;
    fn nt_idle_uninhibit(inhibitor: *mut c_void);
}

pub(crate) struct NativeHandle<T> {
    value: Cell<Option<T>>,
    release: fn(T),
}

impl<T> NativeHandle<T> {
    fn clear(&self) {
        if let Some(value) = self.value.take() {
            (self.release)(value);
        }
    }
}

impl<T: Copy> NativeHandle<T> {
    pub(crate) fn get(&self) -> Option<T> {
        self.value.get()
    }
}

impl<T> Drop for NativeHandle<T> {
    fn drop(&mut self) {
        self.clear();
    }
}

pub(crate) struct NativeHandles<T>(Vec<Weak<NativeHandle<T>>>);

impl<T> Default for NativeHandles<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> NativeHandles<T> {
    pub(crate) fn track(&mut self, value: T, release: fn(T)) -> Rc<NativeHandle<T>> {
        self.0.retain(|handle| handle.strong_count() != 0);
        let handle = Rc::new(NativeHandle {
            value: Cell::new(Some(value)),
            release,
        });
        self.0.push(Rc::downgrade(&handle));
        handle
    }

    pub(crate) fn clear(&mut self) {
        for handle in self.0.drain(..).filter_map(|handle| handle.upgrade()) {
            handle.clear();
        }
    }
}

type Events = Rc<RefCell<Vec<(Notification, bool)>>>;

struct WatchData {
    notification: Notification,
    events: Events,
}

struct Watch {
    object: NonNull<c_void>,
    data: NonNull<WatchData>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            nt_idle_disarm(self.object.as_ptr());
            drop(Box::from_raw(self.data.as_ptr()));
        }
    }
}

unsafe extern "C" fn event(data: *mut c_void, idle: bool) {
    if data.is_null() {
        return;
    }
    let data = unsafe { &*data.cast::<WatchData>() };
    if let Ok(mut events) = data.events.try_borrow_mut() {
        events.push((data.notification, idle));
    }
}

#[derive(Default)]
pub struct WaylandNotifier {
    globals: Option<(NonNull<c_void>, NonNull<c_void>)>,
    watches: HashMap<Notification, Watch>,
    events: Events,
}

impl WaylandNotifier {
    #[allow(
        clippy::missing_safety_doc,
        reason = "Requires live ext_idle_notifier_v1 and wl_seat libwayland-client proxies on the same queue, until cleared or dropped, and single-threaded dispatch"
    )]
    pub unsafe fn set_globals(&mut self, notifier: *mut c_void, seat: *mut c_void) {
        self.watches.clear();
        self.events.take();
        self.globals = NonNull::new(notifier).zip(NonNull::new(seat));
    }

    pub fn clear_globals(&mut self) {
        self.watches.clear();
        self.events.take();
        self.globals = None;
    }

    pub fn take_events(&mut self) -> Vec<(Notification, bool)> {
        self.events.take()
    }
}

impl IdleNotifier for WaylandNotifier {
    fn arm(&mut self, notification: Notification, timeout_ms: u32, input_only: bool) -> bool {
        let Some((notifier, seat)) = self.globals else {
            return false;
        };
        self.disarm(notification);
        let data = NonNull::from(Box::leak(Box::new(WatchData {
            notification,
            events: Rc::clone(&self.events),
        })));
        let raw = unsafe {
            nt_idle_arm(
                notifier.as_ptr(),
                seat.as_ptr(),
                timeout_ms,
                input_only,
                event,
                data.as_ptr().cast(),
            )
        };
        let Some(object) = NonNull::new(raw) else {
            unsafe {
                drop(Box::from_raw(data.as_ptr()));
            }
            return false;
        };
        self.watches.insert(notification, Watch { object, data });
        true
    }

    fn disarm(&mut self, notification: Notification) {
        self.watches.remove(&notification);
    }
}

pub struct WaylandInhibitor {
    _handle: Rc<NativeHandle<NonNull<c_void>>>,
}

#[derive(Default)]
pub struct WaylandInhibitBackend {
    manager: Option<NonNull<c_void>>,
    anchors: BTreeMap<u32, NonNull<c_void>>,
    inhibitors: NativeHandles<NonNull<c_void>>,
    logind_available: bool,
    logind: Option<OwnedFd>,
}

impl Drop for WaylandInhibitBackend {
    fn drop(&mut self) {
        self.clear_globals();
    }
}

impl WaylandInhibitBackend {
    #[allow(
        clippy::missing_safety_doc,
        reason = "Manager must be a live zwp_idle_inhibit_manager_v1 libwayland-client proxy on the owning queue until cleared, replaced or dropped"
    )]
    pub unsafe fn set_manager(&mut self, manager: *mut c_void) {
        let manager = NonNull::new(manager);
        if self.manager.is_some() && self.manager != manager {
            self.clear_globals();
        }
        self.manager = manager;
    }

    pub fn clear_globals(&mut self) {
        self.inhibitors.clear();
        self.manager = None;
        self.anchors.clear();
    }

    #[allow(
        clippy::missing_safety_doc,
        reason = "Non-null surfaces must be live wl_surface proxies on the same connection as the manager, with unique IDs for their lifetimes"
    )]
    pub unsafe fn set_anchors(&mut self, anchors: impl IntoIterator<Item = (u32, *mut c_void)>) {
        self.anchors = anchors
            .into_iter()
            .filter_map(|(id, ptr)| NonNull::new(ptr).map(|ptr| (id, ptr)))
            .collect();
    }

    pub fn set_logind_inhibitor(&mut self, available: bool, fd: Option<OwnedFd>) {
        self.logind_available = available;
        self.logind = if available { fd } else { None };
    }
}

impl InhibitBackend for WaylandInhibitBackend {
    type Surface = u32;
    type Inhibitor = WaylandInhibitor;

    fn wayland_available(&self) -> bool {
        self.manager.is_some()
    }
    fn logind_available(&self) -> bool {
        self.logind_available
    }
    fn acquire_logind(&mut self) -> Option<OwnedFd> {
        self.logind.take()
    }
    fn anchor_surfaces(&self) -> BTreeSet<Self::Surface> {
        self.anchors.keys().copied().collect()
    }

    fn create_wayland(&mut self, surface: Self::Surface) -> Option<Self::Inhibitor> {
        let surface = self.anchors.get(&surface)?;
        let manager = self.manager?;
        let raw = unsafe { nt_idle_inhibit(manager.as_ptr(), surface.as_ptr()) };
        Some(WaylandInhibitor {
            _handle: self.inhibitors.track(NonNull::new(raw)?, |object| unsafe {
                nt_idle_uninhibit(object.as_ptr())
            }),
        })
    }

    fn destroy_wayland(&mut self, inhibitor: Self::Inhibitor) {
        drop(inhibitor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inhibitor_can_outlive_globals() {
        for clear in [true, false] {
            let releases = Rc::new(Cell::new(0u32));
            let mut backend = WaylandInhibitBackend::default();
            let raw = NonNull::from(Box::leak(Box::new(Rc::clone(&releases)))).cast();
            let inhibitor = WaylandInhibitor {
                _handle: backend.inhibitors.track(raw, |raw| {
                    let count = unsafe { Box::from_raw(raw.cast::<Rc<Cell<u32>>>().as_ptr()) };
                    count.set(count.get() + 1);
                }),
            };
            if clear {
                backend.clear_globals();
                assert_eq!(releases.get(), 1);
            }
            drop(backend);
            assert_eq!(releases.get(), 1);
            drop(inhibitor);
            assert_eq!(releases.get(), 1);
        }
    }
}
