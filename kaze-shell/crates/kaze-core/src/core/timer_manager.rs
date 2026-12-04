use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::log::Logger;
use super::poll_source::{PollFd, PollSource};

pub type TimerId = u64;
pub type TimerCallback = Box<dyn FnMut()>;

type Deadline = (Instant, TimerId);

struct Entry {
    interval: Duration,
    callback: TimerCallback,
    callback_type: &'static str,
    repeating: bool,
}

struct State {
    next_id: TimerId,
    entries: BTreeMap<Deadline, Entry>,
    deadlines: HashMap<TimerId, Instant>,
    in_flight: HashSet<TimerId>,
    canceled: HashSet<TimerId>,
}

#[derive(Clone)]
pub struct TimerManager(Rc<RefCell<State>>);

thread_local! {
    static INSTANCE: TimerManager = TimerManager::new();
}

impl Default for TimerManager {
    fn default() -> Self {
        Self::new()
    }
}

impl TimerManager {
    pub fn new() -> Self {
        Self(Rc::new(RefCell::new(State {
            next_id: 1,
            entries: BTreeMap::new(),
            deadlines: HashMap::new(),
            in_flight: HashSet::new(),
            canceled: HashSet::new(),
        })))
    }

    pub fn instance() -> Self {
        INSTANCE.with(Clone::clone)
    }

    pub fn start<F: FnMut() + 'static>(
        &self,
        existing_id: TimerId,
        delay: Duration,
        callback: F,
        repeating: bool,
    ) -> TimerId {
        self.cancel(existing_id);
        let mut state = self.0.borrow_mut();
        let id = state.next_id;
        state.next_id = id.checked_add(1).expect("timer ID space exhausted");
        let delay = delay.min(Duration::from_millis(i64::MAX as u64));
        let due = Instant::now() + delay;
        state.deadlines.insert(id, due);
        state.entries.insert(
            (due, id),
            Entry {
                interval: delay,
                callback: Box::new(callback),
                callback_type: std::any::type_name::<F>(),
                repeating,
            },
        );
        id
    }

    pub fn cancel(&self, id: TimerId) -> bool {
        let mut state = self.0.borrow_mut();
        if let Some(due) = state.deadlines.remove(&id) {
            let entry = state.entries.remove(&(due, id));
            drop(state);
            drop(entry);
            return true;
        }
        if state.in_flight.contains(&id) {
            state.canceled.insert(id);
            return true;
        }
        false
    }

    pub fn active(&self, id: TimerId) -> bool {
        let state = self.0.borrow();
        state.deadlines.contains_key(&id)
            || (state.in_flight.contains(&id) && !state.canceled.contains(&id))
    }

    pub fn poll_timeout_ms(&self) -> i32 {
        self.0
            .borrow()
            .entries
            .first_key_value()
            .map_or(-1, |(&(due, _), _)| {
                let nanos = due.saturating_duration_since(Instant::now()).as_nanos();
                nanos.div_ceil(1_000_000).min(i32::MAX as u128) as i32
            })
    }

    pub fn tick(&self) {
        let mut state = self.0.borrow_mut();
        let now = Instant::now();
        let mut due = Vec::new();
        while state
            .entries
            .first_key_value()
            .is_some_and(|(&(at, _), _)| at <= now)
        {
            let (deadline, entry) = state.entries.pop_first().expect("due timer");
            state.deadlines.remove(&deadline.1);
            state.in_flight.insert(deadline.1);
            due.push((deadline, entry));
        }
        drop(state);

        let mut due = due.into_iter();
        while let Some(((_, id), mut entry)) = due.next() {
            if self.finish_canceled(id) {
                continue;
            }
            let start = Instant::now();
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut entry.callback));
            let mut state = self.0.borrow_mut();
            state.in_flight.remove(&id);
            let canceled = state.canceled.remove(&id);
            if let Err(panic) = result {
                let mut discarded = Vec::new();
                for (deadline, entry) in due {
                    state.in_flight.remove(&deadline.1);
                    if state.canceled.remove(&deadline.1) {
                        discarded.push(entry);
                    } else {
                        state.deadlines.insert(deadline.1, deadline.0);
                        state.entries.insert(deadline, entry);
                    }
                }
                drop(state);
                drop(discarded);
                std::panic::resume_unwind(panic);
            }
            let ms = start.elapsed().as_secs_f32() * 1000.0;
            let callback_type = entry.callback_type;
            if entry.repeating && !canceled {
                let at = Instant::now() + entry.interval;
                state.deadlines.insert(id, at);
                state.entries.insert((at, id), entry);
            } else {
                drop(state);
                drop(entry);
                log_slow_callback(callback_type, id, ms);
                continue;
            }
            drop(state);
            log_slow_callback(callback_type, id, ms);
        }
    }

    fn finish_canceled(&self, id: TimerId) -> bool {
        let mut state = self.0.borrow_mut();
        if state.canceled.remove(&id) {
            state.in_flight.remove(&id);
            true
        } else {
            false
        }
    }
}

