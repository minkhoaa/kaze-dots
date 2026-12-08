use super::upower_charge_limit_support::Thresholds;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChargeLimitState {
    pub configured_start: Option<u32>,
    pub configured_end: Option<u32>,
    pub effective_start: Option<u32>,
    pub effective_end: Option<u32>,
    pub supported_settings: Option<u32>,
    pub supported: bool,
    pub method_available: bool,
    pub enabled_available: bool,
    pub enabled: bool,
    pub request_pending: bool,
    pub requested_enabled: Option<bool>,
}

impl ChargeLimitState {
    pub fn restrictive(&self) -> bool {
        Thresholds {
            start: self.effective_start,
            end: self.effective_end,
        }
        .restrictive()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CatalogDevice {
    pub path: String,
    pub native_path: String,
    pub vendor: String,
    pub model: String,
    pub serial: String,
    pub device_type: u32,
    pub power_supply: bool,
    pub present: bool,
    pub energy_full: f64,
    pub energy_full_design: f64,
}

impl CatalogDevice {
    pub fn same_catalog_entry(&self, other: &Self) -> bool {
        self.path == other.path
            && self.native_path == other.native_path
            && self.vendor == other.vendor
            && self.model == other.model
            && self.serial == other.serial
            && self.device_type == other.device_type
            && self.power_supply == other.power_supply
            && self.present == other.present
    }

    pub fn is_laptop_battery(&self) -> bool {
        self.device_type == 2 && self.power_supply
    }

    pub fn health_percent(&self) -> Option<f64> {
        if self.energy_full <= 0.0 || self.energy_full_design <= 0.0 {
            return None;
        }
        Some((self.energy_full / self.energy_full_design * 100.0).clamp(0.0, 100.0))
    }
}
