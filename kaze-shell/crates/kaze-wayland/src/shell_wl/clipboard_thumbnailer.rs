use std::{
    collections::VecDeque,
    io::{self, Cursor},
    os::{
        fd::{AsFd, BorrowedFd},
        unix::net::UnixStream,
    },
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Arc,
    },
};

use image::{ImageReader, Limits};

#[derive(Debug)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub fn make_thumbnail(data: &[u8], target_px: u32) -> Option<Thumbnail> {
    if target_px == 0 || target_px > 512 || data.len() > 32 * 1024 * 1024 {
        return None;
    }
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .ok()?
        .thumbnail(target_px, target_px)
        .into_rgba8();
    Some(Thumbnail {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

struct Cached {
    id: String,
    target_px: u32,
    image: Option<Arc<Thumbnail>>,
}

struct Job {
    id: String,
    target_px: u32,
    ready: UnixStream,
    result: Receiver<Option<Thumbnail>>,
    discarded: bool,
}

#[derive(Default)]
pub struct ClipboardThumbnailer {
    cache: VecDeque<Cached>,
    bytes: usize,
    jobs: Vec<Job>,
}

impl ClipboardThumbnailer {
    pub fn find(&self, id: &str, target_px: u32) -> Option<Option<&Arc<Thumbnail>>> {
        self.cache
            .iter()
            .find(|item| item.id == id && item.target_px == target_px)
            .map(|item| item.image.as_ref())
    }

    pub fn request(&mut self, id: String, target_px: u32, data: Arc<[u8]>) -> io::Result<bool> {
        if self.jobs.len() >= 2
            || self.find(&id, target_px).is_some()
            || self
                .jobs
                .iter()
                .any(|job| !job.discarded && job.id == id && job.target_px == target_px)
        {
            return Ok(false);
        }
        let (ready, finished) = UnixStream::pair()?;
        let (tx, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("clipboard-thumbnail".into())
            .spawn(move || {
                let _ = tx.send(make_thumbnail(&data, target_px));
                drop(finished);
            })?;
        self.jobs.push(Job {
            id,
            target_px,
            ready,
            result,
            discarded: false,
        });
        Ok(true)
    }

    pub fn pending_fds(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        self.jobs.iter().map(|job| job.ready.as_fd())
    }

    pub fn dispatch_ready(&mut self) -> bool {
        let mut changed = false;
        let mut index = 0;
        while index < self.jobs.len() {
            let result = match self.jobs[index].result.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => None,
                Err(TryRecvError::Empty) => {
                    index += 1;
                    continue;
                }
            };
            let job = self.jobs.swap_remove(index);
            if !job.discarded {
                self.insert(job.id, job.target_px, result);
                changed = true;
            }
        }
        changed
    }

    fn insert(&mut self, id: String, target_px: u32, image: Option<Thumbnail>) {
        let old = self
            .cache
            .iter()
            .position(|item| item.id == id && item.target_px == target_px)
            .and_then(|index| self.cache.remove(index));
        if let Some(item) = old {
            self.bytes -= item.image.map_or(0, |image| image.rgba.len());
        }
        let image = image
            .filter(|image| image.rgba.len() <= 4 * 1024 * 1024)
            .map(Arc::new);
        self.bytes += image.as_ref().map_or(0, |image| image.rgba.len());
        self.cache.push_front(Cached {
            id,
            target_px,
            image,
        });
        while self.cache.len() > 128 || self.bytes > 4 * 1024 * 1024 {
            if let Some(item) = self.cache.pop_back() {
                self.bytes -= item.image.map_or(0, |image| image.rgba.len());
            }
        }
    }

    pub fn clear(&mut self) {
        self.cache.clear();
        self.cache.shrink_to_fit();
        self.bytes = 0;
        for job in &mut self.jobs {
            job.discarded = true;
        }
        self.jobs.shrink_to_fit();
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsRawFd;

    use super::*;

    #[test]
    fn thumbnail_worker_notifies_the_loop_and_caches_failure() {
        let mut worker = ClipboardThumbnailer::default();
        assert!(worker
            .request("invalid".into(), 32, Arc::from(&b"not an image"[..]))
            .expect("spawn worker"));
        let fd = worker.pending_fds().next().expect("completion socket");
        let mut fd = libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        assert_eq!(unsafe { libc::poll(&mut fd, 1, 2000) }, 1);
        assert!(worker.dispatch_ready());
        assert!(matches!(worker.find("invalid", 32), Some(None)));
        assert!(worker.pending_fds().next().is_none());
    }
}
