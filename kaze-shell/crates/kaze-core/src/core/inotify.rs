use std::collections::HashSet;
use std::ffi::{CString, OsStr};
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub type WatchMask = u32;
pub type WatchDescriptor = i32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchEntry {
    pub wd: WatchDescriptor,
    pub path: PathBuf,
    pub mask: WatchMask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event<'a> {
    pub wd: WatchDescriptor,
    pub mask: WatchMask,
    pub cookie: u32,
    pub name: Option<&'a OsStr>,
}

pub struct Inotify {
    fd: OwnedFd,
    watches: HashSet<WatchDescriptor>,
}

impl Inotify {
    pub fn new() -> io::Result<Self> {
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            let error = io::Error::last_os_error();
            super::log::Logger::new("inotify").warn(format_args!("inotify_init1 failed: {error}"));
            return Err(error);
        }
        Ok(Self {
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
            watches: HashSet::new(),
        })
    }

    pub fn watch(&mut self, path: &Path, mask: WatchMask) -> io::Result<WatchDescriptor> {
        let raw = CString::new(path.as_os_str().as_bytes())?;
        let wd = unsafe { libc::inotify_add_watch(self.as_raw_fd(), raw.as_ptr(), mask) };
        if wd < 0 {
            let error = io::Error::last_os_error();
            super::log::Logger::new("inotify").warn(format_args!(
                "failed to watch directory '{}': {error}",
                path.display()
            ));
            return Err(error);
        }
        self.watches.insert(wd);
        Ok(wd)
    }

    pub fn unwatch(&mut self, wd: WatchDescriptor) -> io::Result<()> {
        self.watches.remove(&wd);
        if unsafe { libc::inotify_rm_watch(self.as_raw_fd(), wd) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn drain(&mut self, mut callback: impl FnMut(Event<'_>)) -> io::Result<()> {
        const MAX_DRAIN_READS: usize = 64;
        let mut buffer = [0u8; 4096];
        let header = std::mem::size_of::<libc::inotify_event>();
        for _ in 0..MAX_DRAIN_READS {
            let read =
                unsafe { libc::read(self.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
            if read == 0 {
                return Ok(());
            }
            if read < 0 {
                let error = io::Error::last_os_error();
                match error.kind() {
                    io::ErrorKind::Interrupted => continue,
                    io::ErrorKind::WouldBlock => return Ok(()),
                    _ => return Err(error),
                }
            }
            let mut bytes = &buffer[..read as usize];
            while bytes.len() >= header {
                let raw = unsafe {
                    bytes
                        .as_ptr()
                        .cast::<libc::inotify_event>()
                        .read_unaligned()
                };
                let Some(size) = header.checked_add(raw.len as usize) else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "inotify event overflow",
                    ));
                };
                let Some((event, remaining)) = bytes.split_at_checked(size) else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "truncated inotify event",
                    ));
                };
                if raw.mask & libc::IN_IGNORED != 0 {
                    self.watches.remove(&raw.wd);
                } else if raw.mask & libc::IN_Q_OVERFLOW != 0 || self.watches.contains(&raw.wd) {
                    let name = event
                        .get(header..)
                        .filter(|bytes| !bytes.is_empty())
                        .map(|name| {
                            let end = name
                                .iter()
                                .position(|&byte| byte == 0)
                                .unwrap_or(name.len());
                            OsStr::from_bytes(&name[..end])
                        });
                    callback(Event {
                        wd: raw.wd,
                        mask: raw.mask,
                        cookie: raw.cookie,
                        name,
                    });
                }
                bytes = remaining;
            }
            if !bytes.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "truncated inotify header",
                ));
            }
        }
        Ok(())
    }
}

impl AsFd for Inotify {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

impl AsRawFd for Inotify {
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_real_events_and_discards_removed_watches() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut inotify = Inotify::new()?;
        let wd = inotify.watch(dir.path(), libc::IN_CREATE | libc::IN_CLOSE_WRITE)?;
        let name = OsStr::from_bytes(b"file\xff");
        std::fs::write(dir.path().join(name), "data")?;
        let mut masks = 0;
        inotify.drain(|event| {
            assert_eq!(event.wd, wd);
            assert_eq!(event.name, Some(name));
            masks |= event.mask;
        })?;
        assert_eq!(masks, libc::IN_CREATE | libc::IN_CLOSE_WRITE);
        inotify.unwatch(wd)?;
        std::fs::write(dir.path().join("ignored"), "data")?;
        inotify.drain(|_| panic!("removed watch"))?;
        let flags = unsafe { libc::fcntl(inotify.as_raw_fd(), libc::F_GETFD) };
        assert_ne!(flags & libc::FD_CLOEXEC, 0);
        Ok(())
    }
}
