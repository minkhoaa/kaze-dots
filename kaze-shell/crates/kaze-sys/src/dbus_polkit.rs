#![deny(clippy::unwrap_used)]

use calloop::channel::Sender as CalloopSender;
use kaze_core::{PolkitRequest, SystemEvent};
use std::collections::{HashMap, VecDeque};
use std::ffi::CStr;
use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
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

fn unix_user_uids(identities: &[(String, HashMap<String, OwnedValue>)]) -> Vec<u32> {
    identities
        .iter()
        .filter(|(kind, _)| kind == "unix-user")
        .filter_map(|(_, details)| {
            let val = details.get("uid")?;
            u32::try_from(val.clone()).ok().or_else(|| {
                i32::try_from(val.clone())
                    .ok()
                    .and_then(|v| u32::try_from(v).ok())
            })
        })
        .collect()
}

enum InternalMsg {
    Begin {
        request: PolkitRequest,
        uids: Vec<u32>,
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
        let uids = unix_user_uids(&identities);
        if cookie.is_empty() || !valid_helper_line(&cookie, 4096) || uids.is_empty() {
            return Err(PolkitDBusError::Failed(
                "Invalid authentication request".into(),
            ));
        }
        let mut identities = Vec::new();
        for user in uids.iter().copied().filter_map(resolve_uid_username) {
            if !identities.contains(&user) {
                identities.push(user);
            }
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
                uids,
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

enum HelperBackend<'a> {
    System {
        socket: &'a Path,
        executable: &'a Path,
    },
    Private(PrivateAuthority),
    Unavailable,
}

struct PrivateAuthority {
    conn: Connection,
    owner: OwnedUniqueName,
    uid: u32,
    user: String,
    executable: PathBuf,
}

fn is_system_bus(address: &str) -> bool {
    let (address, options) = address.split_once(',').unwrap_or((address, ""));
    matches!(
        address,
        "unix:path=/run/dbus/system_bus_socket" | "unix:path=/var/run/dbus/system_bus_socket"
    ) && (options.is_empty() || (options.starts_with("guid=") && !options.contains([',', ';'])))
}

fn private_bus_allowed(address: &str, uid: u32, owner_uid: u32) -> bool {
    if uid == 0 || !address.starts_with("unix:") || address.contains(';') {
        return false;
    }
    if owner_uid == uid {
        return true;
    }
    // A root test authority can join a user's private bus. The real system bus
    // socket is not owned by the agent's UID, even through a symlink.
    owner_uid == 0
        && address.strip_prefix("unix:path=").is_some_and(|address| {
            let (path, options) = address.split_once(',').unwrap_or((address, ""));
            (options.is_empty() || (options.starts_with("guid=") && !options.contains(',')))
                && Path::new(path).is_absolute()
                && !path.contains('%')
                && std::fs::metadata(path)
                    .is_ok_and(|socket| socket.file_type().is_socket() && socket.uid() == uid)
        })
}

impl PrivateAuthority {
    async fn resolve(conn: &Connection, owner: &OwnedUniqueName, address: &str) -> Option<Self> {
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        let dbus = zbus::fdo::DBusProxy::new(conn).await.ok()?;
        let owner_uid = dbus
            .get_connection_unix_user(owner.clone().into())
            .await
            .ok()?;
        if !private_bus_allowed(address, uid, owner_uid) {
            return None;
        }
        Some(Self {
            conn: conn.clone(),
            owner: owner.clone(),
            uid,
            user: resolve_uid_username(uid)?,
            executable: std::env::current_exe().ok()?,
        })
    }

    async fn respond(&self, cookie: &str) -> bool {
        let identity = ("unix-user", HashMap::from([("uid", Value::from(self.uid))]));
        matches!(
            tokio::time::timeout(
                HELPER_IO_TIMEOUT,
                self.conn.call_method(
                    Some(self.owner.as_str()),
                    AUTHORITY_PATH,
                    Some(AUTHORITY_IFACE),
                    "AuthenticationAgentResponse2",
                    &(self.uid, cookie, identity),
                )
            )
            .await,
            Ok(Ok(_))
        )
    }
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
    async fn open(backend: &HelperBackend<'_>, user: &str, cookie: &str) -> io::Result<Self> {
        if user.starts_with('-') || !valid_helper_line(user, 4096) {
            return Err(io::Error::other("Invalid authentication identity"));
        }
        let (stream, mut command) = match backend {
            HelperBackend::System { socket, executable } => (
                tokio::time::timeout(HELPER_IO_TIMEOUT, UnixStream::connect(socket))
                    .await
                    .ok()
                    .and_then(Result::ok),
                Command::new(executable),
            ),
            HelperBackend::Private(authority) if user == authority.user => {
                let mut cmd = Command::new(&authority.executable);
                cmd.arg("polkit-pam-worker");
                (None, cmd)
            }
            HelperBackend::Private(_) | HelperBackend::Unavailable => {
                return Err(io::Error::other(
                    "Private authority requires the current user",
                ))
            }
        };
        let (child, input, output): (_, HelperWrite, HelperRead) = if let Some(stream) = stream {
            if stream.peer_cred()?.uid() != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Untrusted Polkit helper socket",
                ));
            }
            let (output, input) = stream.into_split();
            (None, Box::new(input), Box::new(output))
        } else {
            let mut child = command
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
            if matches!(backend, HelperBackend::System { .. }) {
                // Socket helpers read the identity on stdin; legacy helpers take argv[1].
                if helper.child.is_none() {
                    helper.send_line(user).await?;
                }
                helper.send_line(cookie).await?;
            }
            Ok(())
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

    async fn finish(mut self) -> bool {
        drop(self.input);
        let Some(ref mut child) = self.child else {
            return true;
        };
        match tokio::time::timeout(HELPER_IO_TIMEOUT, child.wait()).await {
            Ok(Ok(status)) => status.success(),
            _ => {
                let _ = child.kill().await;
                false
            }
        }
    }

    async fn stop(mut self) {
        // Closing both halves cancels a socket-activated conversation; it is not our process.
        drop(self.input);
        drop(self.lines);
        if let Some(ref mut child) = self.child {
            let _ = child.start_kill();
            let _ = child.wait().await;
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
        // System helpers sanitize the environment (or run under systemd) and answer on
        // the real system bus. An explicitly selected private authority receives
        // our unprivileged, same-user PAM response directly on its own bus.
        let backend = match std::env::var("DBUS_SYSTEM_BUS_ADDRESS") {
            Ok(address) if !is_system_bus(&address) => {
                let private = match authority.get() {
                    Some(owner) => tokio::time::timeout(
                        HELPER_IO_TIMEOUT,
                        PrivateAuthority::resolve(&conn, owner, &address),
                    )
                    .await
                    .ok()
                    .flatten(),
                    None => None,
                };
                private.map_or(HelperBackend::Unavailable, HelperBackend::Private)
            }
            Err(std::env::VarError::NotUnicode(_)) => HelperBackend::Unavailable,
            _ => HelperBackend::System {
                socket: Path::new(HELPER_SOCKET),
                executable: Path::new(DEFAULT_HELPER_PATH),
            },
        };
        run_polkit_coordinator(backend, event_tx, cmd_rx, internal_rx).await;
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
    backend: &HelperBackend<'_>,
    user: &str,
    cookie: &str,
    tx: &CalloopSender<SystemEvent>,
) -> Option<ActiveHelper> {
    match ActiveHelper::open(backend, user, cookie).await {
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
    backend: HelperBackend<'_>,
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
                // Only publish the head. A new cookie gets a fresh surface and keyboard focus.
                let _ = event_tx.send(SystemEvent::PolkitBegin(entry.request.clone()));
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
            CoordinatorEvent::Authority(InternalMsg::Begin {
                mut request,
                uids,
                reply,
            }) => {
                // An unusable identity still gets a cancellable modal, not a helper.
                match &backend {
                    HelperBackend::Private(authority) => {
                        request.identities.clear();
                        if uids.contains(&authority.uid) {
                            request.identities.push(authority.user.clone());
                        }
                    }
                    HelperBackend::Unavailable => request.identities.clear(),
                    HelperBackend::System { .. } => {}
                }
                let duplicate = active
                    .iter()
                    .chain(&queue)
                    .any(|entry| entry.request.cookie == request.cookie);
                if duplicate {
                    let _ = reply.send(Err(PolkitDBusError::Failed(
                        "Duplicate authentication cookie".into(),
                    )));
                } else {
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
                    let _ = event_tx.send(SystemEvent::PolkitCancel { cookie });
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
                    helper = start_helper(&backend, &user, &cookie, &event_tx).await;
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
                let terminal = matches!(line, HelperLine::Success | HelperLine::Failure);
                let mut helper_succeeded = line == HelperLine::Success;
                match line {
                    HelperLine::Prompt { msg, echo } => {
                        let Some(h) = &mut helper else {
                            continue;
                        };
                        h.waiting_for_response = true;
                        if let Some(secret) = h.queued_password.take().filter(|_| !echo) {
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
                if terminal {
                    if let Some(h) = helper.take() {
                        helper_succeeded &= h.finish().await;
                    }
                } else {
                    stop_helper(&mut helper).await;
                }
                let success = helper_succeeded
                    && match &backend {
                        // System helpers send the privileged response before printing SUCCESS.
                        HelperBackend::System { .. } => true,
                        HelperBackend::Private(authority) => authority.respond(&cookie).await,
                        HelperBackend::Unavailable => false,
                    };
                if helper_succeeded && !success {
                    let _ = event_tx.send(SystemEvent::PolkitError {
                        cookie: cookie.clone(),
                        message: "Polkit authority rejected the authentication response".into(),
                    });
                }
                let _ = event_tx.send(SystemEvent::PolkitComplete { cookie, success });
                if success {
                    if let Some(done) = active.take() {
                        let _ = done.reply.send(Ok(()));
                    }
                }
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

    #[test]
    fn private_bus_mode_never_handles_the_system_or_root_authority() {
        assert!(private_bus_allowed("unix:path=/tmp/test-bus", 1000, 1000));
        assert!(!private_bus_allowed("", 1000, 1000));
        assert!(!private_bus_allowed("unix:path=/tmp/test-bus", 1000, 0));
        assert!(!private_bus_allowed("unix:path=/tmp/test-bus", 0, 0));
        assert!(!private_bus_allowed("tcp:host=other", 1000, 1000));
        assert!(!is_system_bus("unix:path=/tmp/kaze-test/bus"));
        assert!(!is_system_bus(
            "unix:path=/run/dbus/system_bus_socket;unix:path=/tmp/test"
        ));
        assert!(is_system_bus("unix:path=/run/dbus/system_bus_socket"));
        assert!(is_system_bus(
            "unix:path=/var/run/dbus/system_bus_socket,guid=foo"
        ));
    }

    struct TestAuthority {
        observed: mpsc::UnboundedSender<(u32, String, u32)>,
        ack: Arc<tokio::sync::Notify>,
    }

    #[zbus::interface(name = "org.freedesktop.PolicyKit1.Authority")]
    impl TestAuthority {
        #[zbus(name = "AuthenticationAgentResponse2")]
        async fn response(
            &self,
            uid: u32,
            cookie: String,
            identity: (String, HashMap<String, OwnedValue>),
        ) {
            let (kind, details) = identity;
            assert_eq!(kind, "unix-user");
            let identity = u32::try_from(details["uid"].clone()).expect("identity UID");
            self.observed
                .send((uid, cookie, identity))
                .expect("record authority response");
            self.ack.notified().await;
        }
    }

    #[tokio::test]
    async fn private_bus_retries_then_presents_unusable_identities_after_cancel() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("kaze-polkit-bus-test-{}", std::process::id()));
        std::fs::create_dir(&dir).expect("private fixture directory");
        let worker = dir.join("pam-worker");
        std::fs::write(
            &worker,
            r#"#!/bin/sh
[ "$1" = polkit-pam-worker ] || exit 1
printf 'PAM_PROMPT_ECHO_OFF Password:\n'
IFS= read -r password || exit 1
if [ "$password" = correct ]; then
    printf 'SUCCESS\n'
    printf 'finished\n' > "$0.finished"
else
    printf 'FAILURE\n'
    exit 1
fi
"#,
        )
        .expect("PAM helper protocol fixture");
        std::fs::set_permissions(&worker, std::fs::Permissions::from_mode(0o700))
            .expect("executable worker");
        let mut bus = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .arg(format!("--address=unix:path={}", dir.join("bus").display()))
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("start private bus");
        let mut stdout = BufReader::new(bus.stdout.take().expect("bus stdout"));
        let mut address = String::new();
        tokio::time::timeout(Duration::from_secs(3), stdout.read_line(&mut address))
            .await
            .expect("bus ready")
            .expect("read address");
        let address = address.trim();
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        if uid != 0 {
            assert!(private_bus_allowed(address, uid, 0));
            assert!(!private_bus_allowed(address, uid, uid.wrapping_add(1)));
        }
        let (response_tx, mut responses) = mpsc::unbounded_channel();
        let ack = Arc::new(tokio::sync::Notify::new());
        let authority = zbus::connection::Builder::address(address)
            .expect("address")
            .name(AUTHORITY_DEST)
            .expect("own authority name")
            .serve_at(
                AUTHORITY_PATH,
                TestAuthority {
                    observed: response_tx,
                    ack: Arc::clone(&ack),
                },
            )
            .expect("export authority")
            .build()
            .await
            .expect("authority connection");
        let agent = zbus::connection::Builder::address(address)
            .expect("address")
            .build()
            .await
            .expect("agent connection");
        let (int_tx, int_rx) = mpsc::unbounded_channel();
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (ev_tx, ev_rx) = calloop::channel::channel();
        let owner = authority
            .unique_name()
            .expect("authority unique name")
            .clone();
        let registered = Arc::new(OnceLock::new());
        registered.set(owner.clone()).expect("register sender");
        agent
            .object_server()
            .at(
                AGENT_OBJECT_PATH,
                PolkitAgentInterface {
                    tx: int_tx,
                    authority: registered,
                },
            )
            .await
            .expect("export agent");
        let user = resolve_uid_username(uid).expect("current account");
        let private = if uid == 0 {
            // Root is forbidden in production; still exercise the wire protocol in root CI.
            PrivateAuthority {
                conn: agent.clone(),
                owner,
                uid,
                user: user.clone(),
                executable: worker,
            }
        } else {
            PrivateAuthority {
                executable: worker,
                ..PrivateAuthority::resolve(&agent, &owner, address)
                    .await
                    .expect("same-UID private bus")
            }
        };
        let handle = tokio::spawn(run_polkit_coordinator(
            HelperBackend::Private(private),
            ev_tx,
            cmd_rx,
            int_rx,
        ));
        let sender = |cookie: &'static str, uids: Vec<u32>| {
            let conn = authority.clone();
            let dest = agent.unique_name().expect("agent unique name").to_owned();
            tokio::spawn(async move {
                conn.call_method(
                    Some(dest.as_str()),
                    AGENT_OBJECT_PATH,
                    Some("org.freedesktop.PolicyKit1.AuthenticationAgent"),
                    "BeginAuthentication",
                    &(
                        "org.example.test",
                        "Authenticate",
                        "",
                        HashMap::<String, String>::new(),
                        cookie,
                        uids.into_iter()
                            .map(|uid| ("unix-user", HashMap::from([("uid", Value::from(uid))])))
                            .collect::<Vec<_>>(),
                    ),
                )
                .await
            })
        };
        let mut first = sender("first", vec![uid, if uid == 0 { 65534 } else { 0 }]);
        next_event(&ev_rx, |e| {
            matches!(e, SystemEvent::PolkitBegin(r) if r.cookie == "first" && r.identities == [user.as_str()])
        }).await;
        let second = sender("second", vec![uid]);
        let submit = |password: &str| {
            cmd_tx
                .send(PolkitCmd::SubmitPassword {
                    cookie: "first".into(),
                    user: user.clone(),
                    password: Zeroizing::new(password.into()),
                })
                .expect("submit password")
        };
        submit("wrong");
        next_event(&ev_rx, |e| matches!(e, SystemEvent::PolkitComplete { cookie, success: false } if cookie == "first")).await;
        assert!(responses.try_recv().is_err());
        assert!(!first.is_finished());
        submit("correct");
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(3), responses.recv())
                .await
                .expect("response")
                .expect("authority called"),
            (uid, "first".into(), uid)
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("pam-worker.finished"))
                .expect("helper exited normally"),
            "finished\n"
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(40), &mut first)
                .await
                .is_err(),
            "BeginAuthentication must wait until Response2 is acknowledged"
        );
        ack.notify_one();
        tokio::time::timeout(Duration::from_secs(3), first)
            .await
            .expect("first cookie completes")
            .expect("task")
            .expect("BeginAuthentication succeeds");
        next_event(
            &ev_rx,
            |e| matches!(e, SystemEvent::PolkitBegin(r) if r.cookie == "second"),
        )
        .await;
        authority
            .call_method(
                agent.unique_name().map(|name| name.as_str()),
                AGENT_OBJECT_PATH,
                Some("org.freedesktop.PolicyKit1.AuthenticationAgent"),
                "CancelAuthentication",
                &("second",),
            )
            .await
            .expect("cancel while BeginAuthentication is outstanding");
        let err = tokio::time::timeout(Duration::from_secs(3), second)
            .await
            .expect("second cookie completes")
            .expect("task")
            .expect_err("cancelled");
        assert!(
            matches!(err, zbus::Error::MethodError(name, _, _) if name.as_str() == "org.freedesktop.PolicyKit1.Error.Cancelled")
        );
        for (cookie, unavailable_uid) in [
            ("foreign", if uid == 65534 { 0 } else { 65534 }),
            ("missing", u32::MAX),
        ] {
            let request = sender(cookie, vec![unavailable_uid]);
            next_event(&ev_rx, |e| {
                matches!(e, SystemEvent::PolkitBegin(r) if r.cookie == cookie && r.identities.is_empty())
            })
            .await;
            cmd_tx
                .send(PolkitCmd::Cancel {
                    cookie: cookie.into(),
                })
                .expect("cancel unavailable identity from modal");
            let err = tokio::time::timeout(Duration::from_secs(3), request)
                .await
                .expect("cancel completes request")
                .expect("task")
                .expect_err("cancelled");
            assert!(
                matches!(err, zbus::Error::MethodError(name, _, _) if name.as_str() == "org.freedesktop.PolicyKit1.Error.Cancelled")
            );
            assert!(responses.try_recv().is_err());
        }
        drop(cmd_tx);
        handle.await.expect("coordinator exits");
        bus.kill().await.expect("reap private bus");
        std::fs::remove_dir_all(dir).expect("fixture cleanup");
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
            uids: Vec::new(),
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

    async fn helper_pid(rx: &calloop::channel::Channel<SystemEvent>, cookie: &str) -> u32 {
        let pid = std::cell::Cell::new(None);
        next_event(rx, |event| {
            if let SystemEvent::PolkitPrompt {
                cookie: actual,
                prompt,
                ..
            } = event
            {
                if actual == cookie {
                    pid.set(Some(prompt.parse().expect("test helper PID")));
                    return true;
                }
            }
            false
        })
        .await;
        pid.get().expect("helper PID")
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
elif [ "$answer" = hold ]; then
    printf 'PAM_PROMPT_ECHO_OFF %s\n' "$$"
    IFS= read -r next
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
                HelperBackend::System {
                    socket: &fixture.with_extension("socket"),
                    executable: &fixture,
                },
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
            |e| matches!(e, SystemEvent::PolkitBegin(request) if request.cookie == "first"),
        )
        .await;
        assert!(ev_rx.try_recv().is_err()); // No second modal and no helper before submit.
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
            |e| matches!(e, SystemEvent::PolkitBegin(request) if request.cookie == "second"),
        )
        .await;
        submit("second", "hold");
        let authority_helper_pid = helper_pid(&ev_rx, "second").await;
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
        assert!(!Path::new(&format!("/proc/{authority_helper_pid}")).exists());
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
            next_event(
                &ev_rx,
                |e| matches!(e, SystemEvent::PolkitBegin(r) if r.cookie == cookie),
            )
            .await;
            submit(&cookie, "hold");
            let pid = helper_pid(&ev_rx, &cookie).await;
            cmd_tx.send(PolkitCmd::Cancel { cookie }).expect("cancel");
            assert!(matches!(
                tokio::time::timeout(Duration::from_secs(3), reply)
                    .await
                    .expect("cancel settles")
                    .expect("reply"),
                Err(PolkitDBusError::Cancelled(_))
            ));
            assert!(
                !Path::new(&format!("/proc/{pid}")).exists(),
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
