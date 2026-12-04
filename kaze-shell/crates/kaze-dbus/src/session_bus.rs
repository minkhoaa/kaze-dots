use zbus::{connection::Builder, Connection};

#[derive(Clone, Debug)]
pub struct SessionBus(Connection);

impl SessionBus {
    pub async fn connect() -> zbus::Result<Self> {
        Ok(Self(Builder::session()?.build().await?))
    }

    pub fn from_connection(connection: Connection) -> Self {
        Self(connection)
    }

    pub fn connection(&self) -> &Connection {
        &self.0
    }

    pub async fn name_has_owner(&self, name: &str) -> zbus::fdo::Result<bool> {
        super::system_bus::name_has_owner(&self.0, name).await
    }
}
