use super::{
    network_manager_service::NAME,
    network_secret_keyring::{remember, reply, NetworkSecretKeyring, Secrets, EAP, VPN, WIFI},
    network_types::take,
    vpn_auth_dialog, Settings,
};
use crate::{call, get, proxy, SessionBus};
use kaze_security::SecureBuffer;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot, watch};
use zbus::{
    connection::Builder, fdo::DBusProxy, message::Header, names::OwnedUniqueName,
    zvariant::OwnedObjectPath, Connection,
};

const PATH: &str = "/org/freedesktop/NetworkManager/SecretAgent";
const MANAGER_PATH: &str = "/org/freedesktop/NetworkManager/AgentManager";
const MANAGER: &str = "org.freedesktop.NetworkManager.AgentManager";
const ID: &str = "org.kaze.SecretAgent";

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.NetworkManager.SecretAgent")]
pub enum Error {
    NoSecrets(String),
    UserCanceled(String),
    AgentCanceled(String),
    #[zbus(error)]
    Bus(zbus::Error),
}

pub struct SecretRequest {
    pub connection: OwnedObjectPath,
    pub name: String,
    pub ssid: Vec<u8>,
    pub setting: String,
    pub hints: Vec<String>,
    pub prompt: vpn_auth_dialog::Prompt,
    pub response: oneshot::Sender<Option<Secrets>>,
    pub closed: oneshot::Receiver<()>,
}

#[derive(Clone, PartialEq, Eq)]
struct RequestId(OwnedObjectPath, String);

type Pending = Arc<Mutex<Option<(RequestId, watch::Sender<bool>)>>>;

struct PendingGuard(Pending);

impl Drop for PendingGuard {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

struct Interface {
    owner: OwnedUniqueName,
    keyring: NetworkSecretKeyring,
    events: mpsc::Sender<SecretRequest>,
    pending: Pending,
}

impl Interface {
    fn validate(&self, header: &Header<'_>) -> Result<(), Error> {
        if header
            .sender()
            .is_some_and(|sender| sender.as_str() == self.owner.as_str())
        {
            Ok(())
        } else {
            Err(Error::NoSecrets(
                "Not the registered NetworkManager peer".into(),
            ))
        }
    }

    async fn collect(
        &self,
        mut settings: Settings,
        path: OwnedObjectPath,
        setting: String,
        hints: Vec<String>,
        flags: u32,
    ) -> Result<Settings, Error> {
        let (uuid, name) = identity(&settings);
        let mut stored =
            tokio::time::timeout(Duration::from_secs(3), self.keyring.lookup(&uuid, &setting))
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default();
        let allow_ui = flags & 1 != 0;
        let request_new = flags & 2 != 0;
        if !stored.is_empty() && !request_new && (!allow_ui || setting != VPN) {
            return Ok(reply(&setting, &stored)?);
        }
        if !allow_ui {
            return Err(Error::NoSecrets("User interaction not permitted".into()));
        }
        let prompt = if setting == VPN {
            let mut vpn = settings
                .get(VPN)
                .map(|props| {
                    props
                        .iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.try_clone().ok()?)))
                        .collect()
                })
                .unwrap_or_default();
            let data = take::<HashMap<String, String>>(&mut vpn, "data")
                .unwrap_or_default()
                .into_iter()
                .collect();
            let mut secrets: vpn_auth_dialog::StringMap =
                take::<HashMap<String, String>>(&mut vpn, "secrets")
                    .unwrap_or_default()
                    .into_iter()
                    .collect();
            for (key, secret) in &stored {
                if let Ok(text) = std::str::from_utf8(secret.bytes()) {
                    secrets.entry(key.clone()).or_insert_with(|| text.into());
                }
            }
            let service = get::<&str>(&vpn, "service-type")
                .unwrap_or_default()
                .to_owned();
            let request = vpn_auth_dialog::Request {
                uuid: uuid.clone(),
                name: name.clone(),
                service,
                flags,
                hints: hints.clone(),
                data,
                secrets,
            };
            let plugin = tokio::task::spawn_blocking({
                let service = request.service.clone();
                move || {
                    vpn_auth_dialog::find_plugin(&service, &vpn_auth_dialog::plugin_directories())
                }
            })
            .await
            .ok()
            .flatten()
            .ok_or_else(|| Error::NoSecrets("VPN plugin unavailable".into()))?;
            let mut prompt = vpn_auth_dialog::run(&plugin, &request).await.map_err(|_| {
                Error::UserCanceled("VPN dialog did not finish successfully".into())
            })?;
            stored = std::mem::take(&mut prompt.known)
                .into_iter()
                .map(|(key, value)| (key, SecureBuffer::from_string(value)))
                .collect();
            Some(prompt)
        } else {
            stored.clear();
            None
        };
        if prompt
            .as_ref()
            .is_none_or(|prompt| !prompt.fields.is_empty())
        {
            let (response, answered) = oneshot::channel();
            let (closed_tx, closed) = oneshot::channel();
            let ssid = settings
                .get_mut("802-11-wireless")
                .and_then(|props| take(props, "ssid"))
                .unwrap_or_default();
            self.events
                .try_send(SecretRequest {
                    connection: path,
                    name: name.clone(),
                    ssid,
                    setting: setting.clone(),
                    hints,
                    prompt: prompt.unwrap_or_default(),
                    response,
                    closed,
                })
                .map_err(|_| Error::NoSecrets("Secret prompt unavailable".into()))?;
            let answer = answered
                .await
                .map_err(|_| Error::NoSecrets("Secret prompt unavailable".into()))?
                .ok_or_else(|| Error::UserCanceled("User canceled the prompt".into()))?;
            drop(closed_tx);
            stored.extend(answer);
        }
        if setting == EAP {
            stored.retain(|name, value| {
                matches!(name.as_str(), "password" | "identity") && !value.is_empty()
            });
            if !stored.contains_key("password") {
                return Err(Error::NoSecrets("Missing Wi-Fi secret".into()));
            }
        } else if setting != VPN {
            stored.retain(|name, value| name == "psk" && !value.is_empty());
            if stored.is_empty() {
                return Err(Error::NoSecrets("Missing Wi-Fi secret".into()));
            }
        }
        let result = reply(&setting, &stored)?;
        let to_save = reply(&setting, &stored)?;
        let keyring = self.keyring.clone();
        tokio::spawn(async move {
            remember(&keyring, &settings, to_save, &uuid, &name).await;
        });
        Ok(result)
    }
}

