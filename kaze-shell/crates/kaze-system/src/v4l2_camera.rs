use std::collections::BTreeSet;
use std::ffi::{CStr, CString};
use std::fs;
use std::io;
use std::mem::size_of;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const VIDEO_CLASS: &str = "/sys/class/video4linux";
const UDEV_DATA: &str = "/run/udev/data";
const COMM_MAX: usize = 15;
const DEV_WATCH_MASK: u32 = libc::IN_ATTRIB | libc::IN_CREATE | libc::IN_MOVED_TO;

fn is_number(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_video_node_name(name: &str) -> bool {
    name.strip_prefix("video").is_some_and(is_number)
}

fn path_tail(value: &str) -> &str {
    value.rsplit('/').next().unwrap_or(value)
}

fn udev_is_camera(class_entry: &Path, udev_data: &Path) -> Option<bool> {
    let dev = fs::read_to_string(class_entry.join("dev"))
        .ok()?
        .lines()
        .next()?
        .trim()
        .to_string();
    let record = fs::read_to_string(udev_data.join(format!("c{dev}"))).ok()?;
    for line in record.lines() {
        if line.starts_with("E:ID_V4L_CAPABILITIES=") {
            return Some(line.contains(":capture:") && !line.contains(":video_output:"));
        }
    }
    None
}

fn is_capture_node(class_entry: &Path, udev_data: &Path) -> bool {
    let Ok(name_text) = fs::read_to_string(class_entry.join("name")) else {
        return false;
    };
    let Some(name) = name_text.lines().next() else {
        return false;
    };
    if name.contains("Metadata") {
        return false;
    }
    udev_is_camera(class_entry, udev_data).unwrap_or(true)
}

pub fn v4l2_camera_same_app(pipewire_label: &str, comm: &str) -> bool {
    let left = path_tail(pipewire_label).to_ascii_lowercase();
    let right = path_tail(comm).to_ascii_lowercase();
    if left.is_empty() || right.is_empty() {
        return false;
    }
    if left == right {
        return true;
    }
    if left.len() == COMM_MAX && right.len() > COMM_MAX && right.starts_with(&left) {
        return true;
    }
    if right.len() == COMM_MAX && left.len() > COMM_MAX && left.starts_with(&right) {
        return true;
    }
    false
}

pub fn v4l2_camera_apps(video_class: &Path, proc_root: &Path, udev_data: &Path) -> Vec<String> {
    let mut devices = BTreeSet::new();
    if let Ok(entries) = fs::read_dir(video_class) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(device) = name.to_str() else {
                continue;
            };
            if is_video_node_name(device) && is_capture_node(&entry.path(), udev_data) {
                devices.insert(PathBuf::from("/dev").join(device));
            }
        }
    }
    if devices.is_empty() {
        return Vec::new();
    }

    let mut apps = BTreeSet::new();
    if let Ok(proc_entries) = fs::read_dir(proc_root) {
        for entry in proc_entries.flatten() {
            let pid_name = entry.file_name();
            let Some(pid_str) = pid_name.to_str() else {
                continue;
            };
            if !is_number(pid_str) {
                continue;
            }
            let Ok(fd_entries) = fs::read_dir(entry.path().join("fd")) else {
                continue;
            };
            for fd_entry in fd_entries.flatten() {
                let Ok(target) = fs::read_link(fd_entry.path()) else {
                    continue;
                };
                if !devices.contains(&target) {
                    continue;
                }
                if let Ok(comm_text) = fs::read_to_string(entry.path().join("comm")) {
                    if let Some(app) = comm_text.lines().next() {
                        if !app.is_empty() && app != "pipewire" && app != "wireplumber" {
                            apps.insert(app.to_string());
                        }
                    }
                }
                break;
            }
        }
    }
    apps.into_iter().collect()
}

pub fn v4l2_camera_apps_default() -> Vec<String> {
    v4l2_camera_apps(
        Path::new(VIDEO_CLASS),
        Path::new("/proc"),
        Path::new(UDEV_DATA),
    )
}

fn is_transient_watch_error(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
    ) || err.raw_os_error() == Some(libc::ENODEV)
}

pub struct V4l2CameraWatch {
    fd: OwnedFd,
    dev_wd: i32,
}

impl V4l2CameraWatch {
    pub fn new() -> io::Result<Self> {
        Self::new_in(Path::new("/dev"), true)
    }

    fn new_in(dev_dir: &Path, scan_existing: bool) -> io::Result<Self> {
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let owned = unsafe { OwnedFd::from_raw_fd(fd) };
        let dev_path = CString::new(dev_dir.as_os_str().as_bytes())
            .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
        let dev_wd = unsafe {
            libc::inotify_add_watch(owned.as_raw_fd(), dev_path.as_ptr(), DEV_WATCH_MASK)
        };
        if dev_wd < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut watch = Self { fd: owned, dev_wd };
        if scan_existing {
            watch.watch_devices()?;
        }
        Ok(watch)
    }

