use crate::{calendar_reminder_monitor::CalendarReminderMonitor, calendar_types::unix_now};
use kaze_core::core::poll_source::{PollFd, PollSource};

pub struct CalendarReminderPollSource<'a>(pub &'a mut CalendarReminderMonitor);

impl PollSource for CalendarReminderPollSource<'_> {
    fn append_poll_fds(&mut self, _: &mut Vec<PollFd>) {}
    fn poll_timeout_ms(&self) -> i32 {
        self.0.next_wake().map_or(-1, |wake| {
            wake.saturating_sub(unix_now())
                .saturating_mul(1000)
                .clamp(0, i64::from(i32::MAX)) as i32
        })
    }
    fn dispatch(&mut self, _: &[PollFd], _: usize) {
        let now = unix_now();
        if self.0.next_wake().is_some_and(|wake| wake <= now) {
            self.0.evaluate(now);
        }
    }
}
