use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use kaze_core::core::poll_source::{readable, PollFd, PollSource};

pub trait LoopHooks {
    fn before_poll(&mut self) {}
    fn after_dispatch(&mut self) {}
}

struct ShutdownState {
    requested: Arc<AtomicBool>,
    wake: io::Result<OwnedFd>,
}

#[derive(Clone)]
pub struct ShutdownTrigger(Arc<ShutdownState>);

impl ShutdownTrigger {
    pub fn request_shutdown(&self) {
        self.0.requested.store(true, Ordering::Release);
        if let Ok(fd) = &self.0.wake {
            if let Err(err) = eventfd_io(|| unsafe { libc::eventfd_write(fd.as_raw_fd(), 1) }) {
                eprintln!("kaze-shell: failed to wake main loop: {err}");
            }
        }
    }
}

fn eventfd_io(mut operation: impl FnMut() -> i32) -> io::Result<()> {
    while operation() != 0 {
        let err = io::Error::last_os_error();
        match err.kind() {
            io::ErrorKind::Interrupted => continue,
            io::ErrorKind::WouldBlock => break,
            _ => return Err(err),
        }
    }
    Ok(())
}

pub struct MainLoop {
    sources: Vec<Box<dyn PollSource>>,
    shutdown: ShutdownTrigger,
}

impl MainLoop {
    pub fn new(sources: Vec<Box<dyn PollSource>>) -> Self {
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        let wake = if fd < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(unsafe { OwnedFd::from_raw_fd(fd) })
        };
        Self {
            sources,
            shutdown: ShutdownTrigger(Arc::new(ShutdownState {
                requested: Arc::new(AtomicBool::new(false)),
                wake,
            })),
        }
    }

    pub(crate) fn shutdown_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.shutdown.0.requested)
    }

    pub fn shutdown_trigger(&self) -> ShutdownTrigger {
        self.shutdown.clone()
    }

    pub fn wake_shutdown(&self) {
        self.shutdown.request_shutdown();
    }

    pub fn request_shutdown(&self) {
        self.wake_shutdown();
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
        let shutdown = &self.shutdown.0;
        let wake_fd = shutdown
            .wake
            .as_ref()
            .map_err(|err| io::Error::new(err.kind(), format!("shutdown eventfd: {err}")))?
            .as_raw_fd();
        let mut deadlines: Vec<Option<Instant>> =
            vec![None; self.sources.len() + usize::from(extra.is_some())];
        while !shutdown.requested.load(Ordering::Acquire) {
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
            fds.push(readable(wake_fd));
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
            if fds.pop().is_some_and(|fd| fd.revents & libc::POLLIN != 0) {
                let mut count = 0;
                eventfd_io(|| unsafe { libc::eventfd_read(wake_fd, &mut count) })?;
            }
            if shutdown.requested.load(Ordering::Acquire) {
                break;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc;
    use std::thread;

    struct IdleSource {
        socket: UnixStream,
        prepared: Option<mpsc::Sender<()>>,
        resume: Option<mpsc::Receiver<()>>,
    }

    impl PollSource for IdleSource {
        fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
            fds.push(readable(self.socket.as_raw_fd()));
            if let Some(prepared) = self.prepared.take() {
                prepared.send(()).expect("notify requester");
            }
            if let Some(resume) = self.resume.take() {
                resume.recv().expect("shutdown before poll");
            }
        }

        fn dispatch(&mut self, _: &[PollFd], _: usize) {
            panic!("idle socket dispatched instead of shutdown");
        }
    }

    fn check_shutdown(before_poll: bool) -> io::Result<()> {
        let (socket, peer) = UnixStream::pair()?;
        let (prepared, ready) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let (finished, exit) = mpsc::channel();
        let source = IdleSource {
            socket,
            prepared: Some(prepared),
            resume: before_poll.then_some(wait),
        };
        assert_eq!(source.poll_timeout_ms(), -1);
        let mut main_loop = MainLoop::new(vec![Box::new(source)]);
        let trigger = main_loop.shutdown_trigger();
        let requester = thread::spawn(move || {
            ready.recv().expect("loop prepared");
            if !before_poll {
                thread::sleep(Duration::from_millis(20));
            }
            let start = Instant::now();
            trigger.request_shutdown();
            if before_poll {
                resume.send(()).expect("release loop into poll");
            }
            let result = exit.recv_timeout(Duration::from_millis(200));
            drop(peer);
            result.expect("shutdown did not wake poll") - start
        });
        main_loop.run()?;
        let _ = finished.send(Instant::now());
        assert!(requester.join().expect("requester") < Duration::from_millis(200));
        Ok(())
    }

    #[test]
    fn shutdown_wakes_indefinite_poll() -> io::Result<()> {
        check_shutdown(false)
    }

    #[test]
    fn shutdown_between_flag_check_and_poll_is_not_lost() -> io::Result<()> {
        check_shutdown(true)
    }
}
