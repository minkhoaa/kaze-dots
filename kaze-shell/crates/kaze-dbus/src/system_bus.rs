use zbus::{connection::Builder, fdo::DBusProxy, names::BusName, Connection};

#[derive(Clone, Debug)]
pub struct SystemBus(Connection);

impl SystemBus {
    pub async fn connect() -> zbus::Result<Self> {
        Ok(Self(Builder::system()?.build().await?))
    }

    pub fn from_connection(connection: Connection) -> Self {
        Self(connection)
    }

    pub fn connection(&self) -> &Connection {
        &self.0
    }

    pub async fn name_has_owner(&self, name: &str) -> zbus::fdo::Result<bool> {
        name_has_owner(&self.0, name).await
    }

    pub async fn is_name_owner(&self, name: &str, peer: &str) -> zbus::fdo::Result<bool> {
        let daemon = DBusProxy::new(&self.0).await?;
        let name = BusName::try_from(name).map_err(zbus::Error::from)?;
        match daemon.get_name_owner(name).await {
            Ok(owner) => Ok(owner.as_str() == peer),
            Err(zbus::fdo::Error::NameHasNoOwner(_)) => Ok(false),
            Err(error) => Err(error),
        }
    }
}

pub(crate) async fn name_has_owner(connection: &Connection, name: &str) -> zbus::fdo::Result<bool> {
    let name = BusName::try_from(name).map_err(zbus::Error::from)?;
    DBusProxy::new(connection).await?.name_has_owner(name).await
}
