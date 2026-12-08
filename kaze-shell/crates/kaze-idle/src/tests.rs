use crate::idle_grace_overlay::{LayerSpec, OverlayBackend, GRACE_LAYER};
use crate::idle_inhibitor::{Caffeine, InhibitBackend};
use crate::idle_manager::{Action, Behavior, Effect};
use crate::idle_session::IdleSession;
use crate::wayland_idle::WaylandNotifier;
use crate::{IdleNotifier, Notification};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Default)]
struct FakeNotifier {
    watches: HashMap<Notification, (u32, bool)>,
    arm_attempts: Vec<(Notification, bool)>,
    input_supported: bool,
}

impl IdleNotifier for FakeNotifier {
    fn arm(&mut self, notification: Notification, millis: u32, input_only: bool) -> bool {
        self.arm_attempts.push((notification, input_only));
        if input_only && !self.input_supported {
            return false;
        }
        self.watches.insert(notification, (millis, input_only));
        true
    }

    fn disarm(&mut self, notification: Notification) {
        self.watches.remove(&notification);
    }
}

#[derive(Default)]
struct FakeInhibitor {
    logind: Option<OwnedFd>,
    logind_available: bool,
    anchors: BTreeSet<u32>,
    created: Vec<u32>,
    destroyed: Vec<u32>,
}

impl InhibitBackend for FakeInhibitor {
    type Surface = u32;
    type Inhibitor = u32;

    fn wayland_available(&self) -> bool {
        true
    }
    fn logind_available(&self) -> bool {
        self.logind_available
    }
    fn acquire_logind(&mut self) -> Option<OwnedFd> {
        self.logind.take()
    }
    fn anchor_surfaces(&self) -> BTreeSet<u32> {
        self.anchors.clone()
    }

    fn create_wayland(&mut self, surface: u32) -> Option<u32> {
        self.created.push(surface);
        Some(surface)
    }

    fn destroy_wayland(&mut self, inhibitor: u32) {
        self.destroyed.push(inhibitor);
    }
}

#[derive(Default)]
struct FakeOverlay {
    outputs: BTreeSet<u32>,
    mapped: BTreeSet<u32>,
    frames: Vec<u32>,
    paints: Vec<(u32, f32)>,
}

impl OverlayBackend for FakeOverlay {
    type Output = u32;
    type Surface = u32;

    fn eligible_outputs(&self) -> BTreeSet<u32> {
        self.outputs.clone()
    }

    fn create(&mut self, output: u32, spec: LayerSpec) -> Option<u32> {
        assert_eq!(spec, GRACE_LAYER);
        self.mapped.insert(output);
        Some(output)
    }

    fn paint_black(&mut self, surface: &u32, alpha: f32) {
        self.paints.push((*surface, alpha));
    }
    fn request_frame(&mut self, surface: &u32) {
        self.frames.push(*surface);
    }
    fn destroy(&mut self, surface: u32) {
        self.mapped.remove(&surface);
    }
}

type Session = IdleSession<FakeNotifier, FakeInhibitor, FakeOverlay>;

fn session() -> Session {
    IdleSession::new(
        FakeNotifier::default(),
        FakeInhibitor::default(),
        FakeOverlay {
            outputs: BTreeSet::from([1, 2]),
            ..FakeOverlay::default()
        },
    )
}

fn behavior(session: &mut Session, index: usize) -> Notification {
    session.notifier_mut().watches.keys().copied().find(|watch| matches!(watch, Notification::Behavior { index: candidate, .. } if index == *candidate)).expect("behavior watch")
}

fn heartbeat(session: &mut Session) -> Notification {
    session
        .notifier_mut()
        .watches
        .keys()
        .copied()
        .find(|watch| matches!(watch, Notification::Heartbeat(_)))
        .expect("heartbeat watch")
}

fn plugin(session: &mut Session, id: i32) -> Notification {
    session
        .notifier_mut()
        .watches
        .keys()
        .copied()
        .find(|watch| matches!(watch, Notification::Plugin { watch, .. } if *watch == id))
        .expect("plugin watch")
}

fn effects(session: &mut Session, now: Instant) -> Vec<Effect> {
    let mut events = vec![];
    session.dispatch(now, |effect| events.push(effect));
    events
}

fn grace(events: &[Effect]) -> u64 {
    events
        .iter()
        .find_map(|event| match event {
            Effect::BeginGrace { generation, .. } => Some(*generation),
            _ => None,
        })
        .expect("grace began")
}

