use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use super::sway_event_handler::State;
use crate::compositor_event_subscriptions::Changes;
use crate::compositor_runtime::{EventStream, ReplyBoundary, Request};
use crate::unix_socket::{invalid, too_large, MAX_MESSAGE};

pub const RUN_COMMAND: u32 = 0;
pub const GET_WORKSPACES: u32 = 1;
pub const SUBSCRIBE: u32 = 2;
pub const GET_OUTPUTS: u32 = 3;
pub const GET_TREE: u32 = 4;
pub const GET_INPUTS: u32 = 100;
pub const WORKSPACE_EVENT: u32 = 0x8000_0000;
pub const OUTPUT_EVENT: u32 = 0x8000_0001;
pub const WINDOW_EVENT: u32 = 0x8000_0003;
pub const INPUT_EVENT: u32 = 0x8000_0015;
const EVENTS: &[u8] = br#"["workspace","window","input","output"]"#;
const MAGIC: &[u8] = b"i3-ipc";
const HEADER: usize = 14;

#[derive(Debug, PartialEq, Eq)]
pub struct Frame {
    pub kind: u32,
    pub payload: Vec<u8>,
}

pub fn socket_path() -> Option<PathBuf> {
    std::env::var_os("SWAYSOCK")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub fn frame(kind: u32, bytes: &[u8]) -> io::Result<Vec<u8>> {
    if bytes.len() > MAX_MESSAGE - HEADER {
        return Err(too_large());
    }
    let mut result = Vec::with_capacity(HEADER + bytes.len());
    result.extend_from_slice(MAGIC);
    result.extend_from_slice(&(bytes.len() as u32).to_ne_bytes());
    result.extend_from_slice(&kind.to_ne_bytes());
    result.extend_from_slice(bytes);
    Ok(result)
}

pub fn frame_size(bytes: &[u8]) -> io::Result<Option<usize>> {
    if bytes.len() < HEADER {
        return Ok(None);
    }
    if !bytes.starts_with(MAGIC) {
        return Err(invalid("invalid i3 IPC magic"));
    }
    let len = u32::from_ne_bytes(
        bytes[6..10]
            .try_into()
            .map_err(|_| invalid("invalid i3 IPC length"))?,
    ) as usize;
    if len > MAX_MESSAGE - HEADER {
        return Err(too_large());
    }
    Ok((bytes.len() >= HEADER + len).then_some(HEADER + len))
}

pub fn decode(bytes: &mut Vec<u8>) -> io::Result<Vec<Frame>> {
    let mut result = Vec::new();
    let mut offset = 0;
    while let Some(end) = frame_size(&bytes[offset..])? {
        let kind = u32::from_ne_bytes(
            bytes[offset + 10..offset + HEADER]
                .try_into()
                .map_err(|_| invalid("invalid i3 IPC type"))?,
        );
        result.push(Frame {
            kind,
            payload: bytes[offset + HEADER..offset + end].to_vec(),
        });
        offset += end;
    }
    bytes.drain(..offset);
    Ok(result)
}

pub fn request(path: &Path, kind: u32, bytes: &[u8]) -> io::Result<Request> {
    Request::connect(path, &frame(kind, bytes)?, ReplyBoundary::I3Frame, false)
}

pub struct Runtime {
    stream: Option<EventStream>,
    pub state: State,
}

impl Runtime {
    pub fn connect(path: &Path) -> io::Result<Self> {
        Ok(Self {
            stream: Some(EventStream::connect(path, &frame(SUBSCRIBE, EVENTS)?)?),
            state: State::default(),
        })
    }
    pub fn from_stream(stream: UnixStream) -> io::Result<Self> {
        Ok(Self {
            stream: Some(EventStream::from_stream(
                stream,
                &frame(SUBSCRIBE, EVENTS)?,
            )?),
            state: State::default(),
        })
    }
    pub fn poll_source(&self) -> Option<(BorrowedFd<'_>, i16)> {
        self.stream
            .as_ref()
            .map(|stream| (stream.as_fd(), stream.interests()))
    }
    pub fn dispatch(&mut self, ready: i16) -> io::Result<(Changes, Vec<u32>)> {
        let Some(stream) = self.stream.as_mut() else {
            return Ok((Changes::empty(), Vec::new()));
        };
        let result = stream.dispatch(ready, decode).and_then(|batch| {
            let mut result = (Changes::empty(), Vec::new());
            for frame in batch.messages {
                let (changes, queries) = self.state.message(frame)?;
                result.0 |= changes;
                for kind in queries {
                    if !result.1.contains(&kind) {
                        result.1.push(kind);
                    }
                }
            }
            if batch.closed {
                self.clear();
                result = (Changes::all(), Vec::new());
            }
            Ok(result)
        });
        if result.is_err() {
            self.clear();
        }
        result
    }
    pub fn clear(&mut self) {
        self.stream = None;
        self.state = State::default();
    }
}

pub(crate) fn quote(value: &str) -> Option<String> {
    crate::hyprland::hyprland_runtime::safe_argument(value)?;
    Some(format!(
        "\"{}\"",
        value.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}
