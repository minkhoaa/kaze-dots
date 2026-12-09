use kaze_core::core::inotify::Inotify;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

const VIDEO_CLASS: &str = "/sys/class/video4linux";
const UDEV_DATA: &str = "/run/udev/data";
const SETTLE: Duration = Duration::from_millis(500);
const HOLD: Duration = Duration::from_secs(3);

fn numeric(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|c| c.is_ascii_digit())
}
fn video(name: &str) -> bool {
    name.strip_prefix("video").is_some_and(numeric)
}

fn device_paths(class: &Path, dev: &Path, udev: &Path) -> BTreeSet<PathBuf> {
    let Ok(entries) = fs::read_dir(class) else {
        return BTreeSet::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !video(&name)
                || fs::read_to_string(entry.path().join("name"))
                    .ok()?
                    .contains("Metadata")
            {
                return None;
            }
            let capabilities = fs::read_to_string(entry.path().join("dev"))
                .ok()
                .and_then(|id| fs::read_to_string(udev.join(format!("c{}", id.trim()))).ok())
                .and_then(|data| {
                    data.lines()
                        .find_map(|line| line.strip_prefix("E:ID_V4L_CAPABILITIES="))
                        .map(|value| {
                            value.contains(":capture:") && !value.contains(":video_output:")
                        })
                });
            (capabilities != Some(false)).then(|| dev.join(name))
        })
        .collect()
}

fn camera_apps(proc: &Path, devices: &BTreeSet<PathBuf>) -> BTreeSet<String> {
    if devices.is_empty() {
        return BTreeSet::new();
    }
    let Ok(processes) = fs::read_dir(proc) else {
        return BTreeSet::new();
    };
    processes
        .flatten()
        .filter_map(|process| {
            if !numeric(process.file_name().to_str()?) {
                return None;
            }
            let uses_camera = fs::read_dir(process.path().join("fd"))
                .ok()?
                .flatten()
                .any(|fd| fs::read_link(fd.path()).is_ok_and(|target| devices.contains(&target)));
            if !uses_camera {
                return None;
            }
            let comm = fs::read_to_string(process.path().join("comm")).ok()?;
            let comm = comm.trim_end();
            (!matches!(comm, "" | "pipewire" | "wireplumber")).then(|| comm.to_owned())
        })
        .collect()
}

struct NotifyOnDrop(UnixDatagram);

impl Drop for NotifyOnDrop {
    fn drop(&mut self) {
        let _ = self.0.send(&[1]);
    }
}

struct Scan {
    read: UnixDatagram,
    worker: thread::JoinHandle<BTreeSet<String>>,
}

pub(crate) struct CameraWatch {
    inotify: Inotify,
    root: Option<i32>,
    watches: BTreeMap<PathBuf, i32>,
    due: Option<Instant>,
    scan: Option<Scan>,
    confirmed: BTreeSet<String>,
    pending: BTreeMap<String, Instant>,
    rescan: bool,
}

impl CameraWatch {
    pub fn new(now: Instant) -> io::Result<Self> {
        let mut inotify = Inotify::new()?;
        let root = inotify
            .watch(
                Path::new("/dev"),
                libc::IN_ATTRIB
                    | libc::IN_CREATE
                    | libc::IN_DELETE
                    | libc::IN_MOVED_TO
                    | libc::IN_MOVED_FROM,
            )
            .ok();
        let mut this = Self {
            inotify,
            root,
            watches: BTreeMap::new(),
            due: Some(now),
            scan: None,
            confirmed: BTreeSet::new(),
            pending: BTreeMap::new(),
            rescan: false,
        };
        this.watch_devices();
        Ok(this)
    }

    fn watch_devices(&mut self) {
        let devices = device_paths(
            Path::new(VIDEO_CLASS),
            Path::new("/dev"),
            Path::new(UDEV_DATA),
        );
        self.watches.retain(|path, wd| {
            if devices.contains(path) {
                true
            } else {
                let _ = self.inotify.unwatch(*wd);
                false
            }
        });
        for path in devices {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.watches.entry(path) {
                if let Ok(wd) = self.inotify.watch(
                    entry.key(),
                    libc::IN_OPEN | libc::IN_CLOSE | libc::IN_DELETE_SELF,
                ) {
                    entry.insert(wd);
                }
            }
        }
    }

    pub fn fd(&self) -> RawFd {
        self.inotify.as_raw_fd()
    }
    pub fn scan_fd(&self) -> Option<RawFd> {
        self.scan.as_ref().map(|scan| scan.read.as_raw_fd())
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.due
    }

    pub fn events(&mut self, now: Instant) -> io::Result<()> {
        let (mut changed, mut rewatch) = (false, false);
        self.inotify.drain(|event| {
            if event.mask & libc::IN_Q_OVERFLOW != 0
                || (Some(event.wd) == self.root
                    && event.name.and_then(|name| name.to_str()).is_some_and(video))
            {
                rewatch = true;
                changed = true;
            } else if Some(event.wd) != self.root {
                changed = true;
            }
        })?;
        if rewatch {
            self.watch_devices();
        }
        if changed {
            if self.scan.is_some() {
                self.rescan = true;
            } else {
                self.schedule(now + SETTLE);
            }
        }
        Ok(())
    }

