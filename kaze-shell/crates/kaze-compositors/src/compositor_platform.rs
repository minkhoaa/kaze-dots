use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::compositor_detect::{detect, CompositorKind};
use crate::compositor_event_subscriptions::{Changes, Subscriptions};
use crate::compositor_runtime::Request;
use crate::hyprland::{
    hyprland_keyboard_backend as hypr_keyboard, hyprland_runtime as hypr,
    hyprland_toplevel_mapping as mapping,
};
use crate::keyboard_backend::KeyboardLayoutState;
use crate::mango::{
    mango_keyboard_backend as mango_keyboard, mango_runtime as mango,
    mango_workspace_backend as mango_workspace,
};
use crate::niri::{niri_keyboard_backend as niri_keyboard, niri_runtime as niri};
use crate::sway::{sway_keyboard_backend as sway_keyboard, sway_runtime as sway};
use crate::umbriel::{umbriel_keyboard_backend as umbriel_keyboard, umbriel_runtime as umbriel};
use crate::unix_socket::invalid;
use crate::wayland_workspaces::WaylandWorkspaces;
use crate::wire;
use crate::workspace_alert_service::WorkspaceAlerts;
use crate::workspace_backend::{Workspace, WorkspaceWindow};

#[derive(Debug, Clone)]
pub enum Endpoint {
    Hyprland(hypr::SocketPaths),
    Sway(PathBuf),
    Mango(PathBuf),
    Niri(PathBuf),
    Umbriel(PathBuf),
}

impl Endpoint {
    pub fn from_env(kind: CompositorKind) -> Option<Self> {
        Some(match kind {
            CompositorKind::Hyprland => Self::Hyprland(hypr::SocketPaths::from_env()?),
            CompositorKind::Sway => Self::Sway(sway::socket_path()?),
            CompositorKind::Mango => Self::Mango(mango::socket_path()?),
            CompositorKind::Niri => Self::Niri(niri::socket_path()?),
            CompositorKind::Umbriel => Self::Umbriel(umbriel::socket_path()?),
            _ => return None,
        })
    }

    pub fn kind(&self) -> CompositorKind {
        match self {
            Self::Hyprland(_) => CompositorKind::Hyprland,
            Self::Sway(_) => CompositorKind::Sway,
            Self::Mango(_) => CompositorKind::Mango,
            Self::Niri(_) => CompositorKind::Niri,
            Self::Umbriel(_) => CompositorKind::Umbriel,
        }
    }

    fn path(&self) -> &Path {
        match self {
            Self::Hyprland(paths) => &paths.request,
            Self::Sway(path) | Self::Mango(path) | Self::Niri(path) | Self::Umbriel(path) => path,
        }
    }
}

enum Backend {
    Hyprland(hypr::Runtime),
    Sway(sway::Runtime),
    Mango(mango::Runtime),
    Niri(niri::Runtime),
    Umbriel(umbriel::Runtime),
}

impl Backend {
    fn connect(endpoint: &Endpoint) -> io::Result<Self> {
        Ok(match endpoint {
            Endpoint::Hyprland(paths) => Self::Hyprland(hypr::Runtime::connect(paths)?),
            Endpoint::Sway(path) => Self::Sway(sway::Runtime::connect(path)?),
            Endpoint::Mango(path) => Self::Mango(mango::Runtime::connect(path)?),
            Endpoint::Niri(path) => Self::Niri(niri::Runtime::connect(path)?),
            Endpoint::Umbriel(path) => Self::Umbriel(umbriel::Runtime::connect(path)?),
        })
    }

