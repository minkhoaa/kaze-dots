use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub temp_c: f64,
    pub source: String,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ProbeResult {
    pub reading: Option<Reading>,
    pub error: String,
}

struct Sensor {
    hwmon_name: String,
    label: String,
    input_path: PathBuf,
    temp_c: f64,
    driver_priority: i32,
    sensor_priority: i32,
}

struct ThermalSensor {
    zone_type: String,
    input_path: PathBuf,
    temp_c: f64,
    priority: i32,
}

fn read_small_text(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    Some(text.trim().to_string())
}

fn read_input_celsius(path: &Path) -> Option<f64> {
    let text = fs::read_to_string(path).ok()?;
    let token = text.split_whitespace().next()?;
    let raw: i64 = token.parse().ok()?;
    if raw < 0 {
        return None;
    }
    if raw >= 1000 {
        Some(raw as f64 / 1000.0)
    } else {
        Some(raw as f64)
    }
}

fn is_temp_input_file_name(file_name: &str) -> bool {
    let Some(rest) = file_name.strip_prefix("temp") else {
        return false;
    };
    let Some(number) = rest.strip_suffix("_input") else {
        return false;
    };
    !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
}

fn temp_input_index(file_name: &str) -> i32 {
    if !is_temp_input_file_name(file_name) {
        return 0;
    }
    let number = &file_name[4..file_name.len() - 6];
    number.parse::<i32>().unwrap_or(0)
}

fn label_for_input_path(input_path: &Path) -> String {
    let file_name = input_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let index = temp_input_index(file_name);
    let base = file_name.strip_suffix("_input").unwrap_or(file_name);
    let label_path = input_path
        .parent()
        .map(|parent| parent.join(format!("{base}_label")));
    label_path
        .as_deref()
        .and_then(read_small_text)
        .unwrap_or_else(|| format!("temp{index}"))
}

fn format_hwmon_source(hwmon_name: &str, label: &str, input_path: &Path) -> String {
    let name = if hwmon_name.is_empty() {
        "unknown"
    } else {
        hwmon_name
    };
    if label.is_empty() {
        format!("hwmon:{name} {}", input_path.display())
    } else {
        format!("hwmon:{name} label=\"{label}\" {}", input_path.display())
    }
}

fn format_thermal_source(zone_type: &str, input_path: &Path) -> String {
    let kind = if zone_type.is_empty() {
        "unknown"
    } else {
        zone_type
    };
    format!("thermal_zone:{kind} {}", input_path.display())
}

fn known_driver_priority(hwmon_name: &str) -> Option<i32> {
    match hwmon_name.to_ascii_lowercase().as_str() {
        "k10temp" => Some(0),
        "zenpower" => Some(1),
        "coretemp" => Some(2),
        "ibmpowernv" => Some(3),
        _ => None,
    }
}

fn sensor_priority_for_driver(hwmon_name: &str, label: &str, input_index: i32) -> i32 {
    let name = hwmon_name.to_ascii_lowercase();
    let lower_label = label.to_ascii_lowercase();

    if name == "k10temp" || name == "zenpower" {
        if label.starts_with("Tctl") {
            return 0;
        }
        if input_index == 1 {
            return 1;
        }
        if label.starts_with("Tdie") {
            return 2;
        }
        if label.starts_with("Package id") {
            return 3;
        }
        if label.starts_with("SoC Temperature") {
            return 4;
        }
        if label.starts_with("Core") || label.starts_with("Tccd") {
            return 5;
        }
        return 20;
    }

    if name == "coretemp" {
        if label.starts_with("Package id") {
            return 0;
        }
        if input_index == 1 {
            return 1;
        }
        if label.starts_with("Core") {
            return 2;
        }
        return 20;
    }

    if name == "ibmpowernv" {
        if lower_label.contains("core") {
            return 0;
        }
        if input_index == 1 {
            return 1;
        }
        return 20;
    }

    100
}