    pub fn drain(&mut self) -> io::Result<bool> {
        let mut changed = false;
        let mut overflow = false;
        let mut buffer = [0u8; 16384];
        loop {
            let count = unsafe {
                libc::read(
                    self.fd.as_raw_fd(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                )
            };
            if count < 0 {
                let error = io::Error::last_os_error();
                match error.kind() {
                    io::ErrorKind::Interrupted => continue,
                    io::ErrorKind::WouldBlock => break,
                    _ => return Err(error),
                }
            }
            if count == 0 {
                break;
            }
            let mut bytes = &buffer[..count as usize];
            while bytes.len() >= size_of::<libc::inotify_event>() {
                let event = unsafe {
                    bytes
                        .as_ptr()
                        .cast::<libc::inotify_event>()
                        .read_unaligned()
                };
                let name_bytes = bytes
                    .get(
                        size_of::<libc::inotify_event>()
                            ..size_of::<libc::inotify_event>() + event.len as usize,
                    )
                    .unwrap_or_default();
                if (event.mask & libc::IN_Q_OVERFLOW) != 0 {
                    overflow = true;
                } else if event.wd != self.dev_wd {
                    changed = true;
                } else if event.len > 0 {
                    if let Ok(name_cstr) = CStr::from_bytes_until_nul(name_bytes) {
                        if let Ok(name) = name_cstr.to_str() {
                            if is_video_node_name(name) {
                                self.watch_device(name)?;
                                changed = true;
                            }
                        }
                    }
                }
                bytes = bytes
                    .get(size_of::<libc::inotify_event>() + event.len as usize..)
                    .unwrap_or_default();
            }
        }
        if overflow {
            self.watch_devices()?;
            changed = true;
        }
        Ok(changed)
    }

    fn watch_devices(&mut self) -> io::Result<()> {
        let entries = match fs::read_dir(VIDEO_CLASS) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err),
        };
        for entry in entries {
            if let Some(name) = entry?.file_name().to_str() {
                self.watch_device(name)?;
            }
        }
        Ok(())
    }

    fn watch_device(&mut self, name: &str) -> io::Result<()> {
        if !is_video_node_name(name)
            || !is_capture_node(&Path::new(VIDEO_CLASS).join(name), Path::new(UDEV_DATA))
        {
            return Ok(());
        }
        let path = Path::new("/dev").join(name);
        if let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) {
            if unsafe { libc::access(c_path.as_ptr(), libc::R_OK) } == 0 {
                let wd = unsafe {
                    libc::inotify_add_watch(
                        self.fd.as_raw_fd(),
                        c_path.as_ptr(),
                        libc::IN_OPEN | libc::IN_CLOSE,
                    )
                };
                if wd < 0 {
                    let err = io::Error::last_os_error();
                    if !is_transient_watch_error(&err) {
                        return Err(err);
                    }
                }
            }
        }
        Ok(())
    }
}

impl AsFd for V4l2CameraWatch {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn matches_app_names_and_filters_non_camera_nodes() {
        assert!(v4l2_camera_same_app("/usr/bin/Firefox", "firefox"));
        assert!(v4l2_camera_same_app(
            "very-long-browser-name",
            "very-long-brows"
        ));
        assert!(!v4l2_camera_same_app("obs", "firefox"));

        let dir = tempfile::tempdir().expect("tempdir");
        let v4l = dir.path().join("video4linux");
        let udev = dir.path().join("udev");
        let proc = dir.path().join("proc");
        fs::create_dir_all(v4l.join("video0")).expect("v0");
        fs::create_dir_all(v4l.join("video1")).expect("v1");
        fs::create_dir_all(v4l.join("video2")).expect("v2");
        fs::create_dir_all(&udev).expect("udev");

        fs::write(v4l.join("video0/name"), "Integrated Camera\n").expect("n0");
        fs::write(v4l.join("video0/dev"), "81:0\n").expect("d0");
        fs::write(udev.join("c81:0"), "E:ID_V4L_CAPABILITIES=:capture:\n").expect("u0");

        fs::write(v4l.join("video1/name"), "Integrated Camera Metadata\n").expect("n1");
        fs::write(v4l.join("video1/dev"), "81:1\n").expect("d1");

        fs::write(v4l.join("video2/name"), "Codec\n").expect("n2");
        fs::write(v4l.join("video2/dev"), "81:2\n").expect("d2");
        fs::write(
            udev.join("c81:2"),
            "E:ID_V4L_CAPABILITIES=:capture:video_output:\n",
        )
        .expect("u2");

        fs::create_dir_all(proc.join("100/fd")).expect("p100");
        symlink("/dev/video0", proc.join("100/fd/5")).expect("l100");
        fs::write(proc.join("100/comm"), "firefox\n").expect("c100");

        fs::create_dir_all(proc.join("101/fd")).expect("p101");
        symlink("/dev/video0", proc.join("101/fd/5")).expect("l101");
        fs::write(proc.join("101/comm"), "pipewire\n").expect("c101");

        fs::create_dir_all(proc.join("102/fd")).expect("p102");
        symlink("/dev/video2", proc.join("102/fd/5")).expect("l102");
        fs::write(proc.join("102/comm"), "ffmpeg\n").expect("c102");

        assert_eq!(v4l2_camera_apps(&v4l, &proc, &udev), vec!["firefox"]);
    }

    #[test]
    fn only_hotplug_and_permission_watch_errors_are_transient() {
        for errno in [libc::ENOENT, libc::EACCES, libc::ENODEV] {
            assert!(is_transient_watch_error(&io::Error::from_raw_os_error(
                errno
            )));
        }
        for errno in [libc::ENOSPC, libc::ENOMEM, libc::EBADF, libc::EINVAL] {
            assert!(!is_transient_watch_error(&io::Error::from_raw_os_error(
                errno
            )));
        }
    }

    #[test]
    fn watch_rejects_missing_dir_and_detects_created_video_node() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(V4l2CameraWatch::new_in(&dir.path().join("missing"), false).is_err());

        let mut watch = V4l2CameraWatch::new_in(dir.path(), false).expect("watch");
        fs::write(dir.path().join("video0"), b"").expect("create video0");
        assert!(watch.drain().expect("drain"));
        assert!(!watch.drain().expect("drain after event"));
    }
}
