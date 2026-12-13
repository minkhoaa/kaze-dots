use crate::dmenu_stdin_provider::DmenuStdinProvider;
use kaze_core::core::poll_source::{PollFd, PollSource};
use std::{
    fs,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{
            ffi::OsStrExt,
            fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const MAX_FRAME: usize = 16 * 1024 * 1024;
const MAX_SESSIONS: usize = 8;
const IO_BUDGET: usize = 128 * 1024;
const DIRECTORY_LOCK: &str = ".kaze-dmenu.lock";

pub(crate) fn peer_matches_euid(fd: RawFd) -> bool {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut len,
        )
    };
    rc == 0
        && len as usize == std::mem::size_of::<libc::ucred>()
        && cred.uid == unsafe { libc::geteuid() }
}

fn probe_socket_stale(path: &Path) -> io::Result<bool> {
    let bytes = path.as_os_str().as_bytes();
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    if bytes.len() >= addr.sun_path.len() || bytes.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "dmenu socket path too long",
        ));
    }
    for (dst, &src) in addr.sun_path.iter_mut().zip(bytes.iter()) {
        *dst = src as libc::c_char;
    }
    let fd = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            0,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    loop {
        let rc = unsafe {
            libc::connect(
                fd.as_raw_fd(),
                (&raw const addr).cast(),
                std::mem::size_of_val(&addr) as libc::socklen_t,
            )
        };
        if rc == 0 {
            return Ok(false);
        }
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return match error.kind() {
            io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound => Ok(true),
            io::ErrorKind::WouldBlock => Ok(false),
            _ if error.raw_os_error() == Some(libc::EINPROGRESS) => Ok(false),
            _ => Err(error),
        };
    }
}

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
    poll_session_fds: usize,
}

fn lock_socket_directory(path: &Path) -> io::Result<fs::File> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let uid = unsafe { libc::geteuid() };
    let directory = fs::symlink_metadata(parent.components().as_path())?;
    if !directory.is_dir() || directory.uid() != uid || directory.mode() & 0o022 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe dmenu socket directory",
        ));
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(parent.join(DIRECTORY_LOCK))?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.uid() != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe dmenu directory lock file",
        ));
    }
    file.try_lock().map_err(io::Error::from)?;
    Ok(file)
}

fn remove_socket_if_matches(path: &Path, expected: (u64, u64)) {
    if fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.file_type().is_socket() && (meta.dev(), meta.ino()) == expected)
    {
        let _ = fs::remove_file(path);
    }
}

