use kaze_core::core::poll_source::{PollFd, PollSource};

use crate::ipc_service::IpcService;

pub struct IpcPollSource<'a> {
    ipc: &'a IpcService,
    count: usize,
}

impl<'a> IpcPollSource<'a> {
    pub fn new(ipc: &'a IpcService) -> Self {
        Self { ipc, count: 0 }
    }
}

impl PollSource for IpcPollSource<'_> {
    fn poll_timeout_ms(&self) -> i32 {
        self.ipc.poll_timeout_ms()
    }

    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        let start = fds.len();
        self.ipc.append_poll_fds(fds);
        self.count = fds.len() - start;
    }

    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        if let Some(owned) = fds.get(start..start.saturating_add(self.count)) {
            self.ipc.dispatch_poll(owned);
        }
    }
}
