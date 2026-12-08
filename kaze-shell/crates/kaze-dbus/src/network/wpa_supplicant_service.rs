use super::{
    network_manager_security::KeyManagement, network_types::take, owned, AccessPoint, Connectivity,
    NetworkSnapshot,
};
use crate::{all_properties, call, get, property, proxy, Properties, SystemBus};
use futures_util::Stream;
use zbus::{
    zvariant::{ObjectPath, OwnedObjectPath},
    Message, Proxy,
};

pub(crate) const NAME: &str = "fi.w1.wpa_supplicant1";
const PATH: &str = "/fi/w1/wpa_supplicant1";
const INTERFACE: &str = "fi.w1.wpa_supplicant1.Interface";
const BSS: &str = "fi.w1.wpa_supplicant1.BSS";

pub struct WpaSupplicantService(SystemBus);

impl WpaSupplicantService {
    pub fn new(bus: SystemBus) -> Self {
        Self(bus)
    }
    async fn target<'a>(&self, path: &'a str, interface: &'static str) -> zbus::Result<Proxy<'a>> {
        proxy(self.0.connection(), NAME, path, interface).await
    }

    pub async fn interfaces(&self) -> zbus::Result<Vec<OwnedObjectPath>> {
        property(&self.target(PATH, NAME).await?, "Interfaces").await
    }

    pub async fn snapshot(&self) -> zbus::Result<NetworkSnapshot> {
        let mut snapshot = NetworkSnapshot::default();
        snapshot.state.kind = Connectivity::None;
        for interface in self.interfaces().await? {
            let mut properties =
                all_properties(&self.target(interface.as_str(), INTERFACE).await?).await?;
            let current: Option<OwnedObjectPath> = take(&mut properties, "CurrentBSS");
            let bsses: Vec<OwnedObjectPath> = take(&mut properties, "BSSs").unwrap_or_default();
            let state = get::<&str>(&properties, "State").unwrap_or_default();
            let connected = state == "completed";
            let resolving = matches!(
                state,
                "associated"
                    | "associating"
                    | "group_handshake"
                    | "4way_handshake"
                    | "authenticating"
            );
            let selected = (connected && !snapshot.state.connected)
                || (resolving && !snapshot.state.resolving && !snapshot.state.connected);
            snapshot.state.wireless_enabled |= state != "interface_disabled";
            snapshot.state.scanning |= get(&properties, "Scanning").unwrap_or(false);
            if selected {
                snapshot.state.kind = Connectivity::Wireless;
                snapshot.state.connected = connected;
                snapshot.state.resolving = resolving;
                snapshot.state.interface_name = get::<&str>(&properties, "Ifname")
                    .unwrap_or_default()
                    .into();
            }
            for path in bsses {
                let target = self.target(path.as_str(), BSS).await?;
                let Ok(mut properties) = all_properties(&target).await else {
                    continue;
                };
                let ssid: Vec<u8> = take(&mut properties, "SSID").unwrap_or_default();
                if ssid.is_empty() {
                    continue;
                }
                let strength = super::iwd_diagnostics::signal_percent(
                    get(&properties, "Signal").unwrap_or(-100),
                );
                let frequency_mhz =
                    u32::from(get::<u16>(&properties, "Frequency").unwrap_or_default());
                let active = current.as_ref() == Some(&path);
                let mut security = Properties::new();
                for key in ["WPA", "RSN"] {
                    if let Some(fields) = take::<Properties>(&mut properties, key) {
                        security.extend(fields);
                    }
                }
                let algorithms: Vec<String> = take(&mut security, "KeyMgmt").unwrap_or_default();
                let management = if algorithms.iter().any(|kind| kind.contains("eap")) {
                    KeyManagement::Enterprise
                } else if algorithms.iter().any(|kind| kind.contains("sae")) {
                    KeyManagement::Sae
                } else if algorithms.iter().any(|kind| kind == "owe") {
                    KeyManagement::Owe
                } else {
                    KeyManagement::Psk
                };
                if active && selected {
                    snapshot.state.ssid.clone_from(&ssid);
                    snapshot.state.signal_strength = strength;
                    snapshot.state.frequency_mhz = frequency_mhz;
                }
                snapshot.access_points.push(AccessPoint {
                    path,
                    device: interface.clone(),
                    ssid,
                    strength,
                    frequency_mhz,
                    secured: !algorithms.is_empty() || get(&properties, "Privacy").unwrap_or(false),
                    key_management: management,
                    supports_psk: algorithms.iter().any(|kind| kind.contains("psk")),
                    active,
                });
            }
        }
        Ok(snapshot)
    }

    pub async fn scan(&self, interface: &str) -> zbus::Result<()> {
        call(
            &self.target(interface, INTERFACE).await?,
            "Scan",
            &(Properties::from([("Type".into(), owned("active")?)]),),
        )
        .await
    }

    pub async fn connect(
        &self,
        interface: &str,
        settings: Properties,
    ) -> zbus::Result<OwnedObjectPath> {
        let target = self.target(interface, INTERFACE).await?;
        let path: OwnedObjectPath = call(&target, "AddNetwork", &(settings,)).await?;
        if let Err(error) = call::<_, ()>(&target, "SelectNetwork", &(&path,)).await {
            let _result = call::<_, ()>(&target, "RemoveNetwork", &(&path,)).await;
            return Err(error);
        }
        Ok(path)
    }

    pub async fn select(&self, interface: &str, saved: &str) -> zbus::Result<()> {
        call(
            &self.target(interface, INTERFACE).await?,
            "SelectNetwork",
            &(ObjectPath::try_from(saved)?,),
        )
        .await
    }
    pub async fn disconnect(&self, interface: &str) -> zbus::Result<()> {
        call(&self.target(interface, INTERFACE).await?, "Disconnect", &()).await
    }
    pub async fn reconnect(&self, interface: &str) -> zbus::Result<()> {
        call(&self.target(interface, INTERFACE).await?, "Reconnect", &()).await
    }
    pub async fn forget(&self, interface: &str, saved: &str) -> zbus::Result<()> {
        call(
            &self.target(interface, INTERFACE).await?,
            "RemoveNetwork",
            &(ObjectPath::try_from(saved)?,),
        )
        .await
    }
    pub async fn save_config(&self, interface: &str) -> zbus::Result<()> {
        call(&self.target(interface, INTERFACE).await?, "SaveConfig", &()).await
    }
    pub async fn changes(&self) -> zbus::Result<impl Stream<Item = Message> + use<>> {
        crate::system_bus_poll_source::service_signals(self.0.connection(), NAME, PATH).await
    }
}
