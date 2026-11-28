use calloop::channel::Sender as CalloopSender;
use kaze_core::crypto::check_network_allowed;
use kaze_core::{SystemEvent, WeatherConfig, WeatherDaily, WeatherHourly, WeatherState};
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::future::pending;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio::time::{sleep_until, Instant};

#[derive(Debug, Clone)]
pub enum WeatherCmd {
    Configure {
        cfg: WeatherConfig,
        offline_mode: bool,
    },
    RefreshNow,
}

#[derive(Deserialize, Serialize)]
struct Cache {
    endpoint: String,
    latitude: f64,
    longitude: f64,
    state: WeatherState,
}

impl Cache {
    fn new(cfg: &WeatherConfig, state: WeatherState) -> Self {
        Self {
            endpoint: cfg.endpoint.clone(),
            latitude: cfg.latitude,
            longitude: cfg.longitude,
            state,
        }
    }

    fn for_location(&self, cfg: &WeatherConfig) -> Option<WeatherState> {
        (self.endpoint == cfg.endpoint
            && self.latitude == cfg.latitude
            && self.longitude == cfg.longitude)
            .then(|| {
                let mut state = self.state.clone();
                state.location_name.clone_from(&cfg.city);
                state
            })
    }
}

fn weather_cache_path() -> PathBuf {
    let base = env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".cache"))
        })
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("kaze-shell").join("weather.json")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn cache_remaining(cfg: &WeatherConfig, state: &WeatherState, now: u64) -> Duration {
    let secs = cfg
        .cache_ttl_secs
        .unwrap_or_else(|| cfg.refresh_interval_mins.max(5).saturating_mul(60))
        .min(365 * 86400);
    Duration::from_secs(secs.saturating_sub(now.saturating_sub(state.updated_epoch_secs)))
}

pub fn wmo_condition_label(code: u32) -> String {
    match code {
        0 => "Clear".into(),
        1..=3 => "Partly Cloudy".into(),
        45 | 48 => "Fog".into(),
        51..=57 => "Drizzle".into(),
        61..=67 | 80..=82 => "Rain".into(),
        71..=77 | 85 | 86 => "Snow".into(),
        95..=99 => "Thunderstorm".into(),
        _ => "Cloudy".into(),
    }
}

