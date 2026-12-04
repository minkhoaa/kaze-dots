pub use libc::pollfd as PollFd;

pub trait PollSource {
    fn add_poll_fds(&mut self, fds: &mut Vec<PollFd>) -> usize {
        let start = fds.len();
        self.append_poll_fds(fds);
        start
    }

    fn poll_timeout_ms(&self) -> i32 {
        -1
    }

    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>);

    fn dispatch(&mut self, fds: &[PollFd], start: usize);
}

pub fn readable(fd: i32) -> PollFd {
    PollFd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Source;
    impl PollSource for Source {
        fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
            fds.push(readable(3));
        }

        fn dispatch(&mut self, fds: &[PollFd], start: usize) {
            assert_eq!(fds[start].fd, 3);
        }
    }

    #[test]
    fn preserves_registration_offset_and_default_timeout() {
        let mut fds = vec![readable(2)];
        let start = Source.add_poll_fds(&mut fds);
        assert_eq!(start, 1);
        assert_eq!(Source.poll_timeout_ms(), -1);
        Source.dispatch(&fds, start);
    }
}
