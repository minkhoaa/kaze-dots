use crate::{all_properties, call, property, proxy, SessionBus};
use std::time::Duration;
use zbus::{
    fdo::DBusProxy,
    names::BusName,
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

const NAME: &str = "org.freedesktop.secrets";
const PATH: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const SESSION: &str = "org.freedesktop.Secret.Session";
const PROBE_OP_TIMEOUT: Duration = Duration::from_millis(2400);
const SESSION_CLOSE_TIMEOUT: Duration = Duration::from_millis(500);

pub struct SecretCollectionProbe(SessionBus);

impl SecretCollectionProbe {
    pub fn new(bus: SessionBus) -> Self {
        Self(bus)
    }

    pub async fn unlocked(&self) -> bool {
        tokio::time::timeout(Duration::from_secs(3), self.probe())
            .await
            .is_ok_and(|result| result.is_ok_and(|unlocked| unlocked))
    }

    async fn probe(&self) -> zbus::Result<bool> {
        let deadline = tokio::time::Instant::now() + PROBE_OP_TIMEOUT;
        let setup = tokio::time::timeout_at(deadline, async {
            let dbus = DBusProxy::new(self.0.connection()).await?;
            let name: BusName<'_> = NAME.try_into()?;
            if !dbus.name_has_owner(name.clone()).await? {
                return Ok(None);
            }
            let owner = dbus.get_name_owner(name).await?;
            let service = proxy(self.0.connection(), owner.as_str(), PATH, SERVICE).await?;
            let _ = all_properties(&service).await;
            let (_, session): (OwnedValue, OwnedObjectPath) =
                call(&service, "OpenSession", &("plain", Value::from(""))).await?;
            if session.as_str().is_empty() || session.as_str() == "/" {
                return Ok(None);
            }
            Ok::<_, zbus::Error>(Some((owner, session)))
        })
        .await
        .map_err(|_| zbus::Error::Failure("Secret Service probe timed out".into()))??;

        let Some((owner, session)) = setup else {
            return Ok(false);
        };

        let result = tokio::time::timeout_at(deadline, async {
            let service = proxy(self.0.connection(), owner.as_str(), PATH, SERVICE).await?;
            let path: OwnedObjectPath = call(&service, "ReadAlias", &("default",)).await?;
            if path.as_str().is_empty() || path.as_str() == "/" {
                return Ok(false);
            }
            let collection = proxy(
                self.0.connection(),
                owner.as_str(),
                path.as_str(),
                COLLECTION,
            )
            .await?;
            Ok(!property::<bool>(&collection, "Locked").await?)
        })
        .await
        .unwrap_or_else(|_| {
            Err(zbus::Error::Failure(
                "Secret Service probe timed out".into(),
            ))
        });

        let _ = tokio::time::timeout(SESSION_CLOSE_TIMEOUT, async {
            if let Ok(target) = proxy(
                self.0.connection(),
                owner.as_str(),
                session.as_str(),
                SESSION,
            )
            .await
            {
                let _ = call::<_, ()>(&target, "Close", &()).await;
            }
        })
        .await;

        result
    }
}
