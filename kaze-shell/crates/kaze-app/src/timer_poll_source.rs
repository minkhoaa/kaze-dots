use kaze_core::core::poll_source::{PollFd, PollSource};
use kaze_core::core::timer_manager::TimerManager;

pub struct TimerPollSource {
    timers: TimerManager,
}

impl TimerPollSource {
    pub fn new(timers: TimerManager) -> Self {
        Self { timers }
    }
}

impl PollSource for TimerPollSource {
    fn poll_timeout_ms(&self) -> i32 {
        self.timers.poll_timeout_ms()
    }

    fn append_poll_fds(&mut self, _: &mut Vec<PollFd>) {}

    fn dispatch(&mut self, _: &[PollFd], _: usize) {
        self.timers.tick();
    }
}