pub fn parse_open_meteo_json(raw: &str, city: &str, now_secs: u64) -> Result<WeatherState, String> {
    let val: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid open-meteo JSON: {e}"))?;
    let cur = val
        .get("current")
        .or_else(|| val.get("current_weather"))
        .ok_or("missing current weather block")?;
    let temp_c = cur
        .get("temperature_2m")
        .or_else(|| cur.get("temperature"))
        .and_then(|v| v.as_f64())
        .ok_or("missing current temperature")? as f32;
    if !temp_c.is_finite() {
        return Err("non-finite current temperature".into());
    }
    let feels_like_c = cur
        .get("apparent_temperature")
        .and_then(|v| v.as_f64())
        .unwrap_or(f64::from(temp_c)) as f32;
    let humidity_pct = cur
        .get("relative_humidity_2m")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(100) as u8;
    let wind_kph = cur
        .get("wind_speed_10m")
        .or_else(|| cur.get("windspeed"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0) as f32;
    let code = cur
        .get("weather_code")
        .or_else(|| cur.get("weathercode"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;

    let mut hourly = Vec::new();
    if let Some(h) = val.get("hourly") {
        let times = h.get("time").and_then(|v| v.as_array());
        let temps = h.get("temperature_2m").and_then(|v| v.as_array());
        let codes = h.get("weather_code").and_then(|v| v.as_array());
        if let (Some(ts), Some(tmps), Some(cs)) = (times, temps, codes) {
            for i in 0..ts.len().min(tmps.len()).min(cs.len()).min(8) {
                let time_raw = ts[i].as_str().unwrap_or("");
                let label = time_raw
                    .split('T')
                    .nth(1)
                    .unwrap_or(time_raw)
                    .chars()
                    .take(5)
                    .collect();
                hourly.push(WeatherHourly {
                    time_label: label,
                    temp_c: tmps[i].as_f64().unwrap_or(0.0) as f32,
                    condition: wmo_condition_label(cs[i].as_u64().unwrap_or(0) as u32),
                });
            }
        }
    }

    let mut daily = Vec::new();
    if let Some(d) = val.get("daily") {
        let dates = d.get("time").and_then(|v| v.as_array());
        let mins = d.get("temperature_2m_min").and_then(|v| v.as_array());
        let maxs = d.get("temperature_2m_max").and_then(|v| v.as_array());
        let codes = d.get("weather_code").and_then(|v| v.as_array());
        if let (Some(ds), Some(mns), Some(mxs), Some(cs)) = (dates, mins, maxs, codes) {
            for i in 0..ds.len().min(mns.len()).min(mxs.len()).min(cs.len()).min(7) {
                let date_label = ds[i].as_str().unwrap_or("").to_string();
                daily.push(WeatherDaily {
                    date_label,
                    min_c: mns[i].as_f64().unwrap_or(0.0) as f32,
                    max_c: mxs[i].as_f64().unwrap_or(0.0) as f32,
                    condition: wmo_condition_label(cs[i].as_u64().unwrap_or(0) as u32),
                });
            }
        }
    }

    Ok(WeatherState {
        available: true,
        stale: false,
        offline_blocked: false,
        temp_c,
        feels_like_c,
        humidity_pct,
        wind_kph,
        condition: wmo_condition_label(code),
        location_name: city.to_string(),
        updated_epoch_secs: now_secs,
        error: None,
        hourly,
        daily,
    })
}

fn forecast_url(cfg: &WeatherConfig) -> String {
    let endpoint = cfg
        .endpoint
        .split('#')
        .next()
        .unwrap_or_default()
        .trim_end_matches(['?', '&']);
    let separator = if endpoint.contains('?') { '&' } else { '?' };
    format!(
        "{endpoint}{separator}latitude={:.4}&longitude={:.4}&current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m&hourly=temperature_2m,weather_code&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto",
        cfg.latitude, cfg.longitude
    )
}

async fn fetch_open_meteo(cfg: WeatherConfig) -> Result<WeatherState, String> {
    let url = forecast_url(&cfg);
    let out = Command::new("curl")
        .args([
            "-q",
            "-fsSL",
            "--proto",
            "=https,http",
            "--max-time",
            "10",
            "--max-filesize",
            "1048576",
            "--globoff",
            "--",
            &url,
        ])
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| format!("curl launch failed: {e}"))?;
    if !out.status.success() {
        return Err(format!("curl failed with status {}", out.status));
    }
    parse_open_meteo_json(&String::from_utf8_lossy(&out.stdout), &cfg.city, now_secs())
}

/// Weather fetcher using Open-Meteo API over `curl`, respecting `offline_mode` (0 network calls when offline).
pub async fn run_weather_task(
    event_tx: CalloopSender<SystemEvent>,
    mut cmd_rx: mpsc::UnboundedReceiver<WeatherCmd>,
) {
    let mut cfg = WeatherConfig::default();
    let mut offline_mode = true;
    let mut cache: Option<Cache> = None;
    let mut cache_loaded = false;
    let mut failure_streak = 0u32;
    let mut fetch = None;
    let mut refresh_at: Option<Instant> = None;

    loop {
        let command = tokio::select! {
            biased;
            cmd = cmd_rx.recv() => cmd,
            _ = async {
                if let Some(at) = refresh_at { sleep_until(at).await } else { pending().await }
            } => Some(WeatherCmd::RefreshNow),
            result = async {
                if let Some(job) = &mut fetch { job.await } else { pending().await }
            } => {
                fetch = None;
                let state = match result {
                    Ok(state) => {
                        failure_streak = 0;
                        let refresh = if cfg.cache_ttl_secs == Some(0) {
                            Duration::from_secs(cfg.refresh_interval_mins.clamp(5, 525600) * 60)
                        } else {
                            cache_remaining(&cfg, &state, now_secs()).max(Duration::from_secs(1))
                        };
                        refresh_at = Some(Instant::now() + refresh);
                        let snapshot = Cache::new(&cfg, state.clone());
                        if let Ok(json) = serde_json::to_string(&snapshot) {
                            let _ = kaze_core::theme::write_atomic(&weather_cache_path(), &json);
                        }
                        cache = Some(snapshot);
                        state
                    }
                    Err(error) => {
                        failure_streak = failure_streak.saturating_add(1);
                        refresh_at = Some(Instant::now() + Duration::from_secs((60u64 << failure_streak.min(5)).min(3600)));
                        let mut state = cache.as_ref().and_then(|cache| cache.for_location(&cfg)).unwrap_or_default();
                        state.stale = true;
                        state.error = Some(error);
                        state
                    }
                };
                let _ = event_tx.send(SystemEvent::WeatherUpdated(state));
                continue;
            }
        };
        match command {
            None => break,
            Some(WeatherCmd::Configure {
                cfg: next,
                offline_mode: offline,
            }) => {
                if next == cfg && offline_mode == offline {
                    continue;
                }
                cfg = next;
                offline_mode = offline;
                fetch = None; // Kill any in-flight curl when going offline or changing location.
                failure_streak = 0;
            }
            Some(WeatherCmd::RefreshNow) if !cfg.enabled || fetch.is_some() => continue,
            Some(WeatherCmd::RefreshNow) => {}
        }
        refresh_at = None;
        if !cfg.enabled {
            let _ = event_tx.send(SystemEvent::WeatherUpdated(WeatherState::default()));
            continue;
        }
        if !cache_loaded {
            cache = fs::read_to_string(weather_cache_path())
                .ok()
                .and_then(|raw| serde_json::from_str(&raw).ok());
            cache_loaded = true;
        }
        let mut state = cache
            .as_ref()
            .and_then(|cached| cached.for_location(&cfg))
            .unwrap_or_default();
        if let Err(err) = check_network_allowed(offline_mode) {
            state.stale = state.available;
            state.offline_blocked = true;
            state.error = Some(err.to_string());
        } else {
            let remaining = cache_remaining(&cfg, &state, now_secs());
            if !state.available || remaining.is_zero() {
                fetch = Some(Box::pin(fetch_open_meteo(cfg.clone())));
                state.stale = state.available;
            } else {
                refresh_at = Some(Instant::now() + remaining);
            }
        }
        let _ = event_tx.send(SystemEvent::WeatherUpdated(state));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn curl_uses_the_configured_forecast_endpoint() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("private HTTP socket");
        let endpoint = format!(
            "http://{}/forecast",
            listener.local_addr().expect("local address")
        );
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("weather request");
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .expect("bounded read");
            let mut first_line = String::new();
            BufReader::new(&socket)
                .read_line(&mut first_line)
                .expect("HTTP request line");
            assert!(first_line.starts_with("GET /forecast?latitude="));
            let body = r#"{"current":{"temperature_2m":19.25,"weather_code":0}}"#;
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .expect("forecast response");
        });
        let state = fetch_open_meteo(WeatherConfig {
            endpoint,
            ..Default::default()
        })
        .await
        .expect("forecast");
        server.join().expect("HTTP server exits");
        assert_eq!(state.temp_c, 19.25);
    }

    #[test]
    fn cache_identity_and_deadline_follow_endpoint_location_and_ttl() {
        let mut config = WeatherConfig {
            endpoint: "http://localhost:8080/forecast?units=metric".into(),
            cache_ttl_secs: Some(90),
            ..WeatherConfig::default()
        };
        assert!(forecast_url(&config)
            .starts_with("http://localhost:8080/forecast?units=metric&latitude="));
        let cached = Cache::new(
            &config,
            WeatherState {
                updated_epoch_secs: 1000,
                available: true,
                ..Default::default()
            },
        );
        let state = cached
            .for_location(&config)
            .expect("matching location cache");
        assert_eq!(
            cache_remaining(&config, &state, 1040),
            Duration::from_secs(50)
        );
        assert!(cache_remaining(&config, &state, 1090).is_zero());
        config.latitude += 1.0;
        assert!(cached.for_location(&config).is_none());
    }

    #[test]
    fn parses_open_meteo_response_and_blocks_network_in_offline_mode() {
        let sample = r#"{
            "current": {
                "temperature_2m": 27.5,
                "apparent_temperature": 30.1,
                "relative_humidity_2m": 78,
                "wind_speed_10m": 12.3,
                "weather_code": 61
            },
            "hourly": {
                "time": ["2026-11-28T13:00", "2026-11-28T14:00"],
                "temperature_2m": [28.0, 27.0],
                "weather_code": [61, 2]
            },
            "daily": {
                "time": ["2026-11-28", "2026-11-29"],
                "temperature_2m_min": [21.0, 20.0],
                "temperature_2m_max": [29.0, 28.0],
                "weather_code": [61, 1]
            }
        }"#;
        let st = parse_open_meteo_json(sample, "Hanoi", 1_700_000_000).expect("parse open-meteo");
        assert!(st.available);
        assert!(!st.stale);
        assert_eq!(st.condition, "Rain");
        assert_eq!(st.hourly.len(), 2);
        assert_eq!(st.hourly[0].time_label, "13:00");
        assert_eq!(st.daily.len(), 2);
        assert!(check_network_allowed(true).is_err());
    }
}
