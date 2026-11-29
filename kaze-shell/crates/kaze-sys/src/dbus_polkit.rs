#![deny(clippy::unwrap_used)]

use calloop::channel::Sender as CalloopSender;
use kaze_core::{PolkitRequest, SystemEvent};
use std::collections::{HashMap, VecDeque};
use std::ffi::CStr;
use std::io;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};
use zbus::message::Header;
use zbus::names::{OwnedUniqueName, WellKnownName};
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;
use zeroize::Zeroizing;

const AGENT_OBJECT_PATH: &str = "/org/kaze/PolicyKit1/AuthenticationAgent";
const AUTHORITY_DEST: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY_IFACE: &str = "org.freedesktop.PolicyKit1.Authority";
const DEFAULT_HELPER_PATH: &str = "/usr/lib/polkit-1/polkit-agent-helper-1";
const HELPER_SOCKET: &str = "/run/polkit/agent-helper.socket";
const HELPER_IO_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
pub enum PolkitDBusError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Cancelled(String),
    Failed(String),
}

pub enum PolkitCmd {
    SubmitPassword {
        cookie: String,
        user: String,
        password: Zeroizing<String>,
    },
    Cancel {
        cookie: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperLine {
    Prompt { msg: String, echo: bool },
    Error(String),
    Info(String),
    Success,
    Failure,
    Unknown,
}

pub fn parse_helper_line(line: &str) -> HelperLine {
    let line = line.trim_end_matches(['\r', '\n']);
    let (command, text) = line.split_once(' ').unwrap_or((line, ""));
    match command {
        "PAM_PROMPT_ECHO_OFF" | "PAM_PROMPT_ECHO_ON" => HelperLine::Prompt {
            msg: decode_helper_text(text),
            echo: command == "PAM_PROMPT_ECHO_ON",
        },
        "PAM_ERROR_MSG" => HelperLine::Error(decode_helper_text(text)),
        "PAM_TEXT_INFO" => HelperLine::Info(decode_helper_text(text)),
        "SUCCESS" if line == command => HelperLine::Success,
        "FAILURE" if line == command => HelperLine::Failure,
        _ => HelperLine::Unknown,
    }
}

fn decode_helper_text(text: &str) -> String {
    // The PAM helper writes GLib-escaped lines (octal escapes encode UTF-8 bytes).
    let mut chars = text.trim().bytes().peekable();
    let mut decoded = Vec::with_capacity(text.len());
    while let Some(b) = chars.next() {
        decoded.push(if b == b'\\' {
            match chars.next() {
                Some(b'n') => b'\n',
                Some(b'r') => b'\r',
                Some(b't') => b'\t',
                Some(b'b') => b'\x08',
                Some(b'f') => b'\x0c',
                Some(b'v') => b'\x0b',
                Some(b'a') => b'\x07',
                Some(oct @ b'0'..=b'7') => {
                    let mut value = oct - b'0';
                    for _ in 0..2 {
                        let Some(next) = chars.next_if(|b| (b'0'..=b'7').contains(b)) else {
                            break;
                        };
                        value = (value << 3) | (next - b'0');
                    }
                    value
                }
                Some(other) => other,
                None => b'\\',
            }
        } else {
            b
        });
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn valid_helper_line(text: &str, limit: usize) -> bool {
    text.len() <= limit && !text.contains(['\r', '\n', '\0'])
}

fn resolve_uid_username(uid: u32) -> Option<String> {
    // SAFETY: `getpwuid` returns pointer to static passwd entry or null; immediately copied out.
    unsafe {
        let pw = libc::getpwuid(uid);
        if !pw.is_null() && !(*pw).pw_name.is_null() {
            if let Ok(name) = CStr::from_ptr((*pw).pw_name).to_str() {
                if !name.is_empty() {
                    return Some(name.to_string());
                }
            }
        }
    }
    None
}

pub fn extract_identities(identities: &[(String, HashMap<String, OwnedValue>)]) -> Vec<String> {
    let mut out = Vec::new();
    for (kind, details) in identities {
        if kind != "unix-user" {
            continue;
        }
        if let Some(val) = details.get("uid") {
            let uid = u32::try_from(val.clone()).ok().or_else(|| {
                i32::try_from(val.clone())
                    .ok()
                    .and_then(|v| u32::try_from(v).ok())
            });
            if let Some(name) = uid
                .and_then(resolve_uid_username)
                .filter(|name| !out.contains(name))
            {
                out.push(name);
            }
        }
    }
    out
}

enum InternalMsg {
    Begin {
        request: PolkitRequest,
        reply: oneshot::Sender<Result<(), PolkitDBusError>>,
    },
    Cancel {
        cookie: String,
        done: oneshot::Sender<()>,
    },
}

enum CoordinatorEvent {
    Authority(InternalMsg),
    Command(PolkitCmd),
    Helper(HelperLine),
}

struct PolkitAgentInterface {
    tx: mpsc::UnboundedSender<InternalMsg>,
    authority: Arc<OnceLock<OwnedUniqueName>>,
}

impl PolkitAgentInterface {
    fn check_sender(&self, header: &Header<'_>) -> Result<(), PolkitDBusError> {
        if self
            .authority
            .get()
            .zip(header.sender())
            .is_some_and(|(owner, sender)| owner.as_str() == sender.as_str())
        {
            Ok(())
        } else {
            Err(PolkitDBusError::Failed(
                "Not the registered Polkit authority".into(),
            ))
        }
    }
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl PolkitAgentInterface {
    #[allow(clippy::too_many_arguments)] // The authority defines this D-Bus method signature.
    async fn begin_authentication(
        &self,
        action_id: String,
        message: String,
        icon_name: String,
        details: HashMap<String, String>,
        cookie: String,
        identities: Vec<(String, HashMap<String, OwnedValue>)>,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), PolkitDBusError> {
        self.check_sender(&header)?;
        let identities = extract_identities(&identities);
        if cookie.is_empty() || !valid_helper_line(&cookie, 4096) || identities.is_empty() {
            return Err(PolkitDBusError::Failed(
                "Invalid authentication request".into(),
            ));
        }
        let mut sorted_details: Vec<(String, String)> = details.into_iter().collect();
        sorted_details.sort_by(|a, b| a.0.cmp(&b.0));
        let request = PolkitRequest {
            cookie,
            action_id,
            message,
            icon_name,
            identities,
            details: sorted_details,
        };
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(InternalMsg::Begin {
                request,
                reply: reply_tx,
            })
            .map_err(|_| PolkitDBusError::Failed("Polkit agent stopped".into()))?;
        reply_rx.await.unwrap_or_else(|_| {
            Err(PolkitDBusError::Cancelled(
                "Authentication cancelled".into(),
            ))
        })
    }

    async fn cancel_authentication(
        &self,
        cookie: String,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), PolkitDBusError> {
        self.check_sender(&header)?;
        let (done, finished) = oneshot::channel();
        self.tx
            .send(InternalMsg::Cancel { cookie, done })
            .map_err(|_| PolkitDBusError::Failed("Polkit agent stopped".into()))?;
        finished
            .await
            .map_err(|_| PolkitDBusError::Failed("Polkit agent stopped".into()))
    }
}

async fn resolve_session_id(conn: &Connection) -> Option<String> {
    if let Some((id, _)) = crate::dbus_logind::resolve_active_session(conn).await {
        return Some(id);
    }
    std::env::var("XDG_SESSION_ID")
        .ok()
        .or_else(|| std::env::var("KAZE_SESSION_ID").ok())
        .filter(|s| !s.trim().is_empty())
}

struct PendingEntry {
    request: PolkitRequest,
    reply: oneshot::Sender<Result<(), PolkitDBusError>>,
}

type HelperRead = Box<dyn AsyncRead + Send + Unpin>;
type HelperWrite = Box<dyn AsyncWrite + Send + Unpin>;

struct ActiveHelper {
    child: Option<Child>,
    input: HelperWrite,
    lines: Lines<BufReader<HelperRead>>,
    user: String,
    waiting_for_response: bool,
    queued_password: Option<Zeroizing<String>>,
}

impl ActiveHelper {
    async fn open(socket: &Path, executable: &Path, user: &str, cookie: &str) -> io::Result<Self> {
        if user.starts_with('-') || !valid_helper_line(user, 4096) {
            return Err(io::Error::other("Invalid authentication identity"));
        }
        let stream = tokio::time::timeout(HELPER_IO_TIMEOUT, UnixStream::connect(socket)).await;
        let (child, input, output): (_, HelperWrite, HelperRead) = if let Ok(Ok(stream)) = stream {
            if stream.peer_cred()?.uid() != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Untrusted Polkit helper socket",
                ));
            }
            let (output, input) = stream.into_split();
            (None, Box::new(input), Box::new(output))
        } else {
            let mut child = Command::new(executable)
                .arg(user)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()?;
            let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
                let _ = child.kill().await;
                return Err(io::Error::other("Polkit helper pipes unavailable"));
            };
            (Some(child), Box::new(input), Box::new(output))
        };
        let mut helper = Self {
            child,
            input,
            lines: BufReader::new(output).lines(),
            user: user.into(),
            waiting_for_response: false,
            queued_password: None,
        };
        let result = async {
            // Newer Polkit reads the identity on its per-request socket; legacy helpers take argv[1].
            if helper.child.is_none() {
                helper.send_line(user).await?;
            }
            helper.send_line(cookie).await
        }
        .await;
        if let Err(err) = result {
            helper.stop().await;
            return Err(err);
        }
        Ok(helper)
    }

    async fn send_line(&mut self, line: &str) -> io::Result<()> {
        let mut buf = Zeroizing::new(Vec::with_capacity(line.len() + 1));
        buf.extend_from_slice(line.as_bytes());
        buf.push(b'\n');
        tokio::time::timeout(HELPER_IO_TIMEOUT, self.input.write_all(&buf)).await?
    }

    async fn answer(&mut self, password: Zeroizing<String>) -> io::Result<()> {
        if self.waiting_for_response {
            self.waiting_for_response = false;
            self.send_line(&password).await?;
        } else if self.queued_password.is_none() {
            self.queued_password = Some(password);
        }
        Ok(())
    }

    async fn stop(mut self) {
        // Close stdin first. A socket-activated helper is not our child; wait for its EOF.
        drop(self.input);
        if let Some(ref mut child) = self.child {
            drop(self.lines);
            let _ = child.start_kill();
            let _ = child.wait().await;
        } else {
            let _ = tokio::time::timeout(
                HELPER_IO_TIMEOUT,
                tokio::io::copy(&mut self.lines.into_inner(), &mut tokio::io::sink()),
            )
            .await;
        }
    }
}

async fn stop_helper(helper: &mut Option<ActiveHelper>) {
    if let Some(h) = helper.take() {
        h.stop().await;
    }
}

pub async fn run_polkit_task(
    sys_conn: Option<Connection>,
    event_tx: CalloopSender<SystemEvent>,
    cmd_rx: mpsc::UnboundedReceiver<PolkitCmd>,
) {
    let Some(conn) = sys_conn else {
        let _ = event_tx.send(SystemEvent::PolkitBusOwned(false));
        return;
    };
    let (internal_tx, internal_rx) = mpsc::unbounded_channel();
    let authority = Arc::new(OnceLock::new());
    let iface = PolkitAgentInterface {
        tx: internal_tx,
        authority: Arc::clone(&authority),
    };
    if conn
        .object_server()
        .at(AGENT_OBJECT_PATH, iface)
        .await
        .is_err()
    {
        let _ = event_tx.send(SystemEvent::PolkitBusOwned(false));
        return;
    }

    let registered = tokio::time::timeout(
        Duration::from_secs(3),
        register_with_authority(&conn, &authority),
    )
    .await
    .unwrap_or(false);
    let _ = event_tx.send(SystemEvent::PolkitBusOwned(registered));
    if registered {
        run_polkit_coordinator(
            Path::new(HELPER_SOCKET),
            Path::new(DEFAULT_HELPER_PATH),
            event_tx,
            cmd_rx,
            internal_rx,
        )
        .await;
    }
    let _ = conn
        .object_server()
        .remove::<PolkitAgentInterface, _>(AGENT_OBJECT_PATH)
        .await;
}

async fn register_with_authority(conn: &Connection, authority: &OnceLock<OwnedUniqueName>) -> bool {
    let Some(session_id) = resolve_session_id(conn).await else {
        eprintln!("kaze-sys: polkit agent skipped — no active logind session_id found");
        return false;
    };
    let subject_details = HashMap::from([("session-id", Value::from(session_id))]);
    let subject = ("unix-session", subject_details);
    let locale = std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".to_string());
    let Ok(dbus) = zbus::fdo::DBusProxy::new(conn).await else {
        return false;
    };
    let Ok(name) = WellKnownName::try_from(AUTHORITY_DEST) else {
        return false;
    };
    // Resolve the unique sender before registration, activating the authority only if needed.
    let owner = match dbus.get_name_owner(name.clone().into()).await {
        Ok(owner) => owner,
        Err(_) => {
            let _ = dbus.start_service_by_name(name.clone(), 0).await;
            let Ok(owner) = dbus.get_name_owner(name.into()).await else {
                return false;
            };
            owner
        }
    };
    let _ = authority.set(owner.clone());
    match conn
        .call_method(
            Some(owner.as_str()),
            AUTHORITY_PATH,
            Some(AUTHORITY_IFACE),
            "RegisterAuthenticationAgent",
            &(subject, locale, AGENT_OBJECT_PATH),
        )
        .await
    {
        Ok(_) => true,
        Err(err) => {
            eprintln!("kaze-sys: RegisterAuthenticationAgent failed: {err}");
            false
        }
    }
}

async fn start_helper(
    socket: &Path,
    executable: &Path,
    user: &str,
    cookie: &str,
    tx: &CalloopSender<SystemEvent>,
) -> Option<ActiveHelper> {
    match ActiveHelper::open(socket, executable, user, cookie).await {
        Ok(helper) => Some(helper),
        Err(err) => {
            let _ = tx.send(SystemEvent::PolkitError {
                cookie: cookie.into(),
                message: format!("Unable to start Polkit helper: {err}"),
            });
            let _ = tx.send(SystemEvent::PolkitComplete {
                cookie: cookie.into(),
                success: false,
            });
            None
        }
    }
}

async fn run_polkit_coordinator(
    socket: &Path,
    executable: &Path,
    event_tx: CalloopSender<SystemEvent>,
    mut cmd_rx: mpsc::UnboundedReceiver<PolkitCmd>,
    mut internal_rx: mpsc::UnboundedReceiver<InternalMsg>,
) {
    let mut queue: VecDeque<PendingEntry> = VecDeque::new();
    let mut active: Option<PendingEntry> = None;
    let mut helper: Option<ActiveHelper> = None;

    loop {
        if active.is_none() {
            active = queue.pop_front();
            if let Some(entry) = &active {
                if let Some(user) = entry.request.identities.first() {
                    helper =
                        start_helper(socket, executable, user, &entry.request.cookie, &event_tx)
                            .await;
                }
            }
        }
        let msg = tokio::select! {
            biased;
            cmd = cmd_rx.recv() => cmd.map(CoordinatorEvent::Command),
            msg = internal_rx.recv() => msg.map(CoordinatorEvent::Authority),
            line = async {
                match helper.as_mut() {
                    Some(h) => h.lines.next_line().await,
                    None => std::future::pending().await,
                }
            } => Some(CoordinatorEvent::Helper(line.ok().flatten().map_or(HelperLine::Failure, |line| parse_helper_line(&line)))),
        };
        let Some(msg) = msg else {
            break;
        };
        match msg {
            CoordinatorEvent::Authority(InternalMsg::Begin { request, reply }) => {
                let duplicate = active
                    .iter()
                    .chain(&queue)
                    .any(|entry| entry.request.cookie == request.cookie);
                if duplicate {
                    let _ = reply.send(Err(PolkitDBusError::Failed(
                        "Duplicate authentication cookie".into(),
                    )));
                } else {
                    let _ = event_tx.send(SystemEvent::PolkitBegin(request.clone()));
                    queue.push_back(PendingEntry { request, reply });
                }
            }
            cancel @ (CoordinatorEvent::Authority(InternalMsg::Cancel { .. })
            | CoordinatorEvent::Command(PolkitCmd::Cancel { .. })) => {
                let (cookie, done) = match cancel {
                    CoordinatorEvent::Authority(InternalMsg::Cancel { cookie, done }) => {
                        (cookie, Some(done))
                    }
                    CoordinatorEvent::Command(PolkitCmd::Cancel { cookie }) => (cookie, None),
                    _ => unreachable!(),
                };
                let cancelled = if active.as_ref().is_some_and(|a| a.request.cookie == cookie) {
                    stop_helper(&mut helper).await;
                    active.take()
                } else {
                    queue
                        .iter()
                        .position(|a| a.request.cookie == cookie)
                        .and_then(|idx| queue.remove(idx))
                };
                if let Some(entry) = cancelled {
                    let _ = entry.reply.send(Err(PolkitDBusError::Cancelled(
                        "Authentication cancelled".into(),
                    )));
                    if done.is_some() {
                        let _ = event_tx.send(SystemEvent::PolkitCancel { cookie });
                    }
                }
                if let Some(done) = done {
                    let _ = done.send(());
                }
            }
            CoordinatorEvent::Command(PolkitCmd::SubmitPassword {
                cookie,
                user,
                password,
            }) => {
                if !active.as_ref().is_some_and(|entry| {
                    entry.request.cookie == cookie && entry.request.identities.contains(&user)
                }) {
                    continue;
                }
                // Linux-PAM's helper reads one response with fgets(PAM_MAX_RESP_SIZE).
                if !valid_helper_line(&password, 510) {
                    stop_helper(&mut helper).await;
                    let _ = event_tx.send(SystemEvent::PolkitError {
                        cookie: cookie.clone(),
                        message: "Invalid authentication response".into(),
                    });
                    let _ = event_tx.send(SystemEvent::PolkitComplete {
                        cookie,
                        success: false,
                    });
                    continue;
                }
                if helper.as_ref().is_none_or(|h| h.user != user) {
                    stop_helper(&mut helper).await;
                    helper = start_helper(socket, executable, &user, &cookie, &event_tx).await;
                }
                if let Some(h) = &mut helper {
                    if h.answer(password).await.is_err() {
                        stop_helper(&mut helper).await;
                        let _ = event_tx.send(SystemEvent::PolkitComplete {
                            cookie,
                            success: false,
                        });
                    }
                }
            }
            CoordinatorEvent::Helper(line) => {
                let Some(entry) = &active else {
                    continue;
                };
                let cookie = entry.request.cookie.clone();
                let success = line == HelperLine::Success;
                match line {
                    HelperLine::Prompt { msg, echo } => {
                        let Some(h) = &mut helper else {
                            continue;
                        };
                        h.waiting_for_response = true;
                        if let Some(secret) = h.queued_password.take() {
                            if h.answer(secret).await.is_ok() {
                                continue;
                            }
                        } else {
                            let _ = event_tx.send(SystemEvent::PolkitPrompt {
                                cookie,
                                prompt: msg,
                                echo,
                            });
                            continue;
                        }
                    }
                    HelperLine::Error(message) => {
                        let _ = event_tx.send(SystemEvent::PolkitError { cookie, message });
                        continue;
                    }
                    HelperLine::Info(_) => continue,
                    HelperLine::Success | HelperLine::Failure | HelperLine::Unknown => {}
                }
                stop_helper(&mut helper).await;
                if success {
                    // The trusted PAM helper already sent the authority's response before SUCCESS
                    // (Response2 for the executable, Response3 for the systemd socket on Polkit 127+).
                    if let Some(done) = active.take() {
                        let _ = done.reply.send(Ok(()));
                    }
                }
                let _ = event_tx.send(SystemEvent::PolkitComplete { cookie, success });
            }
        }
    }
    stop_helper(&mut helper).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_polkit_helper_protocol_lines_cleanly() {
        assert_eq!(
            parse_helper_line("PAM_PROMPT_ECHO_OFF Password: "),
            HelperLine::Prompt {
                msg: "Password:".into(),
                echo: false
            }
        );
        assert_eq!(
            parse_helper_line("PAM_PROMPT_ECHO_ON Username:"),
            HelperLine::Prompt {
                msg: "Username:".into(),
                echo: true
            }
        );
        assert_eq!(
            parse_helper_line("PAM_ERROR_MSG Authentication failure"),
            HelperLine::Error("Authentication failure".into())
        );
        assert_eq!(
            parse_helper_line(r"PAM_ERROR_MSG R\303\251essayez\nici"),
            HelperLine::Error("Réessayez\nici".into())
        );
        assert_eq!(parse_helper_line("SUCCESS\n"), HelperLine::Success);
        assert_eq!(
            parse_helper_line("SUCCESS not authenticated"),
            HelperLine::Unknown
        );
        assert_eq!(parse_helper_line("FAILURE\r\n"), HelperLine::Failure);
        assert!(!valid_helper_line("extra\nline", 510));
        assert!(!valid_helper_line("before\0after", 510));
    }

    fn begin(
        tx: &mpsc::UnboundedSender<InternalMsg>,
        cookie: &str,
    ) -> oneshot::Receiver<Result<(), PolkitDBusError>> {
        let (reply, rx) = oneshot::channel();
        tx.send(InternalMsg::Begin {
            request: PolkitRequest {
                cookie: cookie.into(),
                action_id: "org.example.manage".into(),
                message: "Auth".into(),
                icon_name: String::new(),
                identities: vec!["alice".into()],
                details: Vec::new(),
            },
            reply,
        })
        .expect("queue request");
        rx
    }

    async fn next_event(
        rx: &calloop::channel::Channel<SystemEvent>,
        matches: impl Fn(&SystemEvent) -> bool,
    ) {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                match rx.try_recv() {
                    Ok(event) if matches(&event) => break,
                    Ok(_) => {}
                    Err(_) => tokio::time::sleep(Duration::from_millis(1)).await,
                }
            }
        })
        .await
        .expect("matching Polkit event");
    }

    #[tokio::test]
    async fn wrong_response_retries_same_cookie_and_cancel_only_reaps_its_conversation() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("kaze-polkit-test-{}", std::process::id()));
        std::fs::create_dir(&dir).expect("private helper fixture directory");
        let fixture = dir.join("helper");
        std::fs::write(
            &fixture,
            r#"#!/bin/sh
IFS= read -r cookie || exit 1
printf 'PAM_PROMPT_ECHO_OFF %s\n' "$$"
IFS= read -r answer || exit 1
if [ "$answer" = granted ]; then
    printf 'SUCCESS\n'
else
    printf 'PAM_ERROR_MSG Authentication failed\nFAILURE\n'
fi
"#,
        )
        .expect("write helper fixture");
        std::fs::set_permissions(&fixture, std::fs::Permissions::from_mode(0o700))
            .expect("executable test helper");
        let (ev_tx, ev_rx) = calloop::channel::channel();
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (int_tx, int_rx) = mpsc::unbounded_channel();
        let handle = tokio::spawn(async move {
            run_polkit_coordinator(
                &fixture.with_extension("socket"),
                &fixture,
                ev_tx,
                cmd_rx,
                int_rx,
            )
            .await;
        });

        let mut first = begin(&int_tx, "first");
        let second = begin(&int_tx, "second");
        let submit = |cookie: &str, password: &str| {
            cmd_tx
                .send(PolkitCmd::SubmitPassword {
                    cookie: cookie.into(),
                    user: "alice".into(),
                    password: Zeroizing::new(password.into()),
                })
                .expect("submit");
        };
        next_event(
            &ev_rx,
            |e| matches!(e, SystemEvent::PolkitPrompt { cookie, .. } if cookie == "first"),
        )
        .await;
        submit("first", "wrong");
        next_event(
            &ev_rx,
            |e| matches!(e, SystemEvent::PolkitError { cookie, .. } if cookie == "first"),
        )
        .await;
        next_event(&ev_rx, |e| matches!(e, SystemEvent::PolkitComplete { cookie, success: false } if cookie == "first")).await;
        assert!(matches!(
            first.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        submit("first", "granted");
        tokio::time::timeout(Duration::from_secs(3), first)
            .await
            .expect("first finishes")
            .expect("reply")
            .expect("success");
        next_event(
            &ev_rx,
            |e| matches!(e, SystemEvent::PolkitPrompt { cookie, .. } if cookie == "second"),
        )
        .await;
        let (done, finished) = oneshot::channel();
        int_tx
            .send(InternalMsg::Cancel {
                cookie: "second".into(),
                done,
            })
            .expect("authority cancels");
        tokio::time::timeout(Duration::from_secs(3), finished)
            .await
            .expect("cleanup finishes before acknowledgement")
            .expect("cancel acknowledgement");
        assert!(matches!(
            tokio::time::timeout(Duration::from_secs(3), second)
                .await
                .expect("second finishes")
                .expect("reply"),
            Err(PolkitDBusError::Cancelled(_))
        ));

        let mut unrelated = Command::new("sleep")
            .arg("30")
            .kill_on_drop(true)
            .spawn()
            .expect("unrelated child");
        for i in 0..10 {
            let cookie = format!("cancel-{i}");
            let reply = begin(&int_tx, &cookie);
            let pid = std::cell::Cell::new(0u32);
            next_event(&ev_rx, |event| match event {
                SystemEvent::PolkitPrompt {
                    cookie: actual,
                    prompt,
                    ..
                } if *actual == cookie => {
                    pid.set(prompt.parse().expect("test helper PID"));
                    true
                }
                _ => false,
            })
            .await;
            cmd_tx.send(PolkitCmd::Cancel { cookie }).expect("cancel");
            assert!(matches!(
                tokio::time::timeout(Duration::from_secs(3), reply)
                    .await
                    .expect("cancel settles")
                    .expect("reply"),
                Err(PolkitDBusError::Cancelled(_))
            ));
            assert!(
                !Path::new(&format!("/proc/{}", pid.get())).exists(),
                "own helper not reaped"
            );
        }
        assert!(unrelated.try_wait().expect("unrelated status").is_none());
        unrelated
            .kill()
            .await
            .expect("cleanup unrelated test child");
        drop(cmd_tx);
        handle.await.expect("coordinator shutdown");
        std::fs::remove_dir_all(dir).expect("fixture cleanup");
    }
}
