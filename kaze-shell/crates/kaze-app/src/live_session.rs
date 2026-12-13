#![deny(clippy::unwrap_used)]

use crate::live_runtime::notify_wakeup_fd;
use kaze_auth::fingerprint_authenticator::{
    authenticate as authenticate_fingerprint, Outcome as FingerprintOutcome,
    Status as FingerprintStatus,
};
use kaze_auth::pam_authenticator::authenticate_current_user_bytes;
use kaze_auth::pam_helper_protocol::Status;
use kaze_compositors::compositor_detect::{detect_from, CompositorKind};
use kaze_config::config_types::ShellSessionPowerConfig;
use kaze_shell_session::session_menu::SessionAction;
use kaze_system::process::{self, RunOptions};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use tokio::runtime::Handle;
use tokio::sync::watch;

pub fn verify_user_password(password: &str) -> Result<bool, String> {
    verify_user_password_with_message(password).map(|(ok, _)| ok)
}

pub fn verify_user_password_with_message(password: &str) -> Result<(bool, String), String> {
    if password.is_empty() {
        return Ok((false, "Password is empty".to_owned()));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let password = password.as_bytes().to_vec();
    runtime
        .block_on(authenticate_current_user_bytes(password))
        .map(|reply| {
            let ok = reply.status == Status::Success;
            let message = if ok {
                String::new()
            } else {
                format!("Authentication failed ({:?})", reply.status)
            };
            (ok, message)
        })
        .map_err(|error| error.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LockAuthEvent {
    PamResult {
        generation: u64,
        ok: bool,
        message: String,
    },
    FingerprintStatus {
        generation: u64,
        message: String,
        is_error: bool,
    },
    FingerprintAuthenticated {
        generation: u64,
    },
}

pub struct AsyncLockAuth {
    sender: Sender<LockAuthEvent>,
    receiver: Receiver<LockAuthEvent>,
    wake_read: Option<OwnedFd>,
    wake_write: Option<Arc<OwnedFd>>,
    runtime: Option<Handle>,
    generation: u64,
    fingerprint_cancel: Option<watch::Sender<bool>>,
}

impl Default for AsyncLockAuth {
    fn default() -> Self {
        Self::new()
    }
}

impl AsyncLockAuth {
    pub fn new() -> Self {
        Self::build(None)
    }

    pub fn new_with_runtime(handle: Handle) -> Self {
        Self::build(Some(handle))
    }

    fn build(runtime: Option<Handle>) -> Self {
        let (sender, receiver) = mpsc::channel();
        let (wake_read, wake_write) = create_nonblock_pipe();
        Self {
            sender,
            receiver,
            wake_read,
            wake_write: wake_write.map(Arc::new),
            runtime,
            generation: 0,
            fingerprint_cancel: None,
        }
    }

    pub fn wakeup_fd(&self) -> Option<RawFd> {
        self.wake_read.as_ref().map(AsRawFd::as_raw_fd)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn bump_generation(&mut self) -> u64 {
        self.stop_fingerprint();
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    pub fn start_pam(&mut self, password: String) -> u64 {
        self.stop_fingerprint();
        let gen = self.generation;
        let tx = self.sender.clone();
        let wake = self.wake_write.clone();
        let secret = kaze_security::SecureBuffer::from_string(password);
        if let Some(handle) = &self.runtime {
            handle.spawn(async move {
                let outcome = if secret.is_empty() {
                    Ok((false, "Password is empty".to_owned()))
                } else {
                    let bytes = secret.bytes().to_vec();
                    drop(secret);
                    authenticate_current_user_bytes(bytes)
                        .await
                        .map(|reply| {
                            let ok = reply.status == Status::Success;
                            let message = if ok {
                                String::new()
                            } else {
                                format!("Authentication failed ({:?})", reply.status)
                            };
                            (ok, message)
                        })
                        .map_err(|error| error.to_string())
                };
                let event = match outcome {
                    Ok((ok, message)) => LockAuthEvent::PamResult {
                        generation: gen,
                        ok,
                        message: if ok {
                            String::new()
                        } else if message.trim().is_empty() {
                            "Invalid password".to_owned()
                        } else {
                            message
                        },
                    },
                    Err(error) => LockAuthEvent::PamResult {
                        generation: gen,
                        ok: false,
                        message: error,
                    },
                };
                let _ = tx.send(event);
                notify_wakeup_fd(wake.as_ref());
            });
            return gen;
        }
        std::thread::spawn(move || {
            let outcome = match std::str::from_utf8(secret.bytes()) {
                Ok(text) => verify_user_password_with_message(text),
                Err(_) => Ok((false, "Invalid password encoding".to_owned())),
            };
            drop(secret);
            let event = match outcome {
                Ok((ok, message)) => LockAuthEvent::PamResult {
                    generation: gen,
                    ok,
                    message: if ok {
                        String::new()
                    } else if message.trim().is_empty() {
                        "Invalid password".to_owned()
                    } else {
                        message
                    },
                },
                Err(error) => LockAuthEvent::PamResult {
                    generation: gen,
                    ok: false,
                    message: error,
                },
            };
            let _ = tx.send(event);
            notify_wakeup_fd(wake.as_ref());
        });
        gen
    }

    pub fn start_fingerprint(&mut self, initially_sleeping: bool) {
        self.stop_fingerprint();
        let gen = self.generation;
        let (cancel_tx, cancel_rx) = watch::channel(false);
        self.fingerprint_cancel = Some(cancel_tx);
        let tx = self.sender.clone();
        let wake = self.wake_write.clone();
        let fut = async move {
            let outcome = authenticate_fingerprint(cancel_rx, initially_sleeping, |status| {
                let message = fingerprint_status_text(status);
                let is_error = status.is_error();
                let _ = tx.send(LockAuthEvent::FingerprintStatus {
                    generation: gen,
                    message,
                    is_error,
                });
                notify_wakeup_fd(wake.as_ref());
            })
            .await;
            if matches!(outcome, Ok(FingerprintOutcome::Authenticated)) {
                let _ = tx.send(LockAuthEvent::FingerprintAuthenticated { generation: gen });
                notify_wakeup_fd(wake.as_ref());
            }
        };
        if let Some(handle) = &self.runtime {
            handle.spawn(fut);
            return;
        }
        std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(fut);
        });
    }

    pub fn stop_fingerprint(&mut self) {
        if let Some(cancel) = self.fingerprint_cancel.take() {
            let _ = cancel.send(true);
        }
    }

    pub fn drain_events(&mut self) -> Vec<LockAuthEvent> {
        if let Some(fd) = self.wakeup_fd() {
            let mut buf = [0u8; 64];
            loop {
                let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 {
                    break;
                }
            }
        }
        self.receiver.try_iter().collect()
    }
}

fn fingerprint_status_text(status: FingerprintStatus) -> String {
    status.localized().to_owned()
}

fn create_nonblock_pipe() -> (Option<OwnedFd>, Option<OwnedFd>) {
    let mut fds = [-1; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) } != 0 {
        return (None, None);
    }
    unsafe {
        (
            Some(OwnedFd::from_raw_fd(fds[0])),
            Some(OwnedFd::from_raw_fd(fds[1])),
        )
    }
}

pub fn run_reboot_uefi() -> Result<(), String> {
    run_session_action(SessionAction::RebootUefi)
}

pub fn clock_boottime_secs() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts) } == 0 && ts.tv_sec >= 0 {
        ts.tv_sec as u64
    } else {
        0
    }
}

