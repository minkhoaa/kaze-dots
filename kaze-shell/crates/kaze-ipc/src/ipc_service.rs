use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kaze_core::core::poll_source::{readable, PollFd};

use crate::cli::{find_msg_command, render_args_spec, CommandSpec};
use crate::{
    resolve_socket_path, IpcInvocationContext, CALLER_CWD_SEPARATOR, HOOK_DEPTH_SEPARATOR,
};

const MAX_COMMAND_BYTES: usize = 64 * 1024;
const MAX_DRAIN_BYTES: usize = 512 * 1024;
const MAX_CONNECTIONS: usize = 128;
const DEADLINE: Duration = Duration::from_millis(500);
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);

std::thread_local! {
    static CURRENT_CALLER_CWD: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static CURRENT_HOOK_DEPTH: Cell<u32> = const { Cell::new(0) };
    static DEFERRED_REPLY: RefCell<Option<std::sync::mpsc::Receiver<String>>> =
        const { RefCell::new(None) };
}

const DEFERRED_DEADLINE: Duration = Duration::from_secs(120);

pub fn defer_current_reply(receiver: std::sync::mpsc::Receiver<String>) {
    DEFERRED_REPLY.with(|slot| {
        *slot.borrow_mut() = Some(receiver);
    });
}

fn clear_deferred_reply() {
    DEFERRED_REPLY.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

struct DeferredReplyClearGuard;

impl DeferredReplyClearGuard {
    fn new() -> Self {
        clear_deferred_reply();
        Self
    }
}

impl Drop for DeferredReplyClearGuard {
    fn drop(&mut self) {
        clear_deferred_reply();
    }
}

struct CurrentCallerCwdScope(Option<PathBuf>, u32);

impl CurrentCallerCwdScope {
    fn new(caller_cwd: Option<PathBuf>, hook_depth: u32) -> Self {
        let prev_cwd = CURRENT_CALLER_CWD.with(|current| current.replace(caller_cwd));
        let prev_depth = CURRENT_HOOK_DEPTH.with(|current| current.replace(hook_depth));
        Self(prev_cwd, prev_depth)
    }
}

impl Drop for CurrentCallerCwdScope {
    fn drop(&mut self) {
        CURRENT_CALLER_CWD.with(|current| {
            current.replace(self.0.take());
        });
        CURRENT_HOOK_DEPTH.with(|current| {
            current.set(self.1);
        });
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IpcActionEditorVisibility {
    #[default]
    Shown,
    Hidden,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IpcHandlerOptions {
    pub action_editor_visibility: IpcActionEditorVisibility,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandlerInfo {
    pub command: &'static str,
    pub args: String,
    pub description: &'static str,
    pub action_editor_visibility: IpcActionEditorVisibility,
    pub cycles: bool,
}

impl HandlerInfo {
    pub fn signature(&self) -> String {
        if self.args.is_empty() {
            self.command.to_owned()
        } else {
            format!("{} {}", self.command, self.args)
        }
    }
}

struct Handler {
    info: HandlerInfo,
    call: Box<dyn Fn(&str) -> String>,
}

pub struct InvocationScope<'a> {
    service: &'a IpcService,
    previous: Option<IpcInvocationContext>,
}

impl<'a> InvocationScope<'a> {
    pub fn new(service: &'a IpcService, context: Option<IpcInvocationContext>) -> Self {
        Self {
            service,
            previous: service.invocation_context.replace(context),
        }
    }
}

impl Drop for InvocationScope<'_> {
    fn drop(&mut self) {
        self.service
            .invocation_context
            .replace(self.previous.take());
    }
}

struct Listener {
    socket: UnixListener,
    path: PathBuf,
    identity: (u64, u64),
}

fn lock_socket_directory(path: &Path) -> io::Result<fs::File> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no IPC socket directory"))?;
    let directory = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(parent.components().as_path())?;
    let metadata = directory.metadata()?;
    if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o022 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe IPC socket directory",
        ));
    }
    directory.try_lock().map_err(io::Error::from)?;
    Ok(directory)
}

