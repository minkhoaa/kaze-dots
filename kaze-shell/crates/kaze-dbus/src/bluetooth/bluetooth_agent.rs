use super::bluetooth_service::NAME;
use crate::{call, proxy};
use kaze_security::SecureBuffer;
use std::{fmt, time::Duration};
use tokio::sync::{mpsc, oneshot, watch, Semaphore};
use zbus::{
    connection::Builder,
    fdo::DBusProxy,
    message::Header,
    names::OwnedUniqueName,
    zvariant::{ObjectPath, OwnedObjectPath},
    Connection,
};

const PATH: &str = "/org/kaze_shell/BluetoothAgent";
const MANAGER: &str = "org.bluez.AgentManager1";

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
pub enum AgentError {
    Rejected(String),
    Canceled(String),
    #[zbus(error)]
    Bus(zbus::Error),
}

#[derive(Debug, PartialEq, Eq)]
pub enum PairingKind {
    PinCode,
    DisplayPinCode(String),
    Passkey,
    DisplayPasskey { passkey: u32, entered: u16 },
    Confirm(u32),
    Authorize,
    AuthorizeService(String),
}

#[derive(PartialEq, Eq)]
pub enum PairingResponse {
    Pin(String),
    Passkey(u32),
    Accept,
    Reject,
}

impl fmt::Debug for PairingResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pin(_) => f.write_str("Pin([REDACTED])"),
            Self::Passkey(_) => f.write_str("Passkey([REDACTED])"),
            Self::Accept => f.write_str("Accept"),
            Self::Reject => f.write_str("Reject"),
        }
    }
}

impl Drop for PairingResponse {
    fn drop(&mut self) {
        if let Self::Pin(pin) = self {
            SecureBuffer::zeroize_string(pin);
        }
    }
}

pub enum PairingEvent {
    Prompt {
        device: OwnedObjectPath,
        kind: PairingKind,
        response: oneshot::Sender<PairingResponse>,
    },
    Display {
        device: OwnedObjectPath,
        kind: PairingKind,
    },
    Cancelled,
}

struct Agent {
    owner: OwnedUniqueName,
    events: mpsc::Sender<PairingEvent>,
    active: Semaphore,
    cancel: watch::Sender<()>,
}

impl Agent {
    fn authenticate(&self, header: &Header<'_>) -> Result<(), AgentError> {
        if header
            .sender()
            .is_some_and(|sender| sender.as_str() == self.owner.as_str())
        {
            Ok(())
        } else {
            Err(AgentError::Rejected(
                "Sender is not the registered BlueZ peer".into(),
            ))
        }
    }

    async fn prompt(
        &self,
        device: OwnedObjectPath,
        kind: PairingKind,
        header: &Header<'_>,
    ) -> Result<PairingResponse, AgentError> {
        self.authenticate(header)?;
        let _permit = self
            .active
            .try_acquire()
            .map_err(|_| AgentError::Rejected("Pairing already in progress".into()))?;
        let mut cancel = self.cancel.subscribe();
        let (response, answered) = oneshot::channel();
        self.events
            .try_send(PairingEvent::Prompt {
                device,
                kind,
                response,
            })
            .map_err(|_| AgentError::Rejected("Pairing UI unavailable".into()))?;
        tokio::select! {
            _ = cancel.changed() => Err(AgentError::Canceled("Pairing canceled".into())),
            result = tokio::time::timeout(Duration::from_secs(90), answered) => match result {
                Ok(Ok(PairingResponse::Reject)) => Err(AgentError::Rejected("User rejected pairing".into())),
                Ok(Ok(response)) => Ok(response),
                Err(_) => {
                    let _ = self.events.try_send(PairingEvent::Cancelled);
                    Err(AgentError::Canceled("No pairing response".into()))
                }
                Ok(Err(_)) => Err(AgentError::Canceled("No pairing response".into())),
            }
        }
    }

    async fn approve(
        &self,
        device: OwnedObjectPath,
        kind: PairingKind,
        header: &Header<'_>,
    ) -> Result<(), AgentError> {
        match self.prompt(device, kind, header).await? {
            PairingResponse::Accept => Ok(()),
            _ => Err(AgentError::Rejected("Invalid pairing response".into())),
        }
    }

    fn cancel_pending(&self) {
        self.cancel.send_replace(());
        let _result = self.events.try_send(PairingEvent::Cancelled);
    }
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    async fn release(&self, #[zbus(header)] header: Header<'_>) -> Result<(), AgentError> {
        self.authenticate(&header)?;
        self.cancel_pending();
        Ok(())
    }

    async fn cancel(&self, #[zbus(header)] header: Header<'_>) -> Result<(), AgentError> {
        self.release(header).await
    }