pub(crate) fn resolve_session_action(
    action: SessionAction,
    command: Option<&str>,
    power: &ShellSessionPowerConfig,
) -> SessionAction {
    let configured = match action {
        SessionAction::Suspend => power.suspend.as_deref(),
        SessionAction::Reboot => power.reboot.as_deref(),
        SessionAction::Shutdown => power.shutdown.as_deref(),
        _ => None,
    };
    [command, configured]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|cmd| !cmd.is_empty())
        .map_or(action, |cmd| SessionAction::Shell(cmd.to_owned()))
}

fn uwsm_active() -> bool {
    process::command_exists("uwsm")
        && process::run(
            &["uwsm", "check", "is-active", "compositor-only"],
            &RunOptions {
                timeout: Some(std::time::Duration::from_secs(2)),
                max_output_bytes: 1024,
                ..Default::default()
            },
        )
        .is_ok_and(|result| result.success())
}

fn logout_command(
    uwsm: bool,
    env: impl Fn(&str) -> Option<String>,
) -> Option<(String, Vec<String>)> {
    let desktop = [
        "XDG_CURRENT_DESKTOP",
        "XDG_SESSION_DESKTOP",
        "DESKTOP_SESSION",
    ]
    .into_iter()
    .filter_map(&env)
    .collect::<Vec<_>>()
    .join(":")
    .to_ascii_lowercase();
    let present = |name: &str| env(name).is_some_and(|value| !value.trim().is_empty());
    let (program, args): (&str, &[&str]) = if uwsm {
        ("uwsm", &["stop"])
    } else {
        match detect_from(&env) {
            CompositorKind::Hyprland => ("hyprctl", &["dispatch", "exit"]),
            CompositorKind::Niri => ("niri", &["msg", "action", "quit", "--skip-confirmation"]),
            CompositorKind::Mango => ("mmsg", &["dispatch", "quit"]),
            CompositorKind::Labwc => ("labwc", &["--exit"]),
            _ if present("SCROLLSOCK") || desktop.contains("scroll") => ("scrollmsg", &["exit"]),
            CompositorKind::Sway => ("swaymsg", &["exit"]),
            _ if present("RIVER_SOCKET") || desktop.contains("river") => ("riverctl", &["exit"]),
            _ => {
                let session = env("XDG_SESSION_ID")?;
                let id = session.trim();
                if id.is_empty() || id.starts_with('-') || id.chars().any(char::is_whitespace) {
                    return None;
                }
                return Some((
                    "loginctl".into(),
                    vec!["terminate-session".into(), id.into()],
                ));
            }
        }
    };
    Some((
        program.into(),
        args.iter().map(|arg| (*arg).to_owned()).collect(),
    ))
}

