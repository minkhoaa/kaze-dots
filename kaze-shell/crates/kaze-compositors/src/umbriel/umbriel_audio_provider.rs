use std::{
    io,
    os::fd::{AsFd, BorrowedFd},
    path::Path,
    time::{Duration, Instant},
};

use serde_json::json;

use crate::unix_socket::{invalid, Socket, WRITABLE};
use crate::wire;

const INTERVAL: Duration = Duration::from_nanos(16_666_667);
const TIMEOUT: Duration = Duration::from_millis(200);
const MAX_PACKET: usize = 4096;

pub struct AudioProvider {
    socket: Socket,
    next: Instant,
    pending: Option<Instant>,
    latest: Option<Vec<f32>>,
}

impl AudioProvider {
    pub fn connect(path: &Path, now: Instant) -> io::Result<Self> {
        Ok(Self {
            socket: Socket::connect(path)?,
            next: now,
            pending: None,
            latest: None,
        })
    }

    pub fn update(&mut self, bands: &[f32]) -> io::Result<()> {
        if bands.len() > MAX_PACKET || !bands.iter().all(|n| (0.0..=1.0).contains(n)) {
            return Err(invalid("invalid effect audio bands"));
        }
        self.latest = Some(bands.to_owned());
        Ok(())
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.pending
            .or_else(|| self.latest.as_ref().map(|_| self.next))
    }

    pub fn poll_source(&self) -> (BorrowedFd<'_>, i16) {
        (self.socket.as_fd(), self.socket.interests())
    }

    pub fn dispatch(&mut self, ready: i16, now: Instant) -> io::Result<()> {
        if self.pending.is_some_and(|deadline| now >= deadline) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.socket.dispatch(ready)?;
        if self.socket.eof() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let buffer = self.socket.buffer();
        if !buffer.is_empty() {
            if buffer.len() > MAX_PACKET || self.pending.is_none() {
                return Err(invalid("unexpected effect audio reply"));
            }
            if let Some(end) = buffer.iter().position(|b| *b == b'\n') {
                if end + 1 != buffer.len() || wire::json(buffer)? != json!({"ok": true}) {
                    return Err(invalid("invalid effect audio reply"));
                }
                buffer.clear();
                self.pending = None;
            }
        }
        if self.pending.is_none() && now >= self.next {
            if let Some(bands) = self.latest.take() {
                let message = format!(
                    "{}\n",
                    json!({"cmd": "effect-audio", "version": 2, "bands": bands})
                );
                if message.len() > MAX_PACKET {
                    return Err(invalid("effect audio packet too large"));
                }
                self.socket.queue(message.as_bytes())?;
                self.socket.dispatch(WRITABLE)?;
                self.pending = Some(now + TIMEOUT);
                self.next = now + INTERVAL;
            }
        }
        Ok(())
    }
}
