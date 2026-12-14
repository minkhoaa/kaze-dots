use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use kaze_ipc::ipc_client::{resolve_socket_path, validate_runtime_dir};

pub struct SingleInstanceLock {
    file: Option<File>,
    path: PathBuf,
}

impl SingleInstanceLock {
    pub fn new() -> Self {
        Self {
            file: None,
            path: resolve_socket_path()
                .map(|path| path.with_extension("lock"))
                .unwrap_or_default(),
        }
    }

    pub fn try_acquire(&mut self) -> io::Result<bool> {
        if self.file.is_some() {
            return Ok(true);
        }
        let directory = self.path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "no safe runtime directory available",
            )
        })?;
        validate_runtime_dir(directory)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&self.path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.uid() != unsafe { libc::geteuid() } {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unsafe instance lock file",
            ));
        }
        match file.try_lock() {
            Ok(()) => {
                self.file = Some(file);
                Ok(true)
            }
            Err(TryLockError::WouldBlock) => Ok(false),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    pub fn path(&self) -> &Path {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn lock_contention_release_and_reacquire() -> io::Result<()> {
        let dir = tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir()?;
        let path = dir.path().join("lock");
        let mut first = SingleInstanceLock {
            file: None,
            path: path.clone(),
        };
        let mut second = SingleInstanceLock { file: None, path };
        assert!(first.try_acquire()?);
        assert!(!second.try_acquire()?);
        first.release();
        assert!(second.try_acquire()?);
        Ok(())
    }

    #[test]
    fn rejects_missing_or_unsafe_runtime_directory_and_symlinked_lock() -> io::Result<()> {
        let mut lock = SingleInstanceLock {
            file: None,
            path: PathBuf::new(),
        };
        assert!(
            matches!(lock.try_acquire(), Err(error) if error.kind() == io::ErrorKind::NotFound)
        );

        let dir = tempfile::tempdir()?;
        lock.path = dir.path().join("lock");
        fs::set_permissions(dir.path(), Permissions::from_mode(0o755))?;
        assert!(
            matches!(lock.try_acquire(), Err(error) if error.kind() == io::ErrorKind::PermissionDenied)
        );
        assert!(!lock.path().exists());

        fs::set_permissions(dir.path(), Permissions::from_mode(0o700))?;
        let target = dir.path().join("target");
        fs::write(&target, b"keep")?;
        symlink(&target, lock.path())?;
        assert!(lock.try_acquire().is_err());
        assert_eq!(fs::read(target)?, b"keep");
        Ok(())
    }
}
