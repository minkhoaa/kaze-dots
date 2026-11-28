use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum HookConfig {
    Command(String),
    Settings {
        command: String,
        retry: Option<u8>,
        timeout_ms: Option<u64>,
        backoff_ms: Option<u64>,
    },
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct Hook {
    pub(crate) command: String,
    pub(crate) attempts: u8,
    pub(crate) timeout_ms: u64,
    pub(crate) backoff_ms: u64,
}

impl HookConfig {
    pub(crate) fn resolve(self, defaults: &Hook) -> Hook {
        let (command, retry, timeout_ms, backoff_ms) = match self {
            Self::Command(command) => (command, None, None, None),
            Self::Settings {
                command,
                retry,
                timeout_ms,
                backoff_ms,
            } => (command, retry, timeout_ms, backoff_ms),
        };
        Hook {
            command,
            attempts: retry.unwrap_or(defaults.attempts).clamp(1, 3),
            timeout_ms: timeout_ms.unwrap_or(defaults.timeout_ms).clamp(1, 30_000),
            backoff_ms: backoff_ms.unwrap_or(defaults.backoff_ms).min(5_000),
        }
    }
}

pub(crate) struct HookContext<'a> {
    pub(crate) id: &'a str,
    pub(crate) output: &'a Path,
    pub(crate) theme: &'a str,
    pub(crate) mode: &'a str,
    pub(crate) directory: &'a Path,
}

impl Hook {
    pub(crate) fn run(&self, ctx: &HookContext<'_>, phase: &str) -> Result<(), String> {
        let attempts = if phase == "undo_hook" {
            1
        } else {
            self.attempts
        };
        for attempt in 1..=attempts {
            let mut child = Command::new("/bin/sh")
                .arg("-c")
                .arg(&self.command)
                .current_dir(ctx.directory)
                .env("KAZE_TEMPLATE_ID", ctx.id)
                .env("KAZE_THEME_OUTPUT", ctx.output)
                .env("KAZE_THEME_NAME", ctx.theme)
                .env("KAZE_THEME_MODE", ctx.mode)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .map_err(|err| format!("{phase}: {err}"))?;
            let Some(status) = wait_bounded(&mut child, self.timeout_ms)
                .map_err(|err| format!("{phase}: {err}"))?
            else {
                return Err(format!("{phase}: timed out after {} ms", self.timeout_ms));
            };
            if status.success() {
                return Ok(());
            }
            if attempt == attempts {
                return Err(format!("{phase}: {status} after {attempt} attempt(s)"));
            }
            std::thread::sleep(Duration::from_millis(
                self.backoff_ms * (1_u64 << (attempt - 1)),
            ));
        }
        Err(format!("{phase}: invalid attempt count"))
    }
}

fn wait_bounded(child: &mut Child, timeout_ms: u64) -> io::Result<Option<ExitStatus>> {
    let result = wait_pidfd(child.id(), timeout_ms);
    // SAFETY: process_group(0) put the child in its own process group. Its PID
    // is reserved until Child::wait reaps it, so this cannot hit a reused group.
    unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    let status = child.wait()?;
    result.map(|exited| exited.then_some(status))
}

fn wait_pidfd(pid: u32, timeout_ms: u64) -> io::Result<bool> {
    // SAFETY: pidfd_open takes a PID and flags and has no pointer arguments.
    let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0_u32) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful pidfd_open returned a new descriptor owned here.
    let fd = unsafe { OwnedFd::from_raw_fd(raw as libc::c_int) };
    let mut poll_fd = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(false);
        }
        let timeout = remaining.as_millis().max(1) as libc::c_int;
        // SAFETY: poll reads and writes exactly one valid pollfd.
        let ready = unsafe { libc::poll(&mut poll_fd, 1, timeout) };
        if ready >= 0 {
            return Ok(ready > 0 && poll_fd.revents & libc::POLLIN != 0);
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}
