#![deny(clippy::unwrap_used)]

pub mod accounts;
pub mod bluetooth;
pub mod idle;
pub mod logind;
pub mod modem;
pub mod mpris;
pub mod network;
pub mod notification;
pub mod polkit;
pub mod power;
pub mod secret;
pub mod session_bus;
pub mod session_bus_poll_source;
pub mod system_bus;
pub mod system_bus_poll_source;
pub mod tray;
pub mod upower;

pub use session_bus::SessionBus;
pub use system_bus::SystemBus;
pub use zbus;

use serde::Serialize;
use zbus::{
    proxy::MethodFlags,
    zvariant::{DynamicDeserialize, DynamicType},
    Connection, Proxy,
};

pub(crate) async fn proxy<'a>(
    connection: &Connection,
    destination: &'a str,
    path: &'a str,
    interface: &'a str,
) -> zbus::Result<Proxy<'a>> {
    zbus::proxy::Builder::new(connection)
        .destination(destination)?
        .path(path)?
        .interface(interface)?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}

pub(crate) async fn call<B, R>(proxy: &Proxy<'_>, method: &str, body: &B) -> zbus::Result<R>
where
    B: Serialize + DynamicType,
    R: for<'d> DynamicDeserialize<'d>,
{
    proxy
        .call_with_flags(method, MethodFlags::NoAutoStart.into(), body)
        .await?
        .ok_or(zbus::Error::Failure("D-Bus reply missing".into()))
}

pub(crate) async fn property<T>(target: &Proxy<'_>, name: &str) -> zbus::Result<T>
where
    T: TryFrom<zbus::zvariant::OwnedValue>,
    T::Error: Into<zbus::Error>,
{
    let properties = proxy(
        target.connection(),
        target.destination().as_str(),
        target.path().as_str(),
        "org.freedesktop.DBus.Properties",
    )
    .await?;
    let value = call::<_, zbus::zvariant::OwnedValue>(
        &properties,
        "Get",
        &(target.interface().as_str(), name),
    )
    .await?;
    T::try_from(value).map_err(Into::into)
}

pub type Properties = std::collections::HashMap<String, zbus::zvariant::OwnedValue>;

pub(crate) async fn all_properties(target: &Proxy<'_>) -> zbus::Result<Properties> {
    let properties = proxy(
        target.connection(),
        target.destination().as_str(),
        target.path().as_str(),
        "org.freedesktop.DBus.Properties",
    )
    .await?;
    call(&properties, "GetAll", &(target.interface().as_str(),)).await
}

pub(crate) fn get<'a, T>(properties: &'a Properties, name: &str) -> Option<T>
where
    T: TryFrom<&'a zbus::zvariant::OwnedValue>,
{
    T::try_from(properties.get(name)?).ok()
}

type Interfaces = std::collections::HashMap<String, Properties>;
type ManagedObjects = std::collections::HashMap<zbus::zvariant::OwnedObjectPath, Interfaces>;

pub(crate) async fn managed_objects(
    connection: &Connection,
    name: &str,
    path: &str,
) -> zbus::Result<ManagedObjects> {
    call(
        &proxy(connection, name, path, "org.freedesktop.DBus.ObjectManager").await?,
        "GetManagedObjects",
        &(),
    )
    .await
}

pub(crate) async fn set_property(
    target: &Proxy<'_>,
    name: &str,
    value: zbus::zvariant::Value<'_>,
) -> zbus::Result<()> {
    let properties = proxy(
        target.connection(),
        target.destination().as_str(),
        target.path().as_str(),
        "org.freedesktop.DBus.Properties",
    )
    .await?;
    call(
        &properties,
        "Set",
        &(target.interface().as_str(), name, value),
    )
    .await
}
