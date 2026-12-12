use std::ffi::CString;
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const REFRESH_INTERVAL: Duration = Duration::from_millis(200);
const SYSFS_FAILURE_RESCAN_THRESHOLD: u32 = 3;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LockKeysState {
    pub caps_lock: bool,
    pub num_lock: bool,
    pub scroll_lock: bool,
}

fn read_brightness(fd: &OwnedFd) -> Option<bool> {
    let mut buf = [0u8; 16];
    let n = unsafe { libc::pread(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
    if n <= 0 {
        return None;
    }
    let text = std::str::from_utf8(&buf[..n as usize]).ok()?;
    let trimmed = text.trim();
    let brightness = trimmed.parse::<i32>().ok()?;
    Some(brightness != 0)
}

fn open_read_only(path: &Path) -> Option<OwnedFd> {
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        None
    } else {
        Some(unsafe { OwnedFd::from_raw_fd(fd) })
    }
}

pub type LockKeysChangeCallback = Box<dyn FnMut(LockKeysState, LockKeysState) + Send>;
pub type FallbackStateProvider = Box<dyn FnMut() -> LockKeysState + Send>;

pub struct LockKeysService {
    leds_root: PathBuf,
    state: LockKeysState,
    has_state: bool,
    sysfs_discovered: bool,
    sysfs_read_failures: u32,
    next_refresh_at: Option<Instant>,
    change_callback: Option<LockKeysChangeCallback>,
    fallback_provider: Option<FallbackStateProvider>,
    wayland_state: Option<LockKeysState>,
    caps_lock_fds: Vec<OwnedFd>,
    num_lock_fds: Vec<OwnedFd>,
    scroll_lock_fds: Vec<OwnedFd>,
}

impl Default for LockKeysService {
    fn default() -> Self {
        Self::new(PathBuf::from("/sys/class/leds"))
    }
}

impl LockKeysService {
    pub fn new(leds_root: impl Into<PathBuf>) -> Self {
        Self {
            leds_root: leds_root.into(),
            state: LockKeysState::default(),
            has_state: false,
            sysfs_discovered: false,
            sysfs_read_failures: 0,
            next_refresh_at: None,
            change_callback: None,
            fallback_provider: None,
            wayland_state: None,
            caps_lock_fds: Vec::new(),
            num_lock_fds: Vec::new(),
            scroll_lock_fds: Vec::new(),
        }
    }

    pub fn state(&self) -> LockKeysState {
        self.state
    }

    pub fn set_change_callback(
        &mut self,
        callback: impl FnMut(LockKeysState, LockKeysState) + Send + 'static,
    ) {
        self.change_callback = Some(Box::new(callback));
    }

    pub fn set_fallback_provider(
        &mut self,
        provider: impl FnMut() -> LockKeysState + Send + 'static,
    ) {
        self.fallback_provider = Some(Box::new(provider));
    }

    pub fn update_wayland(&mut self, state: LockKeysState) -> bool {
        if self.wayland_state == Some(state) {
            return false;
        }
        self.wayland_state = Some(state);
        self.refresh_now();
        true
    }

    pub fn poll_timeout_ms(&self) -> i32 {
        let Some(next) = self.next_refresh_at else {
            return 0;
        };
        let now = Instant::now();
        if next <= now {
            return 0;
        }
        let remaining = next.saturating_duration_since(now);
        let millis = remaining.as_millis();
        let ceil_ms = if remaining.subsec_nanos() % 1_000_000 > 0 {
            millis + 1
        } else {
            millis
        };
        ceil_ms.min(i32::MAX as u128) as i32
    }

    pub fn dispatch_poll(&mut self) {
        if let Some(next) = self.next_refresh_at {
            if Instant::now() < next {
                return;
            }
        }
        self.refresh_now();
    }

    pub fn refresh_now(&mut self) {
        let previous = self.state;
        let had_state = self.has_state;

        self.state = self.read_current_state();
        self.has_state = true;
        self.next_refresh_at = Some(Instant::now() + REFRESH_INTERVAL);

        if had_state && previous != self.state {
            if let Some(callback) = self.change_callback.as_mut() {
                callback(previous, self.state);
            }
        }
    }

    pub fn rescan_and_refresh(&mut self) {
        self.sysfs_discovered = false;
        self.refresh_now();
    }

    fn read_current_state(&mut self) -> LockKeysState {
        if !self.sysfs_discovered {
            self.discover_sysfs_leds();
        }
        if let Some(sysfs_state) = self.read_cached_sysfs_state() {
            return sysfs_state;
        }
        self.fallback_provider
            .as_mut()
            .map(|provider| provider())
            .or(self.wayland_state)
            .unwrap_or_default()
    }

    fn read_cached_sysfs_state(&mut self) -> Option<LockKeysState> {
        if !self.has_cached_sysfs_leds() {
            return None;
        }
        let mut state = LockKeysState::default();
        let mut read_any = false;
        let mut had_failure = false;

        for fd in &self.caps_lock_fds {
            match read_brightness(fd) {
                Some(on) => {
                    read_any = true;
                    state.caps_lock |= on;
                }
                None => had_failure = true,
            }
        }
        for fd in &self.num_lock_fds {
            match read_brightness(fd) {
                Some(on) => {
                    read_any = true;
                    state.num_lock |= on;
                }
                None => had_failure = true,
            }
        }
        for fd in &self.scroll_lock_fds {
            match read_brightness(fd) {
                Some(on) => {
                    read_any = true;
                    state.scroll_lock |= on;
                }
                None => had_failure = true,
            }
        }

        if !read_any {
            self.sysfs_read_failures += 1;
            if self.sysfs_read_failures >= SYSFS_FAILURE_RESCAN_THRESHOLD {
                self.discover_sysfs_leds();
            }
            return None;
        }

        if had_failure {
            self.sysfs_read_failures += 1;
            if self.sysfs_read_failures >= SYSFS_FAILURE_RESCAN_THRESHOLD {
                self.discover_sysfs_leds();
            }
        } else {
            self.sysfs_read_failures = 0;
        }

        Some(state)
    }

    fn discover_sysfs_leds(&mut self) {
        self.caps_lock_fds.clear();
        self.num_lock_fds.clear();
        self.scroll_lock_fds.clear();
        self.sysfs_read_failures = 0;
        self.sysfs_discovered = true;

        let Ok(entries) = fs::read_dir(&self.leds_root) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            let Some((_, kind)) = name_str.split_once("::") else {
                continue;
            };
            let target = match kind {
                "capslock" => &mut self.caps_lock_fds,
                "numlock" => &mut self.num_lock_fds,
                "scrolllock" => &mut self.scroll_lock_fds,
                _ => continue,
            };
            let Some(fd) = open_read_only(&entry.path().join("brightness")) else {
                continue;
            };
            if read_brightness(&fd).is_some() {
                target.push(fd);
            }
        }
    }

    pub fn has_cached_sysfs_leds(&self) -> bool {
        !self.caps_lock_fds.is_empty()
            || !self.num_lock_fds.is_empty()
            || !self.scroll_lock_fds.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn wayland_tracks_three_locks_only_without_sysfs() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut service = LockKeysService::new(dir.path());
        let keys = LockKeysState {
            caps_lock: true,
            num_lock: true,
            scroll_lock: true,
        };
        assert!(service.update_wayland(keys));
        assert!(!service.update_wayland(keys));
        assert_eq!(service.state(), keys);
        let led = dir.path().join("input1::capslock");
        fs::create_dir(&led)?;
        fs::write(led.join("brightness"), "0")?;
        service.rescan_and_refresh();
        assert_eq!(service.state(), LockKeysState::default());
        fs::remove_dir_all(led)?;
        service.rescan_and_refresh();
        assert_eq!(service.state(), keys);
        Ok(())
    }

    #[test]
    fn reads_sysfs_led_brightness_and_emits_transitions() {
        let dir = tempfile::tempdir().expect("tempdir");
        let caps = dir.path().join("input0::capslock");
        let num = dir.path().join("input0::numlock");
        fs::create_dir_all(&caps).expect("caps");
        fs::create_dir_all(&num).expect("num");
        fs::write(caps.join("brightness"), "0\n").expect("caps0");
        fs::write(num.join("brightness"), "1\n").expect("num1");

        let events = Arc::new(Mutex::new(Vec::new()));
        let events_clone = Arc::clone(&events);
        let mut service = LockKeysService::new(dir.path());
        service.set_change_callback(move |prev, curr| {
            if let Ok(mut guard) = events_clone.lock() {
                guard.push((prev, curr));
            }
        });

        assert_eq!(service.poll_timeout_ms(), 0);
        service.refresh_now();
        assert_eq!(
            service.state(),
            LockKeysState {
                caps_lock: false,
                num_lock: true,
                scroll_lock: false,
            }
        );
        assert!(events.lock().expect("lock").is_empty());

        fs::write(caps.join("brightness"), "1\n").expect("caps1");
        service.refresh_now();
        assert!(service.state().caps_lock);
        assert_eq!(events.lock().expect("lock").len(), 1);
    }
}
