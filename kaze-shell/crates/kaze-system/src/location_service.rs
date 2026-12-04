pub use crate::service_support::FetchRequest;
use crate::service_support::{cache_path, load, save, timeout_ms};
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

const REFRESH: Duration = Duration::from_secs(6 * 3600);
const RETRY: Duration = Duration::from_secs(300);

#[derive(Debug, Default, Clone, PartialEq)]
pub struct LocationConfig {
    pub auto_locate: bool,
    pub address: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Coordinates {
    pub latitude: f64,
    pub longitude: f64,
}

impl Coordinates {
    pub fn valid(self) -> bool {
        (-90.0..=90.0).contains(&self.latitude) && (-180.0..=180.0).contains(&self.longitude)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedLocation {
    #[serde(flatten)]
    pub coordinates: Coordinates,
    pub name: String,
    pub source_label: String,
}

#[derive(Debug, Default, Clone, PartialEq)]
enum Lookup {
    #[default]
    Manual,
    Ip,
    Address(String),
}

impl From<&LocationConfig> for Lookup {
    fn from(config: &LocationConfig) -> Self {
        if config.auto_locate {
            Self::Ip
        } else if config.address.is_empty() {
            Self::Manual
        } else {
            Self::Address(config.address.clone())
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Cache {
    auto_locate: bool,
    address: String,
    #[serde(flatten)]
    location: ResolvedLocation,
}

#[derive(Deserialize)]
struct Response {
    lat: f64,
    lng: f64,
    #[serde(default)]
    city: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    country: String,
}

pub struct LocationService {
    config: LocationConfig,
    lookup: Lookup,
    cache_path: Option<PathBuf>,
    resolved: Option<ResolvedLocation>,
    error: Option<&'static str>,
    deadline: Option<SystemTime>,
    serial: u64,
    pending: Option<u64>,
    callbacks: Vec<Box<dyn FnMut() + Send>>,
}

impl LocationService {
    pub fn new(config: LocationConfig) -> Self {
        Self::with_cache(config, cache_path("location.json"), SystemTime::now())
    }

    pub fn with_cache(
        config: LocationConfig,
        cache_path: Option<PathBuf>,
        now: SystemTime,
    ) -> Self {
        let mut service = Self {
            config: LocationConfig::default(),
            lookup: Lookup::Manual,
            cache_path,
            resolved: None,
            error: None,
            deadline: None,
            serial: 0,
            pending: None,
            callbacks: Vec::new(),
        };
        service.reload(config, now);
        service
    }

    pub fn add_change_callback(&mut self, callback: impl FnMut() + Send + 'static) {
        self.callbacks.push(Box::new(callback));
    }

    fn notify(&mut self) {
        for callback in &mut self.callbacks {
            callback();
        }
    }

    pub fn reload(&mut self, config: LocationConfig, now: SystemTime) {
        let lookup = Lookup::from(&config);
        if lookup == self.lookup {
            if config != self.config {
                self.config = config;
                if lookup == Lookup::Manual {
                    self.notify();
                }
            }
            return;
        }
        self.config = config;
        self.lookup = lookup;
        self.pending = None;
        self.error = None;
        self.resolved = self
            .cache_path
            .as_deref()
            .and_then(load::<Cache>)
            .filter(|cached| {
                cached.location.coordinates.valid()
                    && match &self.lookup {
                        Lookup::Ip => cached.auto_locate,
                        Lookup::Address(address) => {
                            !cached.auto_locate && &cached.address == address
                        }
                        Lookup::Manual => false,
                    }
            })
            .map(|cache| cache.location);
        self.deadline = if self.network_resolution_configured() && self.resolved.is_none() {
            Some(now)
        } else if self.lookup == Lookup::Ip {
            now.checked_add(REFRESH)
        } else {
            None
        };
        self.notify();
    }

    pub fn network_resolution_configured(&self) -> bool {
        self.lookup != Lookup::Manual
    }
    pub fn resolving(&self) -> bool {
        self.network_resolution_configured() && self.resolved.is_none()
    }
    pub fn error(&self) -> Option<&'static str> {
        self.error
    }

    pub fn resolved_location(&self) -> Option<ResolvedLocation> {
        if self.network_resolution_configured() {
            return self.resolved.clone();
        }
        let (latitude, longitude) = self.config.latitude.zip(self.config.longitude)?;
        let coordinates = Coordinates {
            latitude,
            longitude,
        };
        coordinates.valid().then(|| ResolvedLocation {
            coordinates,
            name: format!("{latitude:.4}, {longitude:.4}"),
            source_label: "location.source.manual".into(),
        })
    }

    pub fn deadline(&self) -> Option<SystemTime> {
        self.deadline
    }

    pub fn poll_timeout_ms(&self, now: SystemTime) -> i32 {
        timeout_ms(self.deadline, now)
    }

    pub fn tick(&mut self, now: SystemTime) -> Option<FetchRequest> {
        if self.deadline? > now || self.pending.is_some() {
            return None;
        }
        let url = match &self.lookup {
            Lookup::Manual => return None,
            Lookup::Ip => "https://api.kaze-shell.dev/geolocate".to_owned(),
            Lookup::Address(address) => {
                let mut url = String::from("https://api.kaze-shell.dev/geocode?city=");
                for b in address.bytes() {
                    if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                        url.push(char::from(b));
                    } else {
                        let _ = write!(url, "%{b:02X}");
                    }
                }
                url
            }
        };
        self.deadline = None;
        self.serial = self.serial.wrapping_add(1);
        self.pending = Some(self.serial);
        Some(FetchRequest {
            serial: self.serial,
            url,
        })
    }

    pub fn complete(&mut self, serial: u64, result: io::Result<&[u8]>, now: SystemTime) -> bool {
        if self.pending != Some(serial) {
            return false;
        }
        self.pending = None;
        let auto_locate = self.lookup == Lookup::Ip;
        let location = match result {
            Err(_) => Err(if auto_locate {
                "location.errors.ip-geolocation-failed"
            } else {
                "location.errors.address-lookup-failed"
            }),
            Ok(bytes) => self.parse(bytes).ok_or(if auto_locate {
                "location.errors.parse-ip-geolocation"
            } else {
                "location.errors.parse-geocode"
            }),
        };
        match location {
            Ok(location) => {
                if let Some(path) = &self.cache_path {
                    let _ = save(
                        path,
                        &Cache {
                            auto_locate,
                            address: self.config.address.clone(),
                            location: location.clone(),
                        },
                    );
                }
                self.resolved = Some(location);
                self.error = None;
                self.deadline = if auto_locate {
                    now.checked_add(REFRESH)
                } else {
                    None
                };
            }
            Err(error) => {
                self.error = Some(error);
                self.deadline = now.checked_add(RETRY);
            }
        }
        self.notify();
        true
    }

    fn parse(&self, bytes: &[u8]) -> Option<ResolvedLocation> {
        let response: Response = serde_json::from_slice(bytes).ok()?;
        let coordinates = Coordinates {
            latitude: response.lat,
            longitude: response.lng,
        };
        if !coordinates.valid() {
            return None;
        }
        let auto = self.lookup == Lookup::Ip;
        let city = if auto { response.city } else { response.name };
        let name = match (city.is_empty(), response.country.is_empty()) {
            (false, false) => format!("{city}, {}", response.country),
            (false, true) => city,
            (true, false) => response.country,
            (true, true) if auto => "location.locations.current".into(),
            (true, true) => self.config.address.clone(),
        };
        Some(ResolvedLocation {
            coordinates,
            name,
            source_label: if auto {
                "location.source.auto"
            } else {
                "location.source.address"
            }
            .into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reload_rejects_stale_lookup_and_reuses_matching_cache() {
        let dir = tempfile::tempdir().expect("directory");
        let cache = dir.path().join("location.json");
        let now = SystemTime::UNIX_EPOCH;
        let config = LocationConfig {
            address: "A & B".into(),
            ..Default::default()
        };
        let mut service = LocationService::with_cache(
            LocationConfig {
                auto_locate: true,
                ..Default::default()
            },
            Some(cache.clone()),
            now,
        );
        let old = service.tick(now).expect("IP request");
        service.reload(config.clone(), now);
        let next = service.tick(now).expect("address request");
        assert!(next.url.ends_with("A%20%26%20B"));
        let body = br#"{"lat":30,"lng":10,"name":"A","country":"B"}"#;
        assert!(!service.complete(old.serial, Ok(body), now));
        assert!(service.complete(next.serial, Ok(body), now));
        let service = LocationService::with_cache(config, Some(cache), now);
        assert_eq!(
            service.resolved_location().expect("cached location").name,
            "A, B"
        );
        assert_eq!(service.poll_timeout_ms(now), -1);
    }

    #[test]
    fn invalid_ip_response_keeps_last_good_coordinates_and_retries() {
        let now = SystemTime::UNIX_EPOCH;
        let mut service = LocationService::with_cache(
            LocationConfig {
                auto_locate: true,
                ..Default::default()
            },
            None,
            now,
        );
        let request = service.tick(now).expect("request");
        service.complete(request.serial, Ok(br#"{"lat":30,"lng":10}"#), now);
        let now = now + REFRESH;
        let request = service.tick(now).expect("refresh");
        service.complete(request.serial, Ok(br#"{"lat":300,"lng":10}"#), now);
        assert_eq!(
            service
                .resolved_location()
                .expect("previous result")
                .coordinates
                .latitude,
            30.0
        );
        assert_eq!(service.deadline(), Some(now + RETRY));
    }
}