pub fn session_command_for(
    action: SessionAction,
    hypr_sig: Option<&str>,
) -> Option<(String, Vec<String>)> {
    let (program, args) = match action {
        SessionAction::Logout => {
            return logout_command(false, |name| {
                if name == "HYPRLAND_INSTANCE_SIGNATURE" {
                    hypr_sig.map(str::to_owned)
                } else {
                    std::env::var(name).ok()
                }
            })
        }
        SessionAction::Suspend => ("systemctl", vec!["suspend".to_owned()]),
        SessionAction::Hibernate => ("systemctl", vec!["hibernate".to_owned()]),
        SessionAction::Reboot => ("systemctl", vec!["reboot".to_owned()]),
        SessionAction::RebootUefi => (
            "systemctl",
            vec!["reboot".into(), "--firmware-setup".into()],
        ),
        SessionAction::Shutdown => ("systemctl", vec!["poweroff".to_owned()]),
        SessionAction::Shell(cmd) => ("sh", vec!["-c".into(), cmd]),
        SessionAction::Lock | SessionAction::Command => return None,
    };
    Some((program.to_owned(), args))
}

fn request_umbriel_exit() -> bool {
    use kaze_compositors::umbriel::umbriel_runtime;
    use std::io::Write;
    let Some(path) = umbriel_runtime::socket_path() else {
        return false;
    };
    let Ok(mut socket) = UnixStream::connect(path) else {
        return false;
    };
    let mut fields = serde_json::Map::new();
    fields.insert("skip_confirmation".into(), true.into());
    let action = umbriel_runtime::action("session-quit", fields);
    socket
        .set_write_timeout(Some(std::time::Duration::from_secs(2)))
        .is_ok()
        && writeln!(socket, "{action}").is_ok()
}

