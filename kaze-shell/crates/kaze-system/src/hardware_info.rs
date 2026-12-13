use crate::disk_mounts::physical_disk_mounts;
use crate::format_units::{format_binary_bytes_as_gib, format_decimal_bytes_usage};
use crate::process::{command_exists, run, RunOptions};
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum CompositorKind {
    #[default]
    Unknown,
    Niri,
    Hyprland,
    Sway,
    Mango,
    Labwc,
    Dwl,
    Kde,
    Umbriel,
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn build_env_hint() -> String {
    [
        "XDG_CURRENT_DESKTOP",
        "XDG_SESSION_DESKTOP",
        "DESKTOP_SESSION",
    ]
    .into_iter()
    .filter_map(non_empty_env)
    .collect::<Vec<_>>()
    .join(":")
}

pub fn detect_compositor() -> CompositorKind {
    static CACHED: OnceLock<CompositorKind> = OnceLock::new();
    *CACHED.get_or_init(|| {
        if non_empty_env("UMBRIEL_SOCKET").is_some() {
            return CompositorKind::Umbriel;
        }
        if non_empty_env("LABWC_PID").is_some() {
            return CompositorKind::Labwc;
        }
        if non_empty_env("NIRI_SOCKET").is_some() {
            return CompositorKind::Niri;
        }
        if non_empty_env("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            return CompositorKind::Hyprland;
        }
        if non_empty_env("SWAYSOCK").is_some() {
            return CompositorKind::Sway;
        }
        if non_empty_env("MANGO_INSTANCE_SIGNATURE").is_some() {
            return CompositorKind::Mango;
        }

        let hint = build_env_hint().to_ascii_lowercase();
        if hint.contains("umbriel") {
            CompositorKind::Umbriel
        } else if hint.contains("niri") {
            CompositorKind::Niri
        } else if hint.contains("hypr") {
            CompositorKind::Hyprland
        } else if hint.contains("sway") {
            CompositorKind::Sway
        } else if hint.contains("mango") {
            CompositorKind::Mango
        } else if hint.contains("dwl") {
            CompositorKind::Dwl
        } else if hint.contains("labwc") {
            CompositorKind::Labwc
        } else if hint.contains("kde") || hint.contains("plasma") {
            CompositorKind::Kde
        } else {
            CompositorKind::Unknown
        }
    })
}

pub fn compositor_name(kind: CompositorKind) -> &'static str {
    match kind {
        CompositorKind::Niri => "Niri",
        CompositorKind::Hyprland => "Hyprland",
        CompositorKind::Sway => "Sway",
        CompositorKind::Mango => "Mango",
        CompositorKind::Dwl => "dwl",
        CompositorKind::Labwc => "Labwc",
        CompositorKind::Kde => "KDE",
        CompositorKind::Umbriel => "Umbriel",
        CompositorKind::Unknown => "Unknown",
    }
}

pub fn compositor_id(kind: CompositorKind) -> &'static str {
    match kind {
        CompositorKind::Niri => "niri",
        CompositorKind::Hyprland => "hyprland",
        CompositorKind::Sway => "sway",
        CompositorKind::Mango => "mango",
        CompositorKind::Dwl => "dwl",
        CompositorKind::Labwc => "labwc",
        CompositorKind::Kde => "kde",
        CompositorKind::Umbriel => "umbriel",
        CompositorKind::Unknown => "unknown",
    }
}

pub fn compositor_version_command(kind: CompositorKind) -> &'static [&'static str] {
    match kind {
        CompositorKind::Niri => &["niri", "--version"],
        CompositorKind::Hyprland => &["Hyprland", "--version"],
        CompositorKind::Sway => &["sway", "--version"],
        CompositorKind::Mango => &["mango", "-v"],
        CompositorKind::Dwl => &["dwl", "-v"],
        CompositorKind::Labwc => &["labwc", "--version"],
        CompositorKind::Kde => &["kwin_wayland", "--version"],
        CompositorKind::Umbriel => &["umbriel", "-v"],
        CompositorKind::Unknown => &[],
    }
}

pub fn parse_cpu_model(content: &str) -> Option<String> {
    for line in content.lines() {
        if line.starts_with("model name") {
            if let Some((_, rhs)) = line.split_once(':') {
                return Some(rhs.trim().to_string());
            }
        }
    }
    None
}

fn read_cpu_model() -> String {
    fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|content| parse_cpu_model(&content))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown CPU".to_string())
}

