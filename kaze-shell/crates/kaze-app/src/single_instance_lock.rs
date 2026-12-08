use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io;
use std::os::fd::AsRawFd;
use std::path::PathBuf;

pub struct SingleInstanceLock {
    file: Option<std::fs::File>,
    path: PathBuf,
}

impl SingleInstanceLock {
    pub fn new() -> Self {
        Self {
            file: None,
            path: resolve_lock_path(),
        }
    }

    pub fn try_acquire(&mut self) -> io::Result<bool> {
        if self.file.is_some() {
            return Ok(true);
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&self.path)?;
        let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if result == 0 {
            self.file = Some(file);
            return Ok(true);
        }
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::WouldBlock {
            return Ok(false);
        }
        Err(error)
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn release(&mut self) {
        self.file.take();
    }
}

impl Default for SingleInstanceLock {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SingleInstanceLock {
    fn drop(&mut self) {
        self.release();
    }
}

fn resolve_lock_path() -> PathBuf {
    let runtime = kaze_ipc::ipc_client::runtime_dir_or_uid_fallback();
    let display = std::env::var("WAYLAND_DISPLAY")
        .ok()
        .filter(|value| !value.is_empty())
        .map(|value| kaze_ipc::ipc_client::sanitize_wayland_display(&value))
        .unwrap_or_else(|| "wayland-0".to_owned());
    let mut name = OsString::from("kaze-");
    name.push(display);
    name.push(".lock");
    runtime.join(name)
}

use std::os::unix::fs::OpenOptionsExt;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_contention_release_and_reacquire() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = dir.path().join("lock");
        let mut first = SingleInstanceLock {
            file: None,
            path: path.clone(),
        };
        let mut second = SingleInstanceLock { file: None, path };
        assert!(first.try_acquire().expect("first lock"));
        assert!(!second.try_acquire().expect("contended lock"));
        first.release();
        assert!(second.try_acquire().expect("released lock"));
    }
}
