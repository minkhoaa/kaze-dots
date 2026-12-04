use crate::weather_service::{FetchRequest, WeatherService};
use std::time::SystemTime;

pub struct WeatherPollSource<'a> {
    service: &'a mut WeatherService,
}

impl<'a> WeatherPollSource<'a> {
    pub fn new(service: &'a mut WeatherService) -> Self {
        Self { service }
    }

    pub fn poll_timeout_ms(&self, now: SystemTime) -> i32 {
        self.service.poll_timeout_ms(now)
    }

    pub fn dispatch(&mut self, now: SystemTime) -> Option<FetchRequest> {
        self.service.tick(now)
    }
}