fn short_vendor_prefix(vendor_name: &str) -> &'static str {
    if vendor_name.contains("AMD") || vendor_name.contains("ATI") {
        "AMD"
    } else if vendor_name.contains("NVIDIA") {
        "NVIDIA"
    } else if vendor_name.contains("Intel") {
        "Intel"
    } else {
        ""
    }
}

pub fn format_gpu_name(vendor_name: &str, raw_name: &str) -> String {
    let prefix = short_vendor_prefix(vendor_name);
    let mut name = raw_name.to_string();

    if let (Some(open), Some(close)) = (raw_name.find('['), raw_name.rfind(']')) {
        if close > open {
            let before = raw_name[..open].trim();
            let inside = &raw_name[open + 1..close];
            let before_is_model = before.contains("RX")
                || before.contains("GTX")
                || before.contains("RTX")
                || before.contains("Arc")
                || before.contains("HD ");
            name = if before_is_model {
                before.to_string()
            } else {
                inside.to_string()
            };
        }
    }

    if !prefix.is_empty() && !name.contains(prefix) {
        format!("{prefix} {name}")
    } else {
        name
    }
}

pub fn lookup_amd_gpu_ids_in(content: &str, device_id: &str, revision_id: &str) -> Option<String> {
    for line in content.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(3, ',');
        let file_device = parts.next()?.trim();
        let file_revision = parts.next()?.trim();
        let rest = parts.next()?.trim();
        if file_device.eq_ignore_ascii_case(device_id)
            && file_revision.eq_ignore_ascii_case(revision_id)
        {
            return Some(rest.to_string());
        }
    }
    None
}

pub fn lookup_pci_ids_in(
    content: &str,
    vendor_id: &str,
    device_id: &str,
    sub_vendor_id: &str,
    sub_device_id: &str,
) -> Option<String> {
    let mut in_vendor = false;
    let mut in_device = false;
    let mut vendor_name = String::new();
    let mut device_name = String::new();

    for line in content.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !line.starts_with('\t') {
            if in_vendor {
                break;
            }
            if line.starts_with(vendor_id) {
                if let Some(pos) = line.find("  ") {
                    vendor_name = line[pos..].trim().to_string();
                    in_vendor = true;
                }
            }
            continue;
        }
        if !in_vendor {
            continue;
        }
        if line.starts_with("\t\t") {
            if in_device && !sub_vendor_id.is_empty() && !sub_device_id.is_empty() {
                let stripped = line.trim();
                let sub_key = format!("{sub_vendor_id} {sub_device_id}");
                if stripped.starts_with(&sub_key) {
                    if let Some(pos) = stripped.find("  ") {
                        let sub_name = stripped[pos..].trim();
                        if !sub_name.is_empty() {
                            return Some(format_gpu_name(&vendor_name, sub_name));
                        }
                    }
                }
            }
            continue;
        }
        if in_device {
            break;
        }
        let stripped = line.trim();
        if stripped.starts_with(device_id) {
            if let Some(pos) = stripped.find("  ") {
                device_name = stripped[pos..].trim().to_string();
                in_device = true;
            }
        }
    }

    if !device_name.is_empty() {
        return Some(format_gpu_name(&vendor_name, &device_name));
    }
    if !vendor_name.is_empty() {
        let prefix = short_vendor_prefix(&vendor_name);
        return Some(if prefix.is_empty() {
            vendor_name
        } else {
            prefix.to_string()
        });
    }
    None
}

fn read_sysfs_line(path: &Path) -> String {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
        .unwrap_or_default()
}

fn strip_hex_prefix(s: &str) -> &str {
    s.strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s)
}

