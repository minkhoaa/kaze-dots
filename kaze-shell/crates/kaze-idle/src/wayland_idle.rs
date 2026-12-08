use crate::idle_inhibitor::InhibitBackend;
use crate::{IdleNotifier, Notification};
use libc::c_void;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::os::fd::OwnedFd;
use std::ptr::NonNull;
use std::rc::Rc;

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
        let data_ptr = Box::into_raw(Box::new(WatchData {
            notification,
            events: Rc::clone(&self.events),
        }));
        let raw = unsafe {
            nt_idle_arm(
                notifier.as_ptr(),
                seat.as_ptr(),
                timeout_ms,
                input_only,
                event,
                data_ptr.cast(),
            )
        };
        let Some(object) = NonNull::new(raw) else {
            unsafe {
                drop(Box::from_raw(data_ptr));
            }
            return false;
        };
        self.watches.insert(
            notification,
            Watch {
                object,
                data: unsafe { NonNull::new_unchecked(data_ptr) },
            },
        );
        true
    }

    fn disarm(&mut self, notification: Notification) {
        self.watches.remove(&notification);
    }
}

pub struct WaylandInhibitor(NonNull<c_void>);

impl Drop for WaylandInhibitor {
    fn drop(&mut self) {
        unsafe { nt_idle_uninhibit(self.0.as_ptr()) };
    }
}

#[derive(Default)]
pub struct WaylandInhibitBackend {
    manager: Option<NonNull<c_void>>,
    anchors: BTreeMap<u32, NonNull<c_void>>,
    logind_available: bool,
    logind: Option<OwnedFd>,
}

impl WaylandInhibitBackend {
    #[allow(
        clippy::missing_safety_doc,
        reason = "Manager must be a live zwp_idle_inhibit_manager_v1 libwayland-client proxy on the owning queue until cleared or dropped"
    )]
    pub unsafe fn set_manager(&mut self, manager: *mut c_void) {
        self.manager = NonNull::new(manager);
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
        NonNull::new(raw).map(WaylandInhibitor)
    }

    fn destroy_wayland(&mut self, inhibitor: Self::Inhibitor) {
        drop(inhibitor);
    }
}
