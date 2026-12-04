use crate::icon_resolver::IconResolver;
use bitflags::bitflags;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::io;
use std::mem::size_of;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::time::{Duration, Instant};

const CHECK_INTERVAL: Duration = Duration::from_secs(60);
const DEBOUNCE_INTERVAL: Duration = Duration::from_millis(2000);
const MAX_DEBOUNCE_INTERVAL: Duration = Duration::from_millis(30_000);
const COMPLETED_FILE_CHANGE: u32 =
    libc::IN_CLOSE_WRITE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO;
const DIRECTORY_CHANGE: u32 =
    libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO;
const WATCH_MASK: u32 = libc::IN_CLOSE_WRITE
    | libc::IN_CREATE
    | libc::IN_DELETE
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO
    | libc::IN_DELETE_SELF
    | libc::IN_MOVE_SELF;

bitflags! {
    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
    struct WatchRole: u8 {
        const BASE_DIR = 1 << 0;
        const THEME_ROOT = 1 << 1;
        const ICON_DIR = 1 << 2;
        const SETTINGS_DIR = 1 << 3;
    }
}

#[derive(Default)]
struct WatchEntry {
    roles: WatchRole,
    settings_files: HashSet<String>,
}

fn is_icon_file(name: &str) -> bool {
    name.ends_with(".svg") || name.ends_with(".png")
}

fn millis_until(deadline: Instant, now: Instant) -> i32 {
    if now >= deadline {
        return 0;
    }
    let remaining = deadline.saturating_duration_since(now);
    let ms = remaining.as_millis();
    let ceil_ms = if !remaining.subsec_nanos().is_multiple_of(1_000_000) {
        ms + 1
    } else {
        ms
    };
    ceil_ms.min(i32::MAX as u128) as i32
}

pub struct IconThemePollSource {
    fd: OwnedFd,
    change_callback: Option<Box<dyn FnMut() + Send>>,
    watches: HashMap<i32, WatchEntry>,
    next_check: Instant,
    debounce_until: Instant,
    first_pending_at: Instant,
    content_pending: bool,
    metadata_pending: bool,
}

impl IconThemePollSource {
    pub fn new() -> io::Result<Self> {
        let raw_fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if raw_fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let now = Instant::now();
        let mut source = Self {
            fd: unsafe { OwnedFd::from_raw_fd(raw_fd) },
            change_callback: None,
            watches: HashMap::new(),
            next_check: now + CHECK_INTERVAL,
            debounce_until: now,
            first_pending_at: now,
            content_pending: false,
            metadata_pending: false,
        };
        source.reset_watches();
        Ok(source)
    }

    pub fn set_change_callback(&mut self, callback: impl FnMut() + Send + 'static) {
        self.change_callback = Some(Box::new(callback));
    }

    pub fn poll_timeout_ms(&self) -> i32 {
        let now = Instant::now();
        let mut timeout = millis_until(self.next_check, now);
        if self.content_pending || self.metadata_pending {
            timeout = timeout.min(millis_until(self.debounce_until, now));
        }
        timeout
    }

    pub fn dispatch(&mut self, readable: bool) -> io::Result<bool> {
        if readable {
            self.drain_events()?;
        }
        let mut notified = false;
        let mut now = Instant::now();
        if (self.content_pending || self.metadata_pending) && now >= self.debounce_until {
            notified |= self.apply_pending_change();
            now = Instant::now();
        }
        if now >= self.next_check {
            self.next_check = now + CHECK_INTERVAL;
            if IconResolver::check_theme_changed() {
                self.reset_watches();
                if let Some(cb) = self.change_callback.as_mut() {
                    cb();
                }
                notified = true;
            }
        }
        Ok(notified)
    }

