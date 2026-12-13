use super::{network_types::take, owned, Settings};
use crate::{all_properties, call, get, property, proxy, Properties, SessionBus};
use kaze_security::SecureBuffer;
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;
use zbus::{
    fdo::DBusProxy,
    names::{BusName, OwnedUniqueName},
    zvariant::{OwnedObjectPath, OwnedValue, Value},
    Proxy,
};

const NAME: &str = "org.freedesktop.secrets";
const PATH: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const ITEM: &str = "org.freedesktop.Secret.Item";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const SESSION: &str = "org.freedesktop.Secret.Session";
const PROMPT: &str = "org.freedesktop.Secret.Prompt";
const OP_TIMEOUT: Duration = Duration::from_millis(2400);
const CLOSE_TIMEOUT: Duration = Duration::from_millis(500);
pub(crate) const WIFI: &str = "802-11-wireless-security";
pub(crate) const EAP: &str = "802-1x";
pub(crate) const VPN: &str = "vpn";

type Attributes = HashMap<String, String>;
pub type Secrets = BTreeMap<String, SecureBuffer>;

fn attributes(uuid: &str, setting: Option<&str>, key: Option<&str>) -> Attributes {
    let mut attrs = Attributes::from([("connection-uuid".into(), uuid.into())]);
    if let Some(setting) = setting {
        attrs.insert("setting-name".into(), setting.into());
    }
    if let Some(key) = key {
        attrs.insert("setting-key".into(), key.into());
    }
    attrs
}

#[derive(Clone)]
pub struct NetworkSecretKeyring(SessionBus);

impl NetworkSecretKeyring {
    pub fn new(bus: SessionBus) -> Self {
        Self(bus)
    }

    async fn owner(&self) -> zbus::Result<OwnedUniqueName> {
        let dbus = DBusProxy::new(self.0.connection()).await?;
        let name: BusName<'_> = NAME.try_into()?;
        if !dbus.name_has_owner(name.clone()).await? {
            return Err(zbus::Error::Failure("Secret Service is not running".into()));
        }
        Ok(dbus.get_name_owner(name).await?)
    }

