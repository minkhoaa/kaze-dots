pub mod enterprise_credentials;
pub mod external_ip_service;
pub mod inetwork_service;
pub mod iwd_diagnostics;
pub mod iwd_secret_agent;
pub mod iwd_service;
pub mod network_display;
pub mod network_manager_security;
pub mod network_manager_service;
pub mod network_secret_agent;
pub mod network_secret_keyring;
pub mod network_types;
pub mod vpn_auth_dialog;
pub mod wpa_supplicant_service;
pub use inetwork_service::NetworkService;
pub use network_types::*;

fn owned(
    value: impl Into<zbus::zvariant::Value<'static>>,
) -> zbus::Result<zbus::zvariant::OwnedValue> {
    Ok(zbus::zvariant::OwnedValue::try_from(value.into())?)
}
