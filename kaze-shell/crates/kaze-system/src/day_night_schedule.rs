use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct GeoCoordinates {
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

impl GeoCoordinates {
    fn pair(self) -> Option<(f64, f64)> {
        self.latitude
            .filter(|v| (-90.0..=90.0).contains(v))
            .zip(self.longitude.filter(|v| (-180.0..=180.0).contains(v)))
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct LocationConfig {
    pub coordinates: GeoCoordinates,
    pub custom_schedule: bool,
    pub sunrise: String,
    pub sunset: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Evaluation {
    pub night: bool,
    pub until_boundary: Duration,
    pub since_boundary: Duration,
}

impl Default for Evaluation {
    fn default() -> Self {
        Self {
            night: false,
            until_boundary: Duration::from_secs(3600),
            since_boundary: Duration::from_secs(3600),
        }
    }
}

fn clock_minutes(value: &str) -> Option<i32> {
    let [a, b, b':', c, d] = *value.as_bytes() else {
        return None;
    };
    if ![a, b, c, d].into_iter().all(|n| n.is_ascii_digit()) {
        return None;
    }
    let hours = (a - b'0') * 10 + (b - b'0');
    let minutes = (c - b'0') * 10 + (d - b'0');
    (hours < 24 && minutes < 60).then_some(i32::from(hours) * 60 + i32::from(minutes))
}

pub fn normalized_clock(value: &str) -> Option<&str> {
    clock_minutes(value).map(|_| value)
}

pub fn resolve_coordinates(config: &LocationConfig, resolved: GeoCoordinates) -> GeoCoordinates {
    if resolved.pair().is_some() {
        resolved
    } else if config.coordinates.pair().is_some() {
        config.coordinates
    } else {
        GeoCoordinates::default()
    }
}

pub fn has_usable_custom_times(config: &LocationConfig) -> bool {
    normalized_clock(&config.sunrise).is_some() && normalized_clock(&config.sunset).is_some()
}

pub fn is_manual_mode(config: &LocationConfig) -> bool {
    config.custom_schedule && has_usable_custom_times(config)
}

fn solar_times(latitude: f64, longitude: f64, local: &libc::tm) -> (i32, i32) {
    let year = std::f64::consts::TAU / 365.0 * f64::from(local.tm_yday);
    let (s1, c1) = year.sin_cos();
    let (s2, c2) = (2.0 * year).sin_cos();
    let (s3, c3) = (3.0 * year).sin_cos();
    let equation =
        229.18 * (0.000075 + 0.001868 * c1 - 0.032077 * s1 - 0.014615 * c2 - 0.040849 * s2);
    let declination = 0.006918 - 0.399912 * c1 + 0.070257 * s1 - 0.006758 * c2 + 0.000907 * s2
        - 0.002697 * c3
        + 0.00148 * s3;
    let lat = latitude.to_radians();
    let angle = 90.833f64.to_radians().cos() / (lat.cos() * declination.cos())
        - lat.tan() * declination.tan();
    if angle > 1.0 {
        return (0, 0);
    }
    if angle < -1.0 {
        return (0, 1440);
    }
    let offset = angle.acos().to_degrees() * 4.0;
    let noon = 720.0 - 4.0 * longitude - equation + local.tm_gmtoff as f64 / 60.0;
    let minutes = |value: f64| (value.round() as i32).rem_euclid(1440);
    (minutes(noon - offset), minutes(noon + offset))
}

fn local_time(now: SystemTime) -> Option<libc::tm> {
    let seconds = match now.duration_since(UNIX_EPOCH) {
        Ok(d) => i128::from(d.as_secs()),
        Err(e) => -i128::from(e.duration().as_secs()),
    };
    let seconds = libc::time_t::try_from(seconds).ok()?;
    let mut local = std::mem::MaybeUninit::uninit();
    unsafe {
        if libc::localtime_r(&seconds, local.as_mut_ptr()).is_null() {
            None
        } else {
            Some(local.assume_init())
        }
    }
}

pub fn evaluate(config: &LocationConfig, resolved: GeoCoordinates, now: SystemTime) -> Evaluation {
    local_time(now).map_or_else(Evaluation::default, |local| {
        evaluate_local(config, resolved, &local)
    })
}

fn evaluate_local(
    config: &LocationConfig,
    resolved: GeoCoordinates,
    local: &libc::tm,
) -> Evaluation {
    let manual = config
        .custom_schedule
        .then(|| clock_minutes(&config.sunrise).zip(clock_minutes(&config.sunset)))
        .flatten();
    let (sunrise, sunset) = if let Some(times) = manual {
        times
    } else {
        let Some((lat, lon)) = resolve_coordinates(config, resolved).pair() else {
            return Evaluation::default();
        };
        match solar_times(lat, lon, local) {
            (0, 0) => {
                return Evaluation {
                    night: true,
                    ..Evaluation::default()
                }
            }
            (0, 1440) => return Evaluation::default(),
            times => times,
        }
    };
    let now = local.tm_hour * 60 + local.tm_min;
    let night = if sunset < sunrise || sunset == sunrise && manual.is_none() {
        now >= sunset && now < sunrise
    } else {
        now >= sunset || now < sunrise
    };
    let (previous, target) = if night {
        (sunset, sunrise)
    } else {
        (sunrise, sunset)
    };
    let next = (target - now - 1).rem_euclid(1440) + 1;
    Evaluation {
        night,
        until_boundary: Duration::from_secs((next * 60 - local.tm_sec).max(1) as u64),
        since_boundary: Duration::from_secs(
            ((now - previous).rem_euclid(1440) * 60 + local.tm_sec) as u64,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(hour: i32, minute: i32, second: i32, day: i32) -> libc::tm {
        libc::tm {
            tm_hour: hour,
            tm_min: minute,
            tm_sec: second,
            tm_yday: day,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: std::ptr::null(),
        }
    }

    #[test]
    fn manual_schedule_wraps_midnight_and_anchors_to_last_boundary() {
        let config = LocationConfig {
            custom_schedule: true,
            sunrise: "06:00".into(),
            sunset: "18:00".into(),
            ..Default::default()
        };
        assert!(is_manual_mode(&config));
        assert_eq!(normalized_clock("6:00"), None);
        assert_eq!(normalized_clock("24:00"), None);
        let night = evaluate_local(&config, GeoCoordinates::default(), &local(5, 59, 59, 0));
        assert!(night.night);
        assert_eq!(night.until_boundary, Duration::from_secs(1));
        assert_eq!(night.since_boundary, Duration::from_secs(12 * 3600 - 1));
        assert!(!evaluate_local(&config, GeoCoordinates::default(), &local(6, 0, 0, 0)).night);
    }

    #[test]
    fn computes_polar_day_and_night_without_fake_boundaries() {
        let config = LocationConfig {
            coordinates: GeoCoordinates {
                latitude: Some(80.0),
                longitude: Some(0.0),
            },
            ..Default::default()
        };
        let resolved = GeoCoordinates {
            latitude: Some(0.0),
            longitude: None,
        };
        assert_eq!(resolve_coordinates(&config, resolved), config.coordinates);
        assert!(evaluate_local(&config, resolved, &local(12, 0, 0, 0)).night);
        assert_eq!(
            evaluate_local(&config, resolved, &local(12, 0, 0, 172)),
            Evaluation::default()
        );
    }
}
