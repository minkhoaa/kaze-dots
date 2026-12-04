use super::NetworkState;
use std::{
    future::Future,
    net::{IpAddr, Ipv4Addr},
    time::Duration,
};
use tokio::{sync::watch, time::Instant};

pub const ENDPOINT: &str = "https://api.kaze-shell.dev/ip";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub interface: String,
    pub ipv4: Option<Ipv4Addr>,
    pub vpn: bool,
}

impl Route {
    pub fn for_state(state: &NetworkState, enabled: bool, offline: bool) -> Option<Self> {
        (enabled && !offline && state.connected).then(|| Self {
            interface: state.interface_name.clone(),
            ipv4: state.ipv4,
            vpn: state.vpn_connected,
        })
    }
}

pub struct ExternalIpService;

impl ExternalIpService {
    pub async fn run<F, Fut>(
        mut routes: watch::Receiver<Option<Route>>,
        address: watch::Sender<Option<IpAddr>>,
        mut fetch_fresh: F,
    ) where
        F: FnMut(&'static str) -> Fut,
        Fut: Future<Output = Option<String>>,
    {
        let mut previous = None;
        let mut last_attempt: Option<Instant> = None;
        loop {
            let route = routes.borrow_and_update().clone();
            if route != previous {
                address.send_replace(None);
                previous = route.clone();
                last_attempt = None;
            }
            let interval = if address.borrow().is_some() {
                Duration::from_secs(300)
            } else {
                Duration::from_secs(30)
            };
            if route.is_some() && last_attempt.is_none_or(|time| time.elapsed() >= interval) {
                for delay in [2, 4] {
                    let probe = async {
                        tokio::time::sleep(Duration::from_secs(delay)).await;
                        tokio::time::timeout(Duration::from_secs(10), fetch_fresh(ENDPOINT))
                            .await
                            .ok()
                            .flatten()
                    };
                    let response = tokio::select! {
                        changed = routes.changed() => {
                            if changed.is_err() { return; }
                            if *routes.borrow() != route { break; }
                            continue;
                        }
                        result = probe => result,
                    };
                    if *routes.borrow() != route {
                        break;
                    }
                    last_attempt = Some(Instant::now());
                    let ip = response
                        .as_deref()
                        .and_then(|text| text.trim().parse().ok());
                    address.send_replace(ip);
                    if ip.is_none() {
                        break;
                    }
                }
            }
            if *routes.borrow() != route {
                continue;
            }
            if routes.changed().await.is_err() {
                return;
            }
        }
    }
}
