use crate::location_service::{FetchRequest, LocationService};
use std::time::SystemTime;

pub struct LocationPollSource<'a> {
    service: &'a mut LocationService,
}

impl<'a> LocationPollSource<'a> {
    pub fn new(service: &'a mut LocationService) -> Self {
        Self { service }
    }

    pub fn poll_timeout_ms(&self, now: SystemTime) -> i32 {
        self.service.poll_timeout_ms(now)
    }

    pub fn dispatch(&mut self, now: SystemTime) -> Option<FetchRequest> {
        self.service.tick(now)
    }
}
