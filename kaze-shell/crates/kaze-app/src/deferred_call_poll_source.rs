use kaze_core::core::deferred_call::DeferredCall;
use kaze_core::core::poll_source::{readable, PollFd, PollSource};

pub struct DeferredCallPollSource {
    fd: i32,
}

impl DeferredCallPollSource {
    pub fn new() -> Self {
        Self {
            fd: DeferredCall::wake_fd(),
        }
    }
}

impl Default for DeferredCallPollSource {
    fn default() -> Self {
        Self::new()
    }
}

impl PollSource for DeferredCallPollSource {
    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        fds.push(readable(self.fd));
    }

    fn dispatch(&mut self, _: &[PollFd], _: usize) {
        DeferredCall::drain_wake_fd();
        for callback in DeferredCall::take_pending() {
            callback();
        }
    }
}
