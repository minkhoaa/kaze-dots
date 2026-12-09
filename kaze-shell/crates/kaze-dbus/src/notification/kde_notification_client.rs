use super::{
    notification_dbus_host::NotificationDbusHost, notification_service::sender, Error,
    Notification, NotificationStore, NAME, PATH,
};
use crate::{call, proxy, Properties};
use std::time::Duration;
use tokio::{sync::watch, task::JoinHandle};
use zbus::{
    connection::Builder, fdo::DBusProxy, message::Header, names::OwnedUniqueName, Connection,
};

const KDE_MANAGER: &str = "org.kde.NotificationManager";
const WATCHER_PATH: &str = "/NotificationWatcher";

struct Watcher {
    store: NotificationStore,
    owner: OwnedUniqueName,
}

#[zbus::interface(name = "org.kde.NotificationWatcher")]
impl Watcher {
    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        id: u32,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: Vec<String>,
        hints: Properties,
        timeout: i32,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Error> {
        let peer = sender(&header)?;
        if peer != self.owner.as_str() {
            return Err(Error::AccessDenied(
                "Not the Plasma notification daemon".into(),
            ));
        }
        let item = Notification::ingest_async(
            peer, app_name, app_icon, summary, body, &actions, &hints, timeout,
        )
        .await;
        self.store
            .put(item, if replaces_id == 0 { id } else { replaces_id }, true)
            .await?;
        Ok(())
    }

    async fn close_notification(
        &self,
        id: u32,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Error> {
        let peer = sender(&header)?;
        if peer != self.owner.as_str() {
            return Err(Error::AccessDenied(
                "Not the Plasma notification daemon".into(),
            ));
        }
        match self.store.remove(id, Some(peer)).await {
            Ok(_) | Err(Error::NotFound(_)) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

pub struct KdeNotificationClient {
    connection: Connection,
    owner: OwnedUniqueName,
    store: NotificationStore,
    inhibit_cookie: u32,
    expiration: JoinHandle<()>,
}

impl KdeNotificationClient {
    pub async fn start(builder: Builder<'_>, timeout: Duration) -> zbus::Result<Self> {
        let connection = builder.build().await?;
        let owner: OwnedUniqueName = DBusProxy::new(&connection)
            .await?
            .get_name_owner(NAME.try_into()?)
            .await?;
        let store = NotificationStore::new(timeout);
        connection
            .object_server()
            .at(
                WATCHER_PATH,
                Watcher {
                    store: store.clone(),
                    owner: owner.clone(),
                },
            )
            .await?;
        let notifications = proxy(&connection, owner.as_str(), PATH, NAME).await?;
        let manager = proxy(&connection, owner.as_str(), PATH, KDE_MANAGER).await?;
        let inhibit_cookie = call(
            &notifications,
            "Inhibit",
            &("", "Kaze Shell handles notifications", Properties::new()),
        )
        .await?;
        if let Err(error) = call::<_, ()>(&manager, "RegisterWatcher", &()).await {
            let _result = call::<_, ()>(&notifications, "UnInhibit", &(inhibit_cookie,)).await;
            return Err(error);
        }
        let expiration = tokio::spawn(expire(store.clone(), connection.clone(), owner.clone()));
        Ok(Self {
            connection,
            owner,
            store,
            inhibit_cookie,
            expiration,
        })
    }

    pub async fn notifications(&self) -> Vec<Notification> {
        self.store.all().await
    }

    pub async fn close(&self, id: u32) -> zbus::Result<()> {
        call(
            &proxy(&self.connection, self.owner.as_str(), PATH, NAME).await?,
            "CloseNotification",
            &(id,),
        )
        .await
    }

    pub async fn action(&self, id: u32, key: &str) -> zbus::Result<()> {
        call(
            &proxy(&self.connection, self.owner.as_str(), PATH, NAME).await?,
            "InvokeAction",
            &(id, key),
        )
        .await
    }

    pub async fn stop(self) -> zbus::Result<()> {
        self.expiration.abort();
        let manager = proxy(&self.connection, self.owner.as_str(), PATH, KDE_MANAGER).await?;
        let notifications = proxy(&self.connection, self.owner.as_str(), PATH, NAME).await?;
        let watcher = call::<_, ()>(&manager, "UnRegisterWatcher", &()).await;
        let inhibit = call::<_, ()>(&notifications, "UnInhibit", &(self.inhibit_cookie,)).await;
        watcher.and(inhibit)
    }
}

async fn expire(store: NotificationStore, connection: Connection, owner: OwnedUniqueName) {
    let mut changes = store.subscribe();
    loop {
        let deadline = store.next_deadline().await;
        tokio::select! {
            result = changes.changed() => if result.is_err() { break },
            () = async { match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            } } => {
                if let Ok(target) = proxy(&connection, owner.as_str(), PATH, NAME).await {
                    let now = deadline.map_or_else(tokio::time::Instant::now, |due| {
                        tokio::time::Instant::now().max(due)
                    });
                    for item in store.take_expired(now).await {
                        let _result = call::<_, ()>(&target, "CloseNotification", &(item.id,)).await;
                    }
                } else { break }
            }
        }
    }
}

impl NotificationDbusHost for KdeNotificationClient {
    fn connection(&self) -> &Connection {
        &self.connection
    }
    fn subscribe(&self) -> watch::Receiver<u64> {
        self.store.subscribe()
    }
}

impl Drop for KdeNotificationClient {
    fn drop(&mut self) {
        self.expiration.abort();
    }
}
