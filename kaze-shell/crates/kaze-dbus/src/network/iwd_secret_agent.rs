use super::iwd_service::{NAME, PATH};
use crate::{call, proxy};
use kaze_security::SecureBuffer;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch, Semaphore};
use zbus::{
    connection::Builder,
    fdo::DBusProxy,
    message::Header,
    names::OwnedUniqueName,
    zvariant::{ObjectPath, OwnedObjectPath},
    Connection,
};

const AGENT: &str = "/net/connman/iwd/Agent";
const MANAGER: &str = "net.connman.iwd.AgentManager";

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "net.connman.iwd.Agent.Error")]
enum Error {
    Canceled(String),
    #[zbus(error)]
    Bus(zbus::Error),
}

pub struct PassphraseRequest {
    pub network: OwnedObjectPath,
    pub response: oneshot::Sender<SecureBuffer>,
}

struct Interface {
    owner: OwnedUniqueName,
    requests: mpsc::Sender<PassphraseRequest>,
    pending: Semaphore,
    cancellation: watch::Sender<()>,
}

impl Interface {
    fn validate(&self, header: &Header<'_>) -> Result<(), Error> {
        if header
            .sender()
            .is_some_and(|sender| sender.as_str() == self.owner.as_str())
        {
            Ok(())
        } else {
            Err(Error::Canceled("Not the registered iwd peer".into()))
        }
    }
}

#[zbus::interface(name = "net.connman.iwd.Agent")]
impl Interface {
    async fn request_passphrase(
        &self,
        network: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<String, Error> {
        self.validate(&header)?;
        let _permit = self
            .pending
            .try_acquire()
            .map_err(|_| Error::Canceled("A request is already pending".into()))?;
        let mut cancelled = self.cancellation.subscribe();
        let (response, answered) = oneshot::channel();
        self.requests
            .try_send(PassphraseRequest { network, response })
            .map_err(|_| Error::Canceled("Passphrase UI unavailable".into()))?;
        let secret = tokio::select! {
            _ = cancelled.changed() => return Err(Error::Canceled("iwd canceled the request".into())),
            secret = tokio::time::timeout(Duration::from_secs(90), answered) => secret.ok().and_then(Result::ok).ok_or_else(|| Error::Canceled("No passphrase response".into()))?,
        };
        let text = std::str::from_utf8(secret.bytes())
            .ok()
            .filter(|text| !text.is_empty() && !text.contains('\0'))
            .ok_or_else(|| Error::Canceled("Invalid passphrase".into()))?;
        Ok(text.into())
    }

    async fn cancel(&self, _reason: &str, #[zbus(header)] header: Header<'_>) -> Result<(), Error> {
        self.validate(&header)?;
        self.cancellation.send_replace(());
        Ok(())
    }

    async fn release(&self, #[zbus(header)] header: Header<'_>) -> Result<(), Error> {
        self.cancel("released", header).await
    }
}

pub struct IwdSecretAgent {
    connection: Connection,
    owner: OwnedUniqueName,
    cancellation: watch::Sender<()>,
}

impl IwdSecretAgent {
    pub async fn start(
        builder: Builder<'_>,
    ) -> zbus::Result<(Self, mpsc::Receiver<PassphraseRequest>)> {
        let connection = builder.build().await?;
        let owner: OwnedUniqueName = DBusProxy::new(&connection)
            .await?
            .get_name_owner(NAME.try_into()?)
            .await?;
        let (requests, receiver) = mpsc::channel(4);
        let cancellation = watch::channel(()).0;
        let interface = Interface {
            owner: owner.clone(),
            requests,
            pending: Semaphore::new(1),
            cancellation: cancellation.clone(),
        };
        let _ = connection
            .object_server()
            .remove::<Interface, _>(AGENT)
            .await;
        connection.object_server().at(AGENT, interface).await?;
        let manager = match proxy(&connection, owner.as_str(), PATH, MANAGER).await {
            Ok(manager) => manager,
            Err(error) => {
                let _ = connection
                    .object_server()
                    .remove::<Interface, _>(AGENT)
                    .await;
                return Err(error);
            }
        };
        if let Err(error) =
            call::<_, ()>(&manager, "RegisterAgent", &(ObjectPath::try_from(AGENT)?,)).await
        {
            let _ = connection
                .object_server()
                .remove::<Interface, _>(AGENT)
                .await;
            return Err(error);
        }
        Ok((
            Self {
                connection,
                owner,
                cancellation,
            },
            receiver,
        ))
    }

    pub async fn stop(self) -> zbus::Result<()> {
        self.cancellation.send_replace(());
        let result = match proxy(&self.connection, self.owner.as_str(), PATH, MANAGER).await {
            Ok(manager) => {
                call(
                    &manager,
                    "UnregisterAgent",
                    &(ObjectPath::try_from(AGENT)?,),
                )
                .await
            }
            Err(error) => Err(error),
        };
        let _ = self
            .connection
            .object_server()
            .remove::<Interface, _>(AGENT)
            .await;
        result
    }
}
