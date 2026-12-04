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
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| OsString::from("/tmp"));
    let display = std::env::var_os("WAYLAND_DISPLAY")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| OsString::from("wayland-0"));
    let mut name = OsString::from("kaze-");
    name.push(display);
    name.push(".lock");
    PathBuf::from(runtime).join(name)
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
