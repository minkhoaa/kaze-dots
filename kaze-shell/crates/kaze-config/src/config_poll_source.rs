use std::collections::{HashMap, HashSet};
use std::ffi::{CString, OsStr, OsString};
use std::io;
use std::mem::size_of;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::config_service::ConfigService;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum WatchKind {
    Config,
    Overrides,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum WatchFilter {
    Toml,
    Name(OsString),
}

pub(crate) type WatchPlan = HashMap<PathBuf, HashSet<(WatchKind, WatchFilter)>>;

#[derive(Debug)]
pub(crate) struct Inotify {
    fd: OwnedFd,
    filters: HashMap<libc::c_int, HashSet<(WatchKind, WatchFilter)>>,
}

impl Inotify {
    pub(crate) fn new() -> io::Result<Self> {
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
            filters: HashMap::new(),
        })
    }

    pub(crate) fn fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    pub(crate) fn update(&mut self, plan: WatchPlan) {
        let mut desired_filters: HashMap<_, HashSet<_>> = HashMap::new();
        for (path, filters) in plan {
            let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
                continue;
            };
            let mask = libc::IN_CLOSE_WRITE
                | libc::IN_MOVED_TO
                | libc::IN_CREATE
                | libc::IN_DELETE
                | libc::IN_MOVED_FROM
                | libc::IN_DELETE_SELF
                | libc::IN_MOVE_SELF
                | libc::IN_ONLYDIR;
            let wd = unsafe { libc::inotify_add_watch(self.fd(), c_path.as_ptr(), mask) };
            if wd >= 0 {
                desired_filters.entry(wd).or_default().extend(filters);
            }
        }
        for wd in self.filters.keys() {
            if !desired_filters.contains_key(wd) {
                unsafe { libc::inotify_rm_watch(self.fd(), *wd) };
            }
        }
        self.filters = desired_filters;
    }

    pub(crate) fn drain(&self) -> io::Result<(bool, bool)> {
        const MAX_DRAIN_READS: usize = 64;
        let mut config = false;
        let mut overrides = false;
        let mut buffer = [0_u8; 8192];
        let header = size_of::<libc::inotify_event>();
        for _ in 0..MAX_DRAIN_READS {
            let read = unsafe { libc::read(self.fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
            if read < 0 {
                let error = io::Error::last_os_error();
                match error.kind() {
                    io::ErrorKind::WouldBlock => break,
                    io::ErrorKind::Interrupted => continue,
                    _ => return Err(error),
                }
            }
            if read == 0 {
                break;
            }
            let mut bytes = &buffer[..read as usize];
            while bytes.len() >= header {
                let event = unsafe {
                    bytes
                        .as_ptr()
                        .cast::<libc::inotify_event>()
                        .read_unaligned()
                };
                let Some(size) = header.checked_add(event.len as usize) else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "inotify event overflow",
                    ));
                };
                if size > bytes.len() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "short inotify event",
                    ));
                }
                let name_bytes = &bytes[header..size];
                let name = OsStr::from_bytes(
                    name_bytes
                        .split(|byte| *byte == 0)
                        .next()
                        .unwrap_or_default(),
                );
                bytes = &bytes[size..];
                if event.mask & libc::IN_Q_OVERFLOW != 0 {
                    config = true;
                    overrides = true;
                }
                if let Some(filters) = self.filters.get(&event.wd) {
                    for (kind, filter) in filters {
                        let matching = event.mask & (libc::IN_DELETE_SELF | libc::IN_MOVE_SELF)
                            != 0
                            || match filter {
                                WatchFilter::Toml => {
                                    Path::new(name).extension() == Some(OsStr::new("toml"))
                                }
                                WatchFilter::Name(expected) => name == expected,
                            };
                        if matching {
                            match kind {
                                WatchKind::Config => config = true,
                                WatchKind::Overrides => overrides = true,
                            }
                        }
                    }
                }
            }
        }
        Ok((config, overrides))
    }
}

pub struct ConfigPollSource<'a> {
    config: &'a mut ConfigService,
}

impl<'a> ConfigPollSource<'a> {
    pub fn new(config: &'a mut ConfigService) -> Self {
        Self { config }
    }

    pub fn add_poll_fds(&self, fds: &mut Vec<libc::pollfd>) {
        if let Some(fd) = self.config.watch_fd() {
            fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
        }
    }

    pub fn dispatch(
        &mut self,
        fds: &[libc::pollfd],
        start_index: usize,
        now: Instant,
    ) -> io::Result<()> {
        if fds.get(start_index).is_some_and(|fd| {
            Some(fd.fd) == self.config.watch_fd() && fd.revents & libc::POLLIN != 0
        }) {
            self.config.check_reload(now)?;
        }
        self.config.dispatch_deadline(now);
        Ok(())
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.config.next_deadline()
    }
}
