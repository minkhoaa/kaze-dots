use crate::idle_grace_overlay::{IdleGraceOverlay, OverlayBackend, OverlayEvents};
use crate::idle_inhibitor::{Caffeine, IdleInhibitor, InhibitBackend, Unavailable};
use crate::idle_manager::{Behavior, Effect, IdleManager};
use crate::plugin_idle_watches::PluginIdleWatches;
use crate::wayland_idle::WaylandNotifier;
use crate::{IdleNotifier, Notification};
use kaze_core::core::poll_source::{PollFd, PollSource};
use std::time::Instant;

pub struct IdleSession<N: IdleNotifier, I: InhibitBackend, O: OverlayBackend> {
    manager: IdleManager,
    notifier: N,
    inhibitor: IdleInhibitor<I>,
    overlay: IdleGraceOverlay<O>,
    plugins: PluginIdleWatches,
}

impl<N: IdleNotifier, I: InhibitBackend, O: OverlayBackend> IdleSession<N, I, O> {
    pub fn new(notifier: N, inhibitor: I, overlay: O) -> Self {
        Self {
            manager: IdleManager::default(),
            notifier,
            inhibitor: IdleInhibitor::new(inhibitor),
            overlay: IdleGraceOverlay::new(overlay),
            plugins: PluginIdleWatches::default(),
        }
    }

    pub fn notifier_mut(&mut self) -> &mut N {
        &mut self.notifier
    }
    pub fn inhibitor_mut(&mut self) -> &mut I {
        self.inhibitor.backend_mut()
    }
    pub fn overlay_mut(&mut self) -> &mut O {
        self.overlay.backend_mut()
    }
    pub fn plugin_watches(&mut self) -> (&mut PluginIdleWatches, &mut N) {
        (&mut self.plugins, &mut self.notifier)
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.manager.deadline()
    }
    pub fn live_idle_seconds(&self, now: Instant) -> u64 {
        self.manager.live_idle_seconds(now)
    }
    pub fn inhibited(&self) -> bool {
        self.manager.inhibited()
    }
    pub fn manual_enabled(&self) -> bool {
        self.inhibitor.enabled()
    }

    pub fn reload(&mut self, behaviors: impl IntoIterator<Item = Behavior>, fade_seconds: f64) {
        self.manager
            .reload(behaviors, fade_seconds, &mut self.notifier);
    }

    pub fn capabilities_changed(&mut self) {
        self.manager.capabilities_changed(&mut self.notifier);
        self.plugins.capabilities_changed(&mut self.notifier);
    }

    pub fn set_locked(&mut self, locked: bool) {
        self.manager.set_locked(locked, &mut self.notifier);
    }

    pub fn set_screensaver_locks(&mut self, count: i64, now: Instant) {
        self.manager
            .set_screensaver_locks(count, now, &mut self.notifier);
    }

    pub fn set_wayland_inhibited(&mut self, active: bool, now: Instant) {
        self.manager
            .set_wayland_inhibited(active, now, &mut self.notifier);
    }

    pub fn sync_inhibitor(&mut self, now: Instant) {
        self.inhibitor.sync();
        self.manager
            .set_manual_inhibited(self.inhibitor.active(), now, &mut self.notifier);
    }

    pub fn caffeine(
        &mut self,
        command: Caffeine,
        now: Instant,
    ) -> Result<Option<bool>, Unavailable> {
        let changed = self.inhibitor.command(command)?;
        self.manager
            .set_manual_inhibited(self.inhibitor.active(), now, &mut self.notifier);
        Ok(changed)
    }

    pub fn prepare_for_sleep(&mut self, sleeping: bool) {
        self.manager.prepare_for_sleep(sleeping, &mut self.notifier);
        self.plugins.prepare_for_sleep(sleeping, &mut self.notifier);
    }

    pub fn outputs_changed(&mut self, now: Instant) {
        self.overlay.outputs_changed();
        self.inhibitor.outputs_changed();
        self.manager
            .set_manual_inhibited(self.inhibitor.active(), now, &mut self.notifier);
    }

    pub fn notifications(
        &mut self,
        notifications: impl IntoIterator<Item = (Notification, bool)>,
        now: Instant,
    ) {
        self.plugins
            .set_inhibited(self.manager.inhibited(), &mut self.notifier);
        for (watch, idle) in notifications {
            match watch {
                Notification::Plugin { .. } => self.plugins.notification(watch, idle),
                _ => self
                    .manager
                    .notification(watch, idle, now, &mut self.notifier),
            }
        }
    }

    pub fn activity(&mut self) {
        self.manager.activity(&mut self.notifier);
    }

    pub fn frame(&mut self, generation: u64, output: O::Output, now: Instant) {
        if let Some(done) = self.overlay.frame(generation, output, now) {
            self.manager.fade_complete(done);
        }
    }

    pub fn dispatch(&mut self, now: Instant, mut deliver: impl FnMut(Effect)) {
        self.manager.dispatch_deadlines(now, &mut self.notifier);
        loop {
            let effects = self.manager.take_effects();
            if effects.is_empty() {
                break;
            }
            for effect in effects {
                match &effect {
                    Effect::BeginGrace {
                        generation, fade, ..
                    } => {
                        if let Some(done) = self.overlay.show(*generation, *fade) {
                            self.manager.fade_complete(done);
                        }
                    }
                    Effect::EndGrace { .. } => self.overlay.hide(),
                    Effect::Inhibited(_) => self
                        .plugins
                        .set_inhibited(self.manager.inhibited(), &mut self.notifier),
                    _ => {}
                }
                deliver(effect);
            }
        }
    }
}

pub struct IdlePollSource<I: InhibitBackend, O: OverlayBackend, F> {
    pub session: IdleSession<WaylandNotifier, I, O>,
    pub receive: F,
}

impl<I: InhibitBackend, O: OverlayEvents, F: FnMut(Effect)> PollSource for IdlePollSource<I, O, F> {
    fn append_poll_fds(&mut self, _: &mut Vec<PollFd>) {}

    fn poll_timeout_ms(&self) -> i32 {
        self.session.deadline().map_or(-1, |deadline| {
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_nanos();
            remaining.div_ceil(1_000_000).min(i32::MAX as u128) as i32
        })
    }

    fn dispatch(&mut self, _: &[PollFd], _: usize) {
        let now = Instant::now();
        let notifications = self.session.notifier.take_events();
        self.session.notifications(notifications, now);
        self.session.dispatch(now, &mut self.receive);
        let frames = self.session.overlay.backend_mut().take_ready_outputs();
        if let Some(generation) = self.session.overlay.active_generation() {
            for output in frames {
                self.session.frame(generation, output, now);
            }
            self.session.dispatch(now, &mut self.receive);
        }
    }
}