fn sorted_directories(root: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return paths;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            paths.push(path);
        }
    }
    paths.sort();
    paths
}

fn read_known_hwmon_sensors(hwmon_root: &Path) -> Vec<Sensor> {
    let mut sensors = Vec::new();
    for hwmon_path in sorted_directories(hwmon_root) {
        let fallback_name = hwmon_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let hwmon_name = read_small_text(&hwmon_path.join("name")).unwrap_or(fallback_name);
        let Some(driver_priority) = known_driver_priority(&hwmon_name) else {
            continue;
        };

        let mut input_paths = Vec::new();
        if let Ok(entries) = fs::read_dir(&hwmon_path) {
            for entry in entries.flatten() {
                let path = entry.path();
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if is_temp_input_file_name(name) {
                        input_paths.push(path);
                    }
                }
            }
        }
        input_paths.sort();

        for input_path in input_paths {
            let Some(temp_c) = read_input_celsius(&input_path) else {
                continue;
            };
            let file_name = input_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            let input_index = temp_input_index(file_name);
            let label = label_for_input_path(&input_path);
            let sensor_priority = sensor_priority_for_driver(&hwmon_name, &label, input_index);
            sensors.push(Sensor {
                hwmon_name: hwmon_name.clone(),
                label,
                input_path,
                temp_c,
                driver_priority,
                sensor_priority,
            });
        }
    }
    sensors
}

fn choose_known_hwmon_sensor(hwmon_root: &Path) -> Option<Reading> {
    let mut sensors = read_known_hwmon_sensors(hwmon_root);
    if sensors.is_empty() {
        return None;
    }
    if sensors.iter().any(|sensor| sensor.temp_c > 0.0) {
        sensors.retain(|sensor| sensor.temp_c > 0.0);
    }
    let best = sensors.into_iter().min_by(|lhs, rhs| {
        lhs.driver_priority
            .cmp(&rhs.driver_priority)
            .then_with(|| lhs.sensor_priority.cmp(&rhs.sensor_priority))
            .then_with(|| lhs.input_path.cmp(&rhs.input_path))
    })?;
    Some(Reading {
        temp_c: best.temp_c,
        source: format_hwmon_source(&best.hwmon_name, &best.label, &best.input_path),
    })
}

fn known_thermal_zone_priority(zone_type: &str) -> Option<i32> {
    match zone_type {
        "cpu-thermal" => Some(0),
        "x86_pkg_temp" => Some(1),
        "acpitz" => Some(2),
        _ => None,
    }
}

fn choose_thermal_zone_sensor(thermal_root: &Path) -> Option<Reading> {
    let mut sensors = Vec::new();
    for zone_path in sorted_directories(thermal_root) {
        let zone_type = read_small_text(&zone_path.join("type")).unwrap_or_default();
        let Some(priority) = known_thermal_zone_priority(&zone_type) else {
            continue;
        };
        let input_path = zone_path.join("temp");
        let Some(temp_c) = read_input_celsius(&input_path) else {
            continue;
        };
        sensors.push(ThermalSensor {
            zone_type,
            input_path,
            temp_c,
            priority,
        });
    }
    if sensors.is_empty() {
        return None;
    }
    if sensors.iter().any(|sensor| sensor.temp_c > 0.0) {
        sensors.retain(|sensor| sensor.temp_c > 0.0);
    }
    let best = sensors.into_iter().min_by(|lhs, rhs| {
        lhs.priority
            .cmp(&rhs.priority)
            .then_with(|| lhs.input_path.cmp(&rhs.input_path))
    })?;
    Some(Reading {
        temp_c: best.temp_c,
        source: format_thermal_source(&best.zone_type, &best.input_path),
    })
}

