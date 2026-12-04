use std::os::fd::AsRawFd;
use std::time::Instant;

use kaze_core::core::poll_source::{PollFd, PollSource};

use crate::compositor_platform::Platform;

pub struct WorkspacePollSource<'a>(pub &'a mut Platform);

impl PollSource for WorkspacePollSource<'_> {
    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        fds.extend(self.0.poll_sources().map(|(fd, events)| PollFd {
            fd: fd.as_raw_fd(),
            events,
            revents: 0,
        }));
    }

    fn poll_timeout_ms(&self) -> i32 {
        let Some(deadline) = self.0.deadline() else {
            return -1;
        };
        let remaining = deadline.saturating_duration_since(Instant::now());
        let millis = remaining.as_nanos().div_ceil(1_000_000);
        i32::try_from(millis).unwrap_or(i32::MAX)
    }

    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        if let Some(fds) = fds.get(start..) {
            self.0.dispatch(fds, Instant::now());
        }
    }
}
