use std::ffi::{CString, OsStr};
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::fd::IntoRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AtomicWriteFallback {
    #[default]
    None,
    ExistingFile,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AtomicWriteTarget {
    pub path: PathBuf,
    pub through_symlink: bool,
}

pub fn resolve_atomic_write_target(path: &Path) -> io::Result<AtomicWriteTarget> {
    if path.as_os_str().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty write target",
        ));
    }

    let mut target = path.to_path_buf();
    for hops in 0..=40 {
        match fs::symlink_metadata(&target) {
            Ok(metadata) if metadata.is_symlink() => {}
            Ok(_) => {
                return Ok(AtomicWriteTarget {
                    path: target,
                    through_symlink: hops != 0,
                });
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(AtomicWriteTarget {
                    path: target,
                    through_symlink: hops != 0,
                });
            }
            Err(error) => return Err(error),
        }

        if hops == 0 {
            match target.canonicalize() {
                Ok(path) => {
                    return Ok(AtomicWriteTarget {
                        path,
                        through_symlink: true,
                    })
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        let destination = fs::read_link(&target)?;
        target.pop();
        target.push(destination);
    }
    Err(io::Error::from_raw_os_error(libc::ELOOP))
}

pub fn write_text_file_atomic(
    path: &Path,
    content: &str,
    mode: Option<u32>,
    fallback: AtomicWriteFallback,
) -> io::Result<()> {
    let target = resolve_atomic_write_target(path)?.path;
    let Some(name) = target.file_name() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "write target has no filename",
        ));
    };
    let parent = match target.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent)?;

    let mode = mode.map(|mode| mode & 0o777).or_else(|| {
        fs::symlink_metadata(&target)
            .ok()
            .filter(|meta| meta.file_type().is_file())
            .map(|meta| meta.permissions().mode() & 0o777)
    });
    let bytes = content.as_bytes();
    let (temporary, file) = match create_staging_file(parent, name, mode.unwrap_or(0o666)) {
        Ok(result) => result,
        Err(error) => {
            if fallback == AtomicWriteFallback::ExistingFile
                && permission_failure(&error)
                && directory_prevents_replacement(parent)
            {
                return write_existing_file(&target, bytes);
            }
            return Err(error);
        }
    };

    let staged = (|| {
        if let Some(mode) = mode {
            file.set_permissions(Permissions::from_mode(mode))?;
        }
        finish_write(file, bytes)
    })();
    if let Err(error) = staged {
        let _ = fs::remove_file(temporary);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temporary, &target) {
        let _ = fs::remove_file(temporary);
        if fallback == AtomicWriteFallback::ExistingFile
            && (matches!(error.raw_os_error(), Some(libc::EBUSY | libc::EXDEV))
                || (permission_failure(&error) && directory_prevents_replacement(parent)))
        {
            return write_existing_file(&target, bytes);
        }
        return Err(error);
    }
    Ok(())
}

fn create_staging_file(
    parent: &Path,
    target_name: &OsStr,
    mode: u32,
) -> io::Result<(PathBuf, File)> {
    static NEXT_STAGING_ID: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .mode(mode)
        .custom_flags(libc::O_CLOEXEC);
    loop {
        let id = NEXT_STAGING_ID.fetch_add(1, Ordering::Relaxed);
        let name = format!(".kaze-tmp-{pid}-{id}");
        if OsStr::new(&name) == target_name {
            continue;
        }
        let path = parent.join(name);
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

fn permission_failure(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EACCES | libc::EROFS))
}

fn directory_prevents_replacement(parent: &Path) -> bool {
    let Ok(parent) = CString::new(parent.as_os_str().as_bytes()) else {
        return false;
    };
    let result = unsafe {
        libc::faccessat(
            libc::AT_FDCWD,
            parent.as_ptr(),
            libc::W_OK,
            libc::AT_EACCESS,
        )
    };
    result != 0 && permission_failure(&io::Error::last_os_error())
}

fn write_existing_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let file = OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "fallback target is not a regular file",
        ));
    }
    file.set_len(0)?;
    finish_write(file, bytes)
}