impl DmenuIpc {
    pub fn bind(path: &Path) -> io::Result<Self> {
        let _lock = lock_socket_directory(path)?;
        if let Ok(metadata) = fs::symlink_metadata(path) {
            if !metadata.file_type().is_socket() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "dmenu socket path is not a socket",
                ));
            }
            if !probe_socket_stale(path)? {
                return Err(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    "dmenu socket is already in use",
                ));
            }
            remove_socket_if_matches(path, (metadata.dev(), metadata.ino()));
        }
        let listener = UnixListener::bind(path)?;
        let mut bound_identity = None;
        let setup = (|| {
            let before = fs::symlink_metadata(path)?;
            if !before.file_type().is_socket() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "bound dmenu path is not a socket",
                ));
            }
            bound_identity = Some((before.dev(), before.ino()));
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
            listener.set_nonblocking(true)?;
            let meta = fs::symlink_metadata(path)?;
            if !meta.file_type().is_socket()
                || (meta.dev(), meta.ino()) != (before.dev(), before.ino())
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "dmenu socket replaced during setup",
                ));
            }
            Ok(meta)
        })();
        let meta = setup.inspect_err(|_| {
            if let Some(identity) = bound_identity {
                remove_socket_if_matches(path, identity);
            }
        })?;
        Ok(Self {
            listener,
            path: path.into(),
            identity: (meta.dev(), meta.ino()),
            sessions: Vec::new(),
            requests: Vec::new(),
            next_id: 1,
            poll_session_fds: 0,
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
            if self.sessions.len() == MAX_SESSIONS
                || !peer_matches_euid(stream.as_raw_fd())
                || stream.set_nonblocking(true).is_err()
            {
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
        self.poll_session_fds = self.sessions.len();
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
                    .div_ceil(1000)
                    .min(i32::MAX as u128) as i32
            })
            .min()
            .unwrap_or(-1)
    }

    fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        let now = Instant::now();
        let mut latest_new_choosing: Option<u64> = None;
        let session_fds_start = start.saturating_add(1).min(fds.len());
        let session_fds_end = session_fds_start
            .saturating_add(self.poll_session_fds)
            .min(fds.len());
        let session_fds = &fds[session_fds_start..session_fds_end];
        self.sessions.retain_mut(|s| {
            let fd_num = s.stream.as_raw_fd();
            let ready = session_fds
                .iter()
                .find(|fd| fd.fd == fd_num)
                .map_or(0, |fd| fd.revents);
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
        let Ok(_lock) = lock_socket_directory(&self.path) else {
            return;
        };
        remove_socket_if_matches(&self.path, self.identity);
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

    #[test]
    fn directory_lock_blocks_stale_socket_cleanup_until_released() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("dmenu.sock");
        drop(UnixListener::bind(&path)?);
        let inode = fs::symlink_metadata(&path)?.ino();
        let lock = lock_socket_directory(&dir.path().join("other.sock"))?;
        assert!(
            matches!(DmenuIpc::bind(&path), Err(error) if error.kind() == io::ErrorKind::WouldBlock)
        );
        assert_eq!(fs::symlink_metadata(&path)?.ino(), inode);
        drop(lock);
        let ipc = DmenuIpc::bind(&path)?;
        UnixStream::connect(&path)?;
        drop(ipc);
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn rejects_symlinked_directory_lock() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("target");
        fs::write(&target, b"keep")?;
        std::os::unix::fs::symlink(&target, dir.path().join(DIRECTORY_LOCK))?;
        let path = dir.path().join("dmenu.sock");
        assert!(DmenuIpc::bind(&path).is_err());
        assert!(!path.exists());
        assert_eq!(fs::read(target)?, b"keep");
        Ok(())
    }

    #[test]
    fn setup_cleanup_checks_identity_and_dispatch_matches_fd_after_swap_remove() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("dmenu.sock");
        let first = UnixListener::bind(&path)?;
        let first_meta = fs::symlink_metadata(&path)?;
        let first_id = (first_meta.dev(), first_meta.ino());
        fs::remove_file(&path)?;
        drop(first);

        let mut ipc = DmenuIpc::bind(&path)?;
        remove_socket_if_matches(&path, first_id);
        assert!(path.exists());

        let (c1_server, _c1_client) = UnixStream::pair()?;
        let (c2_server, mut c2_client) = UnixStream::pair()?;
        c1_server.set_nonblocking(true)?;
        c2_server.set_nonblocking(true)?;
        let c2_fd = c2_server.as_raw_fd();
        let now = Instant::now();
        ipc.sessions.push(Session {
            stream: c1_server,
            token: 1,
            state: State::Choosing,
            deadline: now + Duration::from_secs(5),
            hard_deadline: now + Duration::from_secs(5),
        });
        ipc.sessions.push(Session {
            stream: c2_server,
            token: 2,
            state: State::Reading(Vec::new()),
            deadline: now + Duration::from_secs(5),
            hard_deadline: now + Duration::from_secs(5),
        });
        c2_client.write_all(b"prompt\nalpha\n")?;
        c2_client.shutdown(std::net::Shutdown::Write)?;

        let mut fds = Vec::new();
        ipc.append_poll_fds(&mut fds);
        assert!(ipc.complete(1, None));
        for poll_fd in &mut fds {
            if poll_fd.fd == c2_fd {
                poll_fd.revents = libc::POLLIN;
            }
        }
        ipc.dispatch(&fds, 0);
        let requests = ipc.take_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].token, 2);
        assert_eq!(requests[0].prompt, "prompt");
        Ok(())
    }
}
