use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DistroInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub pretty_name: String,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DistroDetector;

struct SessionUserInfo {
    user_name: String,
    display_name: String,
}

fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        value[1..value.len() - 1].to_string()
    } else {
        value.to_string()
    }
}

pub fn parse_os_release(path: &Path) -> Option<HashMap<String, String>> {
    let content = fs::read_to_string(path).ok()?;
    let mut values = HashMap::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, raw_value)) = trimmed.split_once('=') else {
            continue;
        };
        if key.is_empty() {
            continue;
        }
        values.insert(key.to_string(), unquote(raw_value.trim()));
    }
    Some(values)
}

fn detect_from_paths(candidates: &[&Path]) -> Option<DistroInfo> {
    for path in candidates {
        let Some(parsed) = parse_os_release(path) else {
            continue;
        };
        let info = DistroInfo {
            id: parsed.get("ID").cloned().unwrap_or_default(),
            name: parsed.get("NAME").cloned().unwrap_or_default(),
            version: parsed.get("VERSION").cloned().unwrap_or_default(),
            pretty_name: parsed.get("PRETTY_NAME").cloned().unwrap_or_default(),
        };
        if !info.pretty_name.is_empty() || !info.name.is_empty() || !info.id.is_empty() {
            return Some(info);
        }
    }
    None
}

impl DistroDetector {
    pub fn detect() -> Option<DistroInfo> {
        detect_from_paths(&[
            Path::new("/etc/os-release"),
            Path::new("/usr/lib/os-release"),
        ])
    }
}

pub fn distro_label() -> String {
    if let Some(distro) = DistroDetector::detect() {
        if !distro.pretty_name.is_empty() {
            return distro.pretty_name;
        }
        if !distro.name.is_empty() {
            return distro.name;
        }
        if !distro.id.is_empty() {
            return distro.id;
        }
    }
    "Unknown Linux".to_string()
}