fn finish_write(mut file: File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()?;
    if unsafe { libc::close(file.into_raw_fd()) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::fs::{symlink, MetadataExt};
    use std::sync::Barrier;
    use std::thread;

    #[test]
    fn replaces_the_symlink_target_without_changing_open_readers() -> io::Result<()> {
        let sandbox = tempfile::tempdir()?;
        let parent = sandbox.path().join("dotfiles");
        fs::create_dir(&parent)?;
        let target = parent.join("settings.toml");
        let link = sandbox.path().join("settings.toml");
        fs::write(&target, "before")?;
        symlink("dotfiles/settings.toml", &link)?;
        let mut old_reader = File::open(&target)?;
        let old_inode = old_reader.metadata()?.ino();

        let resolved = resolve_atomic_write_target(&link)?;
        assert!(resolved.through_symlink);
        assert_eq!(resolved.path, target.canonicalize()?);
        write_text_file_atomic(&link, "after", Some(0o640), AtomicWriteFallback::None)?;

        let mut previous = String::new();
        old_reader.read_to_string(&mut previous)?;
        let metadata = fs::metadata(&target)?;
        assert_eq!(previous, "before");
        assert_eq!(fs::read_to_string(&link)?, "after");
        assert_eq!(fs::read_link(&link)?, Path::new("dotfiles/settings.toml"));
        assert_ne!(metadata.ino(), old_inode);
        assert_eq!(metadata.mode() & 0o777, 0o640);
        assert_eq!(fs::read_dir(&parent)?.count(), 1);
        Ok(())
    }

    #[test]
    fn creates_missing_target_without_replacing_any_links() -> io::Result<()> {
        let sandbox = tempfile::tempdir()?;
        let links = sandbox.path().join("links");
        fs::create_dir(&links)?;
        let first = sandbox.path().join("settings.toml");
        let second = links.join("inner.toml");
        symlink("links/inner.toml", &first)?;
        symlink("../data/settings.toml", &second)?;

        write_text_file_atomic(&first, "new", None, AtomicWriteFallback::None)?;

        assert_eq!(fs::read_link(&first)?, Path::new("links/inner.toml"));
        assert_eq!(fs::read_link(&second)?, Path::new("../data/settings.toml"));
        assert_eq!(
            fs::read_to_string(sandbox.path().join("data/settings.toml"))?,
            "new"
        );
        let cycle = links.join("loop");
        symlink("loop", &cycle)?;
        assert_eq!(
            resolve_atomic_write_target(&cycle)
                .err()
                .and_then(|err| err.raw_os_error()),
            Some(libc::ELOOP)
        );
        Ok(())
    }

    #[test]
    fn concurrent_writers_publish_complete_files_and_leave_no_staging_files() -> io::Result<()> {
        let sandbox = tempfile::tempdir()?;
        let target = sandbox.path().join("settings.toml");
        let ready = Barrier::new(2);
        let first = "first".repeat(16_384);
        let second = "second".repeat(16_384);
        let write = |content: &str| {
            ready.wait();
            write_text_file_atomic(&target, content, None, AtomicWriteFallback::None)
        };
        thread::scope(|threads| -> io::Result<()> {
            let a = threads.spawn(|| write(&first));
            let b = threads.spawn(|| write(&second));
            a.join().expect("first writer panicked")?;
            b.join().expect("second writer panicked")?;
            Ok(())
        })?;
        let persisted = fs::read_to_string(&target)?;
        assert!(persisted == first || persisted == second);
        assert_eq!(fs::read_dir(sandbox.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn failed_rename_leaves_directory_and_removes_staging_file() -> io::Result<()> {
        let sandbox = tempfile::tempdir()?;
        let target = sandbox.path().join("not-a-file");
        fs::create_dir(&target)?;
        let retained = target.join("retained");
        fs::write(&retained, "keep")?;

        assert!(
            write_text_file_atomic(&target, "new", None, AtomicWriteFallback::ExistingFile)
                .is_err()
        );
        assert_eq!(fs::read_to_string(retained)?, "keep");
        assert_eq!(fs::read_dir(sandbox.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn fallback_neither_creates_a_file_nor_follows_a_new_symlink() -> io::Result<()> {
        let sandbox = tempfile::tempdir()?;
        let file = sandbox.path().join("original");
        let missing = sandbox.path().join("missing");
        let link = sandbox.path().join("symlink");
        fs::write(&file, "old and longer")?;
        symlink(&file, &link)?;
        assert!(write_existing_file(&missing, b"unwanted").is_err());
        assert!(write_existing_file(&link, b"unwanted").is_err());
        assert!(!missing.exists());
        assert_eq!(fs::read_to_string(&file)?, "old and longer");

        let inode = fs::metadata(&file)?.ino();
        write_existing_file(&file, b"new")?;
        assert_eq!(fs::read_to_string(&file)?, "new");
        assert_eq!(fs::metadata(&file)?.ino(), inode);
        Ok(())
    }

    #[test]
    fn an_unwritable_parent_requires_explicit_fallback() -> io::Result<()> {
        if unsafe { libc::geteuid() } == 0 {
            return Ok(());
        }
        let sandbox = tempfile::tempdir()?;
        let parent = sandbox.path().join("protected");
        fs::create_dir(&parent)?;
        let target = parent.join("settings.toml");
        fs::write(&target, "before")?;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600))?;
        let inode = fs::metadata(&target)?.ino();
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o500))?;
        let strict = write_text_file_atomic(&target, "strict", None, AtomicWriteFallback::None);
        let soft = write_text_file_atomic(
            &target,
            "fallback",
            Some(0o644),
            AtomicWriteFallback::ExistingFile,
        );
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o700))?;
        assert!(strict.is_err());
        soft?;
        let metadata = fs::metadata(&target)?;
        assert_eq!(fs::read_to_string(&target)?, "fallback");
        assert_eq!(metadata.ino(), inode);
        assert_eq!(metadata.mode() & 0o777, 0o600);
        Ok(())
    }

    #[test]
    fn preserves_existing_file_mode_when_mode_is_none() -> io::Result<()> {
        let sandbox = tempfile::tempdir()?;
        let target = sandbox.path().join("secret.toml");
        fs::write(&target, "before")?;
        fs::set_permissions(&target, Permissions::from_mode(0o600))?;
        write_text_file_atomic(&target, "after", None, AtomicWriteFallback::None)?;
        assert_eq!(fs::read_to_string(&target)?, "after");
        assert_eq!(fs::symlink_metadata(&target)?.mode() & 0o777, 0o600);
        Ok(())
    }
}
