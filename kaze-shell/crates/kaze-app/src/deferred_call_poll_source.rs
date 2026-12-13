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

    fn refresh_fd(&mut self) {
        if self.fd < 0 {
            self.fd = DeferredCall::wake_fd();
        }
    }
}

impl Default for DeferredCallPollSource {
    fn default() -> Self {
        Self::new()
    }
}

impl PollSource for DeferredCallPollSource {
    fn poll_timeout_ms(&self) -> i32 {
        if self.fd < 0 {
            100
        } else {
            -1
        }
    }

    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        self.refresh_fd();
        if self.fd >= 0 {
            fds.push(readable(self.fd));
        }
    }

    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        if self.fd >= 0
            && !fds
                .get(start)
                .is_some_and(|fd| fd.revents & libc::POLLIN != 0)
        {
            return;
        }
        self.refresh_fd();
        if self.fd >= 0 {
            DeferredCall::drain_wake_fd();
        }
        for callback in DeferredCall::take_pending() {
            callback();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_wake_fd_after_initial_failure() {
        let mut source = DeferredCallPollSource { fd: -1 };
        assert!(source.poll_timeout_ms() > 0);
        let fd = DeferredCall::wake_fd();
        assert!(fd >= 0);

        let mut fds = Vec::new();
        source.append_poll_fds(&mut fds);

        assert_eq!(fds.len(), 1);
        assert_eq!(fds[0].fd, fd);
        assert_eq!(source.poll_timeout_ms(), -1);
    }
}
