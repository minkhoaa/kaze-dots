use crate::calendar_service::CalendarService;
use kaze_core::core::poll_source::{readable, PollFd, PollSource};

pub struct CalendarPollSource<'a>(pub &'a mut CalendarService);

impl PollSource for CalendarPollSource<'_> {
    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        fds.push(readable(self.0.wake_fd()));
        self.0.add_http_fds(fds);
    }
    fn poll_timeout_ms(&self) -> i32 {
        self.0.timeout_ms()
    }
    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        self.0.dispatch_http(fds, start + 1);
        self.0.dispatch_work();
    }
}