impl Drop for Listener {
    fn drop(&mut self) {
        let Ok(_lock) = lock_socket_directory(&self.path) else {
            return;
        };
        if fs::symlink_metadata(&self.path)
            .is_ok_and(|metadata| (metadata.dev(), metadata.ino()) == self.identity)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

enum Frame {
    Read(Vec<u8>),
    Deferred(std::sync::mpsc::Receiver<String>),
    Write { reply: String, offset: usize },
}

struct Connection {
    socket: UnixStream,
    deadline: Instant,
    frame: Frame,
}

impl Connection {
    fn poll_fd(&self) -> PollFd {
        let mut fd = readable(self.socket.as_raw_fd());
        match self.frame {
            Frame::Write { .. } => fd.events = libc::POLLOUT,
            Frame::Deferred(_) => fd.events = 0,
            Frame::Read(_) => {}
        }
        fd
    }

    fn advance(&mut self, service: &IpcService, revents: i16) -> bool {
        if let Frame::Read(command) = &mut self.frame {
            clear_deferred_reply();
            let mut buffer = [0; 4096];
            let reply = loop {
                let limit = buffer
                    .len()
                    .min((MAX_COMMAND_BYTES + 1).saturating_sub(command.len()));
                if limit == 0 {
                    break "error: IPC command too large\n".to_owned();
                }
                if Instant::now() >= self.deadline {
                    if let Some(newline) = command.iter().position(|byte| *byte == b'\n') {
                        let line = &command[..newline];
                        clear_deferred_reply();
                        break service.execute_socket(line.strip_suffix(b"\r").unwrap_or(line));
                    }
                    if command.is_empty() {
                        return false;
                    }
                    break "error: incomplete IPC command\n".to_owned();
                }
                match self.socket.read(&mut buffer[..limit]) {
                    Ok(0) if command.is_empty() => return false,
                    Ok(0) => {
                        clear_deferred_reply();
                        break service.execute_socket(command);
                    }
                    Ok(count) => {
                        command.extend_from_slice(&buffer[..count]);
                        if command.len() > MAX_COMMAND_BYTES {
                            break "error: IPC command too large\n".to_owned();
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => return true,
                    Err(_) => return false,
                }
            };
            if let Some(receiver) = DEFERRED_REPLY.with(|slot| slot.borrow_mut().take()) {
                self.frame = Frame::Deferred(receiver);
                self.deadline = Instant::now() + DEFERRED_DEADLINE;
            } else {
                self.frame = Frame::Write { reply, offset: 0 };
                self.deadline = Instant::now() + DEADLINE;
            }
        }
        if let Frame::Deferred(receiver) = &self.frame {
            if revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
                return false;
            }
            match receiver.try_recv() {
                Ok(reply) => {
                    self.frame = Frame::Write { reply, offset: 0 };
                    self.deadline = Instant::now() + DEADLINE;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return false,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    return Instant::now() < self.deadline;
                }
            }
        }
        if let Frame::Write { reply, offset } = &mut self.frame {
            while *offset < reply.len() && Instant::now() < self.deadline {
                match self.socket.write(&reply.as_bytes()[*offset..]) {
                    Ok(0) => break,
                    Ok(count) => *offset += count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => return true,
                    Err(_) => break,
                }
            }
            let _ = self.socket.shutdown(std::net::Shutdown::Write);
            drain_unread_nonblocking(&mut self.socket);
        }
        false
    }
}

fn drain_unread_nonblocking(socket: &mut UnixStream) {
    let mut scratch = [0u8; 4096];
    let mut drained = 0usize;
    while drained < MAX_DRAIN_BYTES {
        let to_read = scratch.len().min(MAX_DRAIN_BYTES - drained);
        match socket.read(&mut scratch[..to_read]) {
            Ok(0) => break,
            Ok(count) => drained += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

struct InFlight<'a>(&'a Cell<usize>);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

#[derive(Default)]
pub struct IpcService {
    listener: Option<Listener>,
    connections: RefCell<BTreeMap<RawFd, Connection>>,
    in_flight: Cell<usize>,
    accept_after: Cell<Option<Instant>>,
    handlers: BTreeMap<&'static str, Handler>,
    caller_cwd: RefCell<Option<PathBuf>>,
    last_caller_cwd: RefCell<Option<PathBuf>>,
    invocation_context: RefCell<Option<IpcInvocationContext>>,
}

impl IpcService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start(&mut self) -> bool {
        resolve_socket_path().is_some_and(|path| self.start_at(path).is_ok())
    }

    pub fn start_at(&mut self, path: impl Into<PathBuf>) -> io::Result<()> {
        if self.listener.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "IPC service already started",
            ));
        }
        let path = path.into();
        let _lock = lock_socket_directory(&path)?;
        let socket = match UnixListener::bind(&path) {
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
                let metadata = fs::symlink_metadata(&path)?;
                if !metadata.file_type().is_socket()
                    || !crate::ipc_client::socket_is_stale(&path)
                    || !fs::symlink_metadata(&path).is_ok_and(|current| {
                        (current.dev(), current.ino()) == (metadata.dev(), metadata.ino())
                    })
                {
                    return Err(error);
                }
                fs::remove_file(&path)?;
                UnixListener::bind(&path)?
            }
            result => result?,
        };
        let mut bound_identity = None;
        let listener_result: io::Result<Listener> = (|| {
            let before = fs::symlink_metadata(&path)?;
            if !before.file_type().is_socket() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "bound path is not a socket",
                ));
            }
            bound_identity = Some((before.dev(), before.ino()));
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
            let metadata = fs::symlink_metadata(&path)?;
            if !metadata.file_type().is_socket()
                || (metadata.dev(), metadata.ino()) != (before.dev(), before.ino())
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "bound socket replaced during setup",
                ));
            }
            socket.set_nonblocking(true)?;
            Ok(Listener {
                socket,
                path: path.clone(),
                identity: (metadata.dev(), metadata.ino()),
            })
        })();
        let listener = match listener_result {
            Ok(listener) => listener,
            Err(error) => {
                if let Some(identity) = bound_identity {
                    remove_bound_socket_if_matches(&path, identity);
                }
                return Err(error);
            }
        };
        drop(_lock);
        self.listener = Some(listener);
        Ok(())
    }

    pub fn listen_fd(&self) -> RawFd {
        self.listener
            .as_ref()
            .map_or(-1, |listener| listener.socket.as_raw_fd())
    }

    pub fn socket_path(&self) -> Option<&Path> {
        self.listener
            .as_ref()
            .map(|listener| listener.path.as_path())
    }

    pub fn caller_cwd(&self) -> Option<PathBuf> {
        self.caller_cwd.borrow().clone()
    }

    pub fn last_caller_cwd(&self) -> Option<String> {
        self.last_caller_cwd
            .borrow()
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned())
    }

    pub fn current_caller_cwd() -> Option<String> {
        CURRENT_CALLER_CWD.with(|current| {
            current
                .borrow()
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned())
        })
    }

    pub fn current_hook_depth() -> u32 {
        CURRENT_HOOK_DEPTH.with(Cell::get)
    }

    pub fn invocation_context(&self) -> Option<IpcInvocationContext> {
        self.invocation_context.borrow().clone()
    }

    pub fn handlers(&self) -> Vec<HandlerInfo> {
        self.handlers
            .values()
            .map(|handler| handler.info.clone())
            .collect()
    }

    pub fn has_handler(&self, command: &str) -> bool {
        self.handlers.contains_key(command)
    }

    pub fn handler_cycles(&self, command: &str) -> bool {
        self.handlers
            .get(command)
            .is_some_and(|handler| handler.info.cycles)
    }

    pub fn bind(
        &mut self,
        command: &CommandSpec,
        handler: impl Fn(&str) -> String + 'static,
        options: IpcHandlerOptions,
    ) {
        self.bind_inner(command, handler, options, false);
    }

    pub fn bind_cycle(
        &mut self,
        command: &CommandSpec,
        handler: impl Fn(&str) -> String + 'static,
        options: IpcHandlerOptions,
    ) {
        self.bind_inner(command, handler, options, true);
    }

    fn bind_inner(
        &mut self,
        command: &CommandSpec,
        handler: impl Fn(&str) -> String + 'static,
        options: IpcHandlerOptions,
        cycles: bool,
    ) {
        if let Some(spec) = find_msg_command(command.name) {
            self.handlers.insert(
                spec.name,
                Handler {
                    info: HandlerInfo {
                        command: spec.name,
                        args: render_args_spec(spec),
                        description: spec.summary,
                        action_editor_visibility: options.action_editor_visibility,
                        cycles,
                    },
                    call: Box::new(handler),
                },
            );
        }
    }

    pub fn execute(&self, line: &str) -> String {
        let _clear = DeferredReplyClearGuard::new();
        self.execute_bytes(line.as_bytes())
    }

    fn execute_socket(&self, line: &[u8]) -> String {
        if line.is_empty() {
            return String::new();
        }
        let _scope = InvocationScope::new(self, None);
        self.execute_bytes(line)
    }

    fn execute_bytes(&self, line: &[u8]) -> String {
        use std::os::unix::ffi::OsStrExt;

        let previous_cwd = self.caller_cwd.borrow().clone();
        let response = (|| {
            let (hook_depth, line) = line
                .iter()
                .position(|byte| *byte == HOOK_DEPTH_SEPARATOR as u8)
                .and_then(|index| {
                    let prefix = &line[..index];
                    if prefix.is_empty() || !prefix.iter().all(u8::is_ascii_digit) {
                        return None;
                    }
                    let parsed = std::str::from_utf8(prefix).ok()?.parse::<u32>().ok()?;
                    Some((parsed, &line[index + 1..]))
                })
                .unwrap_or((0u32, line));
            let (cwd, line) = line
                .iter()
                .position(|byte| *byte == CALLER_CWD_SEPARATOR as u8)
                .and_then(|index| {
                    let prefix = &line[..index];
                    if !prefix.starts_with(b"/") || prefix.contains(&0) {
                        return None;
                    }
                    let path = Path::new(std::ffi::OsStr::from_bytes(prefix));
                    let cwd = path.is_dir().then(|| path.to_owned());
                    Some((cwd, &line[index + 1..]))
                })
                .unwrap_or((None, line));
            self.last_caller_cwd.replace(cwd.clone());
            self.caller_cwd.replace(cwd);
            let Ok(line) = std::str::from_utf8(line) else {
                return "error: invalid utf-8 command\n".to_owned();
            };
            let (command, args) = line.split_once(' ').unwrap_or((line, ""));
            if matches!(command, "--help" | "-h") {
                return self.build_help();
            }
            self.handlers.get(command).map_or_else(
                || "error: unknown command (try: kaze-shell msg --help)\n".to_owned(),
                |handler| {
                    let _scope =
                        CurrentCallerCwdScope::new(self.caller_cwd.borrow().clone(), hook_depth);
                    (handler.call)(args)
                },
            )
        })();
        self.caller_cwd.replace(previous_cwd);
        response
    }

    fn build_help(&self) -> String {
        use std::fmt::Write as _;

        let entries: Vec<_> = self
            .handlers
            .values()
            .map(|handler| (handler.info.signature(), handler.info.description))
            .collect();
        let width = entries
            .iter()
            .map(|(signature, _)| signature.len())
            .max()
            .unwrap_or(0);
        let mut out = "Usage: kaze-shell msg <command> [args]\n\nCommands:\n".to_owned();
        for (signature, description) in entries {
            if description.is_empty() {
                let _ = writeln!(out, "  {signature}");
            } else {
                let _ = writeln!(out, "  {signature:width$}  {description}");
            }
        }
        out
    }

    pub fn append_poll_fds(&self, fds: &mut Vec<PollFd>) {
        if self.listen_fd() >= 0 {
            let mut listener = readable(self.listen_fd());
            if !self.can_accept() {
                listener.events = 0;
            }
            fds.push(listener);
            fds.extend(self.connections.borrow().values().map(Connection::poll_fd));
        }
    }

    pub fn poll_timeout_ms(&self) -> i32 {
        let now = Instant::now();
        self.connections
            .borrow()
            .values()
            .map(|conn| conn.deadline)
            .chain(self.accept_after.get())
            .min()
            .map_or(-1, |deadline| {
                let nanos = deadline.saturating_duration_since(now).as_nanos();
                nanos.div_ceil(1_000_000).min(i32::MAX as u128) as i32
            })
    }

    pub fn dispatch(&self) {
        self.process_ready(&[]);
        self.accept_connections();
    }

    pub fn has_deferred(&self) -> bool {
        self.connections
            .borrow()
            .values()
            .any(|conn| matches!(conn.frame, Frame::Deferred(_)))
    }

    pub fn flush_deferred(&self) {
        if self.has_deferred() {
            self.process_ready(&[]);
        }
    }

    pub fn dispatch_poll(&self, fds: &[PollFd]) {
        let Some((listener, clients)) = fds.split_first() else {
            return;
        };
        if listener.fd != self.listen_fd() {
            return;
        }
        self.process_ready(clients);
        if listener.revents & libc::POLLIN != 0 {
            self.accept_connections();
        }
    }

    fn process_ready(&self, clients: &[PollFd]) {
        let now = Instant::now();
        let mut ready = [(0, 0i16); MAX_CONNECTIONS];
        let mut count = 0;
        for (&fd, connection) in self.connections.borrow().iter() {
            let revents = clients
                .iter()
                .find(|entry| entry.fd == fd)
                .map_or(0, |entry| entry.revents);
            if clients.is_empty() || now >= connection.deadline || revents != 0 {
                ready[count] = (fd, revents);
                count += 1;
            }
        }
        for &(fd, revents) in &ready[..count] {
            let connection = self.connections.borrow_mut().remove(&fd);
            if let Some(connection) = connection {
                self.advance_connection(fd, connection, revents);
            }
        }
    }

    fn advance_connection(&self, fd: RawFd, mut connection: Connection, revents: i16) {
        self.in_flight.set(self.in_flight.get() + 1);
        let _flight = InFlight(&self.in_flight);
        if connection.advance(self, revents) {
            self.connections.borrow_mut().insert(fd, connection);
        }
    }

    fn can_accept(&self) -> bool {
        if let Some(deadline) = self.accept_after.get() {
            if Instant::now() < deadline {
                return false;
            }
            self.accept_after.set(None);
        }
        self.in_flight.get() + self.connections.borrow().len() < MAX_CONNECTIONS
    }

    fn accept_connections(&self) {
        let Some(listener) = &self.listener else {
            return;
        };
        for _ in 0..MAX_CONNECTIONS {
            if !self.can_accept() {
                break;
            }
            let socket = match listener.socket.accept() {
                Ok((socket, _)) => socket,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) if matches!(error.raw_os_error(), Some(libc::EMFILE | libc::ENFILE)) => {
                    self.accept_after.set(Some(Instant::now() + ACCEPT_BACKOFF));
                    break;
                }
                Err(_) => break,
            };
            if !crate::ipc_client::peer_matches_euid(socket.as_raw_fd())
                || socket.set_nonblocking(true).is_err()
            {
                continue;
            }
            let fd = socket.as_raw_fd();
            let connection = Connection {
                socket,
                deadline: Instant::now() + DEADLINE,
                frame: Frame::Read(Vec::new()),
            };
            self.advance_connection(fd, connection, 0);
        }
    }
}

