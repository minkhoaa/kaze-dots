use super::{network_manager_security::KeyManagement, AccessPoint, Connectivity, NetworkSnapshot};
use crate::{call, get, managed_objects, proxy, set_property, Properties, SystemBus};
use futures_util::Stream;
use zbus::{
    zvariant::{OwnedObjectPath, Value},
    Message, Proxy,
};

pub(crate) const NAME: &str = "net.connman.iwd";
pub(crate) const PATH: &str = "/net/connman/iwd";
const DEVICE: &str = "net.connman.iwd.Device";
const STATION: &str = "net.connman.iwd.Station";
const DIAGNOSTIC: &str = "net.connman.iwd.StationDiagnostic";
const NETWORK: &str = "net.connman.iwd.Network";
const KNOWN: &str = "net.connman.iwd.KnownNetwork";

pub struct IwdService(SystemBus);

impl IwdService {
    pub fn new(bus: SystemBus) -> Self {
        Self(bus)
    }
    async fn target<'a>(&self, path: &'a str, interface: &'static str) -> zbus::Result<Proxy<'a>> {
        proxy(self.0.connection(), NAME, path, interface).await
    }

    pub async fn snapshot(&self) -> zbus::Result<NetworkSnapshot> {
        let objects = managed_objects(self.0.connection(), NAME, "/").await?;
        let mut snapshot = NetworkSnapshot::default();
        let mut stations: Vec<_> = objects
            .iter()
            .filter(|(_, interfaces)| interfaces.contains_key(STATION))
            .collect();
        stations.sort_by(|a, b| a.0.cmp(b.0));
        for (path, interfaces) in stations {
            let station = &interfaces[STATION];
            let state = get::<&str>(station, "State").unwrap_or_default();
            let device = interfaces.get(DEVICE);
            snapshot.state.wireless_enabled |= device
                .and_then(|props| get(props, "Powered"))
                .unwrap_or(true);
            snapshot.state.scanning |= get(station, "Scanning").unwrap_or(false);
            let order: Vec<(OwnedObjectPath, i16)> = call(
                &self.target(path.as_str(), STATION).await?,
                "GetOrderedNetworks",
                &(),
            )
            .await
            .unwrap_or_default();
            let connected = state == "connected" || state == "roaming";
            let resolving = state == "connecting";
            let station_selected = (connected && !snapshot.state.connected)
                || (resolving && !snapshot.state.connected && !snapshot.state.resolving);
            for (network, signal) in order {
                if let Some(props) = objects
                    .get(&network)
                    .and_then(|interfaces| interfaces.get(NETWORK))
                {
                    let ssid = get::<&str>(props, "Name")
                        .unwrap_or_default()
                        .as_bytes()
                        .to_vec();
                    let kind = get::<&str>(props, "Type").unwrap_or_default();
                    let active = get(props, "Connected").unwrap_or(false);
                    let strength = super::iwd_diagnostics::signal_percent(signal / 100);
                    if station_selected && active {
                        snapshot.state.ssid.clone_from(&ssid);
                        snapshot.state.signal_strength = strength;
                    }
                    snapshot.access_points.push(AccessPoint {
                        path: network,
                        device: path.clone(),
                        ssid,
                        strength,
                        frequency_mhz: 0,
                        secured: kind != "open",
                        key_management: if kind == "8021x" {
                            KeyManagement::Enterprise
                        } else {
                            KeyManagement::Psk
                        },
                        supports_psk: kind != "open" && kind != "8021x",
                        active,
                    });
                }
            }
            if station_selected {
                snapshot.state.kind = Connectivity::Wireless;
                snapshot.state.connected = connected;
                snapshot.state.resolving = resolving;
                snapshot.state.interface_name = device
                    .and_then(|props| get::<&str>(props, "Name"))
                    .unwrap_or_default()
                    .into();
                if connected {
                    if let Ok(diagnostics) = call::<_, Properties>(
                        &self.target(path.as_str(), DIAGNOSTIC).await?,
                        "GetDiagnostics",
                        &(),
                    )
                    .await
                    {
                        super::iwd_diagnostics::apply(&mut snapshot.state, &diagnostics);
                    }
                }
            }
        }
        if snapshot.state.kind == Connectivity::Unknown {
            snapshot.state.kind = Connectivity::None;
        }
        Ok(snapshot)
    }

    pub async fn scan(&self, station: &str) -> zbus::Result<()> {
        call(&self.target(station, STATION).await?, "Scan", &()).await
    }
    pub async fn connect(&self, network: &str) -> zbus::Result<()> {
        call(&self.target(network, NETWORK).await?, "Connect", &()).await
    }
    pub async fn disconnect(&self, station: &str) -> zbus::Result<()> {
        call(&self.target(station, STATION).await?, "Disconnect", &()).await
    }
    pub async fn forget(&self, known_network: &str) -> zbus::Result<()> {
        call(&self.target(known_network, KNOWN).await?, "Forget", &()).await
    }
    pub async fn set_powered(&self, device: &str, enabled: bool) -> zbus::Result<()> {
        set_property(
            &self.target(device, DEVICE).await?,
            "Powered",
            Value::from(enabled),
        )
        .await
    }
    pub async fn changes(&self) -> zbus::Result<impl Stream<Item = Message> + use<>> {
        crate::system_bus_poll_source::service_signals(self.0.connection(), NAME, "/").await
    }
}
