use kaze_core::core::poll_source::{PollFd, PollSource};

use crate::core_wl::wayland_connection::WaylandConnection;

pub struct KeyRepeatPollSource<'a> {
    wayland: &'a mut WaylandConnection,
}

impl<'a> KeyRepeatPollSource<'a> {
    pub fn new(wayland: &'a mut WaylandConnection) -> Self {
        Self { wayland }
    }
}

impl PollSource for KeyRepeatPollSource<'_> {
    fn poll_timeout_ms(&self) -> i32 {
        self.wayland.repeat_poll_timeout_ms()
    }

    fn append_poll_fds(&mut self, _fds: &mut Vec<PollFd>) {}

    fn dispatch(&mut self, _fds: &[PollFd], _start: usize) {
        self.wayland.repeat_tick();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_wl::wayland_connection::ConnectionPurpose;

    #[test]
    fn reports_infinite_timeout_when_idle_and_adds_no_fds() {
        let mut conn = WaylandConnection::new(ConnectionPurpose::Primary);
        let mut source = KeyRepeatPollSource::new(&mut conn);
        assert_eq!(source.poll_timeout_ms(), -1);
        let mut fds = Vec::new();
        let start = source.add_poll_fds(&mut fds);
        assert_eq!(start, 0);
        assert!(fds.is_empty());
        source.dispatch(&fds, start);
    }
}
