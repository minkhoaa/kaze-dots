use crate::pam_helper_protocol::{request_header, ProtocolError, Reply, VERSION};
use std::ffi::{CStr, CString, OsString};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::{ffi::OsStrExt, net::UnixStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use zeroize::{Zeroize, Zeroizing};

const HELPER_NAME: &str = "kaze-pam-helper";
const INSTALLED_HELPER: &str = "/usr/libexec/kaze-shell/kaze-pam-helper";
const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum PamError {
    #[error("no executable PAM helper found: {0:?}")]
    Helper(PathBuf),
    #[error("PAM helper timed out")]
    Timeout,
    #[error("PAM helper exit did not agree with its reply")]
    Exit,
    #[error("PAM credential contains a NUL byte")]
    Nul,
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

fn executable(path: &Path) -> bool {
    path.is_absolute()
        && path.is_file()
        && CString::new(path.as_os_str().as_bytes())
            .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 })
}

pub fn resolve_helper() -> Result<PathBuf, PamError> {
    if let Some(override_path) = std::env::var_os("KAZE_SHELL_PAM_HELPER_PATH") {
        let path = PathBuf::from(override_path);
        return if executable(&path) {
            Ok(path)
        } else {
            Err(PamError::Helper(path))
        };
    }
    if let Ok(mut sibling) = std::env::current_exe() {
        sibling.set_file_name(HELPER_NAME);
        if executable(&sibling) {
            return Ok(sibling);
        }
    }
    let path = PathBuf::from(option_env!("KAZE_SHELL_PAM_HELPER").unwrap_or(INSTALLED_HELPER));
    if executable(&path) {
        Ok(path)
    } else {
        Err(PamError::Helper(path))
    }
}

pub fn current_username() -> Option<OsString> {
    use std::os::unix::ffi::OsStringExt;
    let uid = unsafe { libc::getuid() };
    let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut result = std::ptr::null_mut();
    let mut size = 4096;
    while size <= 1 << 20 {
        let mut bytes = vec![0_u8; size];
        let code = unsafe {
            libc::getpwuid_r(
                uid,
                entry.as_mut_ptr(),
                bytes.as_mut_ptr().cast(),
                size,
                &mut result,
            )
        };
        if code == 0 && !result.is_null() {
            let name = unsafe { (*result).pw_name };
            if !name.is_null() {
                let value = unsafe { CStr::from_ptr(name) }.to_bytes();
                return (!value.is_empty()).then(|| OsString::from_vec(value.to_vec()));
            }
        }
        if code != libc::ERANGE {
            break;
        }
        size *= 2;
    }
    None
}

pub async fn authenticate_current_user(password: Zeroizing<Vec<u8>>) -> Result<Reply, PamError> {
    authenticate_with(&resolve_helper()?, password, TIMEOUT).await
}

pub async fn authenticate_current_user_bytes(password: Vec<u8>) -> Result<Reply, PamError> {
    authenticate_current_user(Zeroizing::new(password)).await
}

pub async fn authenticate_with(
    helper: &Path,
    mut password: Zeroizing<Vec<u8>>,
    timeout: Duration,
) -> Result<Reply, PamError> {
    let header = request_header(password.len())?;
    if password.contains(&0) {
        return Err(PamError::Nul);
    }
    if !executable(helper) {
        return Err(PamError::Helper(helper.to_owned()));
    }
    let (socket, helper_socket) = UnixStream::pair()?;
    socket.set_nonblocking(true)?;
    let mut socket = tokio::net::UnixStream::from_std(socket)?;
    let stdin: OwnedFd = helper_socket.try_clone()?.into();
    let stdout: OwnedFd = helper_socket.into();
    let mut command = Command::new(helper);
    command
        .stdin(Stdio::from(stdin))
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn()?;
    drop(command);
    let result = tokio::time::timeout(timeout, async {
        let sent = async {
            socket.write_all(&header).await?;
            socket.write_all(&password).await
        }
        .await;
        password.zeroize();
        socket.shutdown().await?;
        let version = socket.read_u8().await?;
        if version != VERSION {
            return Err(ProtocolError::Version(version).into());
        }
        sent?;
        let mut frame = [0; 5];
        socket.read_exact(&mut frame).await?;
        let reply = Reply::decode(frame)?;
        let status = child.wait().await?;
        if status.code() != Some(reply.exit_code()) {
            return Err(PamError::Exit);
        }
        Ok(reply)
    })
    .await;
    match result {
        Ok(Ok(reply)) => Ok(reply),
        other => {
            let _ = child.kill().await;
            match other {
                Ok(result) => result,
                Err(_) => Err(PamError::Timeout),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static MOCK_EXEC_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    static MOCK_SEQ: AtomicUsize = AtomicUsize::new(0);

    fn mock(dir: &Path, script: &str) -> io::Result<PathBuf> {
        let id = MOCK_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("helper-{id}"));
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n"))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
        Ok(path)
    }

    #[tokio::test]
    async fn talks_only_to_mock_and_checks_exit() -> Result<(), PamError> {
        let _guard = MOCK_EXEC_LOCK.lock().await;
        let dir = tempfile::tempdir()?;
        let helper = mock(
            dir.path(),
            "wc -c >/dev/null; printf '\\001\\000\\000\\000\\000\\000'; exit 0",
        )?;
        let result =
            authenticate_with(&helper, Zeroizing::new(b"secret".to_vec()), TIMEOUT).await?;
        assert_eq!(result.status, crate::pam_helper_protocol::Status::Success);
        let helper = mock(
            dir.path(),
            "wc -c >/dev/null; printf '\\001\\000\\000\\000\\000\\000'; exit 1",
        )?;
        assert!(matches!(
            authenticate_with(&helper, Zeroizing::new(vec![]), TIMEOUT).await,
            Err(PamError::Exit)
        ));
        Ok(())
    }

    #[tokio::test]
    async fn kills_and_reaps_unresponsive_helper() -> Result<(), PamError> {
        let _guard = MOCK_EXEC_LOCK.lock().await;
        let dir = tempfile::tempdir()?;
        let helper = mock(dir.path(), "exec sleep 30")?;
        let result =
            authenticate_with(&helper, Zeroizing::new(vec![]), Duration::from_millis(200)).await;
        assert!(matches!(result, Err(PamError::Timeout)));
        Ok(())
    }

    #[tokio::test]
    async fn rejects_nul_password_and_invalid_helper_paths() -> Result<(), PamError> {
        let _guard = MOCK_EXEC_LOCK.lock().await;
        let dir = tempfile::tempdir()?;
        let helper = mock(dir.path(), "exit 0")?;
        let nul_result =
            authenticate_with(&helper, Zeroizing::new(b"abc\0def".to_vec()), TIMEOUT).await;
        assert!(matches!(nul_result, Err(PamError::Nul)));

        let non_exec = dir.path().join("plain");
        std::fs::write(&non_exec, b"#!/bin/sh\nexit 0\n")?;
        std::fs::set_permissions(&non_exec, std::fs::Permissions::from_mode(0o600))?;
        assert!(matches!(
            authenticate_with(&non_exec, Zeroizing::new(b"secret".to_vec()), TIMEOUT).await,
            Err(PamError::Helper(_))
        ));

        let relative = PathBuf::from("relative/kaze-pam-helper");
        assert!(matches!(
            authenticate_with(&relative, Zeroizing::new(b"secret".to_vec()), TIMEOUT).await,
            Err(PamError::Helper(_))
        ));
        Ok(())
    }
}