    async fn target<'a>(
        &self,
        owner: &'a OwnedUniqueName,
        path: &'a str,
        interface: &'static str,
    ) -> zbus::Result<Proxy<'a>> {
        proxy(self.0.connection(), owner.as_str(), path, interface).await
    }

    async fn search(
        &self,
        owner: &OwnedUniqueName,
        attrs: Attributes,
    ) -> zbus::Result<Vec<OwnedObjectPath>> {
        let (unlocked, _locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = call(
            &self.target(owner, PATH, SERVICE).await?,
            "SearchItems",
            &(attrs,),
        )
        .await?;
        Ok(unlocked)
    }

    async fn open(&self, owner: &OwnedUniqueName) -> zbus::Result<OwnedObjectPath> {
        let service = self.target(owner, PATH, SERVICE).await?;
        let _ = all_properties(&service).await;
        let (_, session): (OwnedValue, OwnedObjectPath) =
            call(&service, "OpenSession", &("plain", Value::from(""))).await?;
        if session.as_str().is_empty() || session.as_str() == "/" {
            return Err(zbus::Error::Failure(
                "Secret Service did not open a session".into(),
            ));
        }
        Ok(session)
    }

    async fn close(&self, owner: &OwnedUniqueName, session: &OwnedObjectPath) {
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, async {
            if let Ok(target) = self.target(owner, session.as_str(), SESSION).await {
                let _result = call::<_, ()>(&target, "Close", &()).await;
            }
        })
        .await;
    }

    async fn open_with_deadline(
        &self,
        deadline: tokio::time::Instant,
    ) -> zbus::Result<(OwnedUniqueName, OwnedObjectPath)> {
        tokio::time::timeout_at(deadline, async {
            let owner = self.owner().await?;
            let session = self.open(&owner).await?;
            Ok((owner, session))
        })
        .await
        .map_err(|_| zbus::Error::Failure("Secret Service request timed out".into()))?
    }

    pub async fn lookup(&self, uuid: &str, setting: &str) -> zbus::Result<Secrets> {
        if uuid.is_empty() {
            return Ok(Secrets::new());
        }
        let deadline = tokio::time::Instant::now() + OP_TIMEOUT;
        let (owner, session) = self.open_with_deadline(deadline).await?;
        let result = tokio::time::timeout_at(deadline, async {
            let paths = self
                .search(&owner, attributes(uuid, Some(setting), None))
                .await?;
            let mut secrets = Secrets::new();
            for path in paths {
                if path.as_str().is_empty() || path.as_str() == "/" {
                    continue;
                }
                let target = self.target(&owner, path.as_str(), ITEM).await?;
                let attrs: Attributes = property(&target, "Attributes").await?;
                if let Some(key) = attrs.get("setting-key") {
                    let (returned, _, mut data, _): (OwnedObjectPath, Vec<u8>, Vec<u8>, String) =
                        call(&target, "GetSecret", &(&session,)).await?;
                    if returned == session && !data.is_empty() {
                        secrets.insert(key.clone(), SecureBuffer::from_bytes(&data));
                    }
                    SecureBuffer::zeroize_vec(&mut data);
                }
            }
            Ok(secrets)
        })
        .await
        .unwrap_or_else(|_| {
            Err(zbus::Error::Failure(
                "Secret Service request timed out".into(),
            ))
        });
        self.close(&owner, &session).await;
        result
    }

    pub async fn store(
        &self,
        uuid: &str,
        label: &str,
        setting: &str,
        key: &str,
        secret: &SecureBuffer,
    ) -> zbus::Result<()> {
        if uuid.is_empty() || secret.is_empty() {
            return Ok(());
        }
        let deadline = tokio::time::Instant::now() + OP_TIMEOUT;
        let (owner, session) = self.open_with_deadline(deadline).await?;
        let result = tokio::time::timeout_at(deadline, async {
            let service = self.target(&owner, PATH, SERVICE).await?;
            let path: OwnedObjectPath = call(&service, "ReadAlias", &("default",)).await?;
            if path.as_str().is_empty() || path.as_str() == "/" {
                return Err(zbus::Error::Failure(
                    "Default keyring unavailable or locked".into(),
                ));
            }
            let collection = self.target(&owner, path.as_str(), COLLECTION).await?;
            if property::<bool>(&collection, "Locked").await? {
                return Err(zbus::Error::Failure(
                    "Default keyring unavailable or locked".into(),
                ));
            }
            let properties = Properties::from([
                (
                    "org.freedesktop.Secret.Item.Label".into(),
                    owned(format!("Network secret for {label}"))?,
                ),
                (
                    "org.freedesktop.Secret.Item.Attributes".into(),
                    OwnedValue::from(attributes(uuid, Some(setting), Some(key))),
                ),
            ]);
            let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = call(
                &collection,
                "CreateItem",
                &(
                    properties,
                    (&session, Vec::<u8>::new(), secret.bytes(), "text/plain"),
                    true,
                ),
            )
            .await?;
            self.no_prompt(&owner, &prompt).await
        })
        .await
        .unwrap_or_else(|_| {
            Err(zbus::Error::Failure(
                "Secret Service request timed out".into(),
            ))
        });
        self.close(&owner, &session).await;
        result
    }

    async fn no_prompt(
        &self,
        owner: &OwnedUniqueName,
        prompt: &OwnedObjectPath,
    ) -> zbus::Result<()> {
        if !prompt.as_str().is_empty() && prompt.as_str() != "/" {
            let target = self.target(owner, prompt.as_str(), PROMPT).await?;
            let _result = call::<_, ()>(&target, "Dismiss", &()).await;
            return Err(zbus::Error::Failure(
                "Keyring operation requires user interaction".into(),
            ));
        }
        Ok(())
    }

    pub async fn delete(
        &self,
        uuid: &str,
        setting: Option<&str>,
        key: Option<&str>,
    ) -> zbus::Result<()> {
        if uuid.is_empty() {
            return Ok(());
        }
        let deadline = tokio::time::Instant::now() + OP_TIMEOUT;
        let (owner, session) = self.open_with_deadline(deadline).await?;
        let result = tokio::time::timeout_at(deadline, async {
            for path in self.search(&owner, attributes(uuid, setting, key)).await? {
                if path.as_str().is_empty() || path.as_str() == "/" {
                    continue;
                }
                let prompt: OwnedObjectPath = call(
                    &self.target(&owner, path.as_str(), ITEM).await?,
                    "Delete",
                    &(),
                )
                .await?;
                self.no_prompt(&owner, &prompt).await?;
            }
            Ok(())
        })
        .await
        .unwrap_or_else(|_| {
            Err(zbus::Error::Failure(
                "Secret Service request timed out".into(),
            ))
        });
        self.close(&owner, &session).await;
        result
    }
}

