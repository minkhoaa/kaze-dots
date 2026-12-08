pub use crate::location_service::Coordinates as WeatherCoordinates;
use crate::location_service::ResolvedLocation;
pub use crate::service_support::FetchRequest;
use crate::service_support::{cache_path, load, save, timeout_ms};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DAYS: usize = 7;
const HOURS: usize = DAYS * 24;
const INITIAL_RETRY: Duration = Duration::from_secs(30);
const MAX_RETRY: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeatherConfig {
    pub enabled: bool,
    pub effects: bool,
    pub refresh_minutes: u32,
    pub imperial: bool,
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            effects: true,
            refresh_minutes: 30,
            imperial: false,
        }
    }
}

macro_rules! units {
    ($name:ident { $($field:ident => $key:literal),+ $(,)? }) => {
        #[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct $name { $(pub $field: String),+ }
        impl $name {
            fn from_response(json: &Value) -> Self {
                Self { $($field: text(&json[$key])),+ }
            }
        }
    };
}

units!(WeatherCurrentUnits {
    time => "time", interval => "interval", temperature => "temperature_2m",
    wind_speed => "wind_speed_10m", wind_direction => "wind_direction_10m",
    is_day => "is_day", weather_code => "weather_code", uv_index => "uv_index",
    relative_humidity => "relative_humidity_2m",
});
units!(WeatherDailyUnits {
    time => "time", temperature_max => "temperature_2m_max", temperature_min => "temperature_2m_min",
    weather_code => "weather_code", sunrise => "sunrise", sunset => "sunset",
});
units!(WeatherHourlyUnits {
    time => "time", temperature => "temperature_2m", relative_humidity => "relative_humidity_2m",
    precipitation_probability => "precipitation_probability", weather_code => "weather_code",
    is_day => "is_day", wind_speed => "wind_speed_10m",
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurrentConditions {
    pub time_iso: String,
    pub interval_seconds: i32,
    pub temperature_c: f64,
    pub apparent_temperature_c: Option<f64>,
    pub wind_speed_kmh: f64,
    pub wind_direction_deg: i32,
    pub is_day: bool,
    pub weather_code: i32,
    pub uv_index: f64,
    pub relative_humidity_percent: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastHour {
    pub time_iso: String,
    pub weather_code: i32,
    pub temperature_c: f64,
    pub relative_humidity_percent: i32,
    pub precipitation_probability_percent: i32,
    pub is_day: bool,
    pub wind_speed_kmh: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastDay {
    pub date_iso: String,
    pub weather_code: i32,
    pub temperature_max_c: f64,
    pub temperature_min_c: f64,
    pub sunrise_iso: String,
    pub sunset_iso: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherSnapshot {
    pub valid: bool,
    pub location_name: String,
    pub source_label: String,
    #[serde(flatten)]
    pub coordinates: WeatherCoordinates,
    pub generation_time_ms: f64,
    pub utc_offset_seconds: i32,
    pub timezone: String,
    pub timezone_abbreviation: String,
    pub elevation_m: f64,
    pub current_units: WeatherCurrentUnits,
    pub daily_units: WeatherDailyUnits,
    pub hourly_units: WeatherHourlyUnits,
    pub current: CurrentConditions,
    #[serde(default)]
    pub forecast_hours: Vec<ForecastHour>,
    #[serde(default)]
    pub forecast_days: Vec<ForecastDay>,
    pub fetched_at: i64,
}

#[derive(Serialize, Deserialize)]
struct Cache {
    snapshot: WeatherSnapshot,
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}
fn integer(value: &Value) -> Option<i32> {
    i32::try_from(value.as_i64()?).ok()
}
fn boolean(value: &Value) -> Option<bool> {
    value.as_bool().or_else(|| value.as_i64().map(|v| v != 0))
}
fn unix_seconds(time: SystemTime) -> i64 {
    let seconds = |d: Duration| i64::try_from(d.as_secs()).unwrap_or(i64::MAX);
    time.duration_since(UNIX_EPOCH)
        .map_or_else(|e| -seconds(e.duration()), seconds)
}

fn from_seconds(seconds: i64) -> Option<SystemTime> {
    let duration = Duration::from_secs(seconds.unsigned_abs());
    if seconds < 0 {
        UNIX_EPOCH.checked_sub(duration)
    } else {
        UNIX_EPOCH.checked_add(duration)
    }
}

fn rows<'a, const N: usize>(
    table: &'a Value,
    keys: [&str; N],
    limit: usize,
) -> Option<impl Iterator<Item = [&'a Value; N]>> {
    let columns = keys.map(|key| table[key].as_array());
    let count = columns
        .iter()
        .map(|c| c.map(Vec::len))
        .try_fold(limit, |n, len| Some(n.min(len?)))?;
    Some(
        (0..count).map(move |i| {
            columns.map(|column| column.and_then(|c| c.get(i)).unwrap_or(&Value::Null))
        }),
    )
}

impl WeatherSnapshot {
    pub fn from_response(
        bytes: &[u8],
        location: &ResolvedLocation,
        now: SystemTime,
    ) -> Option<Self> {
        let json: Value = serde_json::from_slice(bytes).ok()?;
        let current = &json["current"];
        let forecast_hours = rows(
            &json["hourly"],
            [
                "time",
                "temperature_2m",
                "relative_humidity_2m",
                "precipitation_probability",
                "weather_code",
                "is_day",
                "wind_speed_10m",
            ],
            HOURS,
        )?
        .filter_map(|[time, temp, humidity, precipitation, code, day, wind]| {
            Some(ForecastHour {
                time_iso: time.as_str()?.into(),
                weather_code: integer(code)?,
                temperature_c: temp.as_f64()?,
                relative_humidity_percent: integer(humidity)?,
                precipitation_probability_percent: integer(precipitation)?,
                is_day: boolean(day)?,
                wind_speed_kmh: wind.as_f64()?,
            })
        })
        .collect();
        let forecast_days = rows(
            &json["daily"],
            [
                "time",
                "temperature_2m_max",
                "temperature_2m_min",
                "weather_code",
                "sunrise",
                "sunset",
            ],
            DAYS,
        )?
        .filter_map(|[date, max, min, code, sunrise, sunset]| {
            Some(ForecastDay {
                date_iso: date.as_str()?.into(),
                weather_code: integer(code)?,
                temperature_max_c: max.as_f64()?,
                temperature_min_c: min.as_f64()?,
                sunrise_iso: text(sunrise),
                sunset_iso: text(sunset),
            })
        })
        .collect();
        let mut snapshot = Self {
            valid: true,
            location_name: location.name.clone(),
            source_label: location.source_label.clone(),
            coordinates: location.coordinates,
            generation_time_ms: json["generationtime_ms"].as_f64().unwrap_or_default(),
            utc_offset_seconds: integer(&json["utc_offset_seconds"]).unwrap_or_default(),
            timezone: text(&json["timezone"]),
            timezone_abbreviation: text(&json["timezone_abbreviation"]),
            elevation_m: json["elevation"].as_f64().unwrap_or_default(),
            current_units: WeatherCurrentUnits::from_response(&json["current_units"]),
            daily_units: WeatherDailyUnits::from_response(&json["daily_units"]),
            hourly_units: WeatherHourlyUnits::from_response(&json["hourly_units"]),
            current: CurrentConditions {
                time_iso: text(&current["time"]),
                interval_seconds: integer(&current["interval"]).unwrap_or_default(),
                temperature_c: current["temperature_2m"].as_f64()?,
                apparent_temperature_c: current["apparent_temperature"].as_f64(),
                wind_speed_kmh: current["wind_speed_10m"].as_f64().unwrap_or_default(),
                wind_direction_deg: integer(&current["wind_direction_10m"]).unwrap_or_default(),
                is_day: boolean(&current["is_day"]).unwrap_or(true),
                weather_code: integer(&current["weather_code"])?,
                uv_index: current["uv_index"].as_f64().unwrap_or_default(),
                relative_humidity_percent: integer(&current["relative_humidity_2m"])
                    .unwrap_or_default(),
            },
            forecast_hours,
            forecast_days,
            fetched_at: unix_seconds(now),
        };
        snapshot.prune(now);
        Some(snapshot)
    }

    fn prune(&mut self, now: SystemTime) {
        let seconds = unix_seconds(now).saturating_add(i64::from(self.utc_offset_seconds));
        let mut tm = std::mem::MaybeUninit::uninit();
        let tm = unsafe {
            if libc::gmtime_r(&seconds, tm.as_mut_ptr()).is_null() {
                return;
            }
            tm.assume_init()
        };
        let date = format!(
            "{:04}-{:02}-{:02}",
            i64::from(tm.tm_year) + 1900,
            tm.tm_mon + 1,
            tm.tm_mday
        );
        let hour = format!("{date}T{:02}:00", tm.tm_hour);
        let iso = |value: &str, pattern: &str| {
            value.len() == pattern.len()
                && value.bytes().zip(pattern.bytes()).all(|(v, p)| {
                    if p == b'0' {
                        v.is_ascii_digit()
                    } else {
                        v == p
                    }
                })
        };
        self.forecast_days
            .retain(|d| !iso(&d.date_iso, "0000-00-00") || d.date_iso >= date);
        self.forecast_hours
            .retain(|h| !iso(&h.time_iso, "0000-00-00T00:00") || h.time_iso >= hour);
    }
}

pub struct WeatherService {
    config: WeatherConfig,
    location: Option<ResolvedLocation>,
    location_supplied: bool,
    snapshot: Option<WeatherSnapshot>,
    cache_path: Option<PathBuf>,
    deadline: Option<SystemTime>,
    serial: u64,
    pending: Option<u64>,
    retry: Duration,
    error: Option<&'static str>,
    callbacks: Vec<Box<dyn FnMut() + Send>>,
}

impl WeatherService {
    pub fn new(config: WeatherConfig) -> Self {
        Self::with_cache(config, cache_path("weather.json"), SystemTime::now())
    }

    pub fn with_cache(config: WeatherConfig, cache_path: Option<PathBuf>, now: SystemTime) -> Self {
        let mut service = Self {
            config,
            location: None,
            location_supplied: false,
            snapshot: None,
            cache_path,
            deadline: None,
            serial: 0,
            pending: None,
            retry: INITIAL_RETRY,
            error: None,
            callbacks: Vec::new(),
        };
        service.load_cache(now);
        service.request_refresh(now);
        service
    }

    fn load_cache(&mut self, now: SystemTime) {
        if !self.config.enabled || (self.location_supplied && self.location.is_none()) {
            return;
        }
        if let Some(Cache { mut snapshot }) =
            self.cache_path
                .as_deref()
                .and_then(load::<Cache>)
                .filter(|cache| {
                    let snapshot = &cache.snapshot;
                    snapshot.valid
                        && snapshot.coordinates.valid()
                        && self.location.as_ref().is_none_or(|loc| {
                            same_coordinates(loc.coordinates, snapshot.coordinates)
                        })
                })
        {
            snapshot.forecast_hours.truncate(HOURS);
            snapshot.forecast_days.truncate(DAYS);
            snapshot.prune(now);
            if let Some(location) = &self.location {
                snapshot.location_name.clone_from(&location.name);
                snapshot.source_label.clone_from(&location.source_label);
            } else {
                self.location = Some(ResolvedLocation {
                    coordinates: snapshot.coordinates,
                    name: snapshot.location_name.clone(),
                    source_label: snapshot.source_label.clone(),
                });
            }
            self.snapshot = Some(snapshot);
        }
    }

    pub fn add_change_callback(&mut self, callback: impl FnMut() + Send + 'static) {
        self.callbacks.push(Box::new(callback));
    }
    fn notify(&mut self) {
        for callback in &mut self.callbacks {
            callback();
        }
    }

    pub fn reload(&mut self, config: WeatherConfig, now: SystemTime) {
        if self.config == config {
            return;
        }
        let was_enabled = self.config.enabled;
        self.config = config;
        self.error = None;
        if !self.config.enabled {
            self.clear();
        } else if !was_enabled {
            self.load_cache(now);
            self.request_refresh(now);
        } else if self.pending.is_none() {
            self.deadline = self
                .snapshot
                .as_ref()
                .and_then(|s| from_seconds(s.fetched_at))
                .and_then(|date| date.checked_add(self.refresh_interval()));
            if self.deadline.is_none() {
                self.request_refresh(now);
            }
        }
        self.notify();
    }

    fn clear(&mut self) {
        self.pending = None;
        self.snapshot = None;
        self.error = None;
        self.deadline = None;
        self.retry = INITIAL_RETRY;
    }

    pub fn set_location(&mut self, location: Option<ResolvedLocation>, now: SystemTime) {
        self.location_supplied = true;
        let location = location.filter(|loc| loc.coordinates.valid());
        if self.location == location {
            return;
        }
        let changed = match (&self.location, &location) {
            (Some(a), Some(b)) => !same_coordinates(a.coordinates, b.coordinates),
            _ => true,
        };
        self.location = location;
        if changed {
            self.clear();
            self.request_refresh(now);
        } else if let (Some(s), Some(loc)) = (&mut self.snapshot, &self.location) {
            s.location_name.clone_from(&loc.name);
            s.source_label.clone_from(&loc.source_label);
        }
        self.notify();
    }

    fn refresh_interval(&self) -> Duration {
        Duration::from_secs(u64::from(self.config.refresh_minutes.max(5)) * 60)
    }
    pub fn request_refresh(&mut self, now: SystemTime) {
        if self.enabled() && self.location_configured() {
            self.deadline = Some(now);
        }
    }
    pub fn deadline(&self) -> Option<SystemTime> {
        if self.loading() {
            None
        } else {
            self.deadline
        }
    }
    pub fn poll_timeout_ms(&self, now: SystemTime) -> i32 {
        timeout_ms(self.deadline(), now)
    }

    pub fn tick(&mut self, now: SystemTime) -> Option<FetchRequest> {
        if self.deadline()? > now {
            return None;
        }
        let WeatherCoordinates {
            latitude,
            longitude,
        } = self.location.as_ref()?.coordinates;
        let url = format!(concat!(
            "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}",
            "&current=temperature_2m,apparent_temperature,wind_speed_10m,wind_direction_10m,weather_code,is_day,uv_index,relative_humidity_2m",
            "&hourly=temperature_2m,relative_humidity_2m,precipitation_probability,weather_code,is_day,wind_speed_10m",
            "&daily=temperature_2m_max,temperature_2m_min,weather_code,sunrise,sunset",
            "&forecast_days={}&forecast_hours={}&timezone=auto"), latitude, longitude, DAYS, HOURS);
        self.deadline = None;
        self.serial = self.serial.wrapping_add(1);
        self.pending = Some(self.serial);
        self.error = None;
        self.notify();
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
        let snapshot = result
            .map_err(|_| "weather.errors.fetch-failed")
            .and_then(|bytes| {
                self.location
                    .as_ref()
                    .and_then(|loc| WeatherSnapshot::from_response(bytes, loc, now))
                    .ok_or("weather.errors.parse-weather")
            });
        match snapshot {
            Ok(snapshot) => {
                let cache = Cache { snapshot };
                if let Some(path) = &self.cache_path {
                    let _ = save(path, &cache);
                }
                self.snapshot = Some(cache.snapshot);
                self.error = None;
                self.retry = INITIAL_RETRY;
                if self.deadline.is_none() {
                    self.deadline = now.checked_add(self.refresh_interval());
                }
            }
            Err(error) => {
                self.error = Some(error);
                self.deadline = now.checked_add(self.retry);
                self.retry = (self.retry * 2).min(MAX_RETRY);
                if let Some(snapshot) = &mut self.snapshot {
                    snapshot.prune(now);
                }
            }
        }
        self.notify();
        true
    }

    pub fn enabled(&self) -> bool {
        self.config.enabled
    }
    pub fn effects_enabled(&self) -> bool {
        self.config.effects
    }
    pub fn location_configured(&self) -> bool {
        self.location.is_some()
    }
    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }
    pub fn has_data(&self) -> bool {
        self.snapshot.is_some()
    }
    pub fn error(&self) -> Option<&'static str> {
        self.error
    }
    pub fn snapshot(&self) -> Option<&WeatherSnapshot> {
        self.snapshot.as_ref()
    }
    pub fn use_imperial(&self) -> bool {
        self.config.imperial
    }
    pub fn display_temperature(&self, celsius: f64) -> f64 {
        if self.use_imperial() {
            32.0 + 1.8 * celsius
        } else {
            celsius
        }
    }
    pub fn display_temperature_unit(&self) -> &'static str {
        if self.use_imperial() {
            "\u{b0}F"
        } else {
            "\u{b0}C"
        }
    }

    pub fn glyph_for_code(code: i32, is_day: bool) -> &'static str {
        match code {
            0 if is_day => "weather-sun",
            0 => "weather-moon",
            1 | 2 if is_day => "weather-cloud-sun",
            1 | 2 => "weather-moon-stars",
            45..=48 => "weather-cloud-haze",
            51..=67 | 80..=82 => "weather-cloud-rain",
            71..=77 | 85..=86 => "weather-cloud-snow",
            95..=99 => "weather-cloud-lightning",
            _ => "weather-cloud",
        }
    }

    pub fn short_description_for_code(code: i32) -> &'static str {
        descriptions(code).0
    }
    pub fn description_for_code(code: i32) -> &'static str {
        descriptions(code).1
    }
}

