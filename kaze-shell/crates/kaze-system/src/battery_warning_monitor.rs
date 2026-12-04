use std::collections::{HashMap, HashSet};
use std::time::Duration;

const NO_LEVEL: i32 = 101;
const NOTIFICATION_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Default, Clone, Copy)]
pub struct Charge {
    pub percentage: f64,
    pub state: BatteryState,
    pub present: bool,
}

#[derive(Debug, Default)]
pub struct BatteryDevice {
    pub path: String,
    pub native_path: String,
    pub serial: String,
    pub model: String,
    pub vendor: String,
    pub laptop_battery: bool,
    pub charge: Charge,
}

#[derive(Debug, Default)]
pub struct BatteryConfig {
    pub warning_threshold: i32,
    pub device_thresholds: Vec<(String, i32)>,
}

impl BatteryDevice {
    fn key(&self) -> Option<&str> {
        [&self.path, &self.native_path, &self.serial, &self.model]
            .into_iter()
            .find(|s| !s.is_empty())
            .map(String::as_str)
    }

    fn matches_selector(&self, selector: &str) -> bool {
        let selector = selector.trim();
        !selector.is_empty()
            && [
                &self.path,
                &self.native_path,
                &self.model,
                &self.serial,
                &self.vendor,
            ]
            .into_iter()
            .any(|s| {
                s.strip_suffix(selector).is_some_and(|prefix| {
                    prefix.is_empty() || prefix.ends_with(['/', '_', '-', ':', '.'])
                })
            })
    }

    fn is_system(&self, system: Option<&Self>) -> bool {
        !self.path.is_empty() && system.is_some_and(|system| system.path == self.path)
    }

    fn label(&self) -> DeviceLabel {
        if self.laptop_battery {
            return DeviceLabel::LaptopBattery;
        }
        let label = match (self.vendor.is_empty(), self.model.is_empty()) {
            (false, false) => format!("{} {}", self.vendor, self.model),
            (true, false) => self.model.clone(),
            (false, true) => self.vendor.clone(),
            (true, true) => {
                let path = if self.native_path.is_empty() {
                    &self.path
                } else {
                    &self.native_path
                };
                path.rsplit('/').next().unwrap_or_default().to_owned()
            }
        };
        if label.is_empty() {
            DeviceLabel::BatteryDevice
        } else {
            DeviceLabel::Name(label)
        }
    }
}

pub fn battery_warning_threshold_for_device(
    config: &BatteryConfig,
    device: &BatteryDevice,
    system: Option<&BatteryDevice>,
) -> i32 {
    if device.is_system(system) {
        return config.warning_threshold;
    }
    config
        .device_thresholds
        .iter()
        .find(|(selector, _)| device.matches_selector(selector))
        .map_or(0, |(_, threshold)| *threshold)
}

pub fn battery_warning_threshold_for_selector(
    config: &BatteryConfig,
    devices: &[BatteryDevice],
    system: Option<&BatteryDevice>,
    selector: &str,
) -> i32 {
    let selector = selector.trim();
    if selector.is_empty() || selector.eq_ignore_ascii_case("auto") {
        return config.warning_threshold;
    }
    devices
        .iter()
        .find(|device| device.matches_selector(selector))
        .map_or(config.warning_threshold, |device| {
            battery_warning_threshold_for_device(config, device, system)
        })
}