fn remove_bound_socket_if_matches(path: &Path, expected: (u64, u64)) {
    if fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.file_type().is_socket() && (meta.dev(), meta.ino()) == expected)
    {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IpcPollSource;
    use kaze_core::core::poll_source::PollSource;
    use std::net::Shutdown;

    #[test]
    fn framed_commands_do_not_wait_for_other_clients() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ipc.sock");
        let mut service = IpcService::new();
        service.start_at(&path)?;
        service.bind(
            find_msg_command("clipboard-copy").expect("schema"),
            |args| format!("{args}\n"),
            IpcHandlerOptions::default(),
        );
        let mut pending = UnixStream::connect(&path)?;
        pending.write_all(b"clipboard-copy legacy\r\nignored")?;
        let mut modern = UnixStream::connect(&path)?;
        modern.write_all(b"clipboard-copy one\n")?;
        let mut source = IpcPollSource::new(&service);
        let mut fds = vec![readable(-1)];
        let offset = source.add_poll_fds(&mut fds);
        assert_eq!(
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 0) },
            1
        );
        source.dispatch(&fds, offset);
        assert_eq!(service.connections.borrow().len(), 2);
        modern.write_all(b"two")?;
        modern.shutdown(Shutdown::Write)?;
        modern.set_read_timeout(Some(Duration::from_secs(1)))?;
        fds.clear();
        source.append_poll_fds(&mut fds);
        assert_eq!(
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 0) },
            1
        );
        source.dispatch(&fds, 0);
        let mut reply = String::new();
        modern.read_to_string(&mut reply)?;
        assert_eq!(reply, "one\ntwo\n");
        assert_eq!(service.connections.borrow().len(), 1);
        let mut connections = service.connections.borrow_mut();
        for connection in connections.values_mut() {
            connection.deadline = Instant::now();
        }
        drop(connections);
        let mut fds = Vec::new();
        source.append_poll_fds(&mut fds);
        source.dispatch(&fds, 0);
        pending.set_read_timeout(Some(Duration::from_secs(1)))?;
        reply.clear();
        pending.read_to_string(&mut reply)?;
        assert_eq!(reply, "legacy\n");
        let mut large = UnixStream::connect(&path)?;
        large.set_read_timeout(Some(Duration::from_secs(1)))?;
        large.write_all(&vec![b'a'; MAX_COMMAND_BYTES + 1])?;
        large.shutdown(Shutdown::Write)?;
        service.dispatch();
        reply.clear();
        large.read_to_string(&mut reply)?;
        assert_eq!(reply, "error: IPC command too large\n");
        drop(service);
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn expired_frame_is_not_executed_on_late_eof() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ipc.sock");
        let mut service = IpcService::new();
        service.start_at(&path)?;
        service.bind(
            find_msg_command("clipboard-copy").expect("schema"),
            |_| panic!("expired command executed"),
            IpcHandlerOptions::default(),
        );
        let mut peer = UnixStream::connect(&path)?;
        peer.set_read_timeout(Some(Duration::from_secs(1)))?;
        peer.write_all(b"clipboard-copy late")?;
        service.dispatch();
        for connection in service.connections.borrow_mut().values_mut() {
            connection.deadline = Instant::now();
        }
        peer.shutdown(Shutdown::Write)?;
        service.dispatch();
        let mut reply = String::new();
        peer.read_to_string(&mut reply)?;
        assert_eq!(reply, "error: incomplete IPC command\n");
        Ok(())
    }

    #[test]
    fn backpressured_reply_resumes_on_writability() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ipc.sock");
        let mut service = IpcService::new();
        service.start_at(&path)?;
        service.bind(
            find_msg_command("clipboard-copy").expect("schema"),
            |_| "x".repeat(1024 * 1024),
            IpcHandlerOptions::default(),
        );
        let mut peer = UnixStream::connect(&path)?;
        peer.write_all(b"clipboard-copy")?;
        peer.shutdown(Shutdown::Write)?;
        peer.set_nonblocking(true)?;
        service.dispatch();
        let mut source = IpcPollSource::new(&service);
        let mut fds = Vec::new();
        let mut reply = Vec::new();
        loop {
            match peer.read_to_end(&mut reply) {
                Ok(_) => break,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error),
            }
            fds.clear();
            source.append_poll_fds(&mut fds);
            assert_eq!(fds[1].events, libc::POLLOUT);
            assert_eq!(
                unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, source.poll_timeout_ms()) },
                1
            );
            source.dispatch(&fds, 0);
        }
        assert_eq!(reply, vec![b'x'; 1024 * 1024]);
        assert_eq!(source.poll_timeout_ms(), -1);
        Ok(())
    }

    #[test]
    fn directory_lock_blocks_stale_socket_cleanup_until_released() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ipc.sock");
        drop(UnixListener::bind(&path)?);
        let inode = fs::symlink_metadata(&path)?.ino();
        let lock = lock_socket_directory(&path)?;
        let mut service = IpcService::new();
        assert!(
            matches!(service.start_at(&path), Err(error) if error.kind() == io::ErrorKind::WouldBlock)
        );
        assert_eq!(fs::symlink_metadata(&path)?.ino(), inode);
        drop(lock);
        service.start_at(&path)?;
        Ok(())
    }

    #[test]
    fn rejects_missing_or_symlinked_socket_directory() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &link)?;
        let mut service = IpcService::new();
        assert!(service.start_at("kaze-shell.sock").is_err());
        assert!(service.start_at(link.join("ipc.sock")).is_err());
        Ok(())
    }

    #[test]
    fn refuses_to_replace_live_listeners_and_regular_files() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ipc.sock");
        fs::write(&path, b"keep")?;
        assert!(IpcService::new().start_at(&path).is_err());
        assert_eq!(fs::read(&path)?, b"keep");
        fs::remove_file(&path)?;
        drop(UnixListener::bind(&path)?);
        let mut service = IpcService::new();
        service.start_at(&path)?;
        assert!(IpcService::new().start_at(&path).is_err());
        fs::remove_file(&path)?;
        fs::write(&path, b"replacement")?;
        drop(service);
        assert_eq!(fs::read(&path)?, b"replacement");
        Ok(())
    }

    #[test]
    fn metadata_and_nested_invocation_scope_are_restored() {
        let mut service = IpcService::new();
        let spec = find_msg_command("panel-toggle").expect("schema");
        service.bind_cycle(
            spec,
            |args| format!("{args}\n"),
            IpcHandlerOptions {
                action_editor_visibility: IpcActionEditorVisibility::Hidden,
            },
        );
        assert!(service.handler_cycles("panel-toggle"));
        assert!(service
            .execute("--help")
            .contains("panel-toggle <id> [context]"));
        assert_eq!(
            service.handlers()[0].action_editor_visibility,
            IpcActionEditorVisibility::Hidden
        );
        assert_eq!(service.execute("panel-toggle  panel"), " panel\n");
        let context = IpcInvocationContext {
            bar_name: "test".into(),
            ..IpcInvocationContext::default()
        };
        let _scope = InvocationScope::new(&service, Some(context.clone()));
        {
            let _socket = InvocationScope::new(&service, None);
            assert_eq!(service.invocation_context(), None);
        }
        assert_eq!(service.invocation_context(), Some(context));
    }

    #[test]
    fn caller_cwd_is_visible_only_in_its_own_execution() -> io::Result<()> {
        use std::rc::{Rc, Weak};

        let dir = tempfile::tempdir()?;
        let service = Rc::new_cyclic(|weak: &Weak<IpcService>| {
            let mut service = IpcService::new();
            let weak = weak.clone();
            service.bind(
                find_msg_command("clipboard-copy").expect("schema"),
                move |args| {
                    let service = weak.upgrade().expect("service");
                    let before = service.caller_cwd();
                    if args == "outer" {
                        assert!(before.is_some());
                        assert_eq!(service.execute("clipboard-copy inner"), "no cwd\n");
                        assert_eq!(service.caller_cwd(), before);
                    }
                    before.map_or_else(
                        || "no cwd\n".to_owned(),
                        |path| format!("{}\n", path.display()),
                    )
                },
                IpcHandlerOptions::default(),
            );
            service
        });
        let line = format!(
            "{}{CALLER_CWD_SEPARATOR}clipboard-copy outer",
            dir.path().display()
        );
        assert_eq!(
            service.execute(&line),
            format!("{}\n", dir.path().display())
        );
        assert_eq!(service.caller_cwd(), None);
        assert_eq!(
            service.execute("unknown"),
            "error: unknown command (try: kaze-shell msg --help)\n"
        );
        Ok(())
    }

    #[test]
    fn deferred_connection_closes_on_client_hangup_and_execute_clears_deferred() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ipc.sock");
        let mut service = IpcService::new();
        service.start_at(&path)?;
        let senders = RefCell::new(Vec::new());
        service.bind(
            find_msg_command("clipboard-copy").expect("schema"),
            move |args| {
                if args == "defer" {
                    let (tx, rx) = std::sync::mpsc::channel();
                    senders.borrow_mut().push(tx);
                    defer_current_reply(rx);
                }
                "ok\n".to_owned()
            },
            IpcHandlerOptions::default(),
        );
        assert_eq!(service.execute("clipboard-copy defer"), "ok\n");
        let mut normal = UnixStream::connect(&path)?;
        normal.set_read_timeout(Some(Duration::from_secs(1)))?;
        normal.write_all(b"clipboard-copy plain")?;
        normal.shutdown(Shutdown::Write)?;
        service.dispatch();
        let mut reply = String::new();
        normal.read_to_string(&mut reply)?;
        assert_eq!(reply, "ok\n");
        assert!(!service.has_deferred());

        let mut peer = UnixStream::connect(&path)?;
        peer.write_all(b"clipboard-copy defer")?;
        peer.shutdown(Shutdown::Write)?;
        service.dispatch();
        assert!(service.has_deferred());
        drop(peer);
        let mut source = IpcPollSource::new(&service);
        let mut fds = Vec::new();
        source.append_poll_fds(&mut fds);
        assert_eq!(fds.len(), 2);
        assert_eq!(fds[1].events, 0);
        assert_eq!(
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 1000) },
            1
        );
        assert_ne!(fds[1].revents & libc::POLLHUP, 0);
        source.dispatch(&fds, 0);
        assert!(!service.has_deferred());
        assert_eq!(service.connections.borrow().len(), 0);
        Ok(())
    }

    #[test]
    fn accepts_exact_max_command_bytes_and_rejects_one_byte_over() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ipc.sock");
        let mut service = IpcService::new();
        service.start_at(&path)?;
        service.bind(
            find_msg_command("clipboard-copy").expect("schema"),
            |args| format!("{}\n", args.len()),
            IpcHandlerOptions::default(),
        );

        let prefix = b"clipboard-copy ";
        let arg_len = MAX_COMMAND_BYTES - prefix.len();
        let mut exact_payload = Vec::with_capacity(MAX_COMMAND_BYTES);
        exact_payload.extend_from_slice(prefix);
        exact_payload.resize(MAX_COMMAND_BYTES, b'a');

        let mut exact = UnixStream::connect(&path)?;
        exact.set_read_timeout(Some(Duration::from_secs(1)))?;
        exact.write_all(&exact_payload)?;
        exact.shutdown(Shutdown::Write)?;
        service.dispatch();
        let mut reply = String::new();
        exact.read_to_string(&mut reply)?;
        assert_eq!(reply, format!("{arg_len}\n"));

        let mut oversized_payload = exact_payload;
        oversized_payload.push(b'b');
        let mut oversized = UnixStream::connect(&path)?;
        oversized.set_read_timeout(Some(Duration::from_secs(1)))?;
        oversized.write_all(&oversized_payload)?;
        oversized.shutdown(Shutdown::Write)?;
        service.dispatch();
        reply.clear();
        oversized.read_to_string(&mut reply)?;
        assert_eq!(reply, "error: IPC command too large\n");
        Ok(())
    }

    #[test]
    fn oversized_ipc_client_requests_receive_clean_error_without_reset() -> io::Result<()> {
        use crate::ipc_client::{response_indicates_error, IpcClient, DEFAULT_IPC_TIMEOUT};
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };

        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ipc.sock");
        let done = Arc::new(AtomicBool::new(false));
        let done_server = Arc::clone(&done);
        let server_path = path.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();

        let server = std::thread::spawn(move || -> io::Result<usize> {
            let mut service = IpcService::new();
            service.start_at(&server_path)?;
            service.bind(
                find_msg_command("clipboard-copy").expect("schema"),
                |args| format!("copied:{}\n", args.len()),
                IpcHandlerOptions::default(),
            );
            let _ = ready_tx.send(());
            let mut source = IpcPollSource::new(&service);
            let mut fds = Vec::new();
            while !done_server.load(Ordering::Acquire) {
                fds.clear();
                source.append_poll_fds(&mut fds);
                let timeout = source.poll_timeout_ms();
                let wait = if timeout < 0 { 20 } else { timeout.min(20) };
                let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, wait) };
                if ready > 0 || timeout == 0 {
                    source.dispatch(&fds, 0);
                }
            }
            let remaining = service.connections.borrow().len();
            Ok(remaining)
        });
        ready_rx.recv().expect("server ready");

        let clip_64k = format!("clipboard-copy {}", "x".repeat(64 * 1024));
        let reply_64k =
            IpcClient::send_to(&path, &clip_64k, DEFAULT_IPC_TIMEOUT).expect("64k clean reply");
        assert_eq!(reply_64k, "error: IPC command too large\n");
        assert!(response_indicates_error(&reply_64k));

        let payload_512k = vec![b'z'; 512 * 1024];
        let reply_512k = IpcClient::send_raw(&path, &payload_512k, DEFAULT_IPC_TIMEOUT)
            .expect("512k clean reply");
        assert_eq!(reply_512k, "error: IPC command too large\n");
        assert!(response_indicates_error(&reply_512k));

        let payload_2m = vec![b'y'; 2 * 1024 * 1024];
        let reply_2m =
            IpcClient::send_raw(&path, &payload_2m, DEFAULT_IPC_TIMEOUT).expect("2m clean reply");
        assert_eq!(reply_2m, "error: IPC command too large\n");
        assert!(response_indicates_error(&reply_2m));

        let mut raw_128k = UnixStream::connect(&path)?;
        raw_128k.set_read_timeout(Some(Duration::from_secs(2)))?;
        raw_128k.set_write_timeout(Some(Duration::from_secs(2)))?;
        let raw_payload = vec![b'q'; 128 * 1024];
        raw_128k.write_all(&raw_payload)?;
        raw_128k.shutdown(Shutdown::Write)?;
        let mut raw_reply = String::new();
        raw_128k.read_to_string(&mut raw_reply)?;
        assert_eq!(raw_reply, "error: IPC command too large\n");

        let ok_reply = IpcClient::send_to(&path, "clipboard-copy small", DEFAULT_IPC_TIMEOUT)
            .expect("followup ok");
        assert_eq!(ok_reply, "copied:5\n");

        done.store(true, Ordering::Release);
        let remaining_conns = server.join().expect("server thread")?;
        assert_eq!(remaining_conns, 0);
        Ok(())
    }

    #[test]
    fn framing_separators_inside_command_args_cannot_inject_commands() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut service = IpcService::new();
        service.bind(
            find_msg_command("clipboard-copy").expect("schema"),
            |args| format!("copied:{args}\n"),
            IpcHandlerOptions::default(),
        );
        service.bind(
            find_msg_command("status").expect("schema"),
            |_| panic!("injected status command must not run"),
            IpcHandlerOptions::default(),
        );

        let reply_us =
            service.execute(&format!("clipboard-copy hello{HOOK_DEPTH_SEPARATOR}status"));
        assert_eq!(
            reply_us,
            format!("copied:hello{HOOK_DEPTH_SEPARATOR}status\n")
        );

        let reply_rs =
            service.execute(&format!("clipboard-copy hello{CALLER_CWD_SEPARATOR}status"));
        assert_eq!(
            reply_rs,
            format!("copied:hello{CALLER_CWD_SEPARATOR}status\n")
        );

        let framed = format!(
            "3{HOOK_DEPTH_SEPARATOR}{}{CALLER_CWD_SEPARATOR}clipboard-copy safe{HOOK_DEPTH_SEPARATOR}status",
            dir.path().display()
        );
        assert_eq!(
            service.execute(&framed),
            format!("copied:safe{HOOK_DEPTH_SEPARATOR}status\n")
        );
        Ok(())
    }

    #[test]
    fn setup_error_cleanup_preserves_replacement_socket_identity() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("ipc.sock");
        let first = UnixListener::bind(&path)?;
        let first_meta = fs::symlink_metadata(&path)?;
        let first_id = (first_meta.dev(), first_meta.ino());
        fs::remove_file(&path)?;

        let replacement = UnixListener::bind(&path)?;
        let replacement_meta = fs::symlink_metadata(&path)?;
        let replacement_id = (replacement_meta.dev(), replacement_meta.ino());
        assert_ne!(first_id, replacement_id);

        remove_bound_socket_if_matches(&path, first_id);
        assert!(path.exists());

        remove_bound_socket_if_matches(&path, replacement_id);
        assert!(!path.exists());
        drop(replacement);
        drop(first);
        Ok(())
    }
}