fn descriptions(code: i32) -> (&'static str, &'static str) {
    macro_rules! condition {
        ($short:literal, $full:literal) => {
            (
                concat!("weather.conditions.short.", $short),
                concat!("weather.conditions.full.", $full),
            )
        };
    }
    match code {
        0 => condition!("clear", "clear-sky"),
        1 => condition!("mostly-clear", "mainly-clear"),
        2 => condition!("cloudy", "partly-cloudy"),
        3 => condition!("overcast", "overcast"),
        45 | 48 => condition!("fog", "fog"),
        51..=67 => condition!("drizzle", "drizzle"),
        71..=77 => condition!("snow", "snow"),
        80..=82 => condition!("showers", "rain-showers"),
        85..=86 => condition!("snow-showers", "snow-showers"),
        95..=99 => condition!("storm", "thunderstorm"),
        _ => condition!("weather", "unknown"),
    }
}

fn same_coordinates(a: WeatherCoordinates, b: WeatherCoordinates) -> bool {
    (a.latitude - b.latitude).abs() <= 1e-6 && (a.longitude - b.longitude).abs() <= 1e-6
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESPONSE: &[u8] = br#"{
        "current":{"temperature_2m":17,"weather_code":0},
        "hourly":{"time":["1969-12-31T23:00","1970-01-01T00:00","1970-01-01T01:00"],"temperature_2m":[16,17,null],"relative_humidity_2m":[1,2,3],"precipitation_probability":[4,5,6],"weather_code":[0,1,2],"is_day":[0,true,1],"wind_speed_10m":[7,8,9]},
        "daily":{"time":["1970-01-01"],"temperature_2m_max":[20],"temperature_2m_min":[10],"weather_code":[0],"sunrise":[null],"sunset":[null]}
    }"#;

    fn location(latitude: f64) -> ResolvedLocation {
        ResolvedLocation {
            coordinates: WeatherCoordinates {
                latitude,
                longitude: 2.0,
            },
            name: "Test".into(),
            source_label: "Manual".into(),
        }
    }

    #[test]
    fn parses_filters_and_reloads_cache() {
        let dir = tempfile::tempdir().expect("directory");
        let cache = dir.path().join("weather.json");
        let now = UNIX_EPOCH;
        let mut service =
            WeatherService::with_cache(WeatherConfig::default(), Some(cache.clone()), now);
        service.set_location(Some(location(1.0)), now);
        let request = service.tick(now).expect("request");
        assert!(request.url.contains("forecast_hours=168"));
        assert!(service.complete(request.serial, Ok(RESPONSE), now));
        let snapshot = service.snapshot().expect("parsed forecast");
        assert_eq!(snapshot.forecast_hours.len(), 1);
        assert_eq!(snapshot.forecast_days.len(), 1);
        let service = WeatherService::with_cache(WeatherConfig::default(), Some(cache), now);
        assert_eq!(service.snapshot(), Some(snapshot));
    }

    #[test]
    fn reenable_does_not_resurrect_an_explicitly_cleared_location() {
        let dir = tempfile::tempdir().expect("directory");
        let cache = dir.path().join("weather.json");
        let now = UNIX_EPOCH;
        let enabled = WeatherConfig::default();
        let mut service = WeatherService::with_cache(enabled.clone(), Some(cache), now);
        service.set_location(Some(location(1.0)), now);
        let request = service.tick(now).expect("request");
        assert!(service.complete(request.serial, Ok(RESPONSE), now));
        service.reload(
            WeatherConfig {
                enabled: false,
                ..enabled.clone()
            },
            now,
        );
        service.set_location(None, now);
        service.reload(enabled, now);
        assert!(!service.has_data());
        assert!(service.tick(now).is_none());
    }

    #[test]
    fn ignores_stale_responses_and_backs_off_after_errors() {
        let now = UNIX_EPOCH;
        let mut service = WeatherService::with_cache(WeatherConfig::default(), None, now);
        service.set_location(Some(location(1.0)), now);
        let old = service.tick(now).expect("request");
        service.set_location(Some(location(3.0)), now);
        let request = service.tick(now).expect("request");
        assert!(!service.complete(old.serial, Ok(RESPONSE), now));
        assert!(service.complete(request.serial, Ok(b"[]"), now));
        assert_eq!(service.poll_timeout_ms(now), 30_000);
        let now = now + INITIAL_RETRY;
        let request = service.tick(now).expect("retry");
        service.complete(request.serial, Err(io::Error::other("offline")), now);
        assert_eq!(service.poll_timeout_ms(now), 60_000);
    }
}