    async fn request_pin_code(
        &self,
        device: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<String, AgentError> {
        match self.prompt(device, PairingKind::PinCode, &header).await? {
            PairingResponse::Pin(ref mut pin) => {
                if (1..=16).contains(&pin.len()) && pin.bytes().all(|byte| byte.is_ascii_graphic())
                {
                    Ok(std::mem::take(pin))
                } else {
                    Err(AgentError::Rejected("Invalid PIN".into()))
                }
            }
            _ => Err(AgentError::Rejected("Invalid PIN".into())),
        }
    }

    async fn display_pin_code(
        &self,
        device: OwnedObjectPath,
        pincode: String,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), AgentError> {
        self.approve(device, PairingKind::DisplayPinCode(pincode), &header)
            .await
    }

    async fn request_passkey(
        &self,
        device: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<u32, AgentError> {
        match self.prompt(device, PairingKind::Passkey, &header).await? {
            PairingResponse::Passkey(passkey) if passkey <= 999_999 => Ok(passkey),
            _ => Err(AgentError::Rejected("Invalid passkey".into())),
        }
    }

    async fn display_passkey(
        &self,
        device: OwnedObjectPath,
        passkey: u32,
        entered: u16,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), AgentError> {
        self.authenticate(&header)?;
        let _result = self.events.try_send(PairingEvent::Display {
            device,
            kind: PairingKind::DisplayPasskey { passkey, entered },
        });
        Ok(())
    }

    async fn request_confirmation(
        &self,
        device: OwnedObjectPath,
        passkey: u32,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), AgentError> {
        self.approve(device, PairingKind::Confirm(passkey), &header)
            .await
    }

    async fn request_authorization(
        &self,
        device: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), AgentError> {
        self.approve(device, PairingKind::Authorize, &header).await
    }

    async fn authorize_service(
        &self,
        device: OwnedObjectPath,
        uuid: String,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), AgentError> {
        self.approve(device, PairingKind::AuthorizeService(uuid), &header)
            .await
    }
}

pub struct BluetoothAgent {
    connection: Connection,
    owner: OwnedUniqueName,
    cancel: watch::Sender<()>,
}

impl BluetoothAgent {
    pub async fn start(
        builder: Builder<'_>,
        default_agent: bool,
    ) -> zbus::Result<(Self, mpsc::Receiver<PairingEvent>)> {
        Self::start_on(builder.build().await?, default_agent).await
    }

    pub async fn start_on(
        connection: Connection,
        default_agent: bool,
    ) -> zbus::Result<(Self, mpsc::Receiver<PairingEvent>)> {
        let owner: OwnedUniqueName = DBusProxy::new(&connection)
            .await?
            .get_name_owner(NAME.try_into()?)
            .await?;
        let (events, receiver) = mpsc::channel(16);
        let cancel = watch::channel(()).0;
        let agent = Agent {
            owner: owner.clone(),
            events,
            active: Semaphore::new(1),
            cancel: cancel.clone(),
        };
        let _ = connection.object_server().remove::<Agent, _>(PATH).await;
        connection.object_server().at(PATH, agent).await?;
        let manager = match proxy(&connection, owner.as_str(), "/org/bluez", MANAGER).await {
            Ok(manager) => manager,
            Err(error) => {
                let _ = connection.object_server().remove::<Agent, _>(PATH).await;
                return Err(error);
            }
        };
        let path = ObjectPath::try_from(PATH)?;
        if let Err(error) =
            call::<_, ()>(&manager, "RegisterAgent", &(&path, "KeyboardDisplay")).await
        {
            let _ = connection.object_server().remove::<Agent, _>(PATH).await;
            return Err(error);
        }
        if default_agent {
            if let Err(error) = call::<_, ()>(&manager, "RequestDefaultAgent", &(&path,)).await {
                let _result = call::<_, ()>(&manager, "UnregisterAgent", &(&path,)).await;
                let _ = connection.object_server().remove::<Agent, _>(PATH).await;
                return Err(error);
            }
        }
        Ok((
            Self {
                connection,
                owner,
                cancel,
            },
            receiver,
        ))
    }

    pub async fn stop(self) -> zbus::Result<()> {
        self.cancel.send_replace(());
        let result = match proxy(&self.connection, self.owner.as_str(), "/org/bluez", MANAGER).await
        {
            Ok(manager) => call(&manager, "UnregisterAgent", &(ObjectPath::try_from(PATH)?,)).await,
            Err(error) => Err(error),
        };
        let _ = self
            .connection
            .object_server()
            .remove::<Agent, _>(PATH)
            .await;
        result
    }
}
