use std::time::Instant;

use super::clipboard_service::ClipboardService;

#[derive(Default)]
pub struct ClipboardPollSource {
    transfers: Vec<u64>,
}

impl ClipboardPollSource {
    pub fn deadline(&self, service: &ClipboardService) -> Option<Instant> {
        if service.has_pending_orphan_adopt() {
            Some(Instant::now())
        } else {
            service.deadline()
        }
    }

    pub fn append_fds(&mut self, service: &ClipboardService, fds: &mut Vec<libc::pollfd>) -> usize {
        let start = fds.len();
        self.transfers.clear();
        for (id, fd) in service.poll_fds() {
            self.transfers.push(id);
            fds.push(fd);
        }
        start
    }

    pub fn dispatch(
        &mut self,
        service: &mut ClipboardService,
        fds: &[libc::pollfd],
        start: usize,
        now: Instant,
    ) {
        service.expire(now);
        if let Some(fds) = fds.get(start..) {
            for (id, fd) in self.transfers.drain(..).zip(fds) {
                service.dispatch_fd(id, fd.revents);
            }
        }
    }
}
