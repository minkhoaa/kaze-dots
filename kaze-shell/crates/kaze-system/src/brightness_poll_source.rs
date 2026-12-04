use crate::brightness_service::{BrightnessJob, BrightnessService};
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::time::{Instant, SystemTime};

pub struct BrightnessPollSource<'a> {
    service: &'a mut BrightnessService,
}

impl<'a> BrightnessPollSource<'a> {
    pub fn new(service: &'a mut BrightnessService) -> Self {
        Self { service }
    }
    pub fn watch_fd(&self) -> Option<BorrowedFd<'_>> {
        self.service.watch_fd()
    }

    pub fn add_poll_fds(&self, fds: &mut Vec<libc::pollfd>) {
        if let Some(fd) = self.watch_fd() {
            fds.push(libc::pollfd {
                fd: fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
        }
    }

    pub fn poll_timeout_ms(&self, now: Instant, wall: SystemTime) -> i32 {
        let work = self
            .service
            .work_deadline(now)
            .map(|when| when.saturating_duration_since(now));
        let schedule = self
            .service
            .schedule_deadline()
            .map(|when| when.duration_since(wall).unwrap_or_default());
        work.into_iter().chain(schedule).min().map_or(-1, |delay| {
            i32::try_from(delay.as_nanos().div_ceil(1_000_000)).unwrap_or(i32::MAX)
        })
    }

    pub fn dispatch(
        &mut self,
        fd: Option<&libc::pollfd>,
        now: Instant,
        wall: SystemTime,
    ) -> io::Result<Option<BrightnessJob>> {
        if fd.is_some_and(|fd| {
            fd.revents & libc::POLLIN != 0
                && self
                    .watch_fd()
                    .is_some_and(|watch| watch.as_raw_fd() == fd.fd)
        }) {
            self.service.dispatch_watch(now, wall)?;
        }
        if self
            .service
            .schedule_deadline()
            .is_some_and(|at| at <= wall)
        {
            self.service.tick_schedule(now, wall);
        }
        Ok(self.service.take_job(now))
    }
}
