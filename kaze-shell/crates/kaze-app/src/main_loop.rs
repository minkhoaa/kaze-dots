use std::io;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use kaze_core::core::poll_source::{PollFd, PollSource};

pub trait LoopHooks {
    fn before_poll(&mut self) {}
    fn after_dispatch(&mut self) {}
}

pub struct MainLoop {
    sources: Vec<Box<dyn PollSource>>,
    shutdown: Arc<AtomicBool>,
}

impl MainLoop {
    pub fn new(sources: Vec<Box<dyn PollSource>>) -> Self {
        Self {
            sources,
            shutdown: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn shutdown_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.shutdown)
    }

    pub fn request_shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
    }

    pub fn run(&mut self) -> io::Result<()> {
        self.run_with_hooks(&mut ())
    }

    pub fn run_with_poll_source(&mut self, source: &mut dyn PollSource) -> io::Result<()> {
        self.run_inner(&mut (), Some(source))
    }

    pub fn run_with_hooks(&mut self, hooks: &mut impl LoopHooks) -> io::Result<()> {
        self.run_inner(hooks, None)
    }

    fn run_inner(
        &mut self,
        hooks: &mut impl LoopHooks,
        mut extra: Option<&mut dyn PollSource>,
    ) -> io::Result<()> {
        let mut deadlines: Vec<Option<Instant>> =
            vec![None; self.sources.len() + usize::from(extra.is_some())];
        while !self.shutdown.load(Ordering::Acquire) {
            hooks.before_poll();
            let now = Instant::now();
            for index in 0..deadlines.len() {
                let timeout = if index < self.sources.len() {
                    self.sources[index].poll_timeout_ms()
                } else {
                    extra.as_deref().map_or(-1, PollSource::poll_timeout_ms)
                };
                deadlines[index] = if timeout >= 0 {
                    let next = now + Duration::from_millis(timeout as u64);
                    Some(deadlines[index].map_or(next, |prev| prev.min(next)))
                } else {
                    None
                };
            }
            let mut fds: Vec<PollFd> = Vec::new();
            let mut ranges = Vec::with_capacity(deadlines.len());
            for source in &mut self.sources {
                let start = source.add_poll_fds(&mut fds);
                ranges.push((start, fds.len()));
            }
            if let Some(source) = extra.as_deref_mut() {
                let start = source.add_poll_fds(&mut fds);
                ranges.push((start, fds.len()));
            }
            let now = Instant::now();
            let timeout = deadlines
                .iter()
                .flatten()
                .map(|deadline| {
                    deadline
                        .saturating_duration_since(now)
                        .as_millis()
                        .min(i32::MAX as u128) as i32
                })
                .min()
                .unwrap_or(-1);
            let result =
                unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
            if result < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            let now = Instant::now();
            for index in 0..deadlines.len() {
                let (start, end) = ranges[index];
                let ready = fds[start.min(fds.len())..end.min(fds.len())]
                    .iter()
                    .any(|fd| fd.revents != 0);
                let due = deadlines[index].is_some_and(|deadline| deadline <= now);
                if ready || due {
                    let source: &mut dyn PollSource = if index < self.sources.len() {
                        self.sources[index].as_mut()
                    } else if let Some(source) = extra.as_deref_mut() {
                        source
                    } else {
                        continue;
                    };
                    source.dispatch(&fds, start);
                    deadlines[index] = match source.poll_timeout_ms() {
                        timeout if timeout >= 0 => {
                            Some(Instant::now() + Duration::from_millis(timeout as u64))
                        }
                        _ => None,
                    };
                }
            }
            hooks.after_dispatch();
        }
        Ok(())
    }
}

impl LoopHooks for () {}
