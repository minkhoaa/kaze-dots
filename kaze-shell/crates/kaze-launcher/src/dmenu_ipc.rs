use crate::dmenu_stdin_provider::DmenuStdinProvider;
use kaze_core::core::poll_source::{PollFd, PollSource};
use std::{
    fs,
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{FileTypeExt, MetadataExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const MAX_FRAME: usize = 16 * 1024 * 1024;
const MAX_SESSIONS: usize = 8;
const IO_BUDGET: usize = 128 * 1024;

pub struct DmenuRequest {
    pub token: u64,
    pub prompt: String,
    pub provider: DmenuStdinProvider,
}

enum State {
    Reading(Vec<u8>),
    Choosing,
    Writing { bytes: Vec<u8>, sent: usize },
}

struct Session {
    stream: UnixStream,
    token: u64,
    state: State,
    deadline: Instant,
    hard_deadline: Instant,
}

pub struct DmenuIpc {
    listener: UnixListener,
    path: PathBuf,
    identity: (u64, u64),
    sessions: Vec<Session>,
    requests: Vec<DmenuRequest>,
    next_id: u64,
}

impl DmenuIpc {
    pub fn bind(path: &Path) -> io::Result<Self> {
        if let Ok(metadata) = fs::symlink_metadata(path) {
            if !metadata.file_type().is_socket() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "dmenu socket path is not a socket",
                ));
            }
            match UnixStream::connect(path) {
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        "dmenu socket is already in use",
                    ));
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                    ) =>
                {
                    let _ = fs::remove_file(path);
                }
                Err(error) => return Err(error),
            }
        }
        let listener = UnixListener::bind(path)?;
        let setup = (|| {
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
            listener.set_nonblocking(true)?;
            fs::symlink_metadata(path)
        })();
        let meta = setup.inspect_err(|_| {
            let _ = fs::remove_file(path);
        })?;
        Ok(Self {
            listener,
            path: path.into(),
            identity: (meta.dev(), meta.ino()),
            sessions: Vec::new(),
            requests: Vec::new(),
            next_id: 1,
        })
    }

    pub fn take_requests(&mut self) -> Vec<DmenuRequest> {
        std::mem::take(&mut self.requests)
    }

    pub fn complete(&mut self, token: u64, selection: Option<&str>) -> bool {
        let Some(index) = self
            .sessions
            .iter()
            .position(|s| s.token == token && matches!(s.state, State::Choosing))
        else {
            return false;
        };
        self.requests.retain(|request| request.token != token);
        if let Some(selection) = selection.filter(|s| s.len() < MAX_FRAME) {
            let mut bytes = Vec::from(selection.as_bytes());
            bytes.push(b'\n');
            self.sessions[index].state = State::Writing { bytes, sent: 0 };
            self.sessions[index].deadline = Instant::now() + Duration::from_secs(2);
        } else {
            self.sessions.swap_remove(index);
        }
        true
    }

    fn accept(&mut self, now: Instant) {
        for _ in 0..MAX_SESSIONS {
            let Ok((stream, _)) = self.listener.accept() else {
                break;
            };
            if self.sessions.len() == MAX_SESSIONS || stream.set_nonblocking(true).is_err() {
                continue;
            }
            self.sessions.push(Session {
                stream,
                token: self.next_id,
                state: State::Reading(Vec::new()),
                deadline: now + Duration::from_millis(500),
                hard_deadline: now + Duration::from_secs(4),
            });
            self.next_id = self.next_id.wrapping_add(1);
        }
    }
}

impl PollSource for DmenuIpc {
    fn append_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        fds.push(PollFd {
            fd: self.listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        fds.extend(self.sessions.iter().map(|s| PollFd {
            fd: s.stream.as_raw_fd(),
            events: match s.state {
                State::Reading(_) => libc::POLLIN,
                State::Choosing => 0,
                State::Writing { .. } => libc::POLLOUT,
            },
            revents: 0,
        }));
    }

    fn poll_timeout_ms(&self) -> i32 {
        let now = Instant::now();
        self.sessions
            .iter()
            .filter(|s| !matches!(s.state, State::Choosing))
            .map(|s| {
                s.deadline
                    .saturating_duration_since(now)
                    .as_micros()
                    .div_ceil(1000) as i32
            })
            .min()
            .unwrap_or(-1)
    }

    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        let now = Instant::now();
        let mut latest_new_choosing: Option<u64> = None;
        let mut at = start + 1;
        self.sessions.retain_mut(|s| {
            let ready = fds
                .get(at)
                .filter(|fd| fd.fd == s.stream.as_raw_fd())
                .map_or(0, |fd| fd.revents);
            at += 1;
            match &mut s.state {
                State::Choosing => {
                    let keep = ready & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) == 0;
                    if !keep {
                        self.requests.retain(|request| request.token != s.token);
                    }
                    keep
                }
                State::Reading(frame) => {
                    if ready != 0 {
                        let mut buf = [0; 8192];
                        for _ in 0..IO_BUDGET / buf.len() {
                            match s.stream.read(&mut buf) {
                                Ok(0) => {
                                    if frame.is_empty() {
                                        return false;
                                    }
                                    let Ok(text) = std::str::from_utf8(frame) else {
                                        return false;
                                    };
                                    let (prompt, lines) =
                                        text.split_once('\n').unwrap_or(("", text));
                                    let provider = DmenuStdinProvider::new(
                                        format!("dmenu.stdin.{}", s.token),
                                        lines,
                                    );
                                    self.requests.push(DmenuRequest {
                                        token: s.token,
                                        prompt: prompt.trim_end_matches('\r').into(),
                                        provider,
                                    });
                                    s.state = State::Choosing;
                                    latest_new_choosing = Some(s.token);
                                    return true;
                                }
                                Ok(n) if frame.len() + n <= MAX_FRAME => {
                                    frame.extend_from_slice(&buf[..n]);
                                    s.deadline = s.hard_deadline.min(now + Duration::from_secs(1));
                                }
                                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                                _ => return false,
                            }
                        }
                    }
                    now < s.deadline
                }
                State::Writing { bytes, sent } => {
                    if ready != 0 {
                        let end = (*sent + IO_BUDGET).min(bytes.len());
                        match s.stream.write(&bytes[*sent..end]) {
                            Ok(0) => return false,
                            Ok(n) => *sent += n,
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                                ) => {}
                            Err(_) => return false,
                        }
                    }
                    *sent < bytes.len() && now < s.deadline
                }
            }
        });
        if let Some(newest_token) = latest_new_choosing {
            self.sessions
                .retain(|s| !matches!(s.state, State::Choosing) || s.token == newest_token);
            self.requests.retain(|req| req.token == newest_token);
        }
        if fds
            .get(start)
            .is_some_and(|fd| fd.revents & libc::POLLIN != 0)
        {
            self.accept(now);
        }
    }
}

impl Drop for DmenuIpc {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.path).is_ok_and(|m| (m.dev(), m.ino()) == self.identity) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_unlinks_stale_socket_and_rejects_live_listener_or_regular_file() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("dmenu.sock");

        fs::write(&path, b"keep")?;
        assert!(DmenuIpc::bind(&path).is_err());
        assert_eq!(fs::read(&path)?, b"keep");
        fs::remove_file(&path)?;

        drop(UnixListener::bind(&path)?);
        assert!(fs::symlink_metadata(&path).is_ok());
        let listener = DmenuIpc::bind(&path)?;
        assert!(DmenuIpc::bind(&path).is_err());
        drop(listener);
        assert!(!path.exists());
        Ok(())
    }
}
