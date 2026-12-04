use std::collections::BTreeMap;
use std::time::Instant;

use kaze_core::core::poll_source::{readable, PollFd, PollSource};

use super::pixel_stream_client::PixelStreamClient;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PixelStreamClientId(u64);

#[derive(Default)]
pub struct PixelStreamService {
    clients: BTreeMap<PixelStreamClientId, PixelStreamClient>,
    polled: Vec<(PixelStreamClientId, u64)>,
    next_id: u64,
}

impl PixelStreamService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, client: PixelStreamClient) -> PixelStreamClientId {
        let id = PixelStreamClientId(self.next_id);
        self.next_id += 1;
        self.clients.insert(id, client);
        id
    }

    pub fn remove(&mut self, id: PixelStreamClientId) -> Option<PixelStreamClient> {
        self.clients.remove(&id)
    }

    pub fn client(&self, id: PixelStreamClientId) -> Option<&PixelStreamClient> {
        self.clients.get(&id)
    }

    pub fn client_mut(&mut self, id: PixelStreamClientId) -> Option<&mut PixelStreamClient> {
        self.clients.get_mut(&id)
    }
}

impl PollSource for PixelStreamService {
    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        self.polled.clear();
        for (&id, client) in &self.clients {
            if let Some(connection) = client.connection_id() {
                fds.push(readable(client.fd()));
                self.polled.push((id, connection));
            }
        }
    }

    fn poll_timeout_ms(&self) -> i32 {
        let Some(next) = self
            .clients
            .values()
            .filter_map(PixelStreamClient::retry_at)
            .min()
        else {
            return -1;
        };
        next.saturating_duration_since(Instant::now())
            .as_nanos()
            .div_ceil(1_000_000)
            .min(i32::MAX as u128) as i32
    }

    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        for ((id, connection), entry) in self.polled.drain(..).zip(fds.iter().skip(start)) {
            if entry.revents == 0 {
                continue;
            }
            if let Some(client) = self.clients.get_mut(&id) {
                if client.connection_id() == Some(connection) && client.fd() == entry.fd {
                    client.dispatch(entry.revents);
                }
            }
        }
        let now = Instant::now();
        for client in self.clients.values_mut() {
            client.tick(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixel_stream_client::tests::{memfd, send, Companion};
    use std::os::fd::AsFd;

    #[test]
    fn drives_connections_and_routes_poll_results_after_removal() {
        let first = Companion::new();
        let second = Companion::new();
        let mut service = PixelStreamService::new();
        assert_eq!(service.poll_timeout_ms(), -1);
        let mut client = PixelStreamClient::new();
        client.set_path(first.path());
        let removed_id = service.add(client);
        let mut client = PixelStreamClient::new();
        client.set_path(second.path());
        let live_id = service.add(client);

        let mut fds = vec![readable(-1)];
        assert_eq!(service.poll_timeout_ms(), 0);
        let start = service.add_poll_fds(&mut fds);
        assert_eq!(fds.len(), start);
        service.dispatch(&fds, start);
        let removed_peer = first.accept();
        let live_peer = second.accept();
        assert_eq!(service.poll_timeout_ms(), -1);

        let start = service.add_poll_fds(&mut fds);
        let removed = service.remove(removed_id).expect("registered client");
        assert!(service.client(removed_id).is_none());
        let file = memfd(&[23, 42, 0, 255], true);
        for peer in [&removed_peer, &live_peer] {
            send(peer, &[1, 2, 1, 1], &[file.as_fd()]);
            send(peer, &[2, 2], &[]);
        }
        assert_eq!(
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 0) },
            2
        );
        service.dispatch(&fds, start);
        assert!(removed.frame().is_none());
        let live = service.client(live_id).expect("remaining client");
        assert_eq!(live.frame().expect("routed frame").pixels, [23, 42, 0, 255]);
    }

    #[test]
    fn stale_events_do_not_disconnect_a_replacement_connection() {
        let companion = Companion::new();
        let mut client = PixelStreamClient::new();
        client.set_path(companion.path());
        client.tick(Instant::now());
        let _original = companion.accept();
        let mut service = PixelStreamService::new();
        let id = service.add(client);
        let mut fds = Vec::new();
        let start = service.add_poll_fds(&mut fds);

        let client = service.client_mut(id).expect("registered client");
        client.reconnect();
        client.tick(Instant::now());
        let _replacement = companion.accept();
        fds[start].fd = client.fd();
        fds[start].revents = libc::POLLERR;
        service.dispatch(&fds, start);
        assert!(service.client(id).expect("registered client").connected());
    }
}
