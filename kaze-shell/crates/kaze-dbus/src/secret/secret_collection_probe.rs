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
        let dbus = DBusProxy::new(self.0.connection()).await?;
        let name: BusName<'_> = NAME.try_into()?;
        if !dbus.name_has_owner(name.clone()).await? {
            return Ok(false);
        }
        let owner = dbus.get_name_owner(name).await?;
        let service = proxy(self.0.connection(), owner.as_str(), PATH, SERVICE).await?;
        let _ = all_properties(&service).await;
        let (_, session): (OwnedValue, OwnedObjectPath) =
            call(&service, "OpenSession", &("plain", Value::from(""))).await?;
        if session.as_str().is_empty() || session.as_str() == "/" {
            return Ok(false);
        }
        let result = async {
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
        }
        .await;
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
        result
    }
}
