use std::fs::{DirBuilder, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use thiserror::Error;

pub const CALLER_CWD_SEPARATOR: char = '\x1e';
pub const HOOK_DEPTH_SEPARATOR: char = '\x1f';
pub const DEFAULT_IPC_TIMEOUT: Duration = Duration::from_secs(2);
pub const MAX_IPC_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum IpcClientError {
    #[error("no safe runtime directory available")]
    RuntimeDirNotSet,
    #[error("socket path too long")]
    PathTooLong,
    #[error("socket() failed: {0}")]
    SocketFailed(io::Error),
    #[error("kaze-shell is not running")]
    ConnectFailed(io::Error),
    #[error("write() failed: {0}")]
    WriteFailed(io::Error),
    #[error("shutdown() failed: {0}")]
    ShutdownFailed(io::Error),
    #[error("read() failed: {0}")]
    ReadFailed(io::Error),
    #[error("invalid utf-8 response")]
    InvalidUtf8,
}

pub fn sanitize_wayland_display(display: &str) -> String {
    let cleaned: String = display
        .trim_start_matches(['/', '\\'])
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "wayland-0".to_owned()
    } else {
        cleaned
    }
}

fn open_runtime_dir(dir: &Path, uid: u32, create: bool) -> io::Result<()> {
    if !dir.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "runtime directory must be absolute",
        ));
    }
    if create {
        match DirBuilder::new().mode(0o700).create(dir) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
            _ => (),
        }
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(dir.components().as_path())?;
    let metadata = file.metadata()?;
    if metadata.uid() != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "runtime directory UID mismatch",
        ));
    }
    if metadata.mode() & 0o7777 != 0o700 {
        if !create {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "runtime directory must have mode 0700",
            ));
        }
        file.set_permissions(Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn validate_runtime_dir(dir: &Path) -> io::Result<()> {
    open_runtime_dir(dir, unsafe { libc::geteuid() }, false)
}

fn ensure_safe_runtime_dir(dir: PathBuf, uid: u32) -> Option<PathBuf> {
    open_runtime_dir(&dir, uid, true).ok()?;
    Some(dir)
}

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

pub fn safe_runtime_dir() -> Option<PathBuf> {
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        if validate_runtime_dir(&runtime).is_ok() {
            return Some(runtime);
        }
    }
    let uid = unsafe { libc::geteuid() };
    let name = format!("kaze-runtime-{uid}");
    if let Some(dir) = ensure_safe_runtime_dir(Path::new("/tmp").join(&name), uid) {
        return Some(dir);
    }
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|home| PathBuf::from(home).join(".cache"))
        })?;
    ensure_safe_runtime_dir(base.join(name), uid)
}

pub fn runtime_dir_or_uid_fallback() -> PathBuf {
    safe_runtime_dir().unwrap_or_default()
}

pub fn resolve_socket_path() -> Option<PathBuf> {
    let runtime = safe_runtime_dir()?;
    let display = std::env::var_os("WAYLAND_DISPLAY")
        .filter(|v| !v.is_empty())
        .map(|v| sanitize_wayland_display(&v.to_string_lossy()))
        .unwrap_or_else(|| "wayland-0".to_owned());
    Some(runtime.join(format!("kaze-{display}.sock")))
}

fn build_sockaddr_un(path: &Path) -> Result<libc::sockaddr_un, IpcClientError> {
    let bytes = path.as_os_str().as_bytes();
    let mut addr = unsafe { std::mem::zeroed::<libc::sockaddr_un>() };
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    if bytes.len() >= addr.sun_path.len() || bytes.contains(&0) {
        return Err(IpcClientError::PathTooLong);
    }
    for (dst, &src) in addr.sun_path.iter_mut().zip(bytes.iter()) {
        *dst = src as libc::c_char;
    }
    Ok(addr)
}

fn socket(nonblocking: bool) -> io::Result<OwnedFd> {
    let flags =
        libc::SOCK_STREAM | libc::SOCK_CLOEXEC | if nonblocking { libc::SOCK_NONBLOCK } else { 0 };
    let fd = unsafe { libc::socket(libc::AF_UNIX, flags, 0) };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }
}