fn detect_gpu_in(drm_root: &Path, amd_ids_path: &Path, pci_ids_path: &Path) -> String {
    let Ok(entries) = fs::read_dir(drm_root) else {
        return "Unknown GPU".to_string();
    };
    let mut card_paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with("card") && !name.contains('-'))
        })
        .collect();
    card_paths.sort();

    let amd_ids = fs::read_to_string(amd_ids_path).ok();
    let pci_ids = fs::read_to_string(pci_ids_path).ok();
    let mut gpus = Vec::new();

    for card_path in card_paths {
        let device_dir = card_path.join("device");
        if !device_dir.exists() {
            continue;
        }

        let driver = fs::read_to_string(device_dir.join("uevent"))
            .ok()
            .and_then(|text| {
                text.lines()
                    .find_map(|line| line.strip_prefix("DRIVER=").map(|d| d.trim().to_string()))
            })
            .unwrap_or_default();

        if driver == "simpledrm" {
            continue;
        }

        let vendor_hex = read_sysfs_line(&device_dir.join("vendor"));
        let device_hex = read_sysfs_line(&device_dir.join("device"));
        let sub_vendor_hex = read_sysfs_line(&device_dir.join("subsystem_vendor"));
        let sub_device_hex = read_sysfs_line(&device_dir.join("subsystem_device"));
        let vendor = strip_hex_prefix(&vendor_hex);
        let device = strip_hex_prefix(&device_hex);
        let sub_vendor = strip_hex_prefix(&sub_vendor_hex);
        let sub_device = strip_hex_prefix(&sub_device_hex);

        if !vendor.is_empty() && !device.is_empty() {
            if vendor == "1002" {
                let revision_hex = read_sysfs_line(&device_dir.join("revision"));
                let revision = strip_hex_prefix(&revision_hex);
                if let Some(mut amd_name) = amd_ids
                    .as_deref()
                    .and_then(|c| lookup_amd_gpu_ids_in(c, device, revision))
                {
                    if !amd_name.contains("AMD") {
                        amd_name.insert_str(0, "AMD ");
                    }
                    if !gpus.contains(&amd_name) {
                        gpus.push(amd_name);
                    }
                    continue;
                }
            }
            if let Some(pci_name) = pci_ids
                .as_deref()
                .and_then(|c| lookup_pci_ids_in(c, vendor, device, sub_vendor, sub_device))
            {
                if !gpus.contains(&pci_name) {
                    gpus.push(pci_name);
                }
                continue;
            }
        }

        if !driver.is_empty() {
            let label = match driver.as_str() {
                "i915" | "xe" => format!("Intel GPU ({driver})"),
                "amdgpu" | "radeon" => format!("AMD GPU ({driver})"),
                "nvidia" | "nouveau" => format!("NVIDIA GPU ({driver})"),
                _ => format!("{driver} GPU"),
            };
            if !gpus.contains(&label) {
                gpus.push(label);
            }
        }
    }

    if gpus.is_empty() {
        "Unknown GPU".to_string()
    } else {
        gpus.join(" \u{00b7} ")
    }
}

pub fn parse_meminfo_total_kb(content: &str) -> Option<u64> {
    for line in content.lines() {
        if !line.starts_with("MemTotal:") {
            continue;
        }
        let digits: String = line
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(|c| c.is_ascii_digit())
            .collect();
        return digits.parse::<u64>().ok();
    }
    None
}

fn detect_memory_total() -> String {
    fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|content| parse_meminfo_total_kb(&content))
        .map(|kb| format_binary_bytes_as_gib(kb.saturating_mul(1024)))
        .unwrap_or_else(|| "Unknown".to_string())
}

pub fn first_non_blank_line(text: &str) -> String {
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            let mut result = trimmed.to_string();
            if result
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_lowercase)
            {
                if let Some(first) = result.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
            }
            return result;
        }
    }
    String::new()
}

pub fn parse_compositor_version_output(stdout: &str, stderr: &str, timed_out: bool) -> String {
    if timed_out {
        return String::new();
    }
    let mut parsed = first_non_blank_line(stdout);
    if parsed.is_empty() {
        parsed = first_non_blank_line(stderr);
    }
    if let Some(pos) = parsed.find(" built from ") {
        parsed.truncate(pos);
    }
    parsed
}

pub fn cpu_model_name() -> String {
    static CACHED: OnceLock<String> = OnceLock::new();
    CACHED.get_or_init(read_cpu_model).clone()
}

pub fn gpu_label() -> String {
    static CACHED: OnceLock<String> = OnceLock::new();
    CACHED
        .get_or_init(|| {
            detect_gpu_in(
                Path::new("/sys/class/drm"),
                Path::new("/usr/share/libdrm/amdgpu.ids"),
                Path::new("/usr/share/hwdata/pci.ids"),
            )
        })
        .clone()
}

pub fn memory_total_label() -> String {
    static CACHED: OnceLock<String> = OnceLock::new();
    CACHED.get_or_init(detect_memory_total).clone()
}