#[derive(Debug, PartialEq, Eq)]
pub enum DeviceLabel {
    LaptopBattery,
    BatteryDevice,
    Name(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct BatteryWarning {
    pub device: DeviceLabel,
    pub percentage: i32,
    pub critical_title: bool,
    pub critical_urgency: bool,
    pub timeout: Duration,
    pub bypass_dnd: bool,
}

#[derive(Debug, Default)]
pub struct BatteryWarningMonitor {
    devices: HashMap<String, i32>,
}

impl BatteryWarningMonitor {
    pub fn evaluate(
        &mut self,
        config: &BatteryConfig,
        devices: &[BatteryDevice],
        system: Option<&BatteryDevice>,
        combined: Charge,
    ) -> Vec<BatteryWarning> {
        let mut seen = HashSet::new();
        let mut warnings = Vec::new();
        for device in devices {
            let Some(key) = device.key() else {
                continue;
            };
            seen.insert(key);
            let is_system = device.is_system(system);
            let threshold = battery_warning_threshold_for_device(config, device, system);
            let charge = if is_system { combined } else { device.charge };
            let previous = self.devices.entry(key.to_owned()).or_insert(NO_LEVEL);
            let percent = charge.percentage.round() as i32;
            let level = if threshold <= 0
                || !charge.present
                || !charge.percentage.is_finite()
                || matches!(
                    charge.state,
                    BatteryState::Charging
                        | BatteryState::FullyCharged
                        | BatteryState::PendingCharge
                ) {
                NO_LEVEL
            } else {
                [2, 5]
                    .into_iter()
                    .filter(|point| is_system && *point < threshold)
                    .chain([threshold])
                    .find(|point| *point >= percent)
                    .unwrap_or(NO_LEVEL)
            };
            if level < *previous {
                let critical_title = is_system && level <= 2;
                let critical_urgency = !is_system || level <= 5;
                warnings.push(BatteryWarning {
                    device: device.label(),
                    percentage: percent.clamp(0, 100),
                    critical_title,
                    critical_urgency,
                    timeout: if critical_title {
                        Duration::ZERO
                    } else if critical_urgency {
                        NOTIFICATION_TIMEOUT * 2
                    } else {
                        NOTIFICATION_TIMEOUT
                    },
                    bypass_dnd: is_system,
                });
            }
            *previous = level;
        }
        self.devices.retain(|key, _| seen.contains(key.as_str()));
        warnings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn charge(percentage: f64) -> Charge {
        Charge {
            percentage,
            state: BatteryState::Discharging,
            present: true,
        }
    }

    #[test]
    fn warns_at_startup_escalates_and_rearms_on_recharge() {
        let config = BatteryConfig {
            warning_threshold: 20,
            ..Default::default()
        };
        let devices = [
            BatteryDevice {
                path: "/BAT0".into(),
                laptop_battery: true,
                charge: charge(100.0),
                ..Default::default()
            },
            BatteryDevice {
                path: "/BAT1".into(),
                laptop_battery: true,
                charge: charge(1.0),
                ..Default::default()
            },
        ];
        let mut monitor = BatteryWarningMonitor::default();
        let mut evaluate =
            |percentage| monitor.evaluate(&config, &devices, Some(&devices[0]), charge(percentage));
        let low = evaluate(19.0);
        assert_eq!(low.len(), 1);
        assert!(!low[0].critical_urgency);
        assert!(low[0].bypass_dnd);
        assert!(evaluate(17.0).is_empty());
        assert!(evaluate(5.1)[0].critical_urgency);
        assert_eq!(evaluate(2.0)[0].timeout, Duration::ZERO);
        assert!(evaluate(6.0).is_empty());
        assert_eq!(evaluate(2.0)[0].timeout, Duration::ZERO);
    }

    #[test]
    fn peripheral_requires_selector_and_respects_dnd() {
        let devices = [BatteryDevice {
            path: "/mouse_MX".into(),
            vendor: "Vendor".into(),
            model: "Mouse".into(),
            charge: charge(8.0),
            ..Default::default()
        }];
        let config = BatteryConfig {
            warning_threshold: 20,
            device_thresholds: vec![("MX".into(), 10)],
        };
        assert_eq!(
            battery_warning_threshold_for_selector(&config, &devices, None, " MX "),
            10
        );
        assert_eq!(
            battery_warning_threshold_for_selector(&config, &devices, None, "X"),
            20
        );
        let warnings =
            BatteryWarningMonitor::default().evaluate(&config, &devices, None, Charge::default());
        assert_eq!(warnings[0].device, DeviceLabel::Name("Vendor Mouse".into()));
        assert!(!warnings[0].bypass_dnd);
        assert_eq!(warnings[0].timeout, Duration::from_secs(12));
    }
}