#[test]
fn activity_cancels_joined_fade_and_late_frames_do_not_lock() {
    let now = Instant::now();
    let mut session = session();
    session.reload(
        [
            Behavior::new("dim", 10., Action::Dim),
            Behavior::new("lock", 12., Action::Lock),
        ],
        2.,
    );
    let dim = behavior(&mut session, 0);
    let lock = behavior(&mut session, 1);
    let live = heartbeat(&mut session);
    session.notifications([(live, true), (dim, true), (lock, true)], now);
    let generation = grace(&effects(&mut session, now));
    assert_eq!(session.overlay_mut().mapped, BTreeSet::from([1, 2]));
    session.frame(generation, 1, now);
    session.frame(generation, 1, now + Duration::from_secs(1));
    assert_eq!(session.overlay_mut().paints, [(1, 0.), (1, 0.5)]);
    session.notifications([(live, false), (dim, false), (lock, false)], now);
    assert!(effects(&mut session, now).contains(&Effect::EndGrace {
        generation,
        cancelled: true,
        locks: true
    }));
    assert!(session.overlay_mut().mapped.is_empty());
    session.frame(generation, 1, now + Duration::from_secs(2));
    assert!(effects(&mut session, now + Duration::from_secs(3)).is_empty());
}

#[test]
fn waits_for_every_output_then_ends_grace_before_running_actions() {
    let now = Instant::now();
    let mut session = session();
    session.reload(
        [
            Behavior::new("dpms", 10., Action::DisplayOff),
            Behavior::new("suspend", 30., Action::LockAndSuspend),
        ],
        0.1,
    );
    let dpms = behavior(&mut session, 0);
    let suspend = behavior(&mut session, 1);
    session.notifications([(suspend, true), (dpms, true)], now);
    let generation = grace(&effects(&mut session, now));
    session.frame(generation, 1, now);
    session.frame(generation, 2, now);
    let end = now + Duration::from_millis(100);
    session.frame(generation, 1, end);
    assert!(effects(&mut session, end).is_empty());
    session.frame(generation, 2, end);
    assert_eq!(
        effects(&mut session, end),
        [
            Effect::EndGrace {
                generation,
                cancelled: false,
                locks: true
            },
            Effect::Action {
                behavior: "suspend".into(),
                action: Action::LockAndSuspend
            },
            Effect::Action {
                behavior: "dpms".into(),
                action: Action::DisplayOff
            },
        ]
    );
    assert!(session.overlay_mut().mapped.is_empty());
}

#[test]
fn screen_saver_renewals_do_not_restart_countdowns_and_inputs_can_bypass() {
    let now = Instant::now();
    let mut session = session();
    session.reload([Behavior::new("lock", 10., Action::Lock)], 0.);
    let lock = behavior(&mut session, 0);
    let normal = Rc::new(RefCell::new(vec![]));
    let ignore = Rc::new(RefCell::new(vec![]));
    let (watches, notifier) = session.plugin_watches();
    let received = Rc::clone(&normal);
    watches.watch(
        (1, 1),
        10_000,
        false,
        move |idle| received.borrow_mut().push(idle),
        notifier,
    );
    let received = Rc::clone(&ignore);
    watches.watch(
        (1, 2),
        10_000,
        true,
        move |idle| received.borrow_mut().push(idle),
        notifier,
    );
    let regular = plugin(&mut session, 1);
    let input = plugin(&mut session, 2);
    assert!(session
        .notifier_mut()
        .arm_attempts
        .ends_with(&[(input, true), (input, false)]));
    session.set_screensaver_locks(1, now);
    session.notifications([(lock, true), (regular, true), (input, true)], now);
    assert!(normal.borrow().is_empty());
    assert_eq!(*ignore.borrow(), [true]);
    assert!(!effects(&mut session, now)
        .iter()
        .any(|e| matches!(e, Effect::Action { .. })));
    session.set_screensaver_locks(0, now);
    session.set_screensaver_locks(1, now + Duration::from_millis(500));
    effects(&mut session, now + Duration::from_secs(1));
    assert_eq!(behavior(&mut session, 0), lock);
    session.set_screensaver_locks(0, now + Duration::from_secs(1));
    effects(&mut session, now + Duration::from_secs(2));
    assert_ne!(behavior(&mut session, 0), lock);
    assert_ne!(plugin(&mut session, 1), regular);
    assert_eq!(plugin(&mut session, 2), input);
}

#[test]
fn toggles_inhibitors_uses_logind_when_available_and_resets_on_wake() -> std::io::Result<()> {
    let now = Instant::now();
    let mut session = session();
    let mut stage = Behavior::new("dpms", 10., Action::DisplayOff);
    stage.locked_timeout_seconds = 2.;
    session.reload([stage], 0.);
    let unlocked = behavior(&mut session, 0);
    session.set_locked(true);
    let locked = behavior(&mut session, 0);
    assert_ne!(unlocked, locked);
    assert_eq!(
        session.notifier_mut().watches.get(&locked),
        Some(&(2000, false))
    );
    session.notifications([(locked, true)], now);
    assert_eq!(
        effects(&mut session, now),
        [Effect::Action {
            behavior: "dpms".into(),
            action: Action::DisplayOff
        }]
    );
    session.prepare_for_sleep(true);
    assert!(session.notifier_mut().watches.is_empty());
    session.prepare_for_sleep(false);
    assert_ne!(behavior(&mut session, 0), locked);
    assert_eq!(
        effects(&mut session, now),
        [Effect::Action {
            behavior: "dpms".into(),
            action: Action::DisplayOn
        }]
    );
    session.inhibitor_mut().anchors.insert(4);
    assert!(matches!(
        session.caffeine(Caffeine::Enable, now),
        Ok(Some(true))
    ));
    assert!(session.inhibited());
    assert_eq!(session.inhibitor_mut().created, [4]);
    let fake = tempfile::tempfile()?.into();
    session.inhibitor_mut().logind_available = true;
    session.inhibitor_mut().logind = Some(fake);
    session.sync_inhibitor(now);
    assert_eq!(session.inhibitor_mut().destroyed, [4]);
    assert!(session.inhibited());
    assert!(matches!(
        session.caffeine(Caffeine::Toggle, now),
        Ok(Some(false))
    ));
    assert!(!session.inhibited());
    Ok(())
}

