use crate::distro_info::distro_label;
use crate::hardware_info::{compositor_label, parse_meminfo_total_kb};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const TELEMETRY_ENDPOINT: &str = "https://api.kaze-shell.dev/ping";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryMonitor {
    pub width: i32,
    pub height: i32,
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryUi {
    #[serde(rename = "scaleRatio")]
    pub scale_ratio: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryPayload {
    #[serde(rename = "instanceId")]
    pub instance_id: String,
    pub version: String,
    pub compositor: String,
    pub os: String,
    #[serde(rename = "ramGb")]
    pub ram_gb: i32,
    pub monitors: Vec<TelemetryMonitor>,
    pub ui: TelemetryUi,
}

#[derive(Debug, Clone)]
pub struct TelemetryRequest {
    pub telemetry_enabled: bool,
    pub version: String,
    pub ui_scale: f64,
    pub state_dir: PathBuf,
    pub monitors: Vec<TelemetryMonitor>,
}

pub fn load_or_create_instance_id(state_dir: &Path) -> Option<String> {
    if state_dir.as_os_str().is_empty() {
        return None;
    }
    let path = state_dir.join("instance.id");
    if let Ok(content) = fs::read_to_string(&path) {
        if let Some(line) = content.lines().next() {
            if !line.is_empty() {
                return Some(line.to_string());
            }
        }
    }
    let id = Uuid::new_v4().to_string();
    let _ = fs::create_dir_all(state_dir);
    let _ = fs::write(&path, &id);
    Some(id)
}

pub fn memory_total_gb() -> i32 {
    fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|content| parse_meminfo_total_kb(&content))
        .map(|kb| ((kb + 524_288) / 1_048_576) as i32)
        .unwrap_or(0)
}

#[derive(Debug, Default)]
pub struct TelemetryService {
    sent: bool,
}

impl TelemetryService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn was_attempted(&self) -> bool {
        self.sent
    }

    pub fn maybe_send<F>(&mut self, request: &TelemetryRequest, send: F) -> bool
    where
        F: FnOnce(&str, String),
    {
        if self.sent {
            return false;
        }
        self.sent = true;

        if !request.telemetry_enabled {
            return false;
        }

        let Some(instance_id) = load_or_create_instance_id(&request.state_dir) else {
            return false;
        };

        let payload = TelemetryPayload {
            instance_id,
            version: format!("v{}", request.version.trim_start_matches('v')),
            compositor: compositor_label(),
            os: distro_label(),
            ram_gb: memory_total_gb(),
            monitors: request.monitors.clone(),
            ui: TelemetryUi {
                scale_ratio: request.ui_scale,
            },
        };

        let Ok(body) = serde_json::to_string(&payload) else {
            return false;
        };
        send(TELEMETRY_ENDPOINT, body);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_instance_id_and_sends_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let id1 = load_or_create_instance_id(dir.path()).expect("id1");
        let id2 = load_or_create_instance_id(dir.path()).expect("id2");
        assert_eq!(id1, id2);
        assert!(Uuid::parse_str(&id1).is_ok());

        let request = TelemetryRequest {
            telemetry_enabled: true,
            version: "0.2.0".to_string(),
            ui_scale: 1.25,
            state_dir: dir.path().to_path_buf(),
            monitors: vec![TelemetryMonitor {
                width: 1920,
                height: 1080,
                scale: 1.0,
            }],
        };

        let mut service = TelemetryService::new();
        let mut sent_payload = None;
        assert!(service.maybe_send(&request, |url, body| {
            assert_eq!(url, TELEMETRY_ENDPOINT);
            sent_payload = Some(body);
        }));
        assert!(!service.maybe_send(&request, |_, _| panic!("must not send twice")));

        let parsed: TelemetryPayload =
            serde_json::from_str(&sent_payload.expect("body")).expect("json");
        assert_eq!(parsed.instance_id, id1);
        assert_eq!(parsed.version, "v0.2.0");
        assert_eq!(parsed.ui.scale_ratio, 1.25);
        assert_eq!(parsed.monitors.len(), 1);
    }
}