    fn poll_source(&self) -> Option<(BorrowedFd<'_>, i16)> {
        match self {
            Self::Hyprland(runtime) => runtime.poll_source(),
            Self::Sway(runtime) => runtime.poll_source(),
            Self::Mango(runtime) => runtime.poll_source(),
            Self::Niri(runtime) => runtime.poll_source(),
            Self::Umbriel(runtime) => runtime.poll_source(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Query {
    Hyprland(hypr::Query),
    Sway(u32),
    MangoClients,
    Keyboard,
}

impl Query {
    fn request(&self, endpoint: &Endpoint) -> io::Result<Request> {
        match (self, endpoint) {
            (Self::Hyprland(query), Endpoint::Hyprland(paths)) => paths.request(query.command()),
            (Self::Sway(kind), Endpoint::Sway(path)) => sway::request(path, *kind, b""),
            (Self::MangoClients, Endpoint::Mango(path)) => {
                mango::request(path, mango_workspace::GET_CLIENTS)
            }
            (Self::Keyboard, Endpoint::Niri(path)) => {
                niri::request(path, &json!("KeyboardLayouts"))
            }
            (Self::Keyboard, Endpoint::Umbriel(path)) => {
                umbriel::request(path, &umbriel::command("keyboard-layouts"))
            }
            (Self::Keyboard, Endpoint::Mango(path)) => {
                mango::request(path, mango_keyboard::GET_LAYOUT)
            }
            _ => Err(invalid("incompatible compositor query")),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Command {
    Text(String),
    Json(Value),
}

impl Command {
    fn request(&self, endpoint: &Endpoint) -> io::Result<Request> {
        match (self, endpoint) {
            (Self::Text(command), Endpoint::Hyprland(paths)) => paths.request(command),
            (Self::Text(command), Endpoint::Sway(path)) => {
                sway::request(path, sway::RUN_COMMAND, command.as_bytes())
            }
            (Self::Text(command), Endpoint::Mango(path)) => mango::request(path, command),
            (Self::Json(command), Endpoint::Niri(path)) => niri::request(path, command),
            (Self::Json(command), Endpoint::Umbriel(path)) => umbriel::request(path, command),
            _ => Err(io::ErrorKind::InvalidInput.into()),
        }
    }
}

pub fn command_accepted(kind: CompositorKind, mut response: Vec<u8>) -> io::Result<bool> {
    Ok(match kind {
        CompositorKind::Hyprland => {
            std::str::from_utf8(&response).is_ok_and(|reply| reply.trim() == "ok")
        }
        CompositorKind::Sway => {
            let frame = sway::decode(&mut response)?
                .into_iter()
                .next()
                .filter(|frame| frame.kind == sway::RUN_COMMAND)
                .ok_or_else(|| invalid("invalid sway command response"))?;
            let value = wire::json(&frame.payload)?;
            value.as_array().is_some_and(|items| {
                !items.is_empty() && items.iter().all(|item| wire::flag(item, "success"))
            })
        }
        CompositorKind::Mango => mango::accepted(&wire::json(&response)?),
        CompositorKind::Niri => wire::json(&response)?.get("Ok").is_some(),
        CompositorKind::Umbriel => umbriel::accepted(&wire::json(&response)?).is_some(),
        _ => return Err(io::ErrorKind::Unsupported.into()),
    })
}

pub enum Activation {
    Ipc(Request),
    Wayland(crate::wayland_workspaces::WorkspaceRequest),
}

pub struct Platform {
    kind: CompositorKind,
    endpoint: Option<Endpoint>,
    backend: Option<Backend>,
    queries: VecDeque<Query>,
    inflight: Option<(Query, Request)>,
    reconnect: Option<Instant>,
    backoff: Duration,
    keyboard: Option<KeyboardLayoutState>,
    last_error: Option<io::Error>,
    pub wayland: WaylandWorkspaces,
    pub mapping: mapping::ToplevelMapping,
    pub alerts: WorkspaceAlerts,
    pub subscriptions: Subscriptions,
}

impl Platform {
    pub fn new(kind: CompositorKind) -> Self {
        Self {
            kind,
            endpoint: None,
            backend: None,
            queries: VecDeque::new(),
            inflight: None,
            reconnect: None,
            backoff: Duration::from_secs(2),
            keyboard: None,
            last_error: None,
            wayland: WaylandWorkspaces::default(),
            mapping: mapping::ToplevelMapping::default(),
            alerts: WorkspaceAlerts::default(),
            subscriptions: Subscriptions::default(),
        }
    }

    pub fn from_env() -> io::Result<Self> {
        let kind = detect();
        let mut platform = Self::new(kind);
        if let Some(endpoint) = Endpoint::from_env(kind) {
            if let Err(err) = platform.connect(endpoint.clone()) {
                platform.endpoint = Some(endpoint);
                platform.last_error = Some(err);
                platform.schedule_reconnect(Instant::now());
                if platform.reconnect.is_none() {
                    return Err(platform
                        .last_error
                        .take()
                        .ok_or(io::ErrorKind::NotConnected)?);
                }
            }
        }
        Ok(platform)
    }

    pub fn connect(&mut self, endpoint: Endpoint) -> io::Result<()> {
        if endpoint.kind() != self.kind {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let backend = Backend::connect(&endpoint)?;
        self.disconnect();
        self.reconnect = None;
        self.backoff = Duration::from_secs(2);
        match &backend {
            Backend::Hyprland(_) => {
                self.enqueue(hypr::State::INITIAL.into_iter().map(Query::Hyprland))
            }
            Backend::Mango(_) => self.enqueue([Query::MangoClients, Query::Keyboard]),
            Backend::Niri(_) | Backend::Umbriel(_) => self.enqueue([Query::Keyboard]),
            Backend::Sway(_) => (),
        }
        self.endpoint = Some(endpoint);
        self.backend = Some(backend);
        self.start_next();
        self.subscriptions.notify(Changes::CONNECTION);
        Ok(())
    }

    fn disconnect(&mut self) {
        self.backend = None;
        self.inflight = None;
        self.queries.clear();
        self.keyboard = None;
    }

    pub fn retry(&mut self) -> io::Result<()> {
        let endpoint = self.endpoint.clone().ok_or(io::ErrorKind::NotConnected)?;
        self.connect(endpoint)
    }

    fn schedule_reconnect(&mut self, now: Instant) {
        if matches!(
            self.kind,
            CompositorKind::Niri | CompositorKind::Mango | CompositorKind::Umbriel
        ) {
            self.reconnect = Some(now + self.backoff);
            if self.kind != CompositorKind::Mango {
                self.backoff = (self.backoff * 2).min(Duration::from_secs(30));
            }
        }
    }

    pub fn take_error(&mut self) -> Option<io::Error> {
        self.last_error.take()
    }

    pub fn request(&self, command: &Command) -> io::Result<Request> {
        if self.backend.is_none() {
            return Err(io::ErrorKind::NotConnected.into());
        }
        command.request(self.endpoint.as_ref().ok_or(io::ErrorKind::NotConnected)?)
    }

    fn enqueue(&mut self, next: impl IntoIterator<Item = Query>) {
        for query in next {
            if !self.queries.contains(&query) {
                self.queries.push_back(query);
            }
        }
    }

    fn start_next(&mut self) {
        let Some(endpoint) = &self.endpoint else {
            return;
        };
        while self.inflight.is_none() {
            let Some(query) = self.queries.pop_front() else {
                break;
            };
            match query.request(endpoint) {
                Ok(request) => self.inflight = Some((query, request)),
                Err(error) => self.last_error = Some(error),
            }
        }
    }

    pub fn poll_sources(&self) -> impl Iterator<Item = (BorrowedFd<'_>, i16)> {
        self.backend
            .as_ref()
            .and_then(Backend::poll_source)
            .into_iter()
            .chain(
                self.inflight
                    .as_ref()
                    .map(|(_, request)| (request.as_fd(), request.interests())),
            )
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.inflight
            .as_ref()
            .map(|(_, request)| request.deadline())
            .or(self.reconnect)
    }

    pub fn dispatch(&mut self, fds: &[libc::pollfd], now: Instant) -> Changes {
        let ready = |fd| {
            fds.iter()
                .find(|entry| entry.fd == fd)
                .map(|p| p.revents)
                .unwrap_or(0)
        };
        let event = self
            .backend
            .as_ref()
            .and_then(Backend::poll_source)
            .map_or(0, |(fd, _)| ready(fd.as_raw_fd()));
        let mut changes = Changes::empty();
        if event != 0 {
            match self.dispatch_stream(event) {
                Ok(change) => changes |= change,
                Err(error) => self.last_error = Some(error),
            }
            if self
                .backend
                .as_ref()
                .and_then(Backend::poll_source)
                .is_none()
            {
                self.disconnect();
                self.schedule_reconnect(now);
                changes |= Changes::CONNECTION
                    | Changes::WORKSPACES
                    | Changes::WINDOWS
                    | Changes::KEYBOARD
                    | Changes::OUTPUTS
                    | Changes::OVERVIEW;
            }
        }
        if let Some((_, request)) = &mut self.inflight {
            let flags = ready(request.as_fd().as_raw_fd());
            let result = request.dispatch(flags, now);
            if !matches!(result, Ok(None)) {
                if let Some((query, _)) = self.inflight.take() {
                    match result.and_then(|value| {
                        value.map_or(Ok(Changes::empty()), |bytes| self.reply(query, bytes))
                    }) {
                        Ok(change) => changes |= change,
                        Err(error) => self.last_error = Some(error),
                    }
                }
            }
        }
        self.start_next();
        self.subscriptions.notify(changes);
        if self.reconnect.is_some_and(|deadline| now >= deadline) {
            match self.retry() {
                Ok(()) => changes |= Changes::CONNECTION,
                Err(error) => {
                    self.last_error = Some(error);
                    self.schedule_reconnect(now);
                }
            }
        }
        changes
    }

    fn dispatch_stream(&mut self, ready: i16) -> io::Result<Changes> {
        let mut queries = Vec::new();
        let changes = match self.backend.as_mut() {
            Some(Backend::Hyprland(runtime)) => {
                let (changes, next) = runtime.dispatch(ready)?;
                queries.extend(next.into_iter().map(Query::Hyprland));
                changes
            }
            Some(Backend::Sway(runtime)) => {
                let (changes, next) = runtime.dispatch(ready)?;
                queries.extend(next.into_iter().map(Query::Sway));
                changes
            }
            Some(Backend::Mango(runtime)) => {
                let changes = runtime.dispatch(ready)?;
                if changes.contains(Changes::WINDOWS) {
                    queries.push(Query::MangoClients);
                }
                changes
            }
            Some(Backend::Niri(runtime)) => {
                let changes = runtime.dispatch(ready)?;
                if changes.contains(Changes::KEYBOARD) {
                    queries.push(Query::Keyboard);
                }
                changes
            }
            Some(Backend::Umbriel(runtime)) => {
                let changes = runtime.dispatch(ready)?;
                if changes.contains(Changes::KEYBOARD) {
                    queries.push(Query::Keyboard);
                }
                changes
            }
            None => Changes::empty(),
        };
        self.enqueue(queries);
        Ok(changes)
    }

    fn reply(&mut self, query: Query, mut bytes: Vec<u8>) -> io::Result<Changes> {
        match (&mut self.backend, query) {
            (Some(Backend::Hyprland(runtime)), Query::Hyprland(query)) => {
                runtime.state.reply(query, &bytes)
            }
            (Some(Backend::Sway(runtime)), Query::Sway(kind)) => {
                let frame = sway::decode(&mut bytes)?
                    .into_iter()
                    .next()
                    .filter(|frame| frame.kind == kind)
                    .ok_or_else(|| invalid("unexpected sway IPC reply"))?;
                runtime.state.message(frame).map(|(changes, _)| changes)
            }
            (Some(Backend::Mango(runtime)), Query::MangoClients) => {
                runtime
                    .state
                    .load_clients(&wire::json(&bytes)?)
                    .ok_or_else(|| invalid("invalid Mango clients"))?;
                Ok(Changes::WINDOWS | Changes::WORKSPACES)
            }
            (Some(backend), Query::Keyboard) => {
                let value = wire::json(&bytes)?;
                let next = match backend {
                    Backend::Mango(_) => mango_keyboard::layout(&value),
                    Backend::Niri(runtime) => {
                        let next = niri_keyboard::layout(&value["Ok"]["KeyboardLayouts"]);
                        if next.is_some() {
                            runtime.state.keyboard.clone_from(&next);
                        }
                        next
                    }
                    Backend::Umbriel(runtime) => {
                        let next = umbriel::accepted(&value).and_then(umbriel_keyboard::layout);
                        if next.is_some() {
                            runtime.state.keyboard.clone_from(&next);
                        }
                        next
                    }
                    _ => None,
                }
                .ok_or_else(|| invalid("invalid keyboard layout reply"))?;
                let changed = self.keyboard.as_ref() != Some(&next);
                self.keyboard = Some(next);
                Ok(if changed {
                    Changes::KEYBOARD
                } else {
                    Changes::empty()
                })
            }
            _ => Err(invalid("reply for inactive compositor")),
        }
    }

    pub fn keyboard(&self) -> Option<&KeyboardLayoutState> {
        match &self.backend {
            Some(Backend::Hyprland(runtime)) => runtime.state.keyboard.layout.as_ref(),
            Some(Backend::Sway(runtime)) => runtime.state.keyboard.as_ref(),
            Some(Backend::Niri(runtime)) => runtime.state.keyboard.as_ref(),
            Some(Backend::Umbriel(runtime)) => runtime.state.keyboard.as_ref(),
            _ => self.keyboard.as_ref(),
        }
    }

    pub fn refresh_keyboard(&mut self) {
        let query = match self.backend {
            Some(Backend::Hyprland(_)) => Query::Hyprland(hypr::Query::Devices),
            Some(Backend::Sway(_)) => Query::Sway(sway::GET_INPUTS),
            Some(_) => Query::Keyboard,
            None => return,
        };
        self.enqueue([query]);
        self.start_next();
    }

    pub fn cycle_layout(&self) -> io::Result<Request> {
        let command = match self.kind {
            CompositorKind::Hyprland => Command::Text(hypr_keyboard::CYCLE_LAYOUT.into()),
            CompositorKind::Sway => Command::Text(sway_keyboard::CYCLE_LAYOUT.into()),
            CompositorKind::Mango => Command::Text(mango_keyboard::CYCLE_LAYOUT.into()),
            CompositorKind::Niri => Command::Json(niri_keyboard::cycle_layout()),
            CompositorKind::Umbriel => Command::Json(umbriel_keyboard::cycle_layout()),
            _ => return Err(io::ErrorKind::Unsupported.into()),
        };
        self.request(&command)
    }

    pub fn kind(&self) -> CompositorKind {
        self.kind
    }

    pub fn is_connected(&self) -> bool {
        self.backend.is_some()
    }

    pub fn workspaces(&self, output: Option<u64>) -> Vec<Workspace> {
        let name = output.and_then(|id| self.wayland.output_name(id));
        self.workspaces_with_ids(output, name)
    }

    pub fn workspaces_for_output(&self, name: Option<&str>) -> Vec<Workspace> {
        self.workspaces_with_ids(None, name)
    }

    fn workspaces_with_ids(&self, output: Option<u64>, name: Option<&str>) -> Vec<Workspace> {
        let mut workspaces = match &self.backend {
            Some(Backend::Hyprland(runtime)) => runtime
                .state
                .workspaces
                .snapshot
                .for_output(name)
                .cloned()
                .collect(),
            Some(Backend::Sway(runtime)) => {
                runtime.state.workspaces.for_output(name).cloned().collect()
            }
            Some(Backend::Mango(runtime)) => runtime.state.workspaces(name),
            Some(Backend::Niri(runtime)) if self.wayland.ext.available() => {
                let mut workspaces = self.wayland.workspaces(self.kind, output);
                crate::niri::niri_workspace_backend::apply_metadata(
                    &mut workspaces,
                    &runtime.state.workspaces,
                    name,
                );
                workspaces
            }
            Some(Backend::Niri(runtime)) => {
                runtime.state.workspaces.for_output(name).cloned().collect()
            }
            _ => self.wayland.workspaces(self.kind, output),
        };
        if let Some(Backend::Umbriel(runtime)) = &self.backend {
            runtime.state.apply(&mut workspaces);
        }
        self.alerts.apply(&mut workspaces);
        workspaces
    }

    pub fn windows(&self, output: Option<u64>) -> Vec<WorkspaceWindow> {
        let name = output.and_then(|id| self.wayland.output_name(id));
        self.windows_with_ids(output, name)
    }

    pub fn windows_for_output(&self, name: Option<&str>) -> Vec<WorkspaceWindow> {
        self.windows_with_ids(None, name)
    }

    fn windows_with_ids(&self, output: Option<u64>, name: Option<&str>) -> Vec<WorkspaceWindow> {
        match &self.backend {
            Some(Backend::Hyprland(runtime)) => runtime
                .state
                .workspaces
                .snapshot
                .windows_for_output(name)
                .into_iter()
                .cloned()
                .collect(),
            Some(Backend::Sway(runtime)) => runtime
                .state
                .workspaces
                .windows_for_output(name)
                .into_iter()
                .cloned()
                .collect(),
            Some(Backend::Mango(runtime)) => runtime.state.windows(name),
            Some(Backend::Niri(runtime)) => {
                crate::niri::niri_workspace_backend::windows(&runtime.state.workspaces, name)
            }
            Some(Backend::Umbriel(runtime)) => runtime
                .state
                .windows
                .workspace_windows(&self.wayland.ext.workspaces(output), name),
            None => self.wayland.windows(self.kind, output),
        }
    }

    pub fn activate_workspace(
        &self,
        output: Option<u64>,
        workspace: &Workspace,
    ) -> io::Result<Activation> {
        use crate::{niri::niri_workspace_backend, sway::sway_workspace_backend};
        let name = output.and_then(|id| self.wayland.output_name(id));
        let command = match &self.backend {
            Some(Backend::Hyprland(runtime)) => runtime
                .state
                .workspaces
                .activate(&workspace.id, runtime.state.lua.unwrap_or(false))
                .map(Command::Text),
            Some(Backend::Sway(_)) => {
                sway_workspace_backend::activate(&workspace.id).map(Command::Text)
            }
            Some(Backend::Mango(runtime)) => mango_workspace::activate(
                &workspace.id,
                name.or_else(|| runtime.state.focused_output()),
            )
            .map(Command::Text),
            Some(Backend::Niri(_)) if !self.wayland.ext.available() => {
                niri_workspace_backend::activate(&workspace.id).map(Command::Json)
            }
            _ => {
                return self
                    .wayland
                    .activate(self.kind, output, workspace)
                    .map(Activation::Wayland)
                    .ok_or_else(|| io::ErrorKind::NotFound.into())
            }
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        self.request(&command).map(Activation::Ipc)
    }

    pub fn focus_window(&self, id: &str, warp: bool) -> io::Result<Request> {
        use crate::{
            hyprland::hyprland_window_backend, niri::niri_workspace_backend,
            sway::sway_workspace_backend, umbriel::umbriel_workspace_backend,
        };
        let command = match &self.backend {
            Some(Backend::Hyprland(runtime)) => {
                hyprland_window_backend::focus_window(id, runtime.state.lua.unwrap_or(false))
                    .map(Command::Text)
            }
            Some(Backend::Sway(_)) => sway_workspace_backend::focus_window(id).map(Command::Text),
            Some(Backend::Mango(_)) => mango_workspace::focus_window(id).map(Command::Text),
            Some(Backend::Niri(_)) => niri_workspace_backend::focus_window(id).map(Command::Json),
            Some(Backend::Umbriel(_)) => {
                umbriel_workspace_backend::focus_window(id, warp).map(Command::Json)
            }
            None => return Err(io::ErrorKind::Unsupported.into()),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        self.request(&command)
    }

    pub fn close_window(&self, id: &str) -> io::Result<Request> {
        use crate::{
            hyprland::hyprland_window_backend, niri::niri_workspace_backend,
            sway::sway_workspace_backend, umbriel::umbriel_workspace_backend,
        };
        let command = match &self.backend {
            Some(Backend::Hyprland(runtime)) => {
                hyprland_window_backend::close_window(id, runtime.state.lua.unwrap_or(false))
                    .map(Command::Text)
            }
            Some(Backend::Sway(_)) => sway_workspace_backend::close_window(id).map(Command::Text),
            Some(Backend::Niri(_)) => niri_workspace_backend::close_window(id).map(Command::Json),
            Some(Backend::Umbriel(_)) => {
                umbriel_workspace_backend::close_window(id).map(Command::Json)
            }
            _ => return Err(io::ErrorKind::Unsupported.into()),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        self.request(&command)
    }

    pub fn focused_output(&self) -> Option<&str> {
        match &self.backend {
            Some(Backend::Hyprland(runtime)) => runtime.state.outputs.focused.as_deref(),
            Some(Backend::Sway(runtime)) => runtime.state.outputs.focused.as_deref(),
            Some(Backend::Niri(runtime)) => runtime.state.outputs.focused.as_deref(),
            Some(Backend::Umbriel(runtime)) => runtime.state.outputs.focused.as_deref(),
            Some(Backend::Mango(runtime)) => runtime.state.focused_output(),
            None => self
                .wayland
                .dwl
                .selected_output()
                .and_then(|id| self.wayland.output_name(id)),
        }
    }

    pub fn set_output_power(&self, output: Option<&str>, on: bool) -> io::Result<Request> {
        use crate::{
            hyprland::hyprland_output_backend, mango::mango_output_backend,
            niri::niri_output_backend, sway::sway_output_backend, umbriel::umbriel_output_backend,
        };
        let command = match &self.backend {
            Some(Backend::Hyprland(runtime)) => Command::Text(hyprland_output_backend::set_power(
                on,
                runtime.state.lua.unwrap_or(false),
            )),
            Some(Backend::Sway(_)) => Command::Text(sway_output_backend::set_power(on).into()),
            Some(Backend::Niri(_)) => Command::Json(niri_output_backend::set_power(on)),
            Some(Backend::Umbriel(_)) => Command::Json(umbriel_output_backend::set_power(on)),
            Some(Backend::Mango(_)) => Command::Text(
                mango_output_backend::set_power(output.ok_or(io::ErrorKind::InvalidInput)?, on)
                    .ok_or(io::ErrorKind::InvalidInput)?,
            ),
            None => return Err(io::ErrorKind::Unsupported.into()),
        };
        self.request(&command)
    }

    pub fn focused_record(&self) -> Option<WorkspaceWindow> {
        let id = self.focused_window();
        match &self.backend {
            Some(Backend::Mango(runtime)) => {
                let monitor = runtime
                    .state
                    .monitors
                    .get(runtime.state.focused_output()?)?;
                let mut win = runtime
                    .state
                    .clients
                    .iter()
                    .find(|client| {
                        let w = &client.window;
                        id.map_or_else(
                            || {
                                w.output == runtime.state.focused_output().unwrap_or_default()
                                    && (client.focused
                                        || (!monitor.active_title.is_empty()
                                            && w.title == monitor.active_title
                                            && w.app_id == monitor.active_app))
                            },
                            |id| w.window_id == id,
                        )
                    })
                    .map(|client| client.window.clone())
                    .unwrap_or_default();
                if let Some(id) = id {
                    win.window_id = id.to_owned();
                }
                if win.window_id.is_empty()
                    && monitor.active_title.is_empty()
                    && monitor.active_app.is_empty()
                {
                    return None;
                }
                if !monitor.active_title.is_empty() {
                    win.title.clone_from(&monitor.active_title);
                }
                if !monitor.active_app.is_empty() {
                    win.app_id.clone_from(&monitor.active_app);
                }
                Some(win)
            }
            Some(Backend::Umbriel(runtime)) => runtime.state.windows.entries.get(id?).cloned(),
            _ => id.and_then(|id| {
                self.windows_for_output(None)
                    .into_iter()
                    .find(|w| w.window_id == id)
            }),
        }
    }

    pub fn focused_window(&self) -> Option<&str> {
        match &self.backend {
            Some(Backend::Hyprland(runtime)) => {
                runtime.state.workspaces.snapshot.focused_window.as_deref()
            }
            Some(Backend::Niri(runtime)) => runtime.state.workspaces.focused_window.as_deref(),
            Some(Backend::Sway(runtime)) => runtime.state.workspaces.focused_window.as_deref(),
            Some(Backend::Umbriel(runtime)) => runtime.state.windows.focused.as_deref(),
            Some(Backend::Mango(runtime)) => runtime
                .state
                .monitors
                .get(runtime.state.focused_output()?)
                .map(|m| m.active_client.as_str())
                .filter(|s| !s.is_empty()),
            None => self
                .wayland
                .kwin
                .focused
                .as_ref()
                .map(|w| w.window_id.as_str()),
        }
    }

    pub fn overlay_keys(&self, output: Option<&str>) -> Vec<&str> {
        let Some(Backend::Hyprland(runtime)) = &self.backend else {
            return vec![];
        };
        runtime
            .state
            .workspaces
            .snapshot
            .overlay_by_output
            .iter()
            .filter(|(name, _)| output.is_none_or(|out| *name == out))
            .map(|(_, key)| key.as_str())
            .collect()
    }

    pub fn overview(&self) -> Option<bool> {
        match &self.backend {
            Some(Backend::Niri(runtime)) => runtime.state.workspaces.overview,
            Some(Backend::Umbriel(runtime)) => runtime.state.overview,
            _ => None,
        }
    }

    pub fn close_overview(&self) -> io::Result<Request> {
        if self.overview() != Some(true) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let command = match self.kind {
            CompositorKind::Niri => niri::action(json!({"ToggleOverview": {}})),
            CompositorKind::Umbriel => umbriel::simple_action("overview-toggle"),
            _ => return Err(io::ErrorKind::Unsupported.into()),
        };
        self.request(&Command::Json(command))
    }

    pub fn minimize_window(&self, id: &str) -> io::Result<Request> {
        if self.kind != CompositorKind::Umbriel {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let command = crate::umbriel::umbriel_workspace_backend::minimize_window(id)
            .ok_or(io::ErrorKind::InvalidInput)?;
        self.request(&Command::Json(command))
    }

    pub fn has_on_screen_overlay(&self, output: Option<&str>) -> bool {
        let Some(Backend::Umbriel(runtime)) = &self.backend else {
            return false;
        };
        let outputs = &runtime.state.windows.visible_scratchpad;
        output.map_or_else(|| !outputs.is_empty(), |name| outputs.contains(name))
    }

    pub fn output_power(&self, output: &str) -> Option<bool> {
        let states = match &self.backend {
            Some(Backend::Hyprland(runtime)) => &runtime.state.outputs,
            Some(Backend::Sway(runtime)) => &runtime.state.outputs,
            Some(Backend::Umbriel(runtime)) => &runtime.state.outputs,
            _ => return None,
        };
        states.power.get(output).copied()
    }

    pub fn focused_ext_identifier(&self) -> Option<&str> {
        match &self.backend {
            Some(Backend::Sway(runtime)) => {
                runtime.state.workspaces.focused_ext_identifier.as_deref()
            }
            Some(Backend::Niri(_)) | Some(Backend::Umbriel(_)) => self.focused_window(),
            _ => None,
        }
    }

    pub fn request_path(&self) -> Option<&Path> {
        self.endpoint.as_ref().map(Endpoint::path)
    }
}

#[cfg(test)]
mod wave2b {
    use super::*;
    use crate::compositor_runtime::{LineProtocol, ReplyBoundary};
    use std::os::unix::net::UnixStream;

    #[test]
    fn secondary_poll_sources_distinguish_request_events_and_reconnect() -> io::Result<()> {
        let (stream, peer) = UnixStream::pair()?;
        let (query, _provider) = UnixStream::pair()?;
        let mut platform = Platform::new(CompositorKind::Umbriel);
        platform.backend = Some(Backend::Umbriel(umbriel::Runtime::from_stream(stream)?));
        platform.inflight = Some((
            Query::Keyboard,
            Request::from_stream(query, b"test\n", ReplyBoundary::Line, false)?,
        ));
        let fds: Vec<_> = platform
            .poll_sources()
            .map(|(fd, events)| libc::pollfd {
                fd: fd.as_raw_fd(),
                events,
                revents: 0,
            })
            .collect();
        assert_eq!(fds.len(), 2);
        assert_ne!(fds[0].fd, fds[1].fd);
        let now = Instant::now();
        let expires = platform.deadline().expect("request timeout");
        assert!(expires > now);
        platform.dispatch(&fds, expires);
        assert_eq!(platform.poll_sources().count(), 1);
        assert!(platform.deadline().is_none());
        drop(peer);
        let mut ready = fds[0];
        ready.revents = libc::POLLHUP;
        platform.dispatch(&[ready], expires);
        assert_eq!(platform.poll_sources().count(), 0);
        assert_eq!(platform.deadline(), Some(expires + Duration::from_secs(2)));
        platform.dispatch(&[], expires + Duration::from_secs(2));
        assert_eq!(platform.deadline(), Some(expires + Duration::from_secs(6)));
        Ok(())
    }

    #[test]
    fn mango_and_umbriel_focus_uses_metadata_instead_of_identifier() -> io::Result<()> {
        let (stream, _peer) = UnixStream::pair()?;
        let mut mango = mango::Runtime::from_stream(stream)?;
        mango.state.receive(r#"{"monitors":[{"active":true,"name":"DP","active_client":{"id":9,"title":"Notes","appid":"Writer"}}]}"#)?;
        let mut p = Platform::new(CompositorKind::Mango);
        p.backend = Some(Backend::Mango(mango));
        let w = p.focused_record().expect("mango");
        assert_eq!(
            (w.window_id.as_str(), w.title.as_str(), w.app_id.as_str()),
            ("9", "Notes", "Writer")
        );
        let (stream, _peer) = UnixStream::pair()?;
        let mut umbriel = umbriel::Runtime::from_stream(stream)?;
        umbriel.state.windows = crate::umbriel::umbriel_workspace_backend::Windows::load(
            &json!([{"id":"abc","title":"Inbox","app_id":"Mail","active":true}]),
        )
        .expect("snapshot");
        let mut p = Platform::new(CompositorKind::Umbriel);
        p.backend = Some(Backend::Umbriel(umbriel));
        let w = p.focused_record().expect("umbriel");
        assert_eq!(
            (w.window_id.as_str(), w.title.as_str(), w.app_id.as_str()),
            ("abc", "Inbox", "Mail")
        );
        Ok(())
    }
}
