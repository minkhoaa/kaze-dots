use crate::{IdleNotifier, Notification};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

const HEARTBEAT: Duration = Duration::from_secs(1);
const RELEASE_DEBOUNCE: Duration = Duration::from_secs(1);
const FADE_MARGIN: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Dim,
    Undim,
    Lock,
    DisplayOff,
    DisplayOn,
    Suspend,
    LockAndSuspend,
    Command(String),
}

impl Action {
    fn locks(&self) -> bool {
        matches!(self, Self::Lock | Self::LockAndSuspend)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Behavior {
    pub name: String,
    pub enabled: bool,
    pub timeout_seconds: f64,
    pub locked_timeout_seconds: f64,
    pub on_idle: Action,
    pub on_resume: Option<Action>,
    pub resume_command: Option<String>,
}

impl Behavior {
    pub fn new(name: impl Into<String>, timeout_seconds: f64, on_idle: Action) -> Self {
        let on_resume = match on_idle {
            Action::Dim => Some(Action::Undim),
            Action::DisplayOff => Some(Action::DisplayOn),
            _ => None,
        };
        Self {
            name: name.into(),
            enabled: true,
            timeout_seconds,
            locked_timeout_seconds: 0.,
            on_idle,
            on_resume,
            resume_command: None,
        }
    }

    fn valid(&self) -> bool {
        self.enabled
            && [self.timeout_seconds, self.locked_timeout_seconds]
                .into_iter()
                .all(|value| value.is_finite() && value >= 0.)
            && (self.timeout_seconds > 0. || self.locked_timeout_seconds > 0.)
            && !matches!(&self.on_idle, Action::Command(command) if command.trim().is_empty())
    }

    fn timeout(&self, locked: bool) -> u32 {
        let seconds = if locked && self.locked_timeout_seconds > 0. {
            self.locked_timeout_seconds
        } else {
            self.timeout_seconds
        };
        if seconds <= 0. {
            0
        } else {
            (seconds * 1000.).ceil().clamp(1., f64::from(u32::MAX)) as u32
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Action {
        behavior: String,
        action: Action,
    },
    BeginGrace {
        behavior: String,
        generation: u64,
        fade: Duration,
        locks: bool,
    },
    EndGrace {
        generation: u64,
        cancelled: bool,
        locks: bool,
    },
    LiveIdleChanged,
    Inhibited(bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Waiting,
    Fading,
    Idled,
}

struct State {
    config: Behavior,
    phase: Phase,
    watch: Option<(Notification, u32)>,
}

#[derive(Default)]
pub struct IdleManager {
    behaviors: Vec<State>,
    locked: bool,
    sleeping: bool,
    screensaver: bool,
    release: Option<Instant>,
    manual: bool,
    wayland: bool,
    heartbeat: Option<Notification>,
    idle_since: Option<Instant>,
    generation: u64,
    fade: Option<Duration>,
    grace: Option<(u64, Instant, bool)>,
    grace_order: Vec<usize>,
    effects: Vec<Effect>,
}

impl IdleManager {
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.release
            .into_iter()
            .chain(self.grace.map(|(_, time, _)| time))
            .min()
    }

    pub fn inhibited(&self) -> bool {
        self.screensaver || self.release.is_some() || self.manual || self.wayland
    }

    pub fn live_idle_seconds(&self, now: Instant) -> u64 {
        if self.inhibited() || self.sleeping {
            return 0;
        }
        self.idle_since.map_or(0, |since| {
            now.saturating_duration_since(since).as_secs().max(1)
        })
    }

    fn generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    fn disarm(&mut self, notifier: &mut impl IdleNotifier) {
        if let Some(heartbeat) = self.heartbeat.take() {
            notifier.disarm(heartbeat);
        }
        for state in &mut self.behaviors {
            if let Some((watch, _)) = state.watch.take() {
                notifier.disarm(watch);
            }
        }
        if self.idle_since.take().is_some() {
            self.effects.push(Effect::LiveIdleChanged);
        }
    }

    fn arm_all(&mut self, notifier: &mut impl IdleNotifier) {
        if self.sleeping {
            return;
        }
        let heartbeat = Notification::Heartbeat(self.generation());
        self.heartbeat = notifier
            .arm(heartbeat, HEARTBEAT.as_millis() as u32, false)
            .then_some(heartbeat);
        for index in 0..self.behaviors.len() {
            self.rearm(index, notifier);
        }
    }

    pub fn reload(
        &mut self,
        behaviors: impl IntoIterator<Item = Behavior>,
        fade_seconds: f64,
        notifier: &mut impl IdleNotifier,
    ) {
        self.cancel_grace(false);
        for index in 0..self.behaviors.len() {
            self.resume(index);
        }
        self.disarm(notifier);
        self.behaviors = behaviors
            .into_iter()
            .filter(Behavior::valid)
            .map(|config| State {
                config,
                phase: Phase::Waiting,
                watch: None,
            })
            .collect();
        self.fade = (fade_seconds.is_finite() && fade_seconds > 0.0005).then(|| {
            Duration::from_millis((fade_seconds * 1_000.).round().clamp(1., 600_000.) as u64)
        });
        self.arm_all(notifier);
    }

    pub fn capabilities_changed(&mut self, notifier: &mut impl IdleNotifier) {
        self.cancel_grace(false);
        self.disarm(notifier);
        self.arm_all(notifier);
    }

    fn resume(&mut self, index: usize) {
        let state = &mut self.behaviors[index];
        if state.phase != Phase::Idled {
            return;
        }
        state.phase = Phase::Waiting;
        for action in state.config.on_resume.clone().into_iter().chain(
            state
                .config
                .resume_command
                .clone()
                .filter(|x| !x.is_empty())
                .map(Action::Command),
        ) {
            self.effects.push(Effect::Action {
                behavior: state.config.name.clone(),
                action,
            });
        }
    }

    fn rearm(&mut self, index: usize, notifier: &mut impl IdleNotifier) {
        self.resume(index);
        let generation = self.generation();
        let state = &mut self.behaviors[index];
        if let Some((watch, _)) = state.watch.take() {
            notifier.disarm(watch);
        }
        let millis = state.config.timeout(self.locked);
        if millis > 0 && !self.sleeping {
            let watch = Notification::Behavior { index, generation };
            if notifier.arm(watch, millis, false) {
                state.watch = Some((watch, millis));
            }
        }
    }

    fn sync_waiting(&mut self, notifier: &mut impl IdleNotifier, force: bool) {
        for index in 0..self.behaviors.len() {
            let state = &self.behaviors[index];
            if state.phase == Phase::Waiting
                && (force
                    || state.watch.map_or(0, |(_, ms)| ms) != state.config.timeout(self.locked))
            {
                self.rearm(index, notifier);
            }
        }
    }

    pub fn set_locked(&mut self, locked: bool, notifier: &mut impl IdleNotifier) {
        if self.locked == locked {
            return;
        }
        self.locked = locked;
        if locked {
            self.sync_waiting(notifier, false);
        } else {
            self.cancel_grace(false);
            for index in 0..self.behaviors.len() {
                self.rearm(index, notifier);
            }
        }
    }

    pub fn prepare_for_sleep(&mut self, sleeping: bool, notifier: &mut impl IdleNotifier) {
        if self.sleeping == sleeping {
            return;
        }
        self.sleeping = sleeping;
        if sleeping {
            self.cancel_grace(false);
            self.disarm(notifier);
        } else {
            self.arm_all(notifier);
        }
    }

    pub fn set_screensaver_locks(
        &mut self,
        count: i64,
        now: Instant,
        notifier: &mut impl IdleNotifier,
    ) {
        let was = self.inhibited();
        let next = count > 0;
        if self.screensaver != next {
            self.screensaver = next;
            self.release = (!next).then_some(now + RELEASE_DEBOUNCE);
        }
        self.inhibition_changed(was, now, notifier);
    }

    pub fn set_manual_inhibited(
        &mut self,
        active: bool,
        now: Instant,
        notifier: &mut impl IdleNotifier,
    ) {
        let was = self.inhibited();
        self.manual = active;
        self.inhibition_changed(was, now, notifier);
    }

    pub fn set_wayland_inhibited(
        &mut self,
        active: bool,
        now: Instant,
        notifier: &mut impl IdleNotifier,
    ) {
        let was = self.inhibited();
        self.wayland = active;
        self.inhibition_changed(was, now, notifier);
    }

    fn inhibition_changed(&mut self, was: bool, now: Instant, notifier: &mut impl IdleNotifier) {
        let active = self.inhibited();
        if active == was {
            return;
        }
        self.effects.push(Effect::Inhibited(active));
        if active {
            self.cancel_grace(true);
        } else {
            self.sync_waiting(notifier, true);
            if self.idle_since.is_some() {
                self.idle_since = Some(now.checked_sub(HEARTBEAT).unwrap_or(now));
            }
        }
        if self.idle_since.is_some() {
            self.effects.push(Effect::LiveIdleChanged);
        }
    }

    pub fn notification(
        &mut self,
        watch: Notification,
        idle: bool,
        now: Instant,
        notifier: &mut impl IdleNotifier,
    ) {
        if self.sleeping {
            return;
        }
        if self.heartbeat == Some(watch) {
            if !idle {
                self.activity(notifier);
            }
            if self.idle_since.is_some() != idle {
                self.idle_since = idle.then(|| now.checked_sub(HEARTBEAT).unwrap_or(now));
                if !self.inhibited() {
                    self.effects.push(Effect::LiveIdleChanged);
                }
            }
            return;
        }
        let Notification::Behavior { index, .. } = watch else {
            return;
        };
        let Some(state) = self.behaviors.get(index) else {
            return;
        };
        if !state.watch.is_some_and(|(current, _)| current == watch) {
            return;
        }
        if !idle {
            if state.phase == Phase::Fading {
                self.activity(notifier);
            } else if state.phase == Phase::Idled {
                self.resume(index);
                self.sync_waiting(notifier, false);
            }
            return;
        }
        if self.inhibited() || state.phase != Phase::Waiting {
            return;
        }
        let locks = state.config.on_idle.locks();
        if let Some(fade) = self.fade {
            if let Some((_, _, will_lock)) = &mut self.grace {
                *will_lock |= locks;
            } else {
                let behavior = state.config.name.clone();
                let generation = self.generation();
                self.grace = Some((generation, now + fade + FADE_MARGIN, locks));
                self.effects.push(Effect::BeginGrace {
                    behavior,
                    generation,
                    fade,
                    locks,
                });
            }
            self.behaviors[index].phase = Phase::Fading;
            self.grace_order.push(index);
        } else {
            Self::run(&mut self.behaviors[index], &mut self.effects);
        }
    }

    fn run(state: &mut State, effects: &mut Vec<Effect>) {
        state.phase = Phase::Idled;
        effects.push(Effect::Action {
            behavior: state.config.name.clone(),
            action: state.config.on_idle.clone(),
        });
    }

    pub fn activity(&mut self, notifier: &mut impl IdleNotifier) {
        if self.grace.is_some() {
            self.cancel_grace(true);
            self.sync_waiting(notifier, false);
        }
    }

    fn cancel_grace(&mut self, cancelled: bool) {
        if let Some((generation, _, locks)) = self.grace.take() {
            for index in self.grace_order.drain(..) {
                self.behaviors[index].phase = Phase::Waiting;
            }
            self.effects.push(Effect::EndGrace {
                generation,
                cancelled,
                locks,
            });
        }
    }

    pub fn fade_complete(&mut self, generation: u64) {
        if let Some((current, _, locks)) = self.grace {
            if generation != current {
                return;
            }
            self.grace = None;
            self.effects.push(Effect::EndGrace {
                generation,
                cancelled: false,
                locks,
            });
            for index in self.grace_order.drain(..) {
                Self::run(&mut self.behaviors[index], &mut self.effects);
            }
        }
    }

    pub fn dispatch_deadlines(&mut self, now: Instant, notifier: &mut impl IdleNotifier) {
        if self.release.is_some_and(|deadline| now >= deadline) {
            let was = self.inhibited();
            self.release = None;
            self.inhibition_changed(was, now, notifier);
        }
        if let Some((generation, deadline, _)) = self.grace {
            if now >= deadline {
                self.fade_complete(generation);
            }
        }
    }
}
