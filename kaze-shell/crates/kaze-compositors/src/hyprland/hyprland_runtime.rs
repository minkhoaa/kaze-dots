use std::ffi::OsStr;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::{Component, Path, PathBuf};

use super::hyprland_event_handler::Event;
use super::hyprland_keyboard_backend::Keyboard;
use super::hyprland_output_backend::{focused_monitor, parse_outputs};
use super::hyprland_workspace_backend::Workspaces;
use crate::compositor_event_subscriptions::Changes;
use crate::compositor_runtime::{EventStream, ReplyBoundary, Request};
use crate::output_backend::OutputState;
use crate::wire::{flag, json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketPaths {
    pub request: PathBuf,
    pub event: PathBuf,
}

impl SocketPaths {
    pub fn resolve(runtime_dir: Option<&Path>, signature: &OsStr) -> Option<Self> {
        let path = Path::new(signature);
        let mut parts = path.components();
        if !matches!(parts.next(), Some(Component::Normal(_))) || parts.next().is_some() {
            return None;
        }
        let dir = runtime_dir
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.join("hypr").join(signature))
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| Path::new("/tmp/hypr").join(signature));
        dir.is_dir().then(|| Self {
            request: dir.join(".socket.sock"),
            event: dir.join(".socket2.sock"),
        })
    }

    pub fn from_env() -> Option<Self> {
        let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR");
        Self::resolve(runtime.as_deref().map(Path::new), &signature)
    }

    pub fn request(&self, command: &str) -> io::Result<Request> {
        if command.is_empty() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Request::connect(&self.request, command.as_bytes(), ReplyBoundary::Eof, true)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Query {
    Workspaces,
    Rules,
    Monitors,
    Clients,
    Devices,
    Status,
}

impl Query {
    pub const fn command(self) -> &'static str {
        match self {
            Self::Workspaces => "j/workspaces",
            Self::Rules => "j/workspacerules",
            Self::Monitors => "j/monitors",
            Self::Clients => "j/clients",
            Self::Devices => "j/devices",
            Self::Status => "j/status",
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct State {
    pub workspaces: Workspaces,
    pub keyboard: Keyboard,
    pub outputs: OutputState,
    pub lua: Option<bool>,
    workspace_json: Option<serde_json::Value>,
    rules: serde_json::Value,
}

impl State {
    pub const INITIAL: [Query; 6] = [
        Query::Workspaces,
        Query::Rules,
        Query::Monitors,
        Query::Clients,
        Query::Devices,
        Query::Status,
    ];

    pub fn handle_event(&mut self, event: Event<'_>) -> (Changes, Changes) {
        let before = self.workspaces.snapshot.clone();
        let mut refresh = self.workspaces.event(event);
        let mut changed = self.changes_since(&before);
        if self.keyboard.event(event) {
            changed |= Changes::KEYBOARD;
        }
        if let Some(name) = focused_monitor(event) {
            if self.outputs.focused.as_deref() != Some(name) {
                self.outputs.focused = Some(name.into());
                changed |= Changes::OUTPUTS;
            }
        }
        if event.name == "configreloaded" {
            refresh |= Changes::KEYBOARD;
        }
        (changed, refresh)
    }

    pub fn queries(refresh: Changes) -> Vec<Query> {
        Self::INITIAL
            .into_iter()
            .filter(|query| {
                refresh.intersects(match query {
                    Query::Workspaces | Query::Rules => Changes::WORKSPACES,
                    Query::Monitors => Changes::OUTPUTS,
                    Query::Clients => Changes::WINDOWS,
                    Query::Devices | Query::Status => Changes::KEYBOARD,
                })
            })
            .collect()
    }

    pub fn reply(&mut self, query: Query, bytes: &[u8]) -> io::Result<Changes> {
        let value = json(bytes)?;
        let before = self.workspaces.snapshot.clone();
        let mut changes = Changes::empty();
        match query {
            Query::Workspaces => {
                self.workspaces.load_workspaces(&value, &self.rules)?;
                self.workspace_json = Some(value);
            }
            Query::Rules => {
                if let Some(workspaces) = &self.workspace_json {
                    self.workspaces.load_workspaces(workspaces, &value)?;
                }
                self.rules = value;
            }
            Query::Monitors => {
                if self.workspaces.schema().is_some() {
                    self.workspaces.load_monitors(&value)?;
                }
                if let Some(next) = parse_outputs(&value).filter(|next| *next != self.outputs) {
                    self.outputs = next;
                    changes |= Changes::OUTPUTS;
                }
            }
            Query::Clients => self.workspaces.load_clients(&value)?,
            Query::Devices => {
                if self.keyboard.seed(&value) {
                    changes |= Changes::KEYBOARD;
                }
            }
            Query::Status => {
                self.lua = Some(
                    value["configProvider"].as_str() == Some("lua") || flag(&value, "configIsLua"),
                );
            }
        }
        Ok(changes | self.changes_since(&before))
    }

    fn changes_since(&self, before: &crate::workspace_backend::WorkspaceSnapshot) -> Changes {
        let after = &self.workspaces.snapshot;
        let mut changes = Changes::empty();
        if before.workspaces != after.workspaces
            || before.overlay_by_output != after.overlay_by_output
        {
            changes |= Changes::WORKSPACES;
        }
        if before.windows != after.windows || before.focused_window != after.focused_window {
            changes |= Changes::WINDOWS;
        }
        changes
    }
}

pub struct Runtime {
    stream: Option<EventStream>,
    pub state: State,
}

impl Runtime {
    pub fn connect(paths: &SocketPaths) -> io::Result<Self> {
        Ok(Self {
            stream: Some(EventStream::connect(&paths.event, b"")?),
            state: State::default(),
        })
    }

    pub fn from_stream(stream: UnixStream) -> io::Result<Self> {
        Ok(Self {
            stream: Some(EventStream::from_stream(stream, b"")?),
            state: State::default(),
        })
    }

    pub fn poll_source(&self) -> Option<(BorrowedFd<'_>, i16)> {
        self.stream
            .as_ref()
            .map(|stream| (stream.as_fd(), stream.interests()))
    }

    pub fn dispatch(&mut self, ready: i16) -> io::Result<(Changes, Vec<Query>)> {
        let Some(stream) = self.stream.as_mut() else {
            return Ok((Changes::empty(), Vec::new()));
        };
        let batch = match stream.dispatch_lines(ready) {
            Ok(batch) => batch,
            Err(err) => {
                self.clear();
                return Err(err);
            }
        };
        let (mut changed, mut refresh) = (Changes::empty(), Changes::empty());
        for event in batch.messages.iter().filter_map(|line| Event::parse(line)) {
            let (change, query) = self.state.handle_event(event);
            changed |= change;
            refresh |= query;
        }
        if batch.closed {
            self.clear();
            return Ok((
                changed
                    | Changes::CONNECTION
                    | Changes::WORKSPACES
                    | Changes::WINDOWS
                    | Changes::OUTPUTS
                    | Changes::KEYBOARD,
                Vec::new(),
            ));
        }
        Ok((changed, State::queries(refresh)))
    }

    pub fn clear(&mut self) {
        self.stream = None;
        self.state = State::default();
    }
}

pub(crate) fn safe_argument(value: &str) -> Option<()> {
    (!value.is_empty() && !value.chars().any(char::is_control)).then_some(())
}

pub(crate) fn lua_string(value: &str) -> String {
    let mut result = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' | '"' => {
                result.push('\\');
                result.push(ch);
            }
            _ => result.push(ch),
        }
    }
    result.push('"');
    result
}
