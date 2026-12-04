use crate::desktop_entry::{DesktopEntry, DesktopSources};
use std::collections::HashSet;
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const WATCH_MASK: u32 = libc::IN_CREATE
    | libc::IN_DELETE
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO
    | libc::IN_CLOSE_WRITE
    | libc::IN_DELETE_SELF
    | libc::IN_MOVE_SELF
    | libc::IN_ATTRIB
    | libc::IN_ONLYDIR;

type Signature = Vec<Option<(PathBuf, u64, u64, i64, i64)>>;

fn signature(sources: &DesktopSources) -> Signature {
    sources
        .application_dirs()
        .map(|dir| {
            let canonical = dir.canonicalize().ok()?;
            let metadata = fs::metadata(&canonical).ok()?;
            Some((
                canonical,
                metadata.dev(),
                metadata.ino(),
                metadata.mtime(),
                metadata.mtime_nsec(),
            ))
        })
        .collect()
}

pub struct DesktopEntryPollSource {
    fd: OwnedFd,
    watches: HashSet<i32>,
    sources: DesktopSources,
    language: String,
    signature: Signature,
    entries: Arc<[DesktopEntry]>,
    version: u64,
}

impl DesktopEntryPollSource {
    pub fn new(sources: DesktopSources, language: String) -> io::Result<Self> {
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut cache = Self {
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
            watches: HashSet::new(),
            signature: Vec::new(),
            sources,
            language,
            entries: Arc::new([]),
            version: 0,
        };
        cache.refresh();
        Ok(cache)
    }

    pub fn snapshot(&self) -> Arc<[DesktopEntry]> {
        Arc::clone(&self.entries)
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn set_language(&mut self, language: String) {
        if self.language != language {
            self.language = language;
            self.refresh();
        }
    }

    pub fn refresh_if_sources_changed(&mut self, sources: DesktopSources) -> bool {
        if self.sources == sources && signature(&sources) == self.signature {
            return false;
        }
        self.sources = sources;
        self.refresh();
        true
    }

    pub fn dispatch(&mut self) -> io::Result<bool> {
        let mut changed = false;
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
                if event.mask & libc::IN_IGNORED != 0 {
                    changed |= self.watches.remove(&event.wd);
                } else {
                    changed = true;
                }
                bytes = bytes
                    .get(size_of::<libc::inotify_event>() + event.len as usize..)
                    .unwrap_or_default();
            }
        }
        if changed {
            self.refresh();
        }
        Ok(changed)
    }

    fn refresh(&mut self) {
        let fd = self.fd.as_raw_fd();
        self.signature = signature(&self.sources);
        let mut watches = HashSet::new();
        let mut watch = |path: &Path| {
            if let Ok(path) = CString::new(path.as_os_str().as_bytes()) {
                let wd = unsafe { libc::inotify_add_watch(fd, path.as_ptr(), WATCH_MASK) };
                if wd >= 0 {
                    watches.insert(wd);
                }
            }
        };
        for dir in self.sources.application_dirs() {
            if let Some(parent) = dir
                .parent()
                .and_then(|p| p.ancestors().find(|a| a.is_dir()))
            {
                watch(parent);
            }
        }
        self.entries = self.sources.scan_directories(&self.language, watch).into();
        for wd in self.watches.difference(&watches) {
            unsafe {
                libc::inotify_rm_watch(fd, *wd);
            }
        }
        self.watches = watches;
        self.version += 1;
    }
}

impl AsFd for DesktopEntryPollSource {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refreshes_on_write_without_moving_old_snapshot() {
        let dir = tempfile::tempdir().expect("test directory");
        let apps = dir.path().join("applications");
        fs::create_dir(&apps).expect("applications directory");
        let file = apps.join("test.desktop");
        fs::write(&file, "[Desktop Entry]\nType=Application\nName=Before\n")
            .expect("initial entry");
        let sources = DesktopSources {
            user_data: Some(dir.path().into()),
            data_dirs: Vec::new(),
            desktops: String::new(),
        };
        let mut cache = DesktopEntryPollSource::new(sources, String::new())
            .expect("watch application directories");
        let old = cache.snapshot();
        assert!(!cache.dispatch().expect("no event"));
        fs::write(&file, "[Desktop Entry]\nType=Application\nName=After\n").expect("update entry");
        assert!(cache.dispatch().expect("read inotify events"));
        assert_eq!(cache.version(), 2);
        assert_eq!(old[0].name, "Before");
        assert_eq!(cache.snapshot()[0].name, "After");
    }
}
