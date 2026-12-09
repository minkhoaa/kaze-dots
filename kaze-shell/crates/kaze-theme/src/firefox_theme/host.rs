use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};

use kaze_core::core::inotify::{Inotify, WatchDescriptor};
use kaze_core::util::file_utils::read_regular_file_bounded;
use serde_json::{json, Value};

use super::native_messaging::{write_message, StdinReader};
use super::{
    css, load_colors, persist_mode, publish_command, settings, Command, FirefoxThemePaths,
    HOST_VERSION,
};

pub fn run_firefox_native_messaging_host(paths: &FirefoxThemePaths) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let fd = input.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let result = run_host(paths, &mut input, &mut output);
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags) } < 0 && result.is_ok() {
        return Err(io::Error::last_os_error());
    }
    result
}

pub(super) fn run_host(
    paths: &FirefoxThemePaths,
    input: &mut (impl Read + AsRawFd),
    output: &mut impl Write,
) -> io::Result<()> {
    let socket = LegacySocket::bind(&paths.socket).ok().flatten();
    let mut watcher = Inotify::new().ok();
    let colors_watch = watcher
        .as_mut()
        .and_then(|watcher| watch_path(watcher, &paths.colors_json).ok());
    let command_watch = watcher
        .as_mut()
        .and_then(|watcher| watch_path(watcher, &paths.command).ok());
    let mut fds = [
        poll_fd(input.as_raw_fd()),
        poll_fd(socket.as_ref().map_or(-1, |owner| owner.socket.as_raw_fd())),
        poll_fd(watcher.as_ref().map_or(-1, AsRawFd::as_raw_fd)),
    ];
    let mut reader = StdinReader::default();
    let mut host = Host {
        paths,
        output,
        mode_sent: None,
        persisted_state_sent: false,
    };
    loop {
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if fds[0].revents & libc::POLLIN != 0 {
            while let Some(message) = reader.try_read(input)? {
                host.handle_message(&message)?;
            }
        }
        if reader.eof() || fds[0].revents & libc::POLLHUP != 0 {
            return Ok(());
        }
        if fds
            .iter()
            .any(|fd| fd.revents & (libc::POLLERR | libc::POLLNVAL) != 0)
        {
            return Err(io::Error::other(
                "Firefox theme host poll descriptor failed",
            ));
        }
        if let Some(owner) = socket
            .as_ref()
            .filter(|_| fds[1].revents & libc::POLLIN != 0)
        {
            let mut buffer = [0; 1024];
            loop {
                match owner.socket.recv(&mut buffer) {
                    Ok(size) => {
                        if let Some(command) = Command::from_wire(&buffer[..size]) {
                            let _ = persist_mode(paths, command);
                            host.handle_command(command)?;
                            let _ = publish_command(paths, command);
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    Err(error) => return Err(error),
                }
            }
        }
        if let Some(watcher) = watcher
            .as_mut()
            .filter(|_| fds[2].revents & libc::POLLIN != 0)
        {
            let mut colors_changed = false;
            let mut command_changed = false;
            watcher.drain(|event| {
                if let Some(name) = event.name {
                    colors_changed |= colors_watch == Some(event.wd)
                        && paths.colors_json.file_name() == Some(name);
                    command_changed |=
                        command_watch == Some(event.wd) && paths.command.file_name() == Some(name);
                }
            })?;
            let command = command_changed
                .then(|| read_command(&paths.command))
                .flatten();
            if let Some(command) = command {
                host.handle_command(command)?;
            }
            if colors_changed && command != Some(Command::Update) {
                host.send_colors()?;
            }
        }
    }
}

fn poll_fd(fd: RawFd) -> libc::pollfd {
    libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    }
}

fn watch_path(watcher: &mut Inotify, path: &Path) -> io::Result<WatchDescriptor> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "watch path has no parent"))?;
    fs::create_dir_all(parent)?;
    watcher.watch(
        parent,
        libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE,
    )
}

fn read_command(path: &Path) -> Option<Command> {
    let raw = read_regular_file_bounded(path, 64 * 1024, false).ok()?;
    let line = raw.split(|&byte| byte == b'\n').next()?;
    Command::from_wire(line.strip_suffix(b"\r").map_or(line, |line| line))
}

struct LegacySocket {
    socket: UnixDatagram,
    path: PathBuf,
    identity: (u64, u64),
    _lock: File,
}

