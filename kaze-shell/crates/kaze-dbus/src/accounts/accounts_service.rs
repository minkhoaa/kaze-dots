use crate::{call, property, proxy, SystemBus};
use futures_util::{Stream, StreamExt};
use zbus::{zvariant::OwnedObjectPath, Proxy};

const NAME: &str = "org.freedesktop.Accounts";

pub struct AccountsService(SystemBus);

impl AccountsService {
    pub fn new(bus: SystemBus) -> Self {
        Self(bus)
    }

    pub async fn user_path(&self, username: &str) -> zbus::Result<OwnedObjectPath> {
        let accounts = proxy(self.0.connection(), NAME, "/org/freedesktop/Accounts", NAME).await?;
        call(&accounts, "FindUserByName", &(username,)).await
    }

    async fn user<'a>(&self, path: &'a str) -> zbus::Result<Proxy<'a>> {
        proxy(
            self.0.connection(),
            NAME,
            path,
            "org.freedesktop.Accounts.User",
        )
        .await
    }

    pub async fn icon_file(&self, path: &str) -> zbus::Result<String> {
        property(&self.user(path).await?, "IconFile").await
    }

    pub async fn set_icon_file(&self, path: &str, icon_file: &str) -> zbus::Result<()> {
        let user = self.user(path).await?;
        call(&user, "SetIconFile", &(icon_file,)).await
    }

    pub async fn icon_changes(
        &self,
        path: &str,
    ) -> zbus::Result<impl Stream<Item = zbus::Result<String>> + use<>> {
        let path = path.to_owned();
        let bus = self.0.clone();
        let signals = self.user(&path).await?.receive_signal("Changed").await?;
        let initial = self.icon_file(&path).await?;
        Ok(futures_util::stream::unfold(
            (signals, initial, path, Self(bus)),
            |(mut signals, mut last, path, service)| async move {
                while signals.next().await.is_some() {
                    let event = service.icon_file(&path).await;
                    if let Ok(value) = &event {
                        if *value == last {
                            continue;
                        }
                        last.clone_from(value);
                    }
                    return Some((event, (signals, last, path, service)));
                }
                None
            },
        ))
    }
}