pub fn kernel_label() -> String {
    let mut un = std::mem::MaybeUninit::<libc::utsname>::zeroed();
    if unsafe { libc::uname(un.as_mut_ptr()) } == 0 {
        let un = unsafe { un.assume_init() };
        let release = unsafe { CStr::from_ptr(un.release.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if !release.is_empty() {
            let sysname = unsafe { CStr::from_ptr(un.sysname.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            if !sysname.is_empty() {
                return format!("{sysname} {release}");
            }
            return release;
        }
    }
    "Unknown".to_string()
}

fn statx_birth_seconds(path: &Path) -> Option<u64> {
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut sx = std::mem::MaybeUninit::<libc::statx>::zeroed();
    let rc = unsafe {
        libc::statx(
            libc::AT_FDCWD,
            c_path.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
            libc::STATX_BTIME,
            sx.as_mut_ptr(),
        )
    };
    if rc != 0 {
        return None;
    }
    let sx = unsafe { sx.assume_init() };
    if (sx.stx_mask & libc::STATX_BTIME) != 0 && sx.stx_btime.tv_sec > 0 {
        Some(sx.stx_btime.tv_sec as u64)
    } else {
        None
    }
}

pub fn format_os_age_seconds(seconds: u64) -> String {
    let days = seconds / 86_400;
    let years = days / 365;
    let months = (days % 365) / 30;
    if years > 0 {
        if months > 0 {
            format!("{years}y {months}mo")
        } else {
            format!("{years}y")
        }
    } else {
        format!("{days}d")
    }
}

pub fn os_age_label() -> String {
    let mut oldest = 0u64;
    for path in ["/", "/etc", "/var", "/home"] {
        if let Some(birth) = statx_birth_seconds(Path::new(path)) {
            if oldest == 0 || birth < oldest {
                oldest = birth;
            }
        }
    }
    if oldest == 0 {
        if let Ok(meta) = fs::metadata("/etc/machine-id") {
            if let Ok(modified) = meta.modified() {
                if let Ok(since_epoch) = modified.duration_since(UNIX_EPOCH) {
                    oldest = since_epoch.as_secs();
                }
            }
        }
    }
    if oldest == 0 {
        return "Unknown".to_string();
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if now <= oldest {
        return "< 1d".to_string();
    }
    format_os_age_seconds(now - oldest)
}

fn resolve_session_user(uid: libc::uid_t) -> Option<SessionUserInfo> {
    const MAX_BUFFER_SIZE: usize = 1 << 20;
    let mut pwd = std::mem::MaybeUninit::<libc::passwd>::zeroed();
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let mut buffer = vec![0u8; 4096];

    loop {
        let rc = unsafe {
            libc::getpwuid_r(
                uid,
                pwd.as_mut_ptr(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &mut result,
            )
        };
        if rc == 0 {
            if result.is_null() {
                return None;
            }
            let entry = unsafe { &*result };
            if entry.pw_name.is_null() {
                return None;
            }
            let user_name = unsafe { CStr::from_ptr(entry.pw_name) }
                .to_string_lossy()
                .into_owned();
            if user_name.is_empty() {
                return None;
            }
            let mut display_name = user_name.clone();
            if !entry.pw_gecos.is_null() {
                let gecos = unsafe { CStr::from_ptr(entry.pw_gecos) }.to_string_lossy();
                let first = gecos.split(',').next().unwrap_or("");
                if !first.is_empty() {
                    display_name = first.to_string();
                }
            }
            return Some(SessionUserInfo {
                user_name,
                display_name,
            });
        }
        if rc != libc::ERANGE || buffer.len() >= MAX_BUFFER_SIZE {
            return None;
        }
        buffer.resize(buffer.len() * 2, 0);
    }
}

pub fn session_user_name() -> String {
    let uid = unsafe { libc::getuid() };
    resolve_session_user(uid)
        .map(|info| info.user_name)
        .unwrap_or_else(|| uid.to_string())
}

pub fn session_display_name() -> String {
    let uid = unsafe { libc::getuid() };
    resolve_session_user(uid)
        .map(|info| info.display_name)
        .unwrap_or_else(|| uid.to_string())
}

pub fn host_name() -> String {
    let mut un = std::mem::MaybeUninit::<libc::utsname>::zeroed();
    if unsafe { libc::uname(un.as_mut_ptr()) } == 0 {
        let un = unsafe { un.assume_init() };
        let node = unsafe { CStr::from_ptr(un.nodename.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if !node.is_empty() {
            return node;
        }
    }
    "Unknown".to_string()
}

pub fn parse_uptime(content: &str) -> Option<Duration> {
    let mut parts = content.split_whitespace();
    let up: f64 = parts.next()?.parse().ok()?;
    let _idle: f64 = parts.next()?.parse().ok()?;
    if !up.is_finite() || up < 0.0 {
        return None;
    }
    Some(Duration::from_secs(up as u64))
}

pub fn system_uptime() -> Option<Duration> {
    let content = fs::read_to_string("/proc/uptime").ok()?;
    parse_uptime(&content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_os_release_and_formats_age_and_uptime() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("os-release");
        fs::write(
            &file,
            "# comment\nID=arch\nNAME=\"Arch Linux\"\nPRETTY_NAME='Arch Linux Rolling'\n",
        )
        .expect("write");

        let info = detect_from_paths(&[file.as_path()]).expect("distro");
        assert_eq!(info.id, "arch");
        assert_eq!(info.name, "Arch Linux");
        assert_eq!(info.pretty_name, "Arch Linux Rolling");

        assert_eq!(format_os_age_seconds(45 * 86_400), "45d");
        assert_eq!(format_os_age_seconds(365 * 86_400), "1y");
        assert_eq!(format_os_age_seconds(430 * 86_400), "1y 2mo");
        assert_eq!(
            parse_uptime("12345.67 89012.34\n"),
            Some(Duration::from_secs(12345))
        );
        assert!(!kernel_label().is_empty());
        assert!(!host_name().is_empty());
        assert!(!session_user_name().is_empty());
    }
}
