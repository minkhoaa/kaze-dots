use crate::{call, get, managed_objects, proxy, set_property, Properties, SystemBus};
use futures_util::Stream;
use zbus::{
    zvariant::{ObjectPath, OwnedObjectPath, Value},
    Message, Proxy,
};

pub(crate) const NAME: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    pub path: OwnedObjectPath,
    pub alias: String,
    pub powered: bool,
    pub discovering: bool,
    pub discoverable: bool,
    pub pairable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub path: OwnedObjectPath,
    pub adapter: Option<OwnedObjectPath>,
    pub address: String,
    pub name: String,
    pub alias: String,
    pub icon: String,
    pub paired: bool,
    pub connected: bool,
    pub trusted: bool,
    pub blocked: bool,
    pub services_resolved: bool,
    pub rssi: Option<i16>,
    pub battery: Option<u8>,
    pub uuids: Vec<String>,
}

fn text(properties: &Properties, key: &str) -> String {
    get::<&str>(properties, key).unwrap_or_default().to_owned()
}
fn flag(properties: &Properties, key: &str) -> bool {
    get(properties, key).unwrap_or_default()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BluetoothSnapshot {
    pub adapters: Vec<Adapter>,
    pub devices: Vec<Device>,
}

pub struct BluetoothService(SystemBus);

impl BluetoothService {
    pub fn new(bus: SystemBus) -> Self {
        Self(bus)
    }

    pub async fn snapshot(&self) -> zbus::Result<BluetoothSnapshot> {
        let mut snapshot = BluetoothSnapshot::default();
        for (path, mut interfaces) in managed_objects(self.0.connection(), NAME, "/").await? {
            if let Some(adapter) = interfaces.get(ADAPTER) {
                snapshot.adapters.push(Adapter {
                    path: path.clone(),
                    alias: text(adapter, "Alias"),
                    powered: flag(adapter, "Powered"),
                    discovering: flag(adapter, "Discovering"),
                    discoverable: flag(adapter, "Discoverable"),
                    pairable: flag(adapter, "Pairable"),
                });
            }
            if let Some(mut device) = interfaces.remove(DEVICE) {
                snapshot.devices.push(Device {
                    path,
                    adapter: device
                        .remove("Adapter")
                        .and_then(|value| OwnedObjectPath::try_from(value).ok()),
                    address: text(&device, "Address"),
                    name: text(&device, "Name"),
                    alias: text(&device, "Alias"),
                    icon: text(&device, "Icon"),
                    paired: flag(&device, "Paired"),
                    connected: flag(&device, "Connected"),
                    trusted: flag(&device, "Trusted"),
                    blocked: flag(&device, "Blocked"),
                    services_resolved: flag(&device, "ServicesResolved"),
                    rssi: get(&device, "RSSI"),
                    battery: interfaces
                        .get(BATTERY)
                        .and_then(|props| get::<u8>(props, "Percentage"))
                        .filter(|value| *value <= 100),
                    uuids: device
                        .remove("UUIDs")
                        .and_then(|value| Vec::try_from(value).ok())
                        .unwrap_or_default(),
                });
            }
        }
        snapshot.adapters.sort_by(|a, b| a.path.cmp(&b.path));
        snapshot.devices.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(snapshot)
    }

    async fn adapter<'a>(&self, path: &'a str) -> zbus::Result<Proxy<'a>> {
        proxy(self.0.connection(), NAME, path, ADAPTER).await
    }
    async fn device<'a>(&self, path: &'a str) -> zbus::Result<Proxy<'a>> {
        proxy(self.0.connection(), NAME, path, DEVICE).await
    }

    pub async fn set_powered(&self, adapter: &str, powered: bool) -> zbus::Result<()> {
        set_property(
            &self.adapter(adapter).await?,
            "Powered",
            Value::from(powered),
        )
        .await
    }
    pub async fn set_discoverable(&self, adapter: &str, enabled: bool) -> zbus::Result<()> {
        set_property(
            &self.adapter(adapter).await?,
            "Discoverable",
            Value::from(enabled),
        )
        .await
    }
    pub async fn set_pairable(&self, adapter: &str, enabled: bool) -> zbus::Result<()> {
        set_property(
            &self.adapter(adapter).await?,
            "Pairable",
            Value::from(enabled),
        )
        .await
    }
    pub async fn set_discovery(&self, adapter: &str, enabled: bool) -> zbus::Result<()> {
        call(
            &self.adapter(adapter).await?,
            if enabled {
                "StartDiscovery"
            } else {
                "StopDiscovery"
            },
            &(),
        )
        .await
    }
    pub async fn set_trusted(&self, device: &str, trusted: bool) -> zbus::Result<()> {
        set_property(&self.device(device).await?, "Trusted", Value::from(trusted)).await
    }
    pub async fn set_connected(&self, device: &str, connected: bool) -> zbus::Result<()> {
        call(
            &self.device(device).await?,
            if connected { "Connect" } else { "Disconnect" },
            &(),
        )
        .await
    }
    pub async fn pair(&self, device: &str) -> zbus::Result<()> {
        call(&self.device(device).await?, "Pair", &()).await
    }
    pub async fn cancel_pairing(&self, device: &str) -> zbus::Result<()> {
        call(&self.device(device).await?, "CancelPairing", &()).await
    }
    pub async fn remove(&self, adapter: &str, device: &str) -> zbus::Result<()> {
        call(
            &self.adapter(adapter).await?,
            "RemoveDevice",
            &(ObjectPath::try_from(device)?,),
        )
        .await
    }
    pub async fn changes(&self) -> zbus::Result<impl Stream<Item = Message> + use<>> {
        crate::system_bus_poll_source::service_signals(self.0.connection(), NAME, "/").await
    }
}
