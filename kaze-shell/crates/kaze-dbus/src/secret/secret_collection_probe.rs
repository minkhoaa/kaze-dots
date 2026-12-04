use crate::{call, property, proxy, SessionBus};
use std::time::Duration;
use zbus::zvariant::OwnedObjectPath;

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
        const NAME: &str = "org.freedesktop.secrets";
        let target = proxy(
            self.0.connection(),
            NAME,
            "/org/freedesktop/secrets",
            "org.freedesktop.Secret.Service",
        )
        .await?;
        let path: OwnedObjectPath = call(&target, "ReadAlias", &("default",)).await?;
        if path.as_str() == "/" {
            return Ok(false);
        }
        let collection = proxy(
            self.0.connection(),
            NAME,
            path.as_str(),
            "org.freedesktop.Secret.Collection",
        )
        .await?;
        Ok(!property::<bool>(&collection, "Locked").await?)
    }
}