pub fn run_session_action(action: SessionAction) -> Result<(), String> {
    let (program, args) = match action {
        SessionAction::Lock => return Ok(()),
        SessionAction::Logout => {
            let active = uwsm_active();
            if !active
                && kaze_compositors::compositor_detect::detect() == CompositorKind::Umbriel
                && request_umbriel_exit()
            {
                return Ok(());
            }
            logout_command(active, |name| std::env::var(name).ok())
                .ok_or_else(|| "Cannot log out without a compositor or XDG_SESSION_ID".to_owned())?
        }
        other => session_command_for(other, None)
            .ok_or_else(|| "unsupported session action".to_owned())?,
    };
    let argv: Vec<_> = std::iter::once(program).chain(args).collect();
    process::launch_detached(&argv, &Default::default())
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HyprlandEvent {
    WorkspaceChanged(String),
    ActiveWindowChanged(String, String),
    MonitorChanged(String, String),
    Urgent(String),
    WindowEvent,
    FullscreenChanged(bool),
    SubmapChanged(String),
    ActiveLayoutChanged(String),
    Custom(String),
    MonitorsChanged,
    ConfigReloaded,
}

pub fn parse_hyprland_event_line(line: &str) -> Option<HyprlandEvent> {
    let (kind, value) = line.trim_end_matches(['\r', '\n']).split_once(">>")?;
    match kind {
        "workspace" => Some(HyprlandEvent::WorkspaceChanged(value.to_owned())),
        "workspacev2" | "createworkspacev2" | "destroyworkspacev2" | "renameworkspace" => {
            let name = value.split_once(',').map_or(value, |(_, name)| name);
            Some(HyprlandEvent::WorkspaceChanged(name.to_owned()))
        }
        "moveworkspacev2" => {
            let name = value.split(',').nth(1).unwrap_or(value);
            Some(HyprlandEvent::WorkspaceChanged(name.to_owned()))
        }
        "createworkspace" | "destroyworkspace" | "moveworkspace" => {
            Some(HyprlandEvent::WorkspaceChanged(value.to_owned()))
        }
        "activewindow" => {
            let (class, title) = value.split_once(',')?;
            Some(HyprlandEvent::ActiveWindowChanged(
                class.to_owned(),
                title.to_owned(),
            ))
        }
        "activewindowv2" | "openwindow" | "closewindow" | "movewindow" | "movewindowv2"
        | "windowtitle" | "windowtitlev2" | "activespecial" | "activespecialv2"
        | "changefloatingmode" | "pin" | "togglegroup" | "moveintogroup" | "moveoutofgroup" => {
            Some(HyprlandEvent::WindowEvent)
        }
        "focusedmon" | "focusedmonv2" => {
            let (monitor, workspace) = value.split_once(',')?;
            Some(HyprlandEvent::MonitorChanged(
                monitor.to_owned(),
                workspace.to_owned(),
            ))
        }
        "fullscreen" => Some(HyprlandEvent::FullscreenChanged(value.trim() == "1")),
        "submap" => Some(HyprlandEvent::SubmapChanged(value.to_owned())),
        "activelayout" => {
            let layout = value.split_once(',').map_or(value, |(_, l)| l);
            Some(HyprlandEvent::ActiveLayoutChanged(layout.to_owned()))
        }
        "monitoradded" | "monitoraddedv2" | "monitorremoved" | "monitorremovedv2" => {
            Some(HyprlandEvent::MonitorsChanged)
        }
        "configreloaded" => Some(HyprlandEvent::ConfigReloaded),
        "urgent" => Some(HyprlandEvent::Urgent(value.to_owned())),
        "custom" => Some(HyprlandEvent::Custom(value.to_owned())),
        _ => None,
    }
}

const MAX_PENDING_BYTES: usize = 256 * 1024;

pub struct HyprlandEventStream {
    stream: UnixStream,
    pending: Vec<u8>,
    closed: bool,
    discarding_oversized: bool,
}

impl HyprlandEventStream {
    pub fn connect() -> Option<Self> {
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")?;
        let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        if runtime_dir.is_empty() || signature.is_empty() {
            return None;
        }
        let path = std::path::PathBuf::from(runtime_dir)
            .join("hypr")
            .join(signature)
            .join(".socket2.sock");
        let stream = UnixStream::connect(path).ok()?;
        stream.set_nonblocking(true).ok()?;
        Some(Self {
            stream,
            pending: Vec::new(),
            closed: false,
            discarding_oversized: false,
        })
    }

    pub fn raw_fd(&self) -> RawFd {
        use std::os::fd::AsRawFd;
        self.stream.as_raw_fd()
    }

    pub fn drain_events(&mut self) -> Vec<HyprlandEvent> {
        let mut events = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            match self.stream.read(&mut buffer) {
                Ok(0) => {
                    self.closed = true;
                    break;
                }
                Ok(count) => {
                    let mut slice = &buffer[..count];
                    if self.discarding_oversized {
                        if let Some(newline) = slice.iter().position(|byte| *byte == b'\n') {
                            self.discarding_oversized = false;
                            slice = &slice[newline + 1..];
                        } else {
                            continue;
                        }
                    }
                    if !slice.is_empty() {
                        self.pending.extend_from_slice(slice);
                        while let Some(index) = self.pending.iter().position(|byte| *byte == b'\n')
                        {
                            let line: Vec<_> = self.pending.drain(..=index).collect();
                            let line = String::from_utf8_lossy(&line);
                            if let Some(event) = parse_hyprland_event_line(&line) {
                                events.push(event);
                            }
                        }
                        if self.pending.len() > MAX_PENDING_BYTES {
                            self.pending.clear();
                            self.discarding_oversized = true;
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.closed = true;
                    break;
                }
            }
        }
        events
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn event_stream(stream: UnixStream) -> io::Result<HyprlandEventStream> {
        stream.set_nonblocking(true)?;
        Ok(HyprlandEventStream {
            stream,
            pending: Vec::new(),
            closed: false,
            discarding_oversized: false,
        })
    }

    #[test]
    fn parses_hyprland_event_lines() {
        assert_eq!(
            parse_hyprland_event_line("workspace>>2"),
            Some(HyprlandEvent::WorkspaceChanged("2".to_owned()))
        );
        assert_eq!(
            parse_hyprland_event_line("createworkspacev2>>3,dev"),
            Some(HyprlandEvent::WorkspaceChanged("dev".to_owned()))
        );
        assert_eq!(
            parse_hyprland_event_line("destroyworkspacev2>>3,dev"),
            Some(HyprlandEvent::WorkspaceChanged("dev".to_owned()))
        );
        assert_eq!(
            parse_hyprland_event_line("moveworkspacev2>>4,code,DP-1"),
            Some(HyprlandEvent::WorkspaceChanged("code".to_owned()))
        );
        assert_eq!(
            parse_hyprland_event_line("renameworkspace>>4,web"),
            Some(HyprlandEvent::WorkspaceChanged("web".to_owned()))
        );
        assert_eq!(
            parse_hyprland_event_line("activespecial>>special:scratch,DP-1"),
            Some(HyprlandEvent::WindowEvent)
        );
        assert_eq!(
            parse_hyprland_event_line("activespecialv2>>-98,special:scratch,DP-1"),
            Some(HyprlandEvent::WindowEvent)
        );
        assert_eq!(
            parse_hyprland_event_line("pin>>0x1234,1"),
            Some(HyprlandEvent::WindowEvent)
        );
        assert_eq!(
            parse_hyprland_event_line("changefloatingmode>>0x1234,1"),
            Some(HyprlandEvent::WindowEvent)
        );
        assert_eq!(
            parse_hyprland_event_line("togglegroup>>1,0x1234"),
            Some(HyprlandEvent::WindowEvent)
        );
        assert_eq!(
            parse_hyprland_event_line("moveintogroup>>0x1234"),
            Some(HyprlandEvent::WindowEvent)
        );
        assert_eq!(
            parse_hyprland_event_line("moveoutofgroup>>0x1234"),
            Some(HyprlandEvent::WindowEvent)
        );
        assert_eq!(
            parse_hyprland_event_line("activewindow>>foot,bash"),
            Some(HyprlandEvent::ActiveWindowChanged(
                "foot".to_owned(),
                "bash".to_owned()
            ))
        );
        assert_eq!(
            parse_hyprland_event_line("urgent>>0x1234"),
            Some(HyprlandEvent::Urgent("0x1234".to_owned()))
        );
        assert_eq!(
            parse_hyprland_event_line("focusedmon>>DP-1,3"),
            Some(HyprlandEvent::MonitorChanged(
                "DP-1".to_owned(),
                "3".to_owned()
            ))
        );
        assert_eq!(
            parse_hyprland_event_line("custom>>kaze-lock-keys"),
            Some(HyprlandEvent::Custom("kaze-lock-keys".to_owned()))
        );
    }

    #[test]
    fn logout_stays_within_the_current_compositor_or_session() {
        for (uwsm, name, value, expected) in [
            (true, "HYPRLAND_INSTANCE_SIGNATURE", "instance", "uwsm stop"),
            (
                false,
                "HYPRLAND_INSTANCE_SIGNATURE",
                "instance",
                "hyprctl dispatch exit",
            ),
            (
                false,
                "NIRI_SOCKET",
                "socket",
                "niri msg action quit --skip-confirmation",
            ),
            (false, "SWAYSOCK", "socket", "swaymsg exit"),
            (false, "XDG_CURRENT_DESKTOP", "scroll", "scrollmsg exit"),
            (false, "XDG_SESSION_DESKTOP", "river", "riverctl exit"),
            (false, "LABWC_PID", "1234", "labwc --exit"),
            (
                false,
                "XDG_CURRENT_DESKTOP",
                "MangoWC",
                "mmsg dispatch quit",
            ),
            (
                false,
                "XDG_CURRENT_DESKTOP",
                "dwl",
                "loginctl terminate-session c12",
            ),
            (
                false,
                "XDG_CURRENT_DESKTOP",
                "generic",
                "loginctl terminate-session c12",
            ),
        ] {
            let (program, args) = logout_command(uwsm, |key| {
                if key == name {
                    Some(value.into())
                } else {
                    (key == "XDG_SESSION_ID").then(|| "c12".into())
                }
            })
            .expect("logout command");
            assert_eq!(format!("{program} {}", args.join(" ")), expected);
            assert!(args.iter().all(|arg| arg != "terminate-user"));
        }
        for id in [None, Some(""), Some("  "), Some("--all")] {
            assert!(logout_command(false, |key| if key == "XDG_SESSION_ID" {
                id.map(str::to_owned)
            } else {
                None
            })
            .is_none());
        }
    }

    #[test]
    fn session_command_precedence_preserves_overrides_and_defaults() {
        let power = ShellSessionPowerConfig {
            suspend: Some(" do-sleep ".into()),
            reboot: Some("do-reboot".into()),
            shutdown: Some("do-stop".into()),
        };
        for (action, configured, default) in [
            (SessionAction::Suspend, "do-sleep", "suspend"),
            (SessionAction::Reboot, "do-reboot", "reboot"),
            (SessionAction::Shutdown, "do-stop", "poweroff"),
        ] {
            assert_eq!(
                resolve_session_action(action.clone(), Some(" custom "), &power),
                SessionAction::Shell("custom".into())
            );
            assert_eq!(
                resolve_session_action(action.clone(), Some(" "), &power),
                SessionAction::Shell(configured.into())
            );
            let fallback = resolve_session_action(action, None, &Default::default());
            assert_eq!(
                session_command_for(fallback, None),
                Some(("systemctl".into(), vec![default.into()]))
            );
        }
    }

    #[test]
    fn maps_session_actions() {
        let actions = [
            (SessionAction::Suspend, "systemctl", vec!["suspend"]),
            (SessionAction::Hibernate, "systemctl", vec!["hibernate"]),
            (SessionAction::Reboot, "systemctl", vec!["reboot"]),
            (SessionAction::Shutdown, "systemctl", vec!["poweroff"]),
        ];
        for (action, program, args) in actions {
            let expected = Some((
                program.to_owned(),
                args.into_iter().map(str::to_owned).collect(),
            ));
            assert_eq!(session_command_for(action.clone(), None), expected);
            assert_eq!(session_command_for(action, Some("instance")), expected);
        }
        assert_eq!(session_command_for(SessionAction::Lock, None), None);
        assert_eq!(
            session_command_for(SessionAction::Lock, Some("instance")),
            None
        );
        assert_eq!(session_command_for(SessionAction::Command, None), None);
    }

    #[test]
    fn stream_handles_partial_lines_and_eof() -> io::Result<()> {
        let (mut writer, reader) = UnixStream::pair()?;
        let mut stream = event_stream(reader)?;
        writer.write_all(b"workspace>>")?;
        assert!(stream.drain_events().is_empty());
        assert!(!stream.is_closed());
        writer.write_all(b"2\nurgent>>0x12")?;
        assert_eq!(
            stream.drain_events(),
            vec![HyprlandEvent::WorkspaceChanged("2".to_owned())]
        );
        writer.write_all(b"34\n")?;
        assert_eq!(
            stream.drain_events(),
            vec![HyprlandEvent::Urgent("0x1234".to_owned())]
        );
        drop(writer);
        assert!(stream.drain_events().is_empty());
        assert!(stream.is_closed());
        Ok(())
    }

    #[test]
    fn stream_discards_oversized_partial_line_and_recovers() -> io::Result<()> {
        let (mut writer, reader) = UnixStream::pair()?;
        let mut stream = event_stream(reader)?;
        let writer_thread = std::thread::spawn(move || -> io::Result<()> {
            let chunk = vec![b'x'; 16 * 1024];
            for _ in 0..18 {
                writer.write_all(&chunk)?;
            }
            writer.write_all(b"workspace>>ignored\nworkspace>>9\n")?;
            writer.flush()
        });
        let mut collected = Vec::new();
        for _ in 0..64 {
            collected.extend(stream.drain_events());
            if !collected.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        writer_thread
            .join()
            .map_err(|_| io::Error::other("writer thread panicked"))??;
        collected.extend(stream.drain_events());
        assert_eq!(
            collected,
            vec![HyprlandEvent::WorkspaceChanged("9".to_owned())]
        );
        assert!(stream.pending.len() <= MAX_PENDING_BYTES);
        Ok(())
    }

    #[test]
    fn verify_user_password_builds_runtime_with_io_driver() {
        let result = verify_user_password("non-empty-probe");
        assert!(!matches!(result, Ok(true)));
    }

    #[test]
    fn stream_preserves_non_utf8_xwayland_window_event() -> io::Result<()> {
        let (mut writer, reader) = UnixStream::pair()?;
        let mut stream = event_stream(reader)?;
        let mut payload = b"activewindow>>xwayland,Title ".to_vec();
        payload.extend_from_slice(&[0xff, 0xfe, b'\n']);
        writer.write_all(&payload)?;
        let events = stream.drain_events();
        assert_eq!(events.len(), 1);
        assert!(matches!(
            &events[0],
            HyprlandEvent::ActiveWindowChanged(class, title)
                if class == "xwayland" && title.starts_with("Title ")
        ));
        Ok(())
    }
}