impl LegacySocket {
    fn bind(path: &Path) -> io::Result<Option<Self>> {
        let mut lock_path = path.as_os_str().to_os_string();
        lock_path.push(".lock");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(lock_path)?;
        let uid = unsafe { libc::geteuid() };
        let metadata = lock.metadata()?;
        if !metadata.is_file() || metadata.uid() != uid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "invalid legacy socket lock",
            ));
        }
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } < 0 {
            let error = io::Error::last_os_error();
            return if error.kind() == io::ErrorKind::WouldBlock {
                Ok(None)
            } else {
                Err(error)
            };
        }
        match fs::symlink_metadata(path) {
            Ok(metadata) => {
                if !metadata.file_type().is_socket() || metadata.uid() != uid {
                    return Ok(None);
                }
                match UnixDatagram::unbound()?.connect(path) {
                    Ok(()) => return Ok(None),
                    Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                        fs::remove_file(path)?
                    }
                    Err(error) => return Err(error),
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        let socket = UnixDatagram::bind(path)?;
        let metadata = fs::symlink_metadata(path)?;
        let owner = Self {
            socket,
            path: path.into(),
            identity: (metadata.dev(), metadata.ino()),
            _lock: lock,
        };
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        owner.socket.set_nonblocking(true)?;
        Ok(Some(owner))
    }
}

impl Drop for LegacySocket {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.path).is_ok_and(|metadata| {
            metadata.file_type().is_socket() && (metadata.dev(), metadata.ino()) == self.identity
        }) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

struct Host<'a, W> {
    paths: &'a FirefoxThemePaths,
    output: &'a mut W,
    mode_sent: Option<String>,
    persisted_state_sent: bool,
}

impl<W: Write> Host<'_, W> {
    fn send_colors(&mut self) -> io::Result<()> {
        let message = match load_colors(&self.paths.colors_json) {
            Ok(payload) => json!({"action": "action:colors", "success": true, "data": payload}),
            Err(error) => json!({"action": "action:colors", "success": false, "error": error}),
        };
        write_message(self.output, &message)
    }

    fn send_mode(&mut self, mode: String) -> io::Result<()> {
        if self.mode_sent.as_deref() != Some(&mode) {
            write_message(
                self.output,
                &json!({"action": "theme:mode", "success": true, "data": mode}),
            )?;
            self.mode_sent = Some(mode);
        }
        Ok(())
    }

    fn send_persisted_mode(&mut self) -> io::Result<()> {
        if let Some(mode) =
            settings::get(&self.paths.settings, "theme_mode").filter(|mode| !mode.is_empty())
        {
            self.send_mode(mode)?;
        }
        Ok(())
    }

    fn handle_command(&mut self, command: Command) -> io::Result<()> {
        if let Some(mode) = command.mode() {
            self.send_mode(mode.into())
        } else {
            self.send_persisted_mode()?;
            self.send_colors()
        }
    }

    fn handle_message(&mut self, message: &Value) -> io::Result<()> {
        match message.get("action").and_then(Value::as_str) {
            Some("debug:version") => write_message(
                self.output,
                &json!({
                    "action": "debug:version", "success": true, "data": HOST_VERSION,
                }),
            ),
            Some("action:colors") => {
                self.send_colors()?;
                if !self.persisted_state_sent {
                    self.persisted_state_sent = true;
                    self.send_persisted_mode()?;
                }
                Ok(())
            }
            Some(action @ ("css:enable" | "css:disable" | "css:font:size")) => {
                let Some(target) = message
                    .get("target")
                    .and_then(Value::as_str)
                    .filter(|target| !target.is_empty())
                else {
                    return send_invalid(self.output);
                };
                let chrome = match css::firefox_chrome_path(
                    &self.paths.settings,
                    &self.paths.xdg_profiles,
                    &self.paths.legacy_profiles,
                ) {
                    Ok(path) => path,
                    Err(error) => {
                        return write_message(
                            self.output,
                            &json!({
                                "action": action, "success": false, "data": target, "error": error,
                            }),
                        )
                    }
                };
                let (data, outcome) = match action {
                    "css:enable" => (
                        json!(target),
                        css::enable(&chrome, &self.paths.css_assets, target),
                    ),
                    "css:disable" => (json!(target), css::disable(&chrome, target)),
                    _ => {
                        let Some(size) = message.get("size").and_then(parse_size) else {
                            return send_invalid(self.output);
                        };
                        (json!(size), css::set_font_size(&chrome, target, size))
                    }
                };
                let response = match outcome {
                    Ok(message) => {
                        json!({"action": action, "success": true, "data": data, "message": message})
                    }
                    Err(error) => {
                        json!({"action": action, "success": false, "data": data, "error": error})
                    }
                };
                write_message(self.output, &response)
            }
            _ => send_invalid(self.output),
        }
    }
}

fn send_invalid(output: &mut impl Write) -> io::Result<()> {
    write_message(
        output,
        &json!({"action": "action:invalid", "success": false}),
    )
}

fn parse_size(value: &Value) -> Option<i32> {
    if let Some(number) = value.as_i64() {
        return i32::try_from(number).ok();
    }
    let text = value
        .as_str()?
        .trim_start_matches(|ch: char| ch.is_ascii_whitespace());
    let unsigned = text.trim_start_matches(['-', '+']);
    let sign = text.len() - unsigned.len();
    if sign > 1 {
        return None;
    }
    let digits = unsigned.bytes().take_while(u8::is_ascii_digit).count();
    (digits > 0)
        .then(|| text[..sign + digits].parse().ok())
        .flatten()
}
