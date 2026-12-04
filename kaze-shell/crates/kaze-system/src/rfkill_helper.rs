use std::ffi::CString;
use std::fs;
use std::io;
use std::mem::size_of;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const RFKILL_TYPE_WLAN: u8 = 1;
const RFKILL_TYPE_BLUETOOTH: u8 = 2;
const RFKILL_OP_CHANGE: u8 = 2;
const RFKILL_OP_CHANGE_ALL: u8 = 3;

#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RfkillEvent {
    pub idx: u32,
    pub r#type: u8,
    pub op: u8,
    pub soft: u8,
    pub hard: u8,
}

const _: () = {
    assert!(size_of::<RfkillEvent>() == 8);
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RfkillDeviceType {
    Bluetooth,
    Wlan,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RfkillSwitchResult {
    pub success: bool,
    pub hard_blocked: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RfkillEntry {
    index: u32,
    kind: String,
    soft: bool,
    hard: bool,
}

fn rfkill_type_string(kind: RfkillDeviceType) -> &'static str {
    match kind {
        RfkillDeviceType::Bluetooth => "bluetooth",
        RfkillDeviceType::Wlan => "wlan",
    }
}

fn rfkill_type_id(kind: RfkillDeviceType) -> u8 {
    match kind {
        RfkillDeviceType::Bluetooth => RFKILL_TYPE_BLUETOOTH,
        RfkillDeviceType::Wlan => RFKILL_TYPE_WLAN,
    }
}

fn read_sysfs_u32(path: &Path) -> Option<u32> {
    fs::read_to_string(path)
        .ok()?
        .split_whitespace()
        .next()?
        .parse::<u32>()
        .ok()
}

fn read_sysfs_string(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()?
        .split_whitespace()
        .next()
        .map(str::to_string)
}

fn list_rfkill_entries_in(rfkill_root: &Path) -> Vec<RfkillEntry> {
    let mut entries = Vec::new();
    let Ok(dir) = fs::read_dir(rfkill_root) else {
        return entries;
    };
    for item in dir.flatten() {
        let name = item.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.starts_with("rfkill") {
            continue;
        }
        let base = item.path();
        let Some(index) = read_sysfs_u32(&base.join("index")) else {
            continue;
        };
        let Some(kind) = read_sysfs_string(&base.join("type")) else {
            continue;
        };
        let soft = read_sysfs_u32(&base.join("soft")).is_some_and(|v| v != 0);
        let hard = read_sysfs_u32(&base.join("hard")).is_some_and(|v| v != 0);
        entries.push(RfkillEntry {
            index,
            kind,
            soft,
            hard,
        });
    }
    entries
}

fn find_entries_in(rfkill_root: &Path, kind: RfkillDeviceType) -> Vec<RfkillEntry> {
    let wanted = rfkill_type_string(kind);
    list_rfkill_entries_in(rfkill_root)
        .into_iter()
        .filter(|entry| entry.kind == wanted)
        .collect()
}

fn rfkill_index_for_net_interface_in(net_root: &Path, ifname: &str) -> Option<u32> {
    if ifname.is_empty() {
        return None;
    }
    let phy_path = net_root.join(ifname).join("phy80211");
    let entries = fs::read_dir(&phy_path).ok()?;
    for item in entries.flatten() {
        let name = item.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.starts_with("rfkill") {
            continue;
        }
        if let Some(index) = read_sysfs_u32(&item.path().join("index")) {
            return Some(index);
        }
    }
    None
}

fn write_rfkill_event_to(dev_path: &Path, ev: &RfkillEvent) -> RfkillSwitchResult {
    let Ok(c_path) = CString::new(dev_path.as_os_str().as_bytes()) else {
        return RfkillSwitchResult {
            success: false,
            hard_blocked: false,
            detail: "invalid rfkill device path".to_string(),
        };
    };
    let raw_fd = unsafe { libc::open(c_path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC) };
    if raw_fd < 0 {
        return RfkillSwitchResult {
            success: false,
            hard_blocked: false,
            detail: format!(
                "cannot open {}: {}",
                dev_path.display(),
                io::Error::last_os_error()
            ),
        };
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    let bytes = unsafe {
        std::slice::from_raw_parts(
            (ev as *const RfkillEvent).cast::<u8>(),
            size_of::<RfkillEvent>(),
        )
    };
    let mut written: isize;
    loop {
        written = unsafe { libc::write(fd.as_raw_fd(), bytes.as_ptr().cast(), bytes.len()) };
        if written < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        break;
    }
    if written != bytes.len() as isize {
        let detail = if written < 0 {
            io::Error::last_os_error().to_string()
        } else {
            "short write to /dev/rfkill".to_string()
        };
        return RfkillSwitchResult {
            success: false,
            hard_blocked: false,
            detail,
        };
    }
    RfkillSwitchResult {
        success: true,
        hard_blocked: false,
        detail: String::new(),
    }
}

fn set_rfkill_soft_blocked_by_index_to(
    dev_path: &Path,
    index: u32,
    soft_blocked: bool,
) -> RfkillSwitchResult {
    let ev = RfkillEvent {
        idx: index,
        r#type: 0,
        op: RFKILL_OP_CHANGE,
        soft: u8::from(soft_blocked),
        hard: 0,
    };
    write_rfkill_event_to(dev_path, &ev)
}

fn set_rfkill_soft_blocked_by_type_to(
    dev_path: &Path,
    type_id: u8,
    soft_blocked: bool,
) -> RfkillSwitchResult {
    let ev = RfkillEvent {
        idx: 0,
        r#type: type_id,
        op: RFKILL_OP_CHANGE_ALL,
        soft: u8::from(soft_blocked),
        hard: 0,
    };
    write_rfkill_event_to(dev_path, &ev)
}

pub fn set_rfkill_soft_blocked(kind: RfkillDeviceType, soft_blocked: bool) -> RfkillSwitchResult {
    set_rfkill_soft_blocked_in(
        Path::new("/sys/class/rfkill"),
        Path::new("/dev/rfkill"),
        kind,
        soft_blocked,
    )
}

pub fn set_rfkill_soft_blocked_in(
    rfkill_root: &Path,
    dev_path: &Path,
    kind: RfkillDeviceType,
    soft_blocked: bool,
) -> RfkillSwitchResult {
    let entries = find_entries_in(rfkill_root, kind);
    if entries.is_empty() {
        return RfkillSwitchResult {
            success: false,
            hard_blocked: false,
            detail: "no rfkill switch found".to_string(),
        };
    }
    let hard_blocked = entries.iter().any(|entry| entry.hard);
    if entries.iter().all(|entry| entry.soft == soft_blocked) {
        return RfkillSwitchResult {
            success: true,
            hard_blocked,
            detail: String::new(),
        };
    }
    let mut result =
        set_rfkill_soft_blocked_by_type_to(dev_path, rfkill_type_id(kind), soft_blocked);
    result.hard_blocked = hard_blocked;
    result
}

pub fn set_rfkill_soft_blocked_for_net_interface(
    ifname: &str,
    soft_blocked: bool,
) -> RfkillSwitchResult {
    set_rfkill_soft_blocked_for_net_interface_in(
        Path::new("/sys/class/net"),
        Path::new("/sys/class/rfkill"),
        Path::new("/dev/rfkill"),
        ifname,
        soft_blocked,
    )
}

pub fn set_rfkill_soft_blocked_for_net_interface_in(
    net_root: &Path,
    rfkill_root: &Path,
    dev_path: &Path,
    ifname: &str,
    soft_blocked: bool,
) -> RfkillSwitchResult {
    let Some(index) = rfkill_index_for_net_interface_in(net_root, ifname) else {
        return RfkillSwitchResult {
            success: false,
            hard_blocked: false,
            detail: "no rfkill switch for interface".to_string(),
        };
    };
    let wanted = rfkill_type_string(RfkillDeviceType::Wlan);
    for entry in list_rfkill_entries_in(rfkill_root) {
        if entry.index == index {
            if entry.kind != wanted {
                return RfkillSwitchResult {
                    success: false,
                    hard_blocked: false,
                    detail: "rfkill switch is not WLAN".to_string(),
                };
            }
            if entry.soft == soft_blocked {
                return RfkillSwitchResult {
                    success: true,
                    hard_blocked: entry.hard,
                    detail: String::new(),
                };
            }
            let mut result =
                set_rfkill_soft_blocked_by_index_to(dev_path, entry.index, soft_blocked);
            result.hard_blocked = entry.hard;
            return result;
        }
    }
    set_rfkill_soft_blocked_by_index_to(dev_path, index, soft_blocked)
}

pub fn is_rfkill_soft_blocked(kind: RfkillDeviceType) -> bool {
    is_rfkill_soft_blocked_in(Path::new("/sys/class/rfkill"), kind)
}

pub fn is_rfkill_soft_blocked_in(rfkill_root: &Path, kind: RfkillDeviceType) -> bool {
    find_entries_in(rfkill_root, kind)
        .into_iter()
        .any(|entry| entry.soft)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspects_sysfs_and_writes_change_all_and_index_events() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rfkill = dir.path().join("rfkill");
        let net = dir.path().join("net");
        let dev = dir.path().join("dev_rfkill");
        fs::write(&dev, b"").expect("dev file");

        let sw0 = rfkill.join("rfkill0");
        fs::create_dir_all(&sw0).expect("sw0");
        fs::write(sw0.join("index"), "3\n").expect("idx");
        fs::write(sw0.join("type"), "wlan\n").expect("type");
        fs::write(sw0.join("soft"), "1\n").expect("soft");
        fs::write(sw0.join("hard"), "1\n").expect("hard");

        let net_rfkill = net.join("wlan0/phy80211/rfkill0");
        fs::create_dir_all(&net_rfkill).expect("net_rfkill");
        fs::write(net_rfkill.join("index"), "3\n").expect("net idx");

        assert!(is_rfkill_soft_blocked_in(&rfkill, RfkillDeviceType::Wlan));
        assert!(!is_rfkill_soft_blocked_in(
            &rfkill,
            RfkillDeviceType::Bluetooth
        ));

        let res = set_rfkill_soft_blocked_in(&rfkill, &dev, RfkillDeviceType::Wlan, false);
        assert!(res.success);
        assert!(res.hard_blocked);
        let raw = fs::read(&dev).expect("read event");
        assert_eq!(raw.len(), 8);
        assert_eq!(raw[4], RFKILL_TYPE_WLAN);
        assert_eq!(raw[5], RFKILL_OP_CHANGE_ALL);
        assert_eq!(raw[6], 0);

        fs::write(&dev, b"").expect("clear dev");
        let iface_res =
            set_rfkill_soft_blocked_for_net_interface_in(&net, &rfkill, &dev, "wlan0", false);
        assert!(iface_res.success);
        let raw2 = fs::read(&dev).expect("read iface event");
        assert_eq!(u32::from_ne_bytes([raw2[0], raw2[1], raw2[2], raw2[3]]), 3);
        assert_eq!(raw2[5], RFKILL_OP_CHANGE);
    }
}