#[test]
fn wayland_adapter_handles_missing_globals_without_connection() {
    let mut notifier = WaylandNotifier::default();
    assert!(!notifier.arm(Notification::Heartbeat(1), 1000, false));
    notifier.clear_globals();
    assert!(notifier.take_events().is_empty());
}

#[test]
fn outputs_changed_preserves_logind_inhibitor_and_refreshes_wayland_anchors() -> std::io::Result<()>
{
    let now = Instant::now();
    let mut session = session();
    session.inhibitor_mut().logind_available = true;
    session.inhibitor_mut().logind = Some(tempfile::tempfile()?.into());
    assert!(matches!(
        session.caffeine(Caffeine::Enable, now),
        Ok(Some(true))
    ));
    assert!(session.inhibited());
    assert!(session.inhibitor_mut().created.is_empty());

    session.outputs_changed(now);
    assert!(session.inhibited());
    assert!(session.inhibitor_mut().created.is_empty());

    session.inhibitor_mut().logind_available = false;
    session.inhibitor_mut().anchors.insert(7);
    session.sync_inhibitor(now);
    assert!(session.inhibited());
    assert_eq!(session.inhibitor_mut().created, [7]);

    session.inhibitor_mut().anchors.clear();
    session.inhibitor_mut().anchors.insert(9);
    session.outputs_changed(now);
    assert!(session.inhibited());
    assert_eq!(session.inhibitor_mut().destroyed, [7]);
    assert_eq!(session.inhibitor_mut().created, [7, 9]);
    Ok(())
}

#[test]
fn native_c_shim_handles_null_pointers_safely() {
    use libc::{c_char, c_void};
    unsafe extern "C" fn dummy_idle(_: *mut c_void, _: bool) {}
    unsafe extern "C" fn dummy_ready(_: *mut c_void) {}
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
        fn nt_fade_new(
            compositor: *mut c_void,
            shm: *mut c_void,
            layer_shell: *mut c_void,
            viewporter: *mut c_void,
            output: *mut c_void,
            name: *const c_char,
            ready: unsafe extern "C" fn(*mut c_void),
            user: *mut c_void,
        ) -> *mut c_void;
        fn nt_fade_paint(surface: *mut c_void, alpha: u8);
        fn nt_fade_request_frame(surface: *mut c_void);
        fn nt_fade_free(surface: *mut c_void);
    }

    let null = std::ptr::null_mut();
    unsafe {
        assert!(nt_idle_arm(null, null, 1000, false, dummy_idle, null).is_null());
        nt_idle_disarm(null);
        assert!(nt_idle_inhibit(null, null).is_null());
        nt_idle_uninhibit(null);
        assert!(nt_fade_new(
            null,
            null,
            null,
            null,
            null,
            std::ptr::null(),
            dummy_ready,
            null
        )
        .is_null());
        nt_fade_paint(null, 128);
        nt_fade_request_frame(null);
        nt_fade_free(null);
    }
}

#[test]
fn reload_resumes_idled_behaviors_before_installing_new_config() {
    let now = Instant::now();
    let mut session = session();
    session.reload(
        [
            Behavior::new("dim", 5., Action::Dim),
            Behavior::new("dpms", 10., Action::DisplayOff),
        ],
        0.,
    );
    let dim = behavior(&mut session, 0);
    let dpms = behavior(&mut session, 1);
    session.notifications([(dim, true), (dpms, true)], now);
    assert_eq!(
        effects(&mut session, now),
        [
            Effect::Action {
                behavior: "dim".into(),
                action: Action::Dim,
            },
            Effect::Action {
                behavior: "dpms".into(),
                action: Action::DisplayOff,
            },
        ]
    );

    session.reload([Behavior::new("dim", 30., Action::Dim)], 0.);
    assert_eq!(
        effects(&mut session, now),
        [
            Effect::Action {
                behavior: "dim".into(),
                action: Action::Undim,
            },
            Effect::Action {
                behavior: "dpms".into(),
                action: Action::DisplayOn,
            },
        ]
    );
}
