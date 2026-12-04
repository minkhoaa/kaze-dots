use std::time::{SystemTime, UNIX_EPOCH};

pub type TimePoint = SystemTime;
pub type TickCallback = Box<dyn FnMut()>;
pub type PrecisionProvider = Box<dyn Fn() -> Precision>;
pub type DeadlineProvider = Box<dyn Fn() -> Option<TimePoint>>;

const NANOS_PER_SECOND: i128 = 1_000_000_000;
const NANOS_PER_MINUTE: i128 = NANOS_PER_SECOND * 60;
const NANOS_PER_MILLISECOND: i128 = 1_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Precision {
    #[default]
    Minute,
    Second,
}

pub(super) fn unix_nanos(time: TimePoint) -> i128 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_nanos() as i128,
        Err(error) => -(error.duration().as_nanos() as i128),
    }
}

pub(super) fn unix_seconds(time: TimePoint) -> i64 {
    unix_nanos(time)
        .div_euclid(NANOS_PER_SECOND)
        .clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

fn timeout_ms(nanos: i128) -> i32 {
    ((nanos + NANOS_PER_MILLISECOND - 1) / NANOS_PER_MILLISECOND).clamp(1, i32::MAX as i128) as i32
}

pub struct TimeService {
    tick_callback: Option<TickCallback>,
    precision_provider: Option<PrecisionProvider>,
    deadline_provider: Option<DeadlineProvider>,
    now: TimePoint,
    now_seconds: i64,
}

impl Default for TimeService {
    fn default() -> Self {
        Self::new()
    }
}

impl TimeService {
    pub fn new() -> Self {
        Self::at(SystemTime::now())
    }

    fn at(now: TimePoint) -> Self {
        Self {
            tick_callback: None,
            precision_provider: None,
            deadline_provider: None,
            now,
            now_seconds: unix_seconds(now),
        }
    }

    pub fn set_tick_callback(&mut self, callback: Option<TickCallback>) {
        self.tick_callback = callback;
    }

    pub fn set_precision_provider(&mut self, provider: Option<PrecisionProvider>) {
        self.precision_provider = provider;
    }

    pub fn set_deadline_provider(&mut self, provider: Option<DeadlineProvider>) {
        self.deadline_provider = provider;
    }

    pub fn precision(&self) -> Precision {
        self.precision_provider
            .as_ref()
            .map_or(Precision::Minute, |provider| provider())
    }

    pub fn poll_timeout_ms(&self) -> i32 {
        self.poll_timeout_at(SystemTime::now())
    }

    fn poll_timeout_at(&self, now: TimePoint) -> i32 {
        let now = unix_nanos(now);
        let unit = match self.precision() {
            Precision::Minute => NANOS_PER_MINUTE,
            Precision::Second => NANOS_PER_SECOND,
        };
        let boundary = timeout_ms(unit - now.rem_euclid(unit));
        if let Some(deadline) = self
            .deadline_provider
            .as_ref()
            .and_then(|provider| provider())
        {
            let deadline = unix_nanos(deadline);
            let rounded = deadline.div_euclid(NANOS_PER_SECOND) * NANOS_PER_SECOND;
            let target = (rounded
                + if deadline == rounded {
                    0
                } else {
                    NANOS_PER_SECOND
                })
            .max(now - now.rem_euclid(NANOS_PER_SECOND) + NANOS_PER_SECOND);
            boundary.min(timeout_ms(target - now))
        } else {
            boundary
        }
    }

    pub fn tick(&mut self) {
        self.tick_at(SystemTime::now(), false);
    }

    pub fn force_tick(&mut self) {
        self.tick_at(SystemTime::now(), true);
    }

    fn tick_at(&mut self, now: TimePoint, force: bool) {
        self.now = now;
        let seconds = unix_seconds(now);
        if force || seconds != self.now_seconds {
            self.now_seconds = seconds;
            if let Some(callback) = &mut self.tick_callback {
                callback();
            }
        }
    }

    pub fn now(&self) -> TimePoint {
        self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    #[test]
    fn boundaries_ceil_and_deadlines_never_spin_inside_current_second() {
        let now = UNIX_EPOCH + Duration::new(50, 999_999_999);
        let mut time = TimeService::at(now);
        assert_eq!(time.poll_timeout_at(now), 9001);
        time.set_deadline_provider(Some(Box::new(move || {
            Some(now + Duration::from_millis(100))
        })));
        assert_eq!(time.poll_timeout_at(now), 1001);
        time.set_deadline_provider(Some(Box::new(move || Some(now - Duration::from_secs(5)))));
        assert_eq!(time.poll_timeout_at(now), 1);
        time.set_deadline_provider(None);
        time.set_precision_provider(Some(Box::new(|| Precision::Second)));
        assert_eq!(time.poll_timeout_at(now), 1);
        assert_eq!(
            time.poll_timeout_at(UNIX_EPOCH - Duration::from_nanos(1)),
            1
        );
    }

    #[test]
    fn fires_once_per_changed_second_and_always_on_force() {
        let now = UNIX_EPOCH + Duration::from_secs(200);
        let mut time = TimeService::at(now);
        let count = Rc::new(Cell::new(0));
        let inside = count.clone();
        time.set_tick_callback(Some(Box::new(move || inside.set(inside.get() + 1))));
        let advanced = now + Duration::from_millis(1);
        time.tick_at(advanced, false);
        assert_eq!(time.now(), advanced);
        assert_eq!(count.get(), 0);
        time.tick_at(now + Duration::from_secs(1), false);
        time.tick_at(now, false);
        assert_eq!(count.get(), 2);
        time.force_tick();
        time.force_tick();
        assert_eq!(count.get(), 4);
    }
}