pub(crate) fn reply(setting: &str, secrets: &Secrets) -> zbus::Result<Settings> {
    let values: HashMap<_, _> = secrets
        .iter()
        .filter_map(|(name, value)| {
            let text = std::str::from_utf8(value.bytes()).ok()?.to_owned();
            (!text.contains('\0')).then(|| (name.clone(), text))
        })
        .collect();
    let properties = if setting == VPN {
        Properties::from([("secrets".into(), OwnedValue::from(values))])
    } else {
        values
            .into_iter()
            .map(|(name, value)| Ok((name, owned(value)?)))
            .collect::<zbus::Result<_>>()?
    };
    Ok(Settings::from([(setting.into(), properties)]))
}

pub(crate) async fn remember(
    keyring: &NetworkSecretKeyring,
    original: &Settings,
    mut returned: Settings,
    uuid: &str,
    label: &str,
) {
    for setting in [
        WIFI,
        EAP,
        "gsm",
        "cdma",
        "pppoe",
        "adsl",
        "wireguard",
        "macsec",
    ] {
        let Some(properties) = original.get(setting) else {
            continue;
        };
        for (name, value) in properties {
            let Some(key) = name.strip_suffix("-flags") else {
                continue;
            };
            let Ok(flags) = u32::try_from(value) else {
                continue;
            };
            let secret = returned
                .get(setting)
                .and_then(|props| get::<&str>(props, key));
            apply(keyring, uuid, label, setting, key, flags, secret).await;
        }
    }
    let data = original
        .get(VPN)
        .and_then(|props| props.get("data")?.try_clone().ok())
        .and_then(|value| Attributes::try_from(value).ok())
        .unwrap_or_default();
    let mut secrets = returned
        .remove(VPN)
        .and_then(|mut vpn| take::<Attributes>(&mut vpn, "secrets"))
        .unwrap_or_default();
    for (name, value) in data {
        let Some(key) = name.strip_suffix("-flags") else {
            continue;
        };
        let Ok(flags) = value.parse::<u32>() else {
            continue;
        };
        let mut secret = secrets.remove(key);
        apply(keyring, uuid, label, VPN, key, flags, secret.as_deref()).await;
        if let Some(secret) = secret.as_mut() {
            SecureBuffer::zeroize_string(secret);
        }
    }
    for mut secret in secrets.into_values() {
        SecureBuffer::zeroize_string(&mut secret);
    }
}

async fn apply(
    keyring: &NetworkSecretKeyring,
    uuid: &str,
    label: &str,
    setting: &str,
    key: &str,
    flags: u32,
    secret: Option<&str>,
) {
    if flags & 0b11 == 1 {
        if let Some(secret) = secret.filter(|secret| !secret.is_empty()) {
            let _result = keyring
                .store(
                    uuid,
                    label,
                    setting,
                    key,
                    &SecureBuffer::from_bytes(secret.as_bytes()),
                )
                .await;
        }
    } else {
        let _result = keyring.delete(uuid, Some(setting), Some(key)).await;
    }
}