    fn schedule(&mut self, due: Instant) {
        self.due = Some(self.due.map_or(due, |old| old.min(due)));
    }

    fn start(&mut self) -> io::Result<()> {
        let (read, write) = UnixDatagram::pair()?;
        read.set_nonblocking(true)?;
        let worker = thread::Builder::new()
            .name("kaze-camera-scan".into())
            .spawn(move || {
                let _notify = NotifyOnDrop(write);
                let devices = device_paths(
                    Path::new(VIDEO_CLASS),
                    Path::new("/dev"),
                    Path::new(UDEV_DATA),
                );
                camera_apps(Path::new("/proc"), &devices)
            })?;
        self.scan = Some(Scan { read, worker });
        Ok(())
    }

    pub fn dispatch(
        &mut self,
        now: Instant,
        scan_ready: bool,
    ) -> io::Result<Option<BTreeSet<String>>> {
        let mut result = None;
        if let Some(scan) = self.scan.take_if(|_| scan_ready) {
            let _ = scan.read.recv(&mut [0]);
            let apps = scan.worker.join();
            if std::mem::take(&mut self.rescan) {
                self.schedule(now + SETTLE);
            }
            let apps = apps.map_err(|_| io::Error::other("camera scan failed"))?;
            let mut confirmed = BTreeSet::new();
            let mut pending = BTreeMap::new();
            for app in apps {
                let first = self.pending.get(&app).copied().unwrap_or(now);
                if self.confirmed.contains(&app) || now.saturating_duration_since(first) >= HOLD {
                    confirmed.insert(app);
                } else {
                    self.schedule(first + HOLD);
                    pending.insert(app, first);
                }
            }
            self.pending = pending;
            if confirmed != self.confirmed {
                self.confirmed = confirmed.clone();
                result = Some(confirmed);
            }
        }
        if self.scan.is_none() && self.due.is_some_and(|deadline| now >= deadline) {
            self.due = None;
            self.start()?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn scans_only_camera_devices_and_excludes_broker() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let class = dir.path().join("class");
        let dev = dir.path().join("dev");
        let udev = dir.path().join("udev");
        let proc = dir.path().join("proc");
        fs::create_dir_all(class.join("video0"))?;
        fs::create_dir_all(class.join("video1"))?;
        fs::create_dir_all(&udev)?;
        fs::write(class.join("video0/name"), "Camera")?;
        fs::write(class.join("video1/name"), "Metadata")?;
        fs::write(class.join("video0/dev"), "81:0\n")?;
        fs::write(udev.join("c81:0"), "E:ID_V4L_CAPABILITIES=:capture:\n")?;
        for (pid, app) in [("1", "firefox"), ("2", "pipewire")] {
            fs::create_dir_all(proc.join(pid).join("fd"))?;
            fs::write(proc.join(pid).join("comm"), app)?;
            symlink(dev.join("video0"), proc.join(pid).join("fd/3"))?;
        }
        let devices = device_paths(&class, &dev, &udev);
        assert_eq!(devices, BTreeSet::from([dev.join("video0")]));
        assert_eq!(
            camera_apps(&proc, &devices),
            BTreeSet::from(["firefox".to_owned()])
        );
        Ok(())
    }

    #[test]
    fn notify_on_drop_wakes_reader_when_worker_panics() -> io::Result<()> {
        let (read, write) = UnixDatagram::pair()?;
        read.set_nonblocking(true)?;
        let worker = thread::spawn(move || {
            let _notify = NotifyOnDrop(write);
            panic!("simulated camera scan panic");
        });
        assert!(worker.join().is_err());
        let mut buf = [0u8; 1];
        assert_eq!(read.recv(&mut buf)?, 1);
        assert_eq!(buf[0], 1);
        Ok(())
    }

    #[test]
    fn dispatch_preserves_pending_rescan_when_worker_panics() -> io::Result<()> {
        let (read, write) = UnixDatagram::pair()?;
        read.set_nonblocking(true)?;
        let worker = thread::spawn(move || {
            let _notify = NotifyOnDrop(write);
            panic!("simulated camera scan panic");
        });
        let mut watch = CameraWatch {
            inotify: Inotify::new()?,
            root: None,
            watches: BTreeMap::new(),
            due: None,
            scan: Some(Scan { read, worker }),
            confirmed: BTreeSet::new(),
            pending: BTreeMap::new(),
            rescan: true,
        };
        let now = Instant::now();
        let res = watch.dispatch(now, true);
        assert!(res.is_err());
        assert!(!watch.rescan);
        assert_eq!(watch.due, Some(now + SETTLE));
        assert!(watch.scan.is_none());
        Ok(())
    }
}
