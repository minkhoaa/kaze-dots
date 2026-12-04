use std::time::{Duration, Instant};

use super::timer_manager::{Timer, TimerManager};

pub const DEFAULT_INTERVAL: Duration = Duration::from_millis(33);

pub struct FrameRateLimiter {
    interval: Duration,
    last_step_at: Option<Instant>,
    revive: Timer,
}

impl Default for FrameRateLimiter {
    fn default() -> Self {
        Self::new(DEFAULT_INTERVAL)
    }
}

impl FrameRateLimiter {
    pub fn new(interval: Duration) -> Self {
        Self::with_manager(interval, TimerManager::instance())
    }

    pub fn with_manager(interval: Duration, manager: TimerManager) -> Self {
        Self {
            interval,
            last_step_at: None,
            revive: Timer::new(manager),
        }
    }

    pub fn should_step(&mut self, revive: impl FnOnce() + 'static) -> bool {
        let now = Instant::now();
        if let Some(remaining) = self
            .last_step_at
            .and_then(|last| self.interval.checked_sub(now - last))
            .filter(|remaining| !remaining.is_zero())
        {
            if !self.revive.active() {
                let ms = remaining.as_millis().clamp(1, u64::MAX as u128) as u64;
                self.revive.start(Duration::from_millis(ms), revive);
            }
            return false;
        }
        self.last_step_at = Some(now);
        true
    }

    pub fn reset(&mut self) {
        self.last_step_at = None;
        self.revive.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipped_frames_share_one_revival_and_reset_disarms() {
        let manager = TimerManager::new();
        let mut limiter = FrameRateLimiter::with_manager(Duration::from_secs(10), manager.clone());
        assert!(limiter.should_step(|| panic!("first step must not schedule")));
        assert!(!limiter.should_step(|| panic!("reset must cancel")));
        let id = manager.poll_timeout_ms();
        assert!(!limiter.should_step(|| panic!("second skip must not replace")));
        assert!((1..=id).contains(&manager.poll_timeout_ms()));
        limiter.reset();
        assert_eq!(manager.poll_timeout_ms(), -1);
        assert!(limiter.should_step(|| {}));
    }
}
