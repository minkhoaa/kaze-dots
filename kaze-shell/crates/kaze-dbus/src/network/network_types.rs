use super::network_manager_security::KeyManagement;
use std::net::Ipv4Addr;
use zbus::zvariant::OwnedObjectPath;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessPoint {
    pub path: OwnedObjectPath,
    pub device: OwnedObjectPath,
    pub ssid: Vec<u8>,
    pub strength: u8,
    pub frequency_mhz: u32,
    pub secured: bool,
    pub key_management: KeyManagement,
    pub supports_psk: bool,
    pub active: bool,
}

impl AccessPoint {
    pub fn requires_credentials(&self) -> bool {
        self.secured && self.key_management != KeyManagement::Owe
    }
    pub fn label(&self) -> String {
        String::from_utf8_lossy(&self.ssid).into_owned()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpnConnection {
    pub path: OwnedObjectPath,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connectivity {
    #[default]
    Unknown,
    None,
    Wired,
    Wireless,
    Cellular,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetworkState {
    pub kind: Connectivity,
    pub connected: bool,
    pub resolving: bool,
    pub wireless_enabled: bool,
    pub scanning: bool,
    pub vpn_active: bool,
    pub vpn_connected: bool,
    pub cellular_active: bool,
    pub hotspot_active: bool,
    pub ssid: Vec<u8>,
    pub ipv4: Option<Ipv4Addr>,
    pub interface_name: String,
    pub signal_strength: u8,
    pub frequency_mhz: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetworkSnapshot {
    pub state: NetworkState,
    pub access_points: Vec<AccessPoint>,
}

pub type Settings = std::collections::HashMap<String, crate::Properties>;

pub(crate) fn take<T>(properties: &mut crate::Properties, key: &str) -> Option<T>
where
    T: TryFrom<zbus::zvariant::OwnedValue>,
{
    T::try_from(properties.remove(key)?).ok()
}