fn connect(fd: RawFd, addr: &libc::sockaddr_un) -> io::Result<()> {
    loop {
        let rc = unsafe {
            libc::connect(
                fd,
                (addr as *const libc::sockaddr_un).cast(),
                std::mem::size_of_val(addr) as libc::socklen_t,
            )
        };
        if rc == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(error);
    }
}

pub(crate) fn socket_is_stale(path: &Path) -> bool {
    let (Ok(addr), Ok(fd)) = (build_sockaddr_un(path), socket(true)) else {
        return false;
    };
    connect(fd.as_raw_fd(), &addr)
        .is_err_and(|error| error.kind() == io::ErrorKind::ConnectionRefused)
}

fn remaining(start: Instant, timeout: Duration) -> io::Result<Duration> {
    let left = timeout.saturating_sub(start.elapsed());
    if left.is_zero() {
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "IPC request timed out",
        ))
    } else {
        Ok(left.max(Duration::from_micros(1)))
    }
}

pub fn response_indicates_error(response: &str) -> bool {
    response.starts_with("error:")
        || serde_json::from_str::<serde_json::Value>(response).is_ok_and(|value| {
            value.get("ok") == Some(&serde_json::Value::Bool(false))
                || value.get("error").is_some_and(|error| !error.is_null())
                || value.get("status").and_then(serde_json::Value::as_str) == Some("error")
        })
}

fn encode_ipc_payload(command: &str, hook_depth: Option<u32>, cwd: Option<&Path>) -> Vec<u8> {
    let mut payload = Vec::with_capacity(command.len() + 64);
    if let Some(depth) = hook_depth {
        if depth > 0 {
            payload.extend_from_slice(depth.to_string().as_bytes());
            payload.push(HOOK_DEPTH_SEPARATOR as u8);
        }
    }
    if let Some(cwd) = cwd {
        let bytes = cwd.as_os_str().as_bytes();
        if cwd.is_absolute()
            && !bytes.contains(&(CALLER_CWD_SEPARATOR as u8))
            && !bytes.contains(&(HOOK_DEPTH_SEPARATOR as u8))
        {
            payload.extend_from_slice(bytes);
            payload.push(CALLER_CWD_SEPARATOR as u8);
        }
    }
    payload.extend_from_slice(command.as_bytes());
    payload
}

pub struct IpcClient;

impl IpcClient {
    pub fn send(command: &str) -> i32 {
        Self::send_with_timeout(command, DEFAULT_IPC_TIMEOUT)
    }

    pub fn send_with_timeout(command: &str, timeout: Duration) -> i32 {
        let Some(path) = resolve_socket_path() else {
            eprintln!("error: {}", IpcClientError::RuntimeDirNotSet);
            return 1;
        };
        match Self::send_to(&path, command, timeout) {
            Ok(response) => {
                let allows_empty =
                    matches!(command.split_whitespace().next(), Some("clipboard-text"));
                if response.is_empty() && !allows_empty {
                    eprintln!("error: empty IPC response");
                    return 1;
                }
                let _ = io::stdout().write_all(response.as_bytes());
                let _ = io::stdout().flush();
                i32::from(response_indicates_error(&response))
            }
            Err(err) => {
                eprintln!("error: {err}");
                1
            }
        }
    }

    pub fn send_to(
        path: &Path,
        command: &str,
        timeout: Duration,
    ) -> Result<String, IpcClientError> {
        let hook_depth = std::env::var("KAZE_HOOK_DEPTH")
            .ok()
            .and_then(|depth_raw| depth_raw.trim().parse::<u32>().ok());
        let cwd = std::env::current_dir().ok();
        let payload = encode_ipc_payload(command, hook_depth, cwd.as_deref());
        Self::send_raw(path, &payload, timeout)
    }

    pub fn send_raw(
        path: &Path,
        mut payload: &[u8],
        timeout: Duration,
    ) -> Result<String, IpcClientError> {
        let start = Instant::now();
        let addr = build_sockaddr_un(path)?;
        let fd = socket(false).map_err(IpcClientError::SocketFailed)?;
        let mut stream = UnixStream::from(fd);
        let left = remaining(start, timeout).map_err(IpcClientError::ConnectFailed)?;
        stream
            .set_write_timeout(Some(left))
            .map_err(IpcClientError::ConnectFailed)?;
        connect(stream.as_raw_fd(), &addr).map_err(IpcClientError::ConnectFailed)?;
        if !peer_matches_euid(stream.as_raw_fd()) {
            return Err(IpcClientError::ConnectFailed(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "IPC peer UID mismatch",
            )));
        }

