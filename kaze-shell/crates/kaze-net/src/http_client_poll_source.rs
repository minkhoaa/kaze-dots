use kaze_core::core::poll_source::{PollFd, PollSource};

use crate::http_client::HttpClient;

pub struct HttpClientPollSource<'a> {
    client: &'a mut HttpClient,
}

impl<'a> HttpClientPollSource<'a> {
    pub fn new(client: &'a mut HttpClient) -> Self {
        Self { client }
    }
}

impl PollSource for HttpClientPollSource<'_> {
    fn poll_timeout_ms(&self) -> i32 {
        self.client.timeout_ms()
    }

    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        self.client.add_poll_fds(fds);
    }

    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        self.client.dispatch(fds, start);
    }
}
