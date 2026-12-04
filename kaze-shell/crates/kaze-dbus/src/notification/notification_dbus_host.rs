use zbus::Connection;

pub trait NotificationDbusHost {
    fn connection(&self) -> &Connection;
    fn subscribe(&self) -> tokio::sync::watch::Receiver<u64>;
}
