use std::os::fd::{AsFd, AsRawFd};
use std::time::Instant;

use kaze_core::core::poll_source::{PollFd, PollSource};

use crate::compositor_runtime::Request;

#[derive(Default)]
pub struct KeyboardLayoutPollSource {
    request: Option<Request>,
    result: Option<std::io::Result<Vec<u8>>>,
}

impl KeyboardLayoutPollSource {
    pub fn start(&mut self, request: Request) {
        self.request = Some(request);
        self.result = None;
    }
    pub fn take_result(&mut self) -> Option<std::io::Result<Vec<u8>>> {
        self.result.take()
    }
}

impl PollSource for KeyboardLayoutPollSource {
    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        if let Some(request) = &self.request {
            fds.push(PollFd {
                fd: request.as_fd().as_raw_fd(),
                events: request.interests(),
                revents: 0,
            });
        }
    }

    fn poll_timeout_ms(&self) -> i32 {
        self.request.as_ref().map_or(-1, |req| {
            i32::try_from(
                req.deadline()
                    .saturating_duration_since(Instant::now())
                    .as_nanos()
                    .div_ceil(1_000_000),
            )
            .unwrap_or(i32::MAX)
        })
    }

    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        let Some(request) = &mut self.request else {
            return;
        };
        let ready = fds
            .get(start)
            .filter(|fd| fd.fd == request.as_fd().as_raw_fd())
            .map_or(0, |fd| fd.revents);
        self.result = request.dispatch(ready, Instant::now()).transpose();
        if self.result.is_some() {
            self.request = None;
        }
    }
}