    fn reset_watches(&mut self) {
        let fd = self.fd.as_raw_fd();
        for wd in self.watches.keys() {
            unsafe {
                libc::inotify_rm_watch(fd, *wd);
            }
        }
        self.watches.clear();

        let mut desired: HashMap<String, WatchEntry> = HashMap::new();
        let paths = IconResolver::theme_watch_paths();
        for path in paths.base_dirs {
            desired.entry(path).or_default().roles |= WatchRole::BASE_DIR;
        }
        for path in paths.theme_roots {
            desired.entry(path).or_default().roles |= WatchRole::THEME_ROOT;
        }
        for path in paths.icon_dirs {
            desired.entry(path).or_default().roles |= WatchRole::ICON_DIR;
        }
        for path in paths.settings_files {
            let p = Path::new(&path);
            if let (Some(parent), Some(file_name)) = (
                p.parent().and_then(|d| d.to_str()),
                p.file_name().and_then(|f| f.to_str()),
            ) {
                let entry = desired.entry(parent.to_string()).or_default();
                entry.roles |= WatchRole::SETTINGS_DIR;
                entry.settings_files.insert(file_name.to_string());
            }
        }

        for (path, watch) in desired {
            if !Path::new(&path).is_dir() {
                continue;
            }
            let Ok(c_path) = CString::new(path.as_bytes()) else {
                continue;
            };
            let wd = unsafe { libc::inotify_add_watch(fd, c_path.as_ptr(), WATCH_MASK) };
            if wd >= 0 {
                let active = self.watches.entry(wd).or_default();
                active.roles |= watch.roles;
                active.settings_files.extend(watch.settings_files);
            }
        }
    }

    fn queue_change(&mut self, content: bool, metadata: bool) {
        let now = Instant::now();
        if !self.content_pending && !self.metadata_pending {
            self.first_pending_at = now;
        }
        self.content_pending |= content;
        self.metadata_pending |= metadata;
        self.debounce_until =
            (now + DEBOUNCE_INTERVAL).min(self.first_pending_at + MAX_DEBOUNCE_INTERVAL);
    }

    fn drain_events(&mut self) -> io::Result<()> {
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
                let name = if event.len > 0 {
                    bytes
                        .get(
                            size_of::<libc::inotify_event>()
                                ..size_of::<libc::inotify_event>() + event.len as usize,
                        )
                        .and_then(|slice| CStr::from_bytes_until_nul(slice).ok())
                        .and_then(|s| s.to_str().ok())
                        .unwrap_or("")
                } else {
                    ""
                };
                self.handle_event(event.wd, event.mask, name);
                bytes = bytes
                    .get(size_of::<libc::inotify_event>() + event.len as usize..)
                    .unwrap_or_default();
            }
        }
        Ok(())
    }

    fn handle_event(&mut self, wd: i32, mask: u32, name: &str) {
        if (mask & libc::IN_Q_OVERFLOW) != 0 {
            self.queue_change(true, true);
            return;
        }
        let Some(watch) = self.watches.get(&wd) else {
            return;
        };
        let completed_file_change = (mask & COMPLETED_FILE_CHANGE) != 0;
        let directory_change = (mask & libc::IN_ISDIR) != 0 && (mask & DIRECTORY_CHANGE) != 0;
        let mut content = false;
        let mut metadata = (mask & (libc::IN_DELETE_SELF | libc::IN_MOVE_SELF)) != 0;

        if watch.roles.contains(WatchRole::SETTINGS_DIR)
            && completed_file_change
            && watch.settings_files.contains(name)
        {
            metadata = true;
        }
        if watch.roles.contains(WatchRole::BASE_DIR) && directory_change {
            metadata = true;
        }
        if watch.roles.contains(WatchRole::THEME_ROOT)
            && completed_file_change
            && name == "index.theme"
        {
            metadata = true;
        }
        if watch.roles.contains(WatchRole::ICON_DIR)
            && ((completed_file_change && is_icon_file(name))
                || (watch.roles.contains(WatchRole::THEME_ROOT) && directory_change))
        {
            content = true;
        }
        if content || metadata {
            self.queue_change(content, metadata);
        }
    }

    fn apply_pending_change(&mut self) -> bool {
        let had_content = std::mem::take(&mut self.content_pending);
        let had_metadata = std::mem::take(&mut self.metadata_pending);
        let changed = if had_content {
            IconResolver::invalidate_theme_content();
            true
        } else if had_metadata {
            IconResolver::check_theme_plan_changed()
        } else {
            false
        };
        self.reset_watches();
        if changed {
            if let Some(cb) = self.change_callback.as_mut() {
                cb();
            }
        }
        changed
    }
}

impl AsFd for IconThemePollSource {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initializes_inotify_watch_and_debounces_events() {
        let mut source = IconThemePollSource::new().expect("poll source");
        assert!(source.as_fd().as_raw_fd() >= 0);
        assert!(source.poll_timeout_ms() > 0);
        source.queue_change(true, false);
        assert!(source.poll_timeout_ms() <= 2000);
        assert!(!source.dispatch(false).expect("dispatch"));
    }
}
