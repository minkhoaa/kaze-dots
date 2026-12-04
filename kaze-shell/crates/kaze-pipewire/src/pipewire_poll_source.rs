use std::os::fd::RawFd;
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PollFd {
    pub fd: RawFd,
    pub events: u16,
    pub revents: u16,
}

impl PollFd {
    pub fn readable(fd: RawFd) -> Self {
        Self {
            fd,
            events: libc::POLLIN as u16,
            revents: 0,
        }
    }
}

#[derive(Debug, Default)]
pub struct PollPlan {
    pub fds: Vec<PollFd>,
    pub deadline: Option<Instant>,
}

impl PollPlan {
    pub fn timeout_ms(&self, now: Instant) -> i32 {
        self.deadline.map_or(-1, |deadline| {
            let remaining = deadline.saturating_duration_since(now).as_nanos();
            remaining.div_ceil(1_000_000).min(i32::MAX as u128) as i32
        })
    }
}

pub trait PipeWirePollSource {
    type Output;
    fn prepare(&mut self, now: Instant) -> PollPlan;
    fn dispatch(&mut self, now: Instant, fds: &[PollFd]) -> Self::Output;
}

pub struct PollAdapter<S, F> {
    pub source: S,
    pub receive: F,
    len: usize,
    deadline: Option<Instant>,
}

impl<S, F> PollAdapter<S, F> {
    pub fn new(source: S, receive: F) -> Self {
        Self {
            source,
            receive,
            len: 0,
            deadline: None,
        }
    }
}

impl<S, F> kaze_core::core::poll_source::PollSource for PollAdapter<S, F>
where
    S: PipeWirePollSource,
    F: FnMut(S::Output),
{
    fn append_poll_fds(&mut self, fds: &mut Vec<libc::pollfd>) {
        let plan = self.source.prepare(Instant::now());
        self.deadline = plan.deadline;
        self.len = plan.fds.len();
        fds.extend(plan.fds.into_iter().map(|fd| libc::pollfd {
            fd: fd.fd,
            events: fd.events as i16,
            revents: 0,
        }));
    }

    fn poll_timeout_ms(&self) -> i32 {
        PollPlan {
            fds: vec![],
            deadline: self.deadline,
        }
        .timeout_ms(Instant::now())
    }

    fn dispatch(&mut self, fds: &[libc::pollfd], start: usize) {
        let fds: Vec<_> = fds
            .get(start..start.saturating_add(self.len))
            .unwrap_or_default()
            .iter()
            .map(|fd| PollFd {
                fd: fd.fd,
                events: fd.events as u16,
                revents: fd.revents as u16,
            })
            .collect();
        (self.receive)(self.source.dispatch(Instant::now(), &fds));
    }
}

pub(crate) const RETRY_INITIAL: Duration = Duration::from_millis(250);
pub(crate) const RETRY_MAX: Duration = Duration::from_secs(5);

pub(crate) struct Backoff {
    delay: Duration,
    pub deadline: Option<Instant>,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            delay: RETRY_INITIAL,
            deadline: None,
        }
    }
}

impl Backoff {
    pub fn schedule(&mut self, now: Instant) {
        self.deadline = Some(now + self.delay);
        self.delay = (self.delay * 2).min(RETRY_MAX);
    }

    pub fn due(&self, now: Instant) -> bool {
        self.deadline.is_none_or(|deadline| now >= deadline)
    }
}
