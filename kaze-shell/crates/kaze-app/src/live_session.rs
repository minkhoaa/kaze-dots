#![deny(clippy::unwrap_used)]

use kaze_auth::pam_authenticator::{authenticate_current_user_bytes, current_username};
use kaze_auth::pam_helper_protocol::Status;
use kaze_shell_session::session_menu::SessionAction;
use std::io::{self, Read};
use std::os::fd::RawFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};

pub fn verify_user_password(password: &str) -> Result<bool, String> {
    if password.is_empty() {
        return Ok(false);
    }
    let password = password.as_bytes().to_vec();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime
        .block_on(authenticate_current_user_bytes(password))
        .map(|reply| reply.status == Status::Success)
        .map_err(|error| error.to_string())
}

pub fn session_command_for(
    action: SessionAction,
    hypr_sig: Option<&str>,
) -> Option<(String, Vec<String>)> {
    let (program, args): (&str, Vec<String>) = match action {
        SessionAction::Logout => {
            if hypr_sig.is_some() {
                ("hyprctl", ["dispatch", "exit"].map(str::to_owned).to_vec())
            } else {
                let username = current_username()?.into_string().ok()?;
                ("loginctl", vec!["terminate-user".to_owned(), username])
            }
        }
        SessionAction::Suspend => ("systemctl", vec!["suspend".to_owned()]),
        SessionAction::Hibernate => ("systemctl", vec!["hibernate".to_owned()]),
        SessionAction::Reboot => ("systemctl", vec!["reboot".to_owned()]),
        SessionAction::Shutdown => ("systemctl", vec!["poweroff".to_owned()]),
        SessionAction::Lock | SessionAction::Command => return None,
    };
    Some((program.to_owned(), args))
}

pub fn run_session_action(action: SessionAction) -> Result<(), String> {
    let hypr_sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok();
    let Some((program, args)) = session_command_for(action, hypr_sig.as_deref()) else {
        return if action == SessionAction::Lock {
            Ok(())
        } else {
            Err("unsupported session action".to_owned())
        };
    };
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HyprlandEvent {
    WorkspaceChanged(String),
    ActiveWindowChanged(String, String),
    MonitorChanged(String, String),
    Urgent(String),
}

pub fn parse_hyprland_event_line(line: &str) -> Option<HyprlandEvent> {
    let (kind, value) = line.trim_end_matches(['\r', '\n']).split_once(">>")?;
    match kind {
        "workspace" => Some(HyprlandEvent::WorkspaceChanged(value.to_owned())),
        "activewindow" => {
            let (class, title) = value.split_once(',')?;
            Some(HyprlandEvent::ActiveWindowChanged(
                class.to_owned(),
                title.to_owned(),
            ))
        }
        "focusedmon" => {
            let (monitor, workspace) = value.split_once(',')?;
            Some(HyprlandEvent::MonitorChanged(
                monitor.to_owned(),
                workspace.to_owned(),
            ))
        }
        "urgent" => Some(HyprlandEvent::Urgent(value.to_owned())),
        _ => None,
    }
}

pub struct HyprlandEventStream {
    stream: UnixStream,
    pending: Vec<u8>,
    closed: bool,
}

impl HyprlandEventStream {
    pub fn connect() -> Option<Self> {
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")?;
        let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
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
                    self.pending.extend_from_slice(&buffer[..count]);
                    while let Some(index) = self.pending.iter().position(|byte| *byte == b'\n') {
                        let line: Vec<_> = self.pending.drain(..=index).collect();
                        if let Ok(line) = std::str::from_utf8(&line) {
                            if let Some(event) = parse_hyprland_event_line(line) {
                                events.push(event);
                            }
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
        })
    }

    #[test]
    fn parses_hyprland_event_lines() {
        assert_eq!(
            parse_hyprland_event_line("workspace>>2"),
            Some(HyprlandEvent::WorkspaceChanged("2".to_owned()))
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
            assert_eq!(session_command_for(action, None), expected);
            assert_eq!(session_command_for(action, Some("instance")), expected);
        }
        assert_eq!(
            session_command_for(SessionAction::Logout, Some("instance")),
            Some((
                "hyprctl".to_owned(),
                vec!["dispatch".to_owned(), "exit".to_owned()]
            ))
        );
        let expected_logout = current_username()
            .and_then(|user| user.into_string().ok())
            .map(|user| {
                (
                    "loginctl".to_owned(),
                    vec!["terminate-user".to_owned(), user],
                )
            });
        assert_eq!(
            session_command_for(SessionAction::Logout, None),
            expected_logout
        );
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
    fn verify_user_password_builds_runtime_with_io_driver() {
        let result = verify_user_password("non-empty-probe");
        assert!(!matches!(result, Ok(true)));
    }
}