fn log_slow_callback(callback_type: &str, id: TimerId, ms: f32) {
    let log = Logger::new("timer");
    let message = format_args!("timer callback {callback_type} id={id} took {ms:.1}ms");
    if ms >= 1000.0 {
        log.warn(message);
    } else if ms >= 16.0 {
        log.debug(message);
    }
}

impl PollSource for TimerManager {
    fn append_poll_fds(&mut self, _: &mut Vec<PollFd>) {}

    fn poll_timeout_ms(&self) -> i32 {
        self.poll_timeout_ms()
    }

    fn dispatch(&mut self, _: &[PollFd], _: usize) {
        self.tick();
    }
}

pub struct Timer {
    manager: TimerManager,
    id: TimerId,
}

impl Default for Timer {
    fn default() -> Self {
        Self::new(TimerManager::instance())
    }
}

impl Timer {
    pub fn new(manager: TimerManager) -> Self {
        Self { manager, id: 0 }
    }

    pub fn start(&mut self, delay: Duration, callback: impl FnOnce() + 'static) {
        let mut callback = Some(callback);
        self.id = self.manager.start(
            self.id,
            delay,
            move || {
                if let Some(callback) = callback.take() {
                    callback();
                }
            },
            false,
        );
    }

    pub fn start_repeating(&mut self, interval: Duration, callback: impl FnMut() + 'static) {
        self.id = self.manager.start(self.id, interval, callback, true);
    }

    pub fn stop(&mut self) {
        self.manager.cancel(std::mem::take(&mut self.id));
    }

    pub fn active(&self) -> bool {
        self.manager.active(self.id)
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn start_replaces_and_drop_disarms() {
        let manager = TimerManager::new();
        let mut timer = Timer::new(manager.clone());
        let called = Rc::new(Cell::new(false));
        let result = called.clone();
        timer.start(Duration::from_secs(10), || panic!("replaced timer"));
        assert!(manager.poll_timeout_ms() > 0);
        timer.start(Duration::ZERO, move || result.set(true));
        assert_eq!(manager.poll_timeout_ms(), 0);
        manager.tick();
        assert!(called.get());
        assert!(!timer.active());
        timer.start(Duration::ZERO, || panic!("dropped timer"));
        drop(timer);
        manager.tick();
        assert_eq!(manager.poll_timeout_ms(), -1);
    }

    #[test]
    fn callbacks_can_cancel_due_entries_and_schedule_next_turn() {
        let manager = TimerManager::new();
        let victim = Rc::new(Cell::new(0));
        let id = victim.clone();
        let inside = manager.clone();
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        manager.start(
            0,
            Duration::ZERO,
            move || {
                assert!(inside.cancel(id.get()));
                let count = count.clone();
                inside.start(0, Duration::ZERO, move || count.set(1), false);
            },
            false,
        );
        victim.set(manager.start(0, Duration::ZERO, || panic!("canceled timer"), false));
        manager.tick();
        assert_eq!(calls.get(), 0);
        manager.tick();
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn repeating_zero_delay_fires_once_per_turn_and_can_cancel_itself() {
        let manager = TimerManager::new();
        let inside = manager.clone();
        let id = Rc::new(Cell::new(0));
        let own_id = id.clone();
        let mut calls = 0;
        id.set(manager.start(
            0,
            Duration::ZERO,
            move || {
                calls += 1;
                assert!(calls <= 2);
                assert!(inside.active(own_id.get()));
                if calls == 2 {
                    assert!(inside.cancel(own_id.get()));
                    assert!(!inside.active(own_id.get()));
                }
            },
            true,
        ));
        manager.tick();
        assert!(manager.active(id.get()));
        manager.tick();
        assert!(!manager.active(id.get()));
        manager.tick();
    }
}