        let mut write_error: Option<io::Error> = None;
        while !payload.is_empty() {
            let left = remaining(start, timeout).map_err(IpcClientError::WriteFailed)?;
            stream
                .set_write_timeout(Some(left))
                .map_err(IpcClientError::WriteFailed)?;
            match stream.write(payload) {
                Ok(0) => {
                    write_error = Some(io::ErrorKind::WriteZero.into());
                    break;
                }
                Ok(count) => payload = &payload[count..],
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
                    ) =>
                {
                    write_error = Some(error);
                    break;
                }
                Err(error) => return Err(IpcClientError::WriteFailed(error)),
            }
        }
        if write_error.is_none() {
            if let Err(error) = stream.shutdown(Shutdown::Write) {
                if matches!(
                    error.kind(),
                    io::ErrorKind::BrokenPipe
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::NotConnected
                ) {
                    write_error = Some(error);
                } else {
                    return Err(IpcClientError::ShutdownFailed(error));
                }
            }
        }

        let mut response = Vec::new();
        let mut buf = [0; 4096];
        loop {
            let left = remaining(start, timeout).map_err(IpcClientError::ReadFailed)?;
            stream
                .set_read_timeout(Some(left))
                .map_err(IpcClientError::ReadFailed)?;
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(count) => {
                    if response.len().saturating_add(count) > MAX_IPC_RESPONSE_BYTES {
                        return Err(IpcClientError::ReadFailed(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "IPC response too large",
                        )));
                    }
                    response.extend_from_slice(&buf[..count]);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error)
                    if error.kind() == io::ErrorKind::ConnectionReset && !response.is_empty() =>
                {
                    break;
                }
                Err(error) => {
                    if let Some(write_err) = write_error {
                        return Err(IpcClientError::WriteFailed(write_err));
                    }
                    return Err(IpcClientError::ReadFailed(error));
                }
            }
        }
        if response.is_empty() {
            if let Some(write_err) = write_error {
                return Err(IpcClientError::WriteFailed(write_err));
            }
        }
        String::from_utf8(response).map_err(|_| IpcClientError::InvalidUtf8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn send_to_frames_cwd_and_preserves_newlines() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ipc.sock");
        let listener = UnixListener::bind(&path)?;
        std::thread::scope(|scope| {
            let server = scope.spawn(|| -> io::Result<()> {
                let (mut peer, _) = listener.accept()?;
                let mut request = Vec::new();
                peer.read_to_end(&mut request)?;
                let mut expected = std::env::current_dir()?
                    .into_os_string()
                    .into_encoded_bytes();
                expected.extend_from_slice(b"\x1eclipboard-copy a\nb");
                assert_eq!(request, expected);
                peer.write_all(b"ok\n")
            });
            let reply = IpcClient::send_to(&path, "clipboard-copy a\nb", DEFAULT_IPC_TIMEOUT)
                .expect("reply");
            assert_eq!(reply, "ok\n");
            server.join().expect("server")
        })
    }

    #[test]
    fn rejects_long_paths_and_expires_while_the_peer_holds_open() -> io::Result<()> {
        assert!(matches!(
            IpcClient::send_raw(Path::new(&"x".repeat(108)), b"", DEFAULT_IPC_TIMEOUT),
            Err(IpcClientError::PathTooLong)
        ));
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ipc.sock");
        let listener = UnixListener::bind(&path)?;
        std::thread::scope(|scope| {
            let (release, wait) = std::sync::mpsc::channel::<()>();
            let server = scope.spawn(move || -> io::Result<()> {
                let (mut peer, _) = listener.accept()?;
                let mut request = Vec::new();
                peer.read_to_end(&mut request)?;
                peer.write_all(b"partial")?;
                let _ = wait.recv_timeout(DEFAULT_IPC_TIMEOUT);
                Ok(())
            });
            let result = IpcClient::send_raw(&path, b"command", Duration::from_millis(50));
            drop(release);
            server.join().expect("server")?;
            assert!(
                matches!(result, Err(IpcClientError::ReadFailed(error)) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut))
            );
            Ok(())
        })
    }

    #[test]
    fn response_indicates_error_for_plain_and_json_failures() {
        assert!(response_indicates_error("error: unknown command\n"));
        assert!(response_indicates_error(
            "{\"ok\":false,\"error\":{\"code\":\"command_failed\",\"message\":\"denied\"}}\n"
        ));
        assert!(response_indicates_error("{\"error\":\"denied\"}\n"));
        assert!(response_indicates_error("{\"status\":\"error\"}\n"));
        assert!(!response_indicates_error("{\"ok\":true,\"result\":{}}\n"));
        assert!(!response_indicates_error("ok\n"));
    }

    #[test]
    fn sanitizes_wayland_display_paths() {
        assert_eq!(sanitize_wayland_display("wayland-0"), "wayland-0");
        assert_eq!(
            sanitize_wayland_display("/tmp/nested/wayland-0"),
            "tmp_nested_wayland-0"
        );
        assert_eq!(sanitize_wayland_display("a\\b/c"), "a_b_c");
        assert_eq!(sanitize_wayland_display("///"), "wayland-0");
        assert_eq!(sanitize_wayland_display(""), "wayland-0");
    }

    #[test]
    fn rejects_oversized_ipc_response() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ipc.sock");
        let listener = UnixListener::bind(&path)?;
        std::thread::scope(|scope| {
            let server = scope.spawn(|| -> io::Result<()> {
                let (mut peer, _) = listener.accept()?;
                let mut request = Vec::new();
                peer.read_to_end(&mut request)?;
                let chunk = vec![b'x'; 64 * 1024];
                let mut remaining = MAX_IPC_RESPONSE_BYTES + 1024;
                while remaining > 0 {
                    let take = remaining.min(chunk.len());
                    if peer.write_all(&chunk[..take]).is_err() {
                        break;
                    }
                    remaining -= take;
                }
                Ok(())
            });
            let result = IpcClient::send_raw(&path, b"ping", DEFAULT_IPC_TIMEOUT);
            server.join().expect("server")?;
            assert!(matches!(
                result,
                Err(IpcClientError::ReadFailed(error)) if error.kind() == io::ErrorKind::InvalidData
            ));
            Ok(())
        })
    }

    #[test]
    fn encode_ipc_payload_skips_cwd_with_framing_separators() {
        let bad_cwd_1e = PathBuf::from("/tmp/dir\x1ename");
        assert_eq!(encode_ipc_payload("ping", None, Some(&bad_cwd_1e)), b"ping");
        let bad_cwd_1f = PathBuf::from("/tmp/dir\x1fname");
        assert_eq!(
            encode_ipc_payload("ping", Some(2), Some(&bad_cwd_1f)),
            b"2\x1fping"
        );
        let good_cwd = PathBuf::from("/tmp/clean");
        assert_eq!(
            encode_ipc_payload("ping", Some(2), Some(&good_cwd)),
            b"2\x1f/tmp/clean\x1eping"
        );
    }

    #[test]
    fn ensure_safe_runtime_dir_rejects_symlinks_and_files() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let uid = unsafe { libc::geteuid() };
        let valid = dir.path().join("valid");
        assert_eq!(
            ensure_safe_runtime_dir(valid.clone(), uid),
            Some(valid.clone())
        );
        validate_runtime_dir(&valid)?;
        assert!(open_runtime_dir(&valid, uid.wrapping_add(1), false).is_err());

        let file = dir.path().join("regular");
        std::fs::write(&file, b"x")?;
        assert!(validate_runtime_dir(&file).is_err());

        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&valid, &link)?;
        assert!(validate_runtime_dir(&link.join(".")).is_err());
        assert_eq!(ensure_safe_runtime_dir(link, uid), None);

        std::fs::set_permissions(&valid, Permissions::from_mode(0o755))?;
        assert!(validate_runtime_dir(&valid).is_err());
        assert_eq!(std::fs::metadata(&valid)?.mode() & 0o7777, 0o755);
        assert_eq!(
            ensure_safe_runtime_dir(valid.clone(), uid),
            Some(valid.clone())
        );
        validate_runtime_dir(&valid)?;
        Ok(())
    }

    #[test]
    fn peer_matches_euid_accepts_same_user_and_rejects_invalid_fd() -> io::Result<()> {
        let (a, _b) = UnixStream::pair()?;
        assert!(peer_matches_euid(a.as_raw_fd()));
        assert!(!peer_matches_euid(-1));
        Ok(())
    }
}
