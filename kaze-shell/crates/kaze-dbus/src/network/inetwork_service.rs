use super::{
    iwd_service::{self, IwdService},
    network_manager_service::{self, NetworkManagerService},
    wpa_supplicant_service::{self, WpaSupplicantService},
    Connectivity, NetworkSnapshot, NetworkState,
};
use crate::SystemBus;
use futures_util::{Stream, StreamExt};
use zbus::Message;

pub enum NetworkService {
    NetworkManager(NetworkManagerService),
    Iwd(IwdService),
    WpaSupplicant(WpaSupplicantService),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToggleAction {
    Wifi(bool),
    DisconnectWired,
    DisconnectCellular,
    ConnectWired,
    ConnectCellular,
}

pub fn toggle_action(
    state: &NetworkState,
    wired_available: bool,
    cellular_available: bool,
) -> Option<ToggleAction> {
    if state.connected || state.resolving {
        match state.kind {
            Connectivity::Wireless => return Some(ToggleAction::Wifi(false)),
            Connectivity::Wired => return Some(ToggleAction::DisconnectWired),
            Connectivity::Cellular => return Some(ToggleAction::DisconnectCellular),
            _ => (),
        }
    }
    if !state.wireless_enabled {
        Some(ToggleAction::Wifi(true))
    } else if wired_available {
        Some(ToggleAction::ConnectWired)
    } else if cellular_available {
        Some(ToggleAction::ConnectCellular)
    } else {
        None
    }
}

impl NetworkService {
    pub async fn detect(bus: SystemBus) -> zbus::Result<Option<Self>> {
        if bus.name_has_owner(network_manager_service::NAME).await? {
            Ok(Some(Self::NetworkManager(NetworkManagerService::new(bus))))
        } else if bus.name_has_owner(iwd_service::NAME).await? {
            Ok(Some(Self::Iwd(IwdService::new(bus))))
        } else if bus.name_has_owner(wpa_supplicant_service::NAME).await? {
            Ok(Some(Self::WpaSupplicant(WpaSupplicantService::new(bus))))
        } else {
            Ok(None)
        }
    }
    pub async fn snapshot(&self) -> zbus::Result<NetworkSnapshot> {
        match self {
            Self::NetworkManager(service) => service.snapshot().await,
            Self::Iwd(service) => service.snapshot().await,
            Self::WpaSupplicant(service) => service.snapshot().await,
        }
    }
    pub async fn scan(&self, device: &str) -> zbus::Result<()> {
        match self {
            Self::NetworkManager(service) => service.scan(device, Vec::new()).await,
            Self::Iwd(service) => service.scan(device).await,
            Self::WpaSupplicant(service) => service.scan(device).await,
        }
    }
    pub async fn changes(
        &self,
    ) -> zbus::Result<std::pin::Pin<Box<dyn Stream<Item = Message> + Send>>> {
        Ok(match self {
            Self::NetworkManager(service) => service.changes().await?.boxed(),
            Self::Iwd(service) => service.changes().await?.boxed(),
            Self::WpaSupplicant(service) => service.changes().await?.boxed(),
        })
    }
}
