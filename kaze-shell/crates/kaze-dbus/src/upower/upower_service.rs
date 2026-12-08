use super::upower_charge_limit_support::{read_thresholds, Thresholds};
use crate::{all_properties, call, get, property, proxy, Properties, SystemBus};
use futures_util::Stream;
use std::path::Path;
use zbus::{zvariant::OwnedObjectPath, Message, Proxy};

const NAME: &str = "org.freedesktop.UPower";
const PATH: &str = "/org/freedesktop/UPower";
const DEVICE: &str = "org.freedesktop.UPower.Device";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BatteryState {
    #[default]
    Unknown,
    Charging,
    Discharging,
    Empty,
    FullyCharged,
    PendingCharge,
    PendingDischarge,
}

impl BatteryState {
    pub fn plugged(self) -> Option<bool> {
        match self {
            Self::Charging | Self::FullyCharged | Self::PendingCharge => Some(true),
            Self::Discharging | Self::PendingDischarge => Some(false),
            Self::Empty | Self::Unknown => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceInfo {
    pub path: OwnedObjectPath,
    pub native_path: String,
    pub vendor: String,
    pub model: String,
    pub serial: String,
    pub device_type: u32,
    pub power_supply: bool,
    pub present: bool,
    pub percentage: f64,
    pub energy: f64,
    pub energy_rate: f64,
    pub energy_full: f64,
    pub energy_full_design: f64,
    pub time_to_empty: i64,
    pub time_to_full: i64,
    pub state: BatteryState,
    pub charge_enabled: Option<bool>,
    pub charge_supported: bool,
    pub configured: Thresholds,
}

impl DeviceInfo {
    fn from_properties(path: OwnedObjectPath, properties: &Properties) -> Self {
        let text = |name| get::<&str>(properties, name).unwrap_or_default().to_owned();
        let number = |name| {
            get::<f64>(properties, name)
                .filter(|value| value.is_finite())
                .unwrap_or_default()
        };
        let threshold = |name| get::<u32>(properties, name).filter(|value| *value <= 100);
        Self {
            path,
            native_path: text("NativePath"),
            vendor: text("Vendor"),
            model: text("Model"),
            serial: text("Serial"),
            device_type: get(properties, "Type").unwrap_or_default(),
            power_supply: get(properties, "PowerSupply").unwrap_or_default(),
            present: get(properties, "IsPresent").unwrap_or_default(),
            percentage: number("Percentage").clamp(0.0, 100.0),
            energy: number("Energy"),
            energy_rate: number("EnergyRate"),
            energy_full: number("EnergyFull"),
            energy_full_design: number("EnergyFullDesign"),
            time_to_empty: get(properties, "TimeToEmpty").unwrap_or_default(),
            time_to_full: get(properties, "TimeToFull").unwrap_or_default(),
            state: match get::<u32>(properties, "State") {
                Some(1) => BatteryState::Charging,
                Some(2) => BatteryState::Discharging,
                Some(3) => BatteryState::Empty,
                Some(4) => BatteryState::FullyCharged,
                Some(5) => BatteryState::PendingCharge,
                Some(6) => BatteryState::PendingDischarge,
                _ => BatteryState::Unknown,
            },
            charge_enabled: get(properties, "ChargeThresholdEnabled"),
            charge_supported: get(properties, "ChargeThresholdSupported").unwrap_or_default(),
            configured: Thresholds {
                start: threshold("ChargeStartThreshold"),
                end: threshold("ChargeEndThreshold"),
            },
        }
    }

    pub fn is_laptop_battery(&self) -> bool {
        self.device_type == 2 && self.power_supply
    }

    pub fn health_percent(&self) -> Option<f64> {
        (self.energy_full > 0.0 && self.energy_full_design > 0.0)
            .then(|| (100.0 * self.energy_full / self.energy_full_design).min(100.0))
    }

    pub fn effective_thresholds(&self, root: &Path) -> Thresholds {
        read_thresholds(&self.native_path, root)
    }

    pub fn matches_selector(&self, selector: &str) -> bool {
        let selector = selector.trim();
        !selector.is_empty()
            && [
                self.path.as_str(),
                &self.native_path,
                &self.vendor,
                &self.model,
                &self.serial,
            ]
            .into_iter()
            .any(|value| {
                value.strip_suffix(selector).is_some_and(|prefix| {
                    prefix.is_empty() || prefix.ends_with(['/', '_', '-', ':', '.'])
                })
            })
    }

    pub fn is_peripheral_battery(&self) -> bool {
        self.present && self.device_type > 1 && self.device_type != 3 && !self.is_laptop_battery()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PowerSnapshot {
    pub on_battery: bool,
    pub display: Option<DeviceInfo>,
    pub devices: Vec<DeviceInfo>,
}

impl PowerSnapshot {
    pub fn system_battery(&self) -> Option<&DeviceInfo> {
        self.devices
            .iter()
            .find(|device| device.present && device.is_laptop_battery())
    }

    pub fn primary_battery(&self) -> Option<&DeviceInfo> {
        self.display
            .as_ref()
            .filter(|device| device.present)
            .or_else(|| self.system_battery())
            .or_else(|| {
                self.devices
                    .iter()
                    .filter(|device| device.is_peripheral_battery())
                    .min_by(|a, b| a.percentage.total_cmp(&b.percentage))
            })
    }

    pub fn device(&self, selector: &str) -> Option<&DeviceInfo> {
        if selector.trim().is_empty() || selector.trim().eq_ignore_ascii_case("auto") {
            return self.primary_battery();
        }
        self.devices
            .iter()
            .find(|device| device.device_type > 1 && device.matches_selector(selector))
    }

    pub fn external_power_connected(&self) -> Option<bool> {
        let primary = self.primary_battery()?;
        if primary.is_peripheral_battery() {
            primary.state.plugged()
        } else {
            Some(!self.on_battery)
        }
    }
}

pub struct UPowerService(SystemBus);

impl UPowerService {
    pub fn new(bus: SystemBus) -> Self {
        Self(bus)
    }
    async fn root(&self) -> zbus::Result<Proxy<'static>> {
        proxy(self.0.connection(), NAME, PATH, NAME).await
    }
    async fn device<'a>(&self, path: &'a str) -> zbus::Result<Proxy<'a>> {
        proxy(self.0.connection(), NAME, path, DEVICE).await
    }
    pub async fn on_battery(&self) -> zbus::Result<bool> {
        property(&self.root().await?, "OnBattery").await
    }
    pub async fn display_device(&self) -> zbus::Result<DeviceInfo> {
        let path = call(&self.root().await?, "GetDisplayDevice", &()).await?;
        self.device_info(path).await
    }
    pub async fn device_paths(&self) -> zbus::Result<Vec<OwnedObjectPath>> {
        call(&self.root().await?, "EnumerateDevices", &()).await
    }
    pub async fn device_info(&self, path: OwnedObjectPath) -> zbus::Result<DeviceInfo> {
        let properties = all_properties(&self.device(path.as_str()).await?).await?;
        Ok(DeviceInfo::from_properties(path, &properties))
    }
    pub async fn snapshot(&self) -> zbus::Result<PowerSnapshot> {
        let (on_battery, paths) = tokio::try_join!(self.on_battery(), self.device_paths())?;
        let display = self.display_device().await.ok();
        let mut devices = Vec::new();
        for path in paths {
            if let Ok(device) = self.device_info(path).await {
                devices.push(device);
            }
        }
        devices.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(PowerSnapshot {
            on_battery,
            display,
            devices,
        })
    }

    pub async fn enable_charge_threshold(&self, path: &str, enabled: bool) -> zbus::Result<()> {
        call(
            &self.device(path).await?,
            "EnableChargeThreshold",
            &(enabled,),
        )
        .await
    }
    pub async fn changes(&self) -> zbus::Result<impl Stream<Item = Message> + use<>> {
        crate::system_bus_poll_source::service_signals(self.0.connection(), NAME, PATH).await
    }
}