pub fn compositor_label() -> String {
    let kind = detect_compositor();
    if kind != CompositorKind::Unknown {
        return compositor_name(kind).to_string();
    }
    if let Some(desktop) = non_empty_env("XDG_CURRENT_DESKTOP") {
        return desktop;
    }
    if let Some(session_desktop) = non_empty_env("XDG_SESSION_DESKTOP") {
        return session_desktop;
    }
    "Unknown".to_string()
}

pub fn probe_compositor_version(kind: CompositorKind) -> String {
    let command = compositor_version_command(kind);
    let Some((program, _)) = command.split_first() else {
        return String::new();
    };
    if !command_exists(program) {
        return String::new();
    }
    let options = RunOptions {
        timeout: Some(Duration::from_secs(3)),
        max_output_bytes: 4096,
        ..RunOptions::default()
    };
    match run(command, &options) {
        Ok(result) => parse_compositor_version_output(
            &String::from_utf8_lossy(&result.out),
            &String::from_utf8_lossy(&result.err),
            result.timed_out,
        ),
        Err(_) => String::new(),
    }
}

pub fn compositor_version_line() -> String {
    static CACHED: OnceLock<String> = OnceLock::new();
    CACHED
        .get_or_init(|| probe_compositor_version(detect_compositor()))
        .clone()
}

pub fn physical_disk_mount_points() -> Vec<String> {
    physical_disk_mounts(Path::new("/proc/self/mounts"))
        .into_iter()
        .map(|disk| disk.path.to_string_lossy().into_owned())
        .collect()
}

pub fn disk_usage_label(mount_point: &str) -> String {
    let Ok(c_path) = CString::new(mount_point) else {
        return "Unknown".to_string();
    };
    let mut sv = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    if unsafe { libc::statvfs(c_path.as_ptr(), sv.as_mut_ptr()) } != 0 {
        return "Unknown".to_string();
    }
    let sv = unsafe { sv.assume_init() };
    if sv.f_blocks == 0 || sv.f_frsize == 0 {
        return "Unknown".to_string();
    }
    let total = sv.f_blocks as f64 * sv.f_frsize as f64;
    let avail = sv.f_bavail as f64 * sv.f_frsize as f64;
    let used = (total - avail).max(0.0);
    let percent = if total > 0.0 {
        (used / total) * 100.0
    } else {
        0.0
    };
    format!(
        "{} ({percent:.0}%)",
        format_decimal_bytes_usage(used, total)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_gpu_names_and_parses_pci_and_amd_ids() {
        assert_eq!(
            format_gpu_name(
                "Advanced Micro Devices, Inc. [AMD/ATI]",
                "Navi 32 [Radeon RX 7700 XT / 7800 XT]"
            ),
            "AMD Radeon RX 7700 XT / 7800 XT"
        );
        assert_eq!(
            format_gpu_name(
                "Advanced Micro Devices, Inc. [AMD/ATI]",
                "RX 7800 XT [Hellhound / Red Devil]"
            ),
            "AMD RX 7800 XT"
        );

        let amd_table = "# comment\n747e,\tc8,\tAMD Radeon RX 7800 XT\n";
        assert_eq!(
            lookup_amd_gpu_ids_in(amd_table, "747E", "C8").as_deref(),
            Some("AMD Radeon RX 7800 XT")
        );

        let pci_table = "\
10de  NVIDIA Corporation
\t2684  AD102 [GeForce RTX 4090]
\t\t1043 889c  RTX 4090 [ROG STRIX]
";
        assert_eq!(
            lookup_pci_ids_in(pci_table, "10de", "2684", "1043", "889c").as_deref(),
            Some("NVIDIA RTX 4090")
        );
        assert_eq!(
            lookup_pci_ids_in(pci_table, "10de", "2684", "", "").as_deref(),
            Some("NVIDIA GeForce RTX 4090")
        );
    }

    #[test]
    fn parses_meminfo_and_compositor_version() {
        assert_eq!(
            parse_meminfo_total_kb("MemTotal:       32854016 kB\n"),
            Some(32_854_016)
        );
        assert_eq!(
            parse_compositor_version_output(
                "\nHyprland 0.57.0 built from branch main at commit abc\n",
                "",
                false
            ),
            "Hyprland 0.57.0"
        );
        assert_eq!(
            parse_compositor_version_output("", "  umbriel 0.1.0\n", false),
            "Umbriel 0.1.0"
        );
        assert_eq!(parse_compositor_version_output("niri 0.1", "", true), "");
    }
}
