use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, RawFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::inotify::{Inotify, WatchDescriptor};
use super::log::Logger;
use super::poll_source::{readable, PollFd, PollSource};

pub type WatchId = u64;
pub type Callback = Box<dyn FnMut(&mut FileWatcher)>;

const LOG: Logger<'static> = Logger::new("file-watcher");
const WATCH_MASK: u32 =
    libc::IN_MODIFY | libc::IN_CLOSE_WRITE | libc::IN_CREATE | libc::IN_MOVED_TO;
const DEBOUNCE: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum WatchTrigger {
    #[default]
    Modified,
    WriteCompleted,
}

impl WatchTrigger {
    fn matches(self, mask: u32) -> bool {
        mask & match self {
            Self::Modified => WATCH_MASK,
            Self::WriteCompleted => libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO,
        } != 0
    }
}

struct Entry {
    filename: OsString,
    callback: Option<Callback>,
    dir_wd: WatchDescriptor,
    trigger: WatchTrigger,
    last_fired: Option<Instant>,
}

pub struct FileWatcher {
    inotify: Inotify,
    next_id: WatchId,
    watches: HashMap<WatchId, Entry>,
    ref_counts: HashMap<WatchDescriptor, usize>,
    directories: HashMap<PathBuf, WatchDescriptor>,
}

impl FileWatcher {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            inotify: Inotify::new()?,
            next_id: 1,
            watches: HashMap::new(),
            ref_counts: HashMap::new(),
            directories: HashMap::new(),
        })
    }

    pub fn watch(
        &mut self,
        path: &Path,
        mut callback: impl FnMut() + 'static,
        trigger: WatchTrigger,
    ) -> io::Result<WatchId> {
        self.watch_with(path, move |_| callback(), trigger)
    }

    pub fn watch_with(
        &mut self,
        path: &Path,
        callback: impl FnMut(&mut Self) + 'static,
        trigger: WatchTrigger,
    ) -> io::Result<WatchId> {
        let filename = path
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing filename"))?;
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let dir_wd = match self.directories.get(dir) {
            Some(&wd) => wd,
            None => {
                let wd = self.inotify.watch(dir, WATCH_MASK).inspect_err(|_| {
                    LOG.warn(format_args!(
                        "failed to watch directory '{}'",
                        dir.display()
                    ))
                })?;
                self.directories.insert(dir.to_owned(), wd);
                wd
            }
        };
        *self.ref_counts.entry(dir_wd).or_default() += 1;
        let id = self.next_id;
        self.next_id = id.checked_add(1).expect("watch ID space exhausted");
        self.watches.insert(
            id,
            Entry {
                filename: filename.to_owned(),
                callback: Some(Box::new(callback)),
                dir_wd,
                trigger,
                last_fired: None,
            },
        );
        LOG.debug(format_args!("watching '{}' (id {id})", path.display()));
        Ok(id)
    }

    pub fn unwatch(&mut self, id: WatchId) {
        let Some(entry) = self.watches.remove(&id) else {
            return;
        };
        LOG.debug(format_args!("unwatching id {id}"));
        if let Some(count) = self.ref_counts.get_mut(&entry.dir_wd) {
            *count -= 1;
            if *count == 0 {
                let _ = self.inotify.unwatch(entry.dir_wd);
                self.ref_counts.remove(&entry.dir_wd);
                self.directories.retain(|_, wd| *wd != entry.dir_wd);
            }
        }
    }

    pub fn dispatch(&mut self) -> io::Result<()> {
        let mut triggered = Vec::new();
        let mut seen = HashSet::new();
        self.inotify.drain(|event| {
            if event.mask & libc::IN_Q_OVERFLOW != 0 {
                for &id in self.watches.keys() {
                    if seen.insert(id) {
                        triggered.push(id);
                    }
                }
            } else if let Some(name) = event.name {
                for (&id, entry) in &self.watches {
                    if entry.dir_wd == event.wd
                        && entry.filename == name
                        && entry.trigger.matches(event.mask)
                        && seen.insert(id)
                    {
                        triggered.push(id);
                    }
                }
            }
        })?;

        let now = Instant::now();
        for id in triggered {
            let Some(entry) = self.watches.get_mut(&id) else {
                continue;
            };
            if entry
                .last_fired
                .is_some_and(|last| now.saturating_duration_since(last) < DEBOUNCE)
            {
                continue;
            }
            if let Some(mut callback) = entry.callback.take() {
                entry.last_fired = Some(now);
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(self)));
                if let Some(entry) = self.watches.get_mut(&id) {
                    entry.callback = Some(callback);
                }
                if let Err(panic) = result {
                    std::panic::resume_unwind(panic);
                }
            }
        }
        Ok(())
    }
}

impl AsFd for FileWatcher {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.inotify.as_fd()
    }
}

impl AsRawFd for FileWatcher {
    fn as_raw_fd(&self) -> RawFd {
        self.inotify.as_raw_fd()
    }
}

pub struct FileWatchPollSource<'a>(pub &'a mut FileWatcher);

impl PollSource for FileWatchPollSource<'_> {
    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        fds.push(readable(self.0.as_raw_fd()));
    }

    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        if fds
            .get(start)
            .is_some_and(|fd| fd.revents & libc::POLLIN != 0)
        {
            if let Err(error) = self.0.dispatch() {
                LOG.warn(format_args!("inotify dispatch failed: {error}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::fs::File;
    use std::io::Write;
    use std::rc::Rc;

    #[test]
    fn shares_directory_watch_debounces_and_filters_completed_writes() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("file");
        let mut watcher = FileWatcher::new()?;
        let modified = Rc::new(Cell::new(0));
        let completed = Rc::new(Cell::new(0));
        let count = modified.clone();
        let first = watcher.watch(
            &file,
            move || count.set(count.get() + 1),
            WatchTrigger::Modified,
        )?;
        let count = completed.clone();
        let second = watcher.watch(
            &file,
            move || count.set(count.get() + 1),
            WatchTrigger::WriteCompleted,
        )?;
        assert_eq!(watcher.directories.len(), 1);
        let mut writer = File::create(&file)?;
        writer.write_all(b"one")?;
        let mut source = FileWatchPollSource(&mut watcher);
        let mut fds = vec![readable(-1)];
        let start = source.add_poll_fds(&mut fds);
        assert_eq!(
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 0) },
            1
        );
        source.dispatch(&fds, start);
        assert_eq!((modified.get(), completed.get()), (1, 0));
        drop(writer);
        watcher.dispatch()?;
        assert_eq!((modified.get(), completed.get()), (1, 1));
        watcher.unwatch(first);
        assert_eq!(watcher.directories.len(), 1);
        let replacement = dir.path().join("replacement");
        std::fs::write(&replacement, "two")?;
        std::fs::rename(replacement, file)?;
        watcher.watches.get_mut(&second).expect("watch").last_fired =
            Some(Instant::now() - DEBOUNCE);
        watcher.dispatch()?;
        assert_eq!(completed.get(), 2);
        watcher.unwatch(second);
        assert!(watcher.directories.is_empty());
        Ok(())
    }

    #[test]
    fn callback_can_remove_itself() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("file");
        let mut watcher = FileWatcher::new()?;
        let id = Rc::new(Cell::new(0));
        let own_id = id.clone();
        id.set(watcher.watch_with(
            &file,
            move |watcher| watcher.unwatch(own_id.get()),
            WatchTrigger::Modified,
        )?);
        std::fs::write(file, "value")?;
        watcher.dispatch()?;
        assert!(watcher.watches.is_empty());
        Ok(())
    }
}
