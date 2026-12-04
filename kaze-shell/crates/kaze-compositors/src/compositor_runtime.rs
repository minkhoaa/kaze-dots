use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::unix_socket::{invalid, Socket};

pub const REQUEST_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyBoundary {
    Eof,
    Line,
    I3Frame,
}

pub struct EventStream {
    socket: Socket,
}

#[derive(Debug, Default)]
pub struct EventBatch<T> {
    pub messages: Vec<T>,
    pub closed: bool,
}

impl EventStream {
    pub fn connect(path: &Path, subscription: &[u8]) -> io::Result<Self> {
        Self::new(Socket::connect(path)?, subscription)
    }

    pub fn from_stream(stream: UnixStream, subscription: &[u8]) -> io::Result<Self> {
        Self::new(Socket::from_stream(stream)?, subscription)
    }

    fn new(mut socket: Socket, subscription: &[u8]) -> io::Result<Self> {
        socket.queue(subscription)?;
        Ok(Self { socket })
    }

    pub fn interests(&self) -> i16 {
        self.socket.interests()
    }

    pub fn dispatch<T>(
        &mut self,
        ready: i16,
        decode: impl FnOnce(&mut Vec<u8>) -> io::Result<Vec<T>>,
    ) -> io::Result<EventBatch<T>> {
        self.socket.dispatch(ready)?;
        let messages = decode(self.socket.buffer())?;
        Ok(EventBatch {
            messages,
            closed: self.socket.eof(),
        })
    }

    pub fn dispatch_lines(&mut self, ready: i16) -> io::Result<EventBatch<String>> {
        self.dispatch(ready, |bytes| Ok(crate::wire::lines(bytes)))
    }
}

impl AsFd for EventStream {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

pub trait LineProtocol: Default {
    const SUBSCRIBE: &'static [u8];
    fn receive(&mut self, line: &str)
        -> io::Result<crate::compositor_event_subscriptions::Changes>;
}

pub struct LineRuntime<S> {
    stream: Option<EventStream>,
    pub state: S,
}

impl<S: LineProtocol> LineRuntime<S> {
    pub fn connect(path: &Path) -> io::Result<Self> {
        Ok(Self {
            stream: Some(EventStream::connect(path, S::SUBSCRIBE)?),
            state: S::default(),
        })
    }

    pub fn from_stream(stream: UnixStream) -> io::Result<Self> {
        Ok(Self {
            stream: Some(EventStream::from_stream(stream, S::SUBSCRIBE)?),
            state: S::default(),
        })
    }

    pub fn poll_source(&self) -> Option<(BorrowedFd<'_>, i16)> {
        self.stream
            .as_ref()
            .map(|stream| (stream.as_fd(), stream.interests()))
    }

    pub fn dispatch(
        &mut self,
        ready: i16,
    ) -> io::Result<crate::compositor_event_subscriptions::Changes> {
        use crate::compositor_event_subscriptions::Changes;
        let Some(stream) = self.stream.as_mut() else {
            return Ok(Changes::empty());
        };
        let result = stream.dispatch_lines(ready).and_then(|batch| {
            let mut changes = Changes::empty();
            for line in batch.messages {
                changes |= self.state.receive(&line)?;
            }
            if batch.closed {
                self.clear();
                changes |= Changes::all();
            }
            Ok(changes)
        });
        if result.is_err() {
            self.clear();
        }
        result
    }

    pub fn clear(&mut self) {
        self.stream = None;
        self.state = S::default();
    }
}

pub struct Request {
    socket: Socket,
    deadline: Instant,
    boundary: ReplyBoundary,
}

impl Request {
    pub fn connect(
        path: &Path,
        bytes: &[u8],
        boundary: ReplyBoundary,
        half_close: bool,
    ) -> io::Result<Self> {
        Self::new(Socket::connect(path)?, bytes, boundary, half_close)
    }

    pub fn from_stream(
        stream: UnixStream,
        bytes: &[u8],
        boundary: ReplyBoundary,
        half_close: bool,
    ) -> io::Result<Self> {
        Self::new(Socket::from_stream(stream)?, bytes, boundary, half_close)
    }

    fn new(
        mut socket: Socket,
        bytes: &[u8],
        boundary: ReplyBoundary,
        half_close: bool,
    ) -> io::Result<Self> {
        socket.queue(bytes)?;
        if half_close {
            socket.finish_writing();
        }
        Ok(Self {
            socket,
            deadline: Instant::now() + REQUEST_TIMEOUT,
            boundary,
        })
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    pub fn interests(&self) -> i16 {
        self.socket.interests()
    }

    pub fn dispatch(&mut self, ready: i16, now: Instant) -> io::Result<Option<Vec<u8>>> {
        if now >= self.deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.socket.dispatch(ready)?;
        let eof = self.socket.eof();
        let bytes = self.socket.buffer();
        let end = match self.boundary {
            ReplyBoundary::Eof => eof.then_some(bytes.len()),
            ReplyBoundary::Line => bytes
                .iter()
                .position(|b| *b == b'\n')
                .map(|i| i + 1)
                .or_else(|| (eof && !bytes.is_empty()).then_some(bytes.len())),
            ReplyBoundary::I3Frame => crate::sway::sway_runtime::frame_size(bytes)?,
        };
        if let Some(end) = end {
            return Ok(Some(bytes.drain(..end).collect()));
        }
        if eof {
            return Err(invalid("truncated IPC response"));
        }
        Ok(None)
    }
}

impl AsFd for Request {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}