fn read_configured_sensor(configured_path: &Path) -> ProbeResult {
    let file_name = configured_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    if !is_temp_input_file_name(file_name) {
        return ProbeResult {
            reading: None,
            error: format!(
                "configured CPU temperature sensor is not a temp*_input file: {}",
                configured_path.display()
            ),
        };
    }
    let Ok(metadata) = fs::metadata(configured_path) else {
        return ProbeResult {
            reading: None,
            error: format!(
                "configured CPU temperature sensor does not exist: {}",
                configured_path.display()
            ),
        };
    };
    if !metadata.is_file() {
        return ProbeResult {
            reading: None,
            error: format!(
                "configured CPU temperature sensor is not readable as a regular file: {}",
                configured_path.display()
            ),
        };
    }
    let Some(temp_c) = read_input_celsius(configured_path) else {
        return ProbeResult {
            reading: None,
            error: format!(
                "configured CPU temperature sensor could not be parsed: {}",
                configured_path.display()
            ),
        };
    };
    let label = label_for_input_path(configured_path);
    let hwmon_name = configured_path
        .parent()
        .and_then(|parent| read_small_text(&parent.join("name")))
        .unwrap_or_default();
    ProbeResult {
        reading: Some(Reading {
            temp_c,
            source: format!(
                "configured {}",
                format_hwmon_source(&hwmon_name, &label, configured_path)
            ),
        }),
        error: String::new(),
    }
}

pub fn read(hwmon_root: &Path, thermal_root: &Path, configured_sensor_path: &str) -> ProbeResult {
    if !configured_sensor_path.is_empty() {
        return read_configured_sensor(Path::new(configured_sensor_path));
    }
    if let Some(reading) = choose_known_hwmon_sensor(hwmon_root) {
        return ProbeResult {
            reading: Some(reading),
            error: String::new(),
        };
    }
    if let Some(reading) = choose_thermal_zone_sensor(thermal_root) {
        return ProbeResult {
            reading: Some(reading),
            error: String::new(),
        };
    }
    ProbeResult {
        reading: None,
        error: "no CPU temperature sensor found".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_k10temp_tctl_and_skips_zero_when_nonzero_exists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let hwmon = dir.path().join("hwmon");
        let thermal = dir.path().join("thermal");
        let coretemp = hwmon.join("hwmon0");
        let k10 = hwmon.join("hwmon1");
        fs::create_dir_all(&coretemp).expect("coretemp");
        fs::create_dir_all(&k10).expect("k10");
        fs::write(coretemp.join("name"), "coretemp\n").expect("name");
        fs::write(coretemp.join("temp1_input"), "55000\n").expect("temp1");
        fs::write(k10.join("name"), "k10temp\n").expect("name");
        fs::write(k10.join("temp1_label"), "Tctl\n").expect("label");
        fs::write(k10.join("temp1_input"), "0\n").expect("zero");
        fs::write(k10.join("temp2_label"), "Tdie\n").expect("label2");
        fs::write(k10.join("temp2_input"), "62500\n").expect("temp2");

        let result = read(&hwmon, &thermal, "");
        let reading = result.reading.expect("reading");
        assert_eq!(reading.temp_c, 62.5);
        assert!(reading.source.contains("hwmon:k10temp"));
        assert!(reading.source.contains("Tdie"));
    }

    #[test]
    fn falls_back_to_thermal_zone_and_validates_configured_sensor() {
        let dir = tempfile::tempdir().expect("tempdir");
        let hwmon = dir.path().join("hwmon");
        let thermal = dir.path().join("thermal");
        let zone = thermal.join("thermal_zone0");
        fs::create_dir_all(&zone).expect("zone");
        fs::write(zone.join("type"), "x86_pkg_temp\n").expect("type");
        fs::write(zone.join("temp"), "48000\n").expect("temp");

        let result = read(&hwmon, &thermal, "");
        let reading = result.reading.expect("thermal reading");
        assert_eq!(reading.temp_c, 48.0);
        assert!(reading.source.starts_with("thermal_zone:x86_pkg_temp "));

        let bad = read(&hwmon, &thermal, "/tmp/not_a_sensor");
        assert!(bad.reading.is_none());
        assert!(bad.error.contains("not a temp*_input file"));
    }
}