fn identity(settings: &Settings) -> (String, String) {
    let read = |key| {
        settings
            .get("connection")
            .and_then(|props| get::<&str>(props, key))
            .unwrap_or_default()
            .to_owned()
    };
    (read("uuid"), read("id"))
}

#[zbus::interface(name = "org.freedesktop.NetworkManager.SecretAgent")]
impl Interface {
    async fn get_secrets(
        &self,
        connection: Settings,
        connection_path: OwnedObjectPath,
        setting_name: String,
        hints: Vec<String>,
        flags: u32,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<Settings, Error> {
        self.validate(&header)?;
        if !matches!(setting_name.as_str(), WIFI | EAP | VPN) {
            return Err(Error::NoSecrets("Unsupported setting".into()));
        }
        let mut cancellation = {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if pending.is_some() {
                return Err(Error::NoSecrets("Another secret request is pending".into()));
            }
            let (cancel, cancellation) = watch::channel(false);
            *pending = Some((
                RequestId(connection_path.clone(), setting_name.clone()),
                cancel,
            ));
            cancellation
        };
        let _pending_guard = PendingGuard(self.pending.clone());
        tokio::select! {
            biased;
            _ = cancellation.changed() => Err(Error::AgentCanceled("NetworkManager canceled the request".into())),
            result = tokio::time::timeout(Duration::from_secs(240), self.collect(connection, connection_path, setting_name, hints, flags)) => result.map_err(|_| Error::AgentCanceled("Secret request timed out".into())).and_then(|result| result),
        }
    }

    async fn cancel_get_secrets(
        &self,
        connection_path: OwnedObjectPath,
        setting_name: String,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Error> {
        self.validate(&header)?;
        if let Some((id, cancel)) = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            if *id == RequestId(connection_path, setting_name) {
                cancel.send_replace(true);
            }
        }
        Ok(())
    }

    async fn save_secrets(
        &self,
        connection: Settings,
        _connection_path: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Error> {
        self.validate(&header)?;
        let (uuid, name) = identity(&connection);
        let copy = connection
            .iter()
            .map(|(setting, props)| {
                (
                    setting.clone(),
                    props
                        .iter()
                        .filter_map(|(key, value)| Some((key.clone(), value.try_clone().ok()?)))
                        .collect(),
                )
            })
            .collect();
        remember(&self.keyring, &connection, copy, &uuid, &name).await;
        Ok(())
    }

    async fn delete_secrets(
        &self,
        connection: Settings,
        _connection_path: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Error> {
        self.validate(&header)?;
        let (uuid, _) = identity(&connection);
        self.keyring.delete(&uuid, None, None).await?;
        Ok(())
    }
}

pub struct NetworkSecretAgent {
    connection: Connection,
    owner: OwnedUniqueName,
    pending: Pending,
}

impl NetworkSecretAgent {
    pub async fn start(
        builder: Builder<'_>,
        session: SessionBus,
    ) -> zbus::Result<(Self, mpsc::Receiver<SecretRequest>)> {
        Self::start_on(builder.build().await?, session).await
    }

    pub async fn start_on(
        connection: Connection,
        session: SessionBus,
    ) -> zbus::Result<(Self, mpsc::Receiver<SecretRequest>)> {
        let owner: OwnedUniqueName = DBusProxy::new(&connection)
            .await?
            .get_name_owner(NAME.try_into()?)
            .await?;
        let (events, receiver) = mpsc::channel(4);
        let pending = Pending::default();
        let interface = Interface {
            owner: owner.clone(),
            keyring: NetworkSecretKeyring::new(session),
            events,
            pending: pending.clone(),
        };
        let _ = connection
            .object_server()
            .remove::<Interface, _>(PATH)
            .await;
        connection.object_server().at(PATH, interface).await?;
        let manager = match proxy(&connection, owner.as_str(), MANAGER_PATH, MANAGER).await {
            Ok(manager) => manager,
            Err(error) => {
                let _ = connection
                    .object_server()
                    .remove::<Interface, _>(PATH)
                    .await;
                return Err(error);
            }
        };
        if let Err(error) = call::<_, ()>(&manager, "RegisterWithCapabilities", &(ID, 1u32)).await {
            let _ = connection
                .object_server()
                .remove::<Interface, _>(PATH)
                .await;
            return Err(error);
        }
        Ok((
            Self {
                connection,
                owner,
                pending,
            },
            receiver,
        ))
    }

    pub async fn stop(self) -> zbus::Result<()> {
        if let Some((_, cancel)) = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            cancel.send_replace(true);
        }
        let result = match proxy(&self.connection, self.owner.as_str(), MANAGER_PATH, MANAGER).await
        {
            Ok(manager) => call(&manager, "Unregister", &()).await,
            Err(error) => Err(error),
        };
        let _ = self
            .connection
            .object_server()
            .remove::<Interface, _>(PATH)
            .await;
        result
    }
}
