use super::{
    enterprise_credentials::EnterpriseCredentials, network_manager_security::KeyManagement,
    network_types::take, owned, AccessPoint, Connectivity, NetworkSnapshot, NetworkState, Settings,
    VpnConnection,
};
use crate::{all_properties, call, get, property, proxy, set_property, Properties, SystemBus};
use futures_util::{Stream, StreamExt};
use kaze_security::SecureBuffer;
use std::time::Duration;
use zbus::{
    zvariant::{ObjectPath, OwnedObjectPath, Value},
    Message, Proxy,
};

pub(crate) const NAME: &str = "org.freedesktop.NetworkManager";
const PATH: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const AP: &str = "org.freedesktop.NetworkManager.AccessPoint";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const IP4: &str = "org.freedesktop.NetworkManager.IP4Config";
const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
const SETTINGS_PATH: &str = "/org/freedesktop/NetworkManager/Settings";
const PROFILE: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const SECURITY: &str = "802-11-wireless-security";
const WIFI: &str = "802-11-wireless";

pub enum WifiCredential<'a> {
    None,
    Personal(&'a SecureBuffer),
    Enterprise(&'a EnterpriseCredentials),
}

pub fn wifi_profile(ap: &AccessPoint, credentials: WifiCredential<'_>) -> zbus::Result<Settings> {
    if ap.ssid.is_empty() || ap.ssid.len() > 32 {
        return Err(zbus::Error::Failure(
            "SSID must contain 1 to 32 bytes".into(),
        ));
    }
    let mut settings = Settings::from([
        (
            "connection".into(),
            Properties::from([
                ("id".into(), owned(ap.label())?),
                ("type".into(), owned(WIFI)?),
            ]),
        ),
        (
            WIFI.into(),
            Properties::from([
                ("ssid".into(), owned(ap.ssid.clone())?),
                ("mode".into(), owned("infrastructure")?),
            ]),
        ),
        (
            "ipv4".into(),
            Properties::from([("method".into(), owned("auto")?)]),
        ),
        (
            "ipv6".into(),
            Properties::from([("method".into(), owned("auto")?)]),
        ),
    ]);
    let mut security = Properties::from([("key-mgmt".into(), owned(ap.key_management.nm_name())?)]);
    match (ap.secured, ap.key_management, credentials) {
        (false, _, WifiCredential::None) => return Ok(settings),
        (true, KeyManagement::Owe, WifiCredential::None) => (),
        (true, KeyManagement::Enterprise, WifiCredential::Enterprise(credentials)) => {
            settings.insert("802-1x".into(), credentials.settings(ap.key_management)?);
        }
        (
            true,
            mode @ (KeyManagement::Sae | KeyManagement::Psk),
            WifiCredential::Personal(secret),
        ) => {
            let password = std::str::from_utf8(secret.bytes())
                .map_err(|_| zbus::Error::Failure("Invalid Wi-Fi passphrase".into()))?;
            let valid = !password.contains('\0')
                && match mode {
                    KeyManagement::Sae => (1..=63).contains(&password.len()),
                    _ => {
                        (8..=63).contains(&password.len())
                            || (password.len() == 64
                                && password.bytes().all(|byte| byte.is_ascii_hexdigit()))
                    }
                };
            if !valid {
                return Err(zbus::Error::Failure("Invalid Wi-Fi passphrase".into()));
            }
            security.insert("psk".into(), owned(password.to_owned())?);
        }
        _ => {
            return Err(zbus::Error::Failure(
                "Credentials do not match the access point security".into(),
            ))
        }
    }
    settings.insert(SECURITY.into(), security);
    Ok(settings)
}

pub struct NetworkManagerService(SystemBus);

impl NetworkManagerService {
    pub fn new(bus: SystemBus) -> Self {
        Self(bus)
    }
    async fn target<'a>(&self, path: &'a str, interface: &'static str) -> zbus::Result<Proxy<'a>> {
        proxy(self.0.connection(), NAME, path, interface).await
    }
    async fn root(&self) -> zbus::Result<Proxy<'static>> {
        self.target(PATH, NAME).await
    }
    pub async fn devices(&self) -> zbus::Result<Vec<OwnedObjectPath>> {
        call(&self.root().await?, "GetDevices", &()).await
    }
    pub async fn settings_paths(&self) -> zbus::Result<Vec<OwnedObjectPath>> {
        call(
            &self.target(SETTINGS_PATH, SETTINGS).await?,
            "ListConnections",
            &(),
        )
        .await
    }
    pub async fn profile(&self, path: &str) -> zbus::Result<Settings> {
        call(&self.target(path, PROFILE).await?, "GetSettings", &()).await
    }
    pub async fn saved_wifi_profiles(&self, ssid: &[u8]) -> zbus::Result<Vec<OwnedObjectPath>> {
        let mut profiles = Vec::new();
        for path in self.settings_paths().await? {
            let Ok(mut profile) = self.profile(path.as_str()).await else {
                continue;
            };
            let Some(mut wifi) = profile.remove(WIFI) else {
                continue;
            };
            if matches!(get::<&str>(&wifi, "mode"), Some("ap" | "adhoc" | "mesh"))
                || take::<Vec<u8>>(&mut wifi, "ssid").as_deref() != Some(ssid)
            {
                continue;
            }
            let priority = profile
                .get("connection")
                .and_then(|properties| get::<i32>(properties, "autoconnect-priority"))
                .unwrap_or_default();
            profiles.push((priority, path));
        }
        profiles.sort_by(|(ap, a), (bp, b)| bp.cmp(ap).then_with(|| a.cmp(b)));
        Ok(profiles.into_iter().map(|(_, path)| path).collect())
    }

    pub async fn connect_wifi(
        &self,
        point: &AccessPoint,
        credentials: WifiCredential<'_>,
        remember: bool,
    ) -> zbus::Result<OwnedObjectPath> {
        if matches!(credentials, WifiCredential::None) {
            for path in self.saved_wifi_profiles(&point.ssid).await? {
                let Ok(settings) = self.profile(path.as_str()).await else {
                    continue;
                };
                let mode = settings
                    .get(SECURITY)
                    .and_then(|properties| get::<&str>(properties, "key-mgmt"));
                if mode == point.secured.then(|| point.key_management.nm_name()) {
                    return self
                        .activate(path.as_str(), point.device.as_str(), point.path.as_str())
                        .await;
                }
            }
        }
        let (profile, active) = self
            .add_and_activate(
                wifi_profile(point, credentials)?,
                point.device.as_str(),
                point.path.as_str(),
                false,
            )
            .await?;
        let activation = tokio::time::timeout(
            Duration::from_secs(60),
            self.wait_for_activation(active.as_str()),
        )
        .await
        .map_err(|_| zbus::Error::Failure("Network activation timed out".into()))
        .and_then(|result| result);
        if let Err(error) = activation {
            let _result = self.forget(profile.as_str()).await;
            return Err(error);
        }
        if remember {
            self.persist(profile.as_str()).await?;
        }
        Ok(active)
    }

    async fn wait_for_activation(&self, path: &str) -> zbus::Result<()> {
        let target = self.target(path, ACTIVE).await?;
        let mut changes = Box::pin(target.receive_signal("StateChanged").await?);
        loop {
            match property::<u32>(&target, "State").await? {
                2 => return Ok(()),
                3 | 4 => break,
                _ => {
                    if changes.next().await.is_none() {
                        break;
                    }
                }
            }
        }
        Err(zbus::Error::Failure("Connection did not activate".into()))
    }

    pub async fn forget(&self, profile: &str) -> zbus::Result<()> {
        call(&self.target(profile, PROFILE).await?, "Delete", &()).await
    }
    pub async fn persist(&self, profile: &str) -> zbus::Result<()> {
        call(&self.target(profile, PROFILE).await?, "Save", &()).await
    }
    pub async fn update_profile(
        &self,
        profile: &str,
        settings: Settings,
        persist: bool,
    ) -> zbus::Result<()> {
        call(
            &self.target(profile, PROFILE).await?,
            if persist { "Update" } else { "UpdateUnsaved" },
            &(settings,),
        )
        .await
    }
    pub async fn scan(&self, device: &str, ssids: Vec<Vec<u8>>) -> zbus::Result<()> {
        let options = if ssids.is_empty() {
            Properties::new()
        } else {
            Properties::from([("ssids".into(), owned(ssids)?)])
        };
        call(
            &self.target(device, WIRELESS).await?,
            "RequestScan",
            &(options,),
        )
        .await
    }
    pub async fn set_wireless_enabled(&self, enabled: bool) -> zbus::Result<()> {
        set_property(&self.root().await?, "WirelessEnabled", Value::from(enabled)).await
    }
    pub async fn activate(
        &self,
        profile: &str,
        device: &str,
        specific: &str,
    ) -> zbus::Result<OwnedObjectPath> {
        call(
            &self.root().await?,
            "ActivateConnection",
            &(
                ObjectPath::try_from(profile)?,
                ObjectPath::try_from(device)?,
                ObjectPath::try_from(specific)?,
            ),
        )
        .await
    }
    pub async fn add_and_activate(
        &self,
        settings: Settings,
        device: &str,
        specific: &str,
        persist: bool,
    ) -> zbus::Result<(OwnedObjectPath, OwnedObjectPath)> {
        let options = Properties::from([(
            "persist".into(),
            owned(if persist { "disk" } else { "memory" })?,
        )]);
        let (profile, active, _): (OwnedObjectPath, OwnedObjectPath, Properties) = call(
            &self.root().await?,
            "AddAndActivateConnection2",
            &(
                settings,
                ObjectPath::try_from(device)?,
                ObjectPath::try_from(specific)?,
                options,
            ),
        )
        .await?;
        Ok((profile, active))
    }
    pub async fn deactivate(&self, active: &str) -> zbus::Result<()> {
        call(
            &self.root().await?,
            "DeactivateConnection",
            &(ObjectPath::try_from(active)?,),
        )
        .await
    }
    pub async fn disconnect(&self, device: &str) -> zbus::Result<()> {
        call(&self.target(device, DEVICE).await?, "Disconnect", &()).await
    }
    pub async fn changes(&self) -> zbus::Result<impl Stream<Item = Message> + use<>> {
        crate::system_bus_poll_source::service_signals(self.0.connection(), NAME, PATH).await
    }

    pub async fn access_points(
        &self,
        device: &OwnedObjectPath,
        active: Option<&OwnedObjectPath>,
    ) -> zbus::Result<Vec<AccessPoint>> {
        let paths: Vec<OwnedObjectPath> = call(
            &self.target(device.as_str(), WIRELESS).await?,
            "GetAccessPoints",
            &(),
        )
        .await?;
        let mut points = Vec::new();
        for path in paths {
            let target = self.target(path.as_str(), AP).await?;
            let Ok(mut props) = all_properties(&target).await else {
                continue;
            };
            let ssid = take::<Vec<u8>>(&mut props, "Ssid").unwrap_or_default();
            if ssid.is_empty() {
                continue;
            }
            let rsn = get::<u32>(&props, "RsnFlags").unwrap_or_default();
            let wpa = get::<u32>(&props, "WpaFlags").unwrap_or_default();
            points.push(AccessPoint {
                active: active == Some(&path),
                path,
                device: device.clone(),
                ssid,
                strength: get::<u8>(&props, "Strength").unwrap_or(0).min(100),
                frequency_mhz: get(&props, "Frequency").unwrap_or(0),
                secured: rsn != 0
                    || wpa != 0
                    || get::<u32>(&props, "Flags").is_some_and(|flags| flags & 1 != 0),
                key_management: KeyManagement::from_rsn(rsn | wpa),
            });
        }
        points.sort_by(|a, b| {
            (b.active, b.strength)
                .cmp(&(a.active, a.strength))
                .then_with(|| a.path.cmp(&b.path))
        });
        Ok(points)
    }

    async fn active_connections(
        &self,
        paths: Vec<OwnedObjectPath>,
    ) -> zbus::Result<Vec<(OwnedObjectPath, Properties)>> {
        let mut active = Vec::new();
        for path in paths {
            let target = self.target(path.as_str(), ACTIVE).await?;
            if let Ok(props) = all_properties(&target).await {
                active.push((path, props));
            }
        }
        Ok(active)
    }

    pub async fn vpn_connections(&self) -> zbus::Result<Vec<VpnConnection>> {
        let mut root = all_properties(&self.root().await?).await?;
        let paths = take(&mut root, "ActiveConnections").unwrap_or_default();
        let active = self.active_connections(paths).await?;
        let mut vpns = Vec::new();
        for path in self.settings_paths().await? {
            let Ok(profile) = self.profile(path.as_str()).await else {
                continue;
            };
            let Some(connection) = profile.get("connection") else {
                continue;
            };
            if get::<&str>(connection, "type") != Some("vpn") {
                continue;
            }
            let is_active = active.iter().any(|(_, props)| {
                get::<&ObjectPath<'_>>(props, "Connection")
                    .is_some_and(|connection| connection.as_str() == path.as_str())
                    && matches!(get::<u32>(props, "State"), Some(1 | 2))
            });
            vpns.push(VpnConnection {
                path,
                name: get::<&str>(connection, "id").unwrap_or_default().to_owned(),
                active: is_active,
            });
        }
        Ok(vpns)
    }

    pub async fn snapshot(&self) -> zbus::Result<NetworkSnapshot> {
        let mut root = all_properties(&self.root().await?).await?;
        let wireless_enabled = get(&root, "WirelessEnabled").unwrap_or(false);
        let primary: Option<OwnedObjectPath> = take(&mut root, "PrimaryConnection");
        let activating: Option<OwnedObjectPath> = take(&mut root, "ActivatingConnection");
        let paths = take(&mut root, "ActiveConnections").unwrap_or_default();
        let mut active = self.active_connections(paths).await?;
        let mut state = NetworkState {
            wireless_enabled,
            kind: Connectivity::None,
            ..Default::default()
        };
        for (_, props) in &active {
            let status = get::<u32>(props, "State");
            if matches!(status, Some(1 | 2)) {
                if get::<bool>(props, "Vpn") == Some(true) {
                    state.vpn_active = true;
                    state.vpn_connected |= status == Some(2);
                }
                state.cellular_active |= matches!(get::<&str>(props, "Type"), Some("gsm" | "cdma"));
            }
        }
        let best = active
            .iter_mut()
            .filter(|(_, props)| {
                matches!(get::<u32>(props, "State"), Some(1 | 2))
                    && get::<bool>(props, "Vpn") != Some(true)
            })
            .max_by_key(|(path, props)| {
                (
                    primary.as_ref() == Some(path),
                    get::<u32>(props, "State") == Some(2),
                    activating.as_ref() == Some(path),
                )
            });
        let mut selected_device = None;
        if let Some((_, props)) = best {
            state.kind = match get::<&str>(props, "Type") {
                Some(WIFI) => Connectivity::Wireless,
                Some("802-3-ethernet") => Connectivity::Wired,
                Some("gsm" | "cdma") => Connectivity::Cellular,
                _ => Connectivity::Unknown,
            };
            state.connected = get::<u32>(props, "State") == Some(2);
            state.resolving = !state.connected;
            selected_device = take::<Vec<OwnedObjectPath>>(props, "Devices")
                .and_then(|devices| devices.into_iter().next());
            if let Some(ip4) =
                take::<OwnedObjectPath>(props, "Ip4Config").filter(|path| path.as_str() != "/")
            {
                let target = self.target(ip4.as_str(), IP4).await?;
                if let Ok(mut properties) = all_properties(&target).await {
                    state.ipv4 = take::<Vec<Properties>>(&mut properties, "AddressData").and_then(
                        |addresses| {
                            addresses
                                .iter()
                                .find_map(|props| get::<&str>(props, "address")?.parse().ok())
                        },
                    );
                }
            }
        }
        let mut access_points = Vec::new();
        for device in self.devices().await? {
            let target = self.target(device.as_str(), DEVICE).await?;
            let Ok(props) = all_properties(&target).await else {
                continue;
            };
            let selected = selected_device.as_ref() == Some(&device);
            if selected {
                state.interface_name = get::<&str>(&props, "Interface").unwrap_or_default().into();
            }
            if get::<u32>(&props, "DeviceType") != Some(2) {
                continue;
            }
            let target = self.target(device.as_str(), WIRELESS).await?;
            let Ok(mut props) = all_properties(&target).await else {
                continue;
            };
            let current = take::<OwnedObjectPath>(&mut props, "ActiveAccessPoint");
            let hotspot = get::<u32>(&props, "Mode") == Some(3);
            state.hotspot_active |= hotspot;
            let mut points = self
                .access_points(&device, current.as_ref())
                .await
                .unwrap_or_default();
            if hotspot {
                points.retain(|ap| ap.active);
            }
            if selected {
                if let Some(ap) = points.iter().find(|ap| ap.active) {
                    state.ssid.clone_from(&ap.ssid);
                    state.frequency_mhz = ap.frequency_mhz;
                    state.signal_strength = ap.strength;
                }
            }
            access_points.extend(points);
        }
        Ok(NetworkSnapshot {
            state,
            access_points,
        })
    }
}
