use super::{CloseReason, NotificationStore};
use std::future::pending;
use tokio::{sync::watch, time::Instant};
use zbus::Connection;

pub(crate) async fn expire(
    store: NotificationStore,
    connection: Connection,
    mut updates: watch::Receiver<u64>,
) {
    loop {
        let deadline = store.next_deadline().await;
        tokio::select! {
            result = updates.changed() => if result.is_err() { return },
            () = async {
                match deadline {
                    Some(deadline) => tokio::time::sleep_until(deadline).await,
                    None => pending().await,
                }
            } => {
                for notification in store.take_expired(Instant::now()).await {
                    let _result = notification.emit(&connection, "NotificationClosed", &(notification.id, CloseReason::Expired as u32)).await;
                }
            }
        }
    }
}
