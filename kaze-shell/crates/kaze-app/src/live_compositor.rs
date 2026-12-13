use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kaze_compositors::compositor_platform::{Activation, Platform};
use kaze_compositors::workspace_alert_service::WorkspaceAlerts;
use kaze_compositors::{
    hyprland::{
        hyprland_window_id::{normalize_window_id, window_ids_equal},
        hyprland_workspace_backend::workspace_selector,
    },
    keyboard_backend::KeyboardLayoutState,
    wayland_workspaces::WorkspaceRequest,
};
use kaze_shell_bar::bar::Workspace;
use serde_json::{json, Value};

use crate::live_session::{HyprlandEvent, HyprlandEventStream};

pub type WorkspaceAlertService = WorkspaceAlerts;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompositorKind {
    Hyprland,
    Niri,
    Sway,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveWindow {
    pub urgent: bool,
    pub id: String,
    pub app_id: String,
    pub title: String,
    pub workspace: String,
    pub focused: bool,
}

const MAX_UNIX_PENDING_BYTES: usize = 256 * 1024;

struct UnixEventStream {
    stream: UnixStream,
    pending: Vec<u8>,
    closed: bool,
    discarding_oversized: bool,
}

enum EventStream {
    Hyprland(HyprlandEventStream),
    Unix(UnixEventStream),
}

pub struct LiveCompositor {
    kind: CompositorKind,
    event_stream: Option<EventStream>,
    platform: Option<Platform>,
    alerts: WorkspaceAlertService,
    workspaces: Vec<Workspace>,
    workspace_outputs: HashMap<i32, String>,
    focused_output: String,
    fullscreen_active: bool,
    active_submap: String,
    keyboard: KeyboardLayoutState,
    overview: bool,
    wayland_actions: Vec<WorkspaceRequest>,
    windows_known: bool,
    lock_keys_dirty: bool,
    active_window_title: String,
    windows: Vec<LiveWindow>,
    minimized_ids: HashSet<String>,
    last_reconnect_attempt: Option<Instant>,
    reconnect_backoff_secs: u64,
}

impl Default for LiveCompositor {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveCompositor {
    pub fn new() -> Self {
        let kind = if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")
            .is_some_and(|value| !value.is_empty())
        {
            CompositorKind::Hyprland
        } else if std::env::var_os("NIRI_SOCKET").is_some_and(|value| !value.is_empty()) {
            CompositorKind::Niri
        } else if std::env::var_os("SWAYSOCK").is_some_and(|value| !value.is_empty()) {
            CompositorKind::Sway
        } else {
            CompositorKind::Unknown
        };
        let event_stream = connect_event_stream(&kind);
        let platform = if kind == CompositorKind::Unknown {
            Platform::from_env().ok()
        } else {
            None
        };
        let mut compositor = Self {
            kind,
            event_stream,
            platform,
            alerts: WorkspaceAlertService::default(),
            workspaces: Vec::new(),
            workspace_outputs: HashMap::new(),
            focused_output: String::new(),
            fullscreen_active: false,
            active_submap: String::new(),
            keyboard: Default::default(),
            overview: false,
            wayland_actions: Vec::new(),
            windows_known: false,
            lock_keys_dirty: false,
            active_window_title: String::new(),
            windows: Vec::new(),
            minimized_ids: HashSet::new(),
            last_reconnect_attempt: None,
            reconnect_backoff_secs: 1,
        };
        compositor.refresh();
        compositor
    }

    pub fn sync_wayland(&mut self, shell: &mut kaze_wayland::shell_wl::state::ShellState) -> bool {
        let Some(platform) = &mut self.platform else {
            shell.workspaces.events.clear();
            return false;
        };
        let kind = platform.kind();
        let wl = &mut platform.wayland;
        let mut changed = false;
        for event in shell.workspaces.events.drain(..) {
            changed |= apply_workspace_event(wl, event);
        }
        if kind == kaze_compositors::compositor_detect::CompositorKind::Labwc {
            let windows = shell
                .foreign_toplevels
                .windows(None)
                .filter_map(|win| {
                    let props = win.properties();
                    Some(kaze_compositors::labwc::labwc_workspace_backend::Toplevel {
                        handle: win.identity().strip_prefix("wlr:")?.parse().ok()?,
                        mapped: true,
                        activated: props.activated,
                        minimized: props.minimized.unwrap_or(false),
                        app_id: props.app_id.clone(),
                        title: props.title.clone(),
                    })
                })
                .collect::<Vec<_>>();
            changed |= wl.labwc.sync(&wl.ext.workspaces(None), &windows);
        }
        changed && self.refresh()
    }

    pub fn flush_wayland(
        &mut self,
        wire: &kaze_wayland::shell_wl::workspace_protocols::WorkspaceProtocols,
    ) {
        use kaze_compositors::{
            ext_workspace::ext_workspace_backend::Request as Ext,
            kde::kwin_workspace_backend::Request as Kde,
        };
        for action in self.wayland_actions.drain(..) {
            match action {
                WorkspaceRequest::Ext(actions) => {
                    for request in actions {
                        match request {
                            Ext::Activate(handle) => wire.activate(handle),
                            Ext::Commit => wire.commit(),
                            _ => {}
                        }
                    }
                }
                WorkspaceRequest::Dwl(tags) => {
                    wire.set_tags(tags.handle, tags.mask, tags.toggle_tagset)
                }
                WorkspaceRequest::Kde(Kde::Activate(handle)) => wire.desktop(handle, None),
                WorkspaceRequest::Kde(Kde::EnterOutput(handle, name)) => {
                    wire.desktop(handle, Some(name))
                }
                _ => {}
            }
        }
    }

    pub fn kind(&self) -> CompositorKind {
        self.kind.clone()
    }

    pub fn detected_name(&self) -> &'static str {
        match self.kind {
            CompositorKind::Hyprland => "hyprland",
            CompositorKind::Niri => "niri",
            CompositorKind::Sway => "sway",
            CompositorKind::Unknown => {
                self.platform
                    .as_ref()
                    .map_or("unknown", |platform| match platform.kind() {
                        kaze_compositors::compositor_detect::CompositorKind::Hyprland => "hyprland",
                        kaze_compositors::compositor_detect::CompositorKind::Niri => "niri",
                        kaze_compositors::compositor_detect::CompositorKind::Sway => "sway",
                        kaze_compositors::compositor_detect::CompositorKind::Labwc => "labwc",
                        kaze_compositors::compositor_detect::CompositorKind::Mango => "mango",
                        kaze_compositors::compositor_detect::CompositorKind::Umbriel => "umbriel",
                        kaze_compositors::compositor_detect::CompositorKind::Dwl => "dwl",
                        kaze_compositors::compositor_detect::CompositorKind::Kde => "kde",
                        kaze_compositors::compositor_detect::CompositorKind::Unknown => "unknown",
                    })
            }
        }
    }

    pub fn is_socket_connected(&self) -> bool {
        self.event_fd().is_some()
            || self
                .platform
                .as_ref()
                .is_some_and(kaze_compositors::compositor_platform::Platform::is_connected)
    }

    pub fn event_fd(&self) -> Option<RawFd> {
        if let Some(stream) = self.event_stream.as_ref() {
            return match stream {
                EventStream::Hyprland(stream) if !stream.is_closed() => Some(stream.raw_fd()),
                EventStream::Unix(unix) if !unix.closed => Some(unix.stream.as_raw_fd()),
                _ => None,
            };
        }
        None
    }

    pub fn poll_sources(&self) -> Vec<libc::pollfd> {
        let mut fds = Vec::new();
        if let Some(fd) = self.event_fd() {
            fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
        }
        if let Some(platform) = &self.platform {
            fds.extend(platform.poll_sources().map(|(fd, events)| libc::pollfd {
                fd: fd.as_raw_fd(),
                events,
                revents: 0,
            }));
        }
        fds
    }
    pub fn deadline(&self) -> Option<Instant> {
        if let Some(platform) = &self.platform {
            return platform.deadline();
        }
        if self.kind == CompositorKind::Unknown || self.event_fd().is_some() {
            return None;
        }
        Some(
            self.last_reconnect_attempt
                .map_or_else(Instant::now, |last| {
                    last + Duration::from_secs(self.reconnect_backoff_secs)
                }),
        )
    }

    pub fn dispatch_ready(&mut self, fds: &[libc::pollfd], now: Instant) -> bool {
        if let Some(platform) = &mut self.platform {
            if (fds.iter().any(|fd| fd.revents != 0)
                || platform.deadline().is_some_and(|t| t <= now))
                && !platform.dispatch(fds, now).is_empty()
            {
                self.refresh();
                return true;
            }
            return false;
        }
        if self.event_fd().is_none() {
            return self.maybe_reconnect(now);
        }
        fds.iter().any(|fd| fd.revents != 0) && self.dispatch_events()
    }

    pub fn maybe_reconnect(&mut self, now: Instant) -> bool {
        if self.kind == CompositorKind::Unknown || self.event_fd().is_some() {
            return false;
        }
        if let Some(last) = self.last_reconnect_attempt {
            if now.saturating_duration_since(last)
                < Duration::from_secs(self.reconnect_backoff_secs)
            {
                return false;
            }
        }
        self.last_reconnect_attempt = Some(now);
        if let Some(stream) = connect_event_stream(&self.kind) {
            self.event_stream = Some(stream);
            self.reconnect_backoff_secs = 1;
            self.refresh();
            true
        } else {
            self.reconnect_backoff_secs = (self.reconnect_backoff_secs * 2).min(15);
            false
        }
    }

    pub fn focused_output(&self) -> Option<&str> {
        (!self.focused_output.is_empty()).then_some(self.focused_output.as_str())
    }

    pub fn active_layout(&self) -> Option<&str> {
        self.keyboard.current_name()
    }

    pub fn layout_count(&self) -> usize {
        self.keyboard.names.len()
    }
    pub fn windows_known(&self) -> bool {
        self.windows_known
    }
    pub fn overview(&self) -> bool {
        self.overview
    }
    pub fn close_overview(&self) -> Result<(), String> {
        if self.kind == CompositorKind::Niri {
            niri_command(&json!({"Action":{"CloseOverview":{}}}))
        } else if let Some(platform) = &self.platform {
            finish_platform_request(&mut platform.close_overview().map_err(|e| e.to_string())?)
        } else {
            Ok(())
        }
    }

    pub fn take_lock_keys_dirty(&mut self) -> bool {
        std::mem::take(&mut self.lock_keys_dirty)
    }

    pub fn fullscreen_active(&self) -> bool {
        self.fullscreen_active
    }

    pub fn active_submap(&self) -> &str {
        &self.active_submap
    }

    pub fn cycle_keyboard_layout(&self) -> Result<(), String> {
        match self.kind {
            CompositorKind::Hyprland => {
                if let Ok(mut child) = std::process::Command::new("hyprctl")
                    .args(["switchxkblayout", "all", "next"])
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                {
                    let _ = std::thread::Builder::new()
                        .name("kaze-reap".to_owned())
                        .spawn(move || {
                            let _ = child.wait();
                        });
                }
                Ok(())
            }
            CompositorKind::Niri => {
                niri_command(&json!({"Action": {"SwitchLayout": {"layout": "Next"}}}))
            }
            CompositorKind::Sway => sway_command("input type:keyboard xkb_switch_layout next"),
            CompositorKind::Unknown => {
                let Some(platform) = self.platform.as_ref() else {
                    return Err("compositor unavailable".to_owned());
                };
                let mut req = platform.cycle_layout().map_err(|e| e.to_string())?;
                finish_platform_request(&mut req)
            }
        }
    }

    pub fn dispatch_events(&mut self) -> bool {
        let mut need_refresh = false;
        let mut state_changed = false;
        let mut disconnected = false;
        match self.event_stream.as_mut() {
            Some(EventStream::Hyprland(stream)) => {
                for event in stream.drain_events() {
                    match event {
                        HyprlandEvent::WorkspaceChanged(_)
                        | HyprlandEvent::ActiveWindowChanged(_, _)
                        | HyprlandEvent::WindowEvent
                        | HyprlandEvent::MonitorsChanged
                        | HyprlandEvent::ConfigReloaded => {
                            need_refresh = true;
                        }
                        HyprlandEvent::Urgent(addr) => {
                            if !addr.is_empty() {
                                if let Some(win) = self
                                    .windows
                                    .iter_mut()
                                    .find(|w| window_ids_equal(&w.id, &addr))
                                {
                                    state_changed |= !win.urgent;
                                    win.urgent = true;
                                }
                            }
                            need_refresh = true;
                        }
                        HyprlandEvent::MonitorChanged(monitor, _) => {
                            if !monitor.is_empty() && self.focused_output != monitor {
                                self.focused_output = monitor;
                                state_changed = true;
                            }
                            need_refresh = true;
                        }
                        HyprlandEvent::FullscreenChanged(fs) => {
                            if self.fullscreen_active != fs {
                                self.fullscreen_active = fs;
                                state_changed = true;
                            }
                        }
                        HyprlandEvent::SubmapChanged(sub) => {
                            if self.active_submap != sub {
                                self.active_submap = sub;
                                state_changed = true;
                            }
                        }
                        HyprlandEvent::ActiveLayoutChanged(layout) => {
                            if self.keyboard.current_name() != Some(&layout) {
                                self.keyboard = KeyboardLayoutState::single(&layout);
                                state_changed = true;
                            }
                        }
                        HyprlandEvent::Custom(payload) => {
                            if payload.trim() == "kaze-lock-keys" {
                                self.lock_keys_dirty = true;
                                state_changed = true;
                            }
                        }
                    }
                }
                if stream.is_closed() {
                    disconnected = true;
                }
            }
            Some(EventStream::Unix(unix)) => {
                let mut buffer = [0; 8192];
                loop {
                    match unix.stream.read(&mut buffer) {
                        Ok(0) => {
                            unix.closed = true;
                            disconnected = true;
                            break;
                        }
                        Ok(count) => {
                            let mut slice = &buffer[..count];
                            match self.kind {
                                CompositorKind::Niri => {
                                    if unix.discarding_oversized {
                                        if let Some(nl) = slice.iter().position(|&b| b == b'\n') {
                                            unix.discarding_oversized = false;
                                            slice = &slice[nl + 1..];
                                        } else {
                                            continue;
                                        }
                                    }
                                    if !slice.is_empty() {
                                        unix.pending.extend_from_slice(slice);
                                        while let Some(pos) =
                                            unix.pending.iter().position(|&b| b == b'\n')
                                        {
                                            let line_bytes: Vec<u8> =
                                                unix.pending.drain(..=pos).collect();
                                            if let Ok(line) = std::str::from_utf8(&line_bytes) {
                                                let trimmed = line.trim();
                                                if !trimmed.is_empty() {
                                                    if apply_niri_stream_line(
                                                        trimmed,
                                                        &mut self.workspaces,
                                                        &mut self.workspace_outputs,
                                                        &mut self.focused_output,
                                                        &mut self.windows,
                                                        &mut self.windows_known,
                                                        &mut self.active_window_title,
                                                        &mut self.keyboard,
                                                        &mut self.overview,
                                                        &mut self.alerts,
                                                    ) {
                                                        state_changed = true;
                                                    } else {
                                                        need_refresh = true;
                                                    }
                                                }
                                            }
                                        }
                                        if unix.pending.len() > MAX_UNIX_PENDING_BYTES {
                                            unix.pending.clear();
                                            unix.discarding_oversized = true;
                                            need_refresh = true;
                                        }
                                    }
                                }
                                CompositorKind::Sway => {
                                    unix.pending.extend_from_slice(slice);
                                    loop {
                                        if unix.pending.len() >= 6
                                            && &unix.pending[..6] != b"i3-ipc"
                                        {
                                            if let Some(offset) = unix
                                                .pending
                                                .windows(6)
                                                .position(|window| window == b"i3-ipc")
                                            {
                                                unix.pending.drain(..offset);
                                            } else {
                                                let keep = unix.pending.len().min(5);
                                                let drain_len = unix.pending.len() - keep;
                                                unix.pending.drain(..drain_len);
                                                need_refresh = true;
                                                break;
                                            }
                                        }
                                        if unix.pending.len() < 14
                                            || &unix.pending[..6] != b"i3-ipc"
                                        {
                                            break;
                                        }
                                        let Ok(len_bytes) = unix.pending[6..10].try_into() else {
                                            break;
                                        };
                                        let Ok(kind_bytes) = unix.pending[10..14].try_into() else {
                                            break;
                                        };
                                        let length = u32::from_ne_bytes(len_bytes) as usize;
                                        let frame_kind = u32::from_ne_bytes(kind_bytes);
                                        if length > MAX_UNIX_PENDING_BYTES {
                                            unix.pending.clear();
                                            need_refresh = true;
                                            break;
                                        }
                                        if unix.pending.len() < 14 + length {
                                            break;
                                        }
                                        let payload: Vec<u8> =
                                            unix.pending.drain(..14 + length).skip(14).collect();
                                        if let Ok(text) = std::str::from_utf8(&payload) {
                                            if apply_sway_stream_frame(
                                                frame_kind,
                                                text,
                                                &mut self.workspaces,
                                                &self.workspace_outputs,
                                                &mut self.keyboard,
                                                &mut self.focused_output,
                                                &mut self.windows,
                                                &mut self.active_window_title,
                                                &mut self.alerts,
                                            ) {
                                                state_changed = true;
                                            } else {
                                                need_refresh = true;
                                            }
                                        } else {
                                            need_refresh = true;
                                        }
                                    }
                                    if unix.pending.len() > MAX_UNIX_PENDING_BYTES {
                                        unix.pending.clear();
                                        need_refresh = true;
                                    }
                                }
                                _ => {
                                    unix.pending.extend_from_slice(slice);
                                    if unix.pending.len() > MAX_UNIX_PENDING_BYTES {
                                        unix.pending.clear();
                                        need_refresh = true;
                                    }
                                }
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => {
                            unix.closed = true;
                            disconnected = true;
                            break;
                        }
                    }
                }
            }
            None => {}
        }
        if disconnected {
            self.event_stream = None;
        }
        let refreshed = need_refresh && self.refresh();
        if !refreshed && state_changed {
            self.sync_minimized_ids();
        }
        refreshed || state_changed
    }

    pub fn refresh(&mut self) -> bool {
        let (workspaces, workspace_outputs, focused_output, title, windows) = match self.kind {
            CompositorKind::Hyprland => hyprland_snapshot(&self.windows),
            CompositorKind::Niri => niri_snapshot(),
            CompositorKind::Sway => sway_snapshot(),
            CompositorKind::Unknown => platform_snapshot(self.platform.as_ref()),
        };
        let prev_keyboard = self.keyboard.clone();
        let prev_overview = self.overview;
        let prev_known = self.windows_known;
        self.windows_known = windows.is_some();
        let windows = windows.unwrap_or_default();
        match self.kind {
            CompositorKind::Niri => {
                if let Some(reply) = niri_request_value(&json!("KeyboardLayouts"))
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                {
                    if let Some(layout) = kaze_compositors::niri::niri_keyboard_backend::layout(
                        &reply["Ok"]["KeyboardLayouts"],
                    ) {
                        self.keyboard = layout;
                    }
                }
            }
            CompositorKind::Sway => {
                if let Some(inputs) = std::env::var_os("SWAYSOCK")
                    .and_then(|path| sway_request(&PathBuf::from(path), 100, b""))
                    .and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok())
                {
                    inputs
                        .iter()
                        .any(|input| apply_sway_keyboard(input, &mut self.keyboard));
                }
            }
            CompositorKind::Unknown => {
                if let Some(platform) = &self.platform {
                    self.keyboard = platform.keyboard().cloned().unwrap_or_default();
                    self.overview = platform.overview().unwrap_or(false);
                }
            }
            CompositorKind::Hyprland => {}
        };
        let changed = prev_known != self.windows_known
            || prev_keyboard != self.keyboard
            || prev_overview != self.overview
            || self.workspaces != workspaces
            || self.workspace_outputs != workspace_outputs
            || self.active_window_title != title
            || self.windows != windows
            || (!focused_output.is_empty() && self.focused_output != focused_output);
        self.workspaces = workspaces;
        self.workspace_outputs = workspace_outputs;
        if !focused_output.is_empty() {
            self.focused_output = focused_output;
        }
        self.active_window_title = title;
        self.windows = windows;
        self.sync_minimized_ids();
        changed
    }

    fn sync_minimized_ids(&mut self) {
        self.minimized_ids
            .retain(|id| self.windows.iter().any(|w| &w.id == id && !w.focused));
    }

    pub fn is_window_minimized(&self, id: &str) -> bool {
        self.minimized_ids.contains(id)
    }

    pub fn minimize_window(&mut self, id: &str) -> Result<(), String> {
        validate_ipc_arg(id, "window id")?;
        let toggled_to_minimized = !self.minimized_ids.contains(id);
        match self.kind {
            CompositorKind::Hyprland => {
                if toggled_to_minimized {
                    let ok = hyprland_command(&format!(
                        "dispatch movetoworkspacesilent special:minimized,address:{id}"
                    ))?;
                    if ok {
                        self.minimized_ids.insert(id.to_owned());
                        return Ok(());
                    }
                    Err("compositor rejected command".to_owned())
                } else {
                    let target_ws = self
                        .workspaces
                        .iter()
                        .find(|ws| ws.active)
                        .map(|ws| ws.id.to_string())
                        .unwrap_or_else(|| "1".to_owned());
                    let ok = hyprland_command(&format!(
                        "dispatch movetoworkspace {target_ws},address:{id}"
                    ))?;
                    if ok {
                        self.minimized_ids.remove(id);
                        return self.focus_window(id);
                    }
                    Err("compositor rejected command".to_owned())
                }
            }
            CompositorKind::Sway => {
                let window = id.parse::<u64>().map_err(|error| error.to_string())?;
                if toggled_to_minimized {
                    sway_command(&format!("[con_id={window}] move scratchpad"))?;
                    self.minimized_ids.insert(id.to_owned());
                    Ok(())
                } else {
                    sway_command(&format!("[con_id={window}] scratchpad show"))?;
                    self.minimized_ids.remove(id);
                    self.focus_window(id)
                }
            }
            CompositorKind::Niri | CompositorKind::Unknown => {
                if toggled_to_minimized {
                    self.minimized_ids.insert(id.to_owned());
                    Ok(())
                } else {
                    self.minimized_ids.remove(id);
                    self.focus_window(id)
                }
            }
        }
    }

    pub fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    pub fn workspace_outputs(&self) -> &HashMap<i32, String> {
        &self.workspace_outputs
    }

    pub fn active_window_title(&self) -> &str {
        &self.active_window_title
    }

    pub fn windows(&self) -> &[LiveWindow] {
        &self.windows
    }

    pub fn switch_workspace_relative(&mut self, delta: i32) -> Result<(), String> {
        let scoped: Vec<Workspace> =
            if !self.focused_output.is_empty() && !self.workspace_outputs.is_empty() {
                let matched: Vec<_> = self
                    .workspaces
                    .iter()
                    .filter(|ws| {
                        self.workspace_outputs
                            .get(&ws.id)
                            .is_some_and(|out| out == &self.focused_output)
                    })
                    .cloned()
                    .collect();
                if matched.is_empty() {
                    self.workspaces.clone()
                } else {
                    matched
                }
            } else {
                self.workspaces.clone()
            };
        if scoped.is_empty() {
            return self.switch_workspace(if delta < 0 { "prev" } else { "next" });
        }
        let active = scoped
            .iter()
            .position(|workspace| workspace.active)
            .unwrap_or(0);
        let next = (active as i64 + i64::from(delta)).clamp(0, (scoped.len() - 1) as i64) as usize;
        if next == active {
            return Ok(());
        }
        let selector = relative_workspace_selector(&self.kind, &scoped[next]);
        self.switch_workspace(&selector)
    }

    pub fn switch_workspace(&mut self, target: &str) -> Result<(), String> {
        validate_ipc_arg(target, "workspace target")?;
        if matches!(target, "next" | "prev") && !self.workspaces.is_empty() {
            return self.switch_workspace_relative(if target == "prev" { -1 } else { 1 });
        }
        match self.kind {
            CompositorKind::Hyprland => {
                let selector = match target {
                    "next" => "m+1",
                    "prev" => "m-1",
                    other => other,
                };
                if selector == "special" || selector.starts_with("special:") {
                    return hyprland_command(&format!(
                        "dispatch togglespecialworkspace {}",
                        selector.strip_prefix("special:").unwrap_or("")
                    ))
                    .and_then(accepted);
                }
                if hyprland_command(&format!("dispatch workspace {selector}"))? {
                    return Ok(());
                }
                let escaped = selector.replace('\\', "\\\\").replace('"', "\\\"");
                hyprland_command(&format!(
                    "dispatch hl.dsp.focus({{workspace = \"{escaped}\"}})"
                ))
                .and_then(accepted)
            }
            CompositorKind::Niri => {
                let action = match target {
                    "next" => json!({"FocusWorkspaceDown": {}}),
                    "prev" => json!({"FocusWorkspaceUp": {}}),
                    value => {
                        json!({"FocusWorkspace": {"reference": if let Ok(id) = value.parse::<u64>() { json!({"Id": id}) } else { json!({"Name": value}) }}})
                    }
                };
                niri_command(&json!({"Action": action}))
            }
            CompositorKind::Sway => match target {
                "next" => sway_command("workspace next_on_output"),
                "prev" => sway_command("workspace prev_on_output"),
                other => sway_command(&format!("workspace {}", sway_quote(other)?)),
            },
            CompositorKind::Unknown => {
                let Some(platform) = self.platform.as_ref() else {
                    return Err("compositor unavailable".to_owned());
                };
                let (output, target_ws) = platform_targets(platform)
                    .into_iter()
                    .find(|(output, ws)| {
                        platform_selector(*output, ws) == target
                            || ws.name == target
                            || ws.id == target
                    })
                    .unwrap_or_else(|| {
                        (
                            None,
                            kaze_compositors::workspace_backend::Workspace {
                                id: target.to_owned(),
                                name: target.to_owned(),
                                index: target.parse().unwrap_or_default(),
                                ..Default::default()
                            },
                        )
                    });
                match platform
                    .activate_workspace(output, &target_ws)
                    .map_err(|e| e.to_string())?
                {
                    Activation::Ipc(mut req) => finish_platform_request(&mut req),
                    Activation::Wayland(request) => {
                        self.wayland_actions.push(request);
                        Ok(())
                    }
                }
            }
        }
    }

    pub fn focus_window(&mut self, id: &str) -> Result<(), String> {
        validate_ipc_arg(id, "window id")?;
        self.minimized_ids.remove(id);
        match self.kind {
            CompositorKind::Hyprland => {
                if hyprland_command(&format!("dispatch focuswindow address:{id}"))? {
                    return Ok(());
                }
                let escaped = id.replace('\\', "\\\\").replace('"', "\\\"");
                hyprland_command(&format!(
                    "dispatch hl.dsp.focus({{window = \"address:{escaped}\"}})"
                ))
                .and_then(accepted)
            }
            CompositorKind::Niri => {
                let window = id.parse::<u64>().map_err(|error| error.to_string())?;
                niri_command(&json!({"Action": {"FocusWindow": {"id": window}}}))
            }
            CompositorKind::Sway => {
                let window = id.parse::<u64>().map_err(|error| error.to_string())?;
                sway_command(&format!("[con_id={window}] focus"))
            }
            CompositorKind::Unknown => {
                let Some(platform) = self.platform.as_ref() else {
                    return Err("compositor unavailable".to_owned());
                };
                let mut req = platform.focus_window(id, true).map_err(|e| e.to_string())?;
                finish_platform_request(&mut req)
            }
        }
    }

    pub fn close_window(&mut self, id: &str) -> Result<(), String> {
        validate_ipc_arg(id, "window id")?;
        self.minimized_ids.remove(id);
        match self.kind {
            CompositorKind::Hyprland => {
                if hyprland_command(&format!("dispatch closewindow address:{id}"))? {
                    return Ok(());
                }
                let escaped = id.replace('\\', "\\\\").replace('"', "\\\"");
                hyprland_command(&format!(
                    "dispatch hl.dsp.close({{window = \"address:{escaped}\"}})"
                ))
                .and_then(accepted)
            }
            CompositorKind::Niri => {
                let window = id.parse::<u64>().map_err(|error| error.to_string())?;
                niri_command(&json!({"Action": {"CloseWindow": {"id": window}}}))
            }
            CompositorKind::Sway => {
                let window = id.parse::<u64>().map_err(|error| error.to_string())?;
                sway_command(&format!("[con_id={window}] kill"))
            }
            CompositorKind::Unknown => {
                let Some(platform) = self.platform.as_ref() else {
                    return Err("compositor unavailable".to_owned());
                };
                let mut req = platform.close_window(id).map_err(|e| e.to_string())?;
                finish_platform_request(&mut req)
            }
        }
    }

    pub fn alerts(&self) -> &WorkspaceAlertService {
        &self.alerts
    }

    pub fn alerts_mut(&mut self) -> &mut WorkspaceAlertService {
        &mut self.alerts
    }
}

fn activate_on_output(workspaces: &mut [Workspace], outputs: &HashMap<i32, String>, id: i32) {
    let output = outputs.get(&id);
    for ws in workspaces {
        if outputs.get(&ws.id) == output {
            ws.active = ws.id == id;
        }
    }
}

fn apply_sway_keyboard(input: &Value, keyboard: &mut KeyboardLayoutState) -> bool {
    if input["type"].as_str().is_some_and(|t| t != "keyboard") {
        return false;
    }
    let Some(name) = input["xkb_active_layout_name"]
        .as_str()
        .filter(|s| !s.is_empty())
    else {
        return false;
    };
    let names: Vec<String> = input["xkb_layout_names"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_else(|| keyboard.names.clone());
    *keyboard = if let Some(current_index) = names.iter().position(|s| s == name) {
        KeyboardLayoutState {
            names,
            current_index,
        }
    } else {
        KeyboardLayoutState::single(name)
    };
    true
}

fn workspace_handle(selector: &str, number: Option<i32>, used: &mut HashSet<i32>) -> i32 {
    if let Some(n) = number.filter(|&n| n >= 0 && used.insert(n)) {
        return n;
    }
    let mut id = selector.bytes().fold(2166136261u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(16777619)
    }) as i32
        | i32::MIN;
    while !used.insert(id) {
        id = id.wrapping_sub(1) | i32::MIN;
    }
    id
}

pub fn parse_hyprland_clients(json_text: &str) -> Vec<LiveWindow> {
    hyprland_clients(json_text, &[])
}

fn hyprland_clients(json_text: &str, previous: &[LiveWindow]) -> Vec<LiveWindow> {
    try_hyprland_clients(json_text, previous).unwrap_or_default()
}

fn try_hyprland_clients(json_text: &str, previous: &[LiveWindow]) -> Option<Vec<LiveWindow>> {
    let Ok(Value::Array(clients)) = serde_json::from_str(json_text) else {
        return None;
    };
    Some(
        clients
            .iter()
            .filter_map(|client| {
                let id = match client.get("address")? {
                    Value::String(addr) => format!("0x{}", normalize_window_id(addr)?),
                    other => format!("0x{:x}", other.as_u64()?),
                };
                let urgent = client["urgent"]
                    .as_bool()
                    .unwrap_or_else(|| previous.iter().any(|w| w.id == id && w.urgent));
                Some(LiveWindow {
                    urgent,
                    id,
                    app_id: client
                        .get("class")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    title: client
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    workspace: workspace_selector(&client["workspace"])
                        .or_else(|| client["workspace"]["name"].as_str().map(str::to_owned))
                        .unwrap_or_default(),
                    focused: client["focused"].as_bool() == Some(true)
                        || client.get("focusHistoryID").and_then(Value::as_i64) == Some(0),
                })
            })
            .collect(),
    )
}

pub fn relative_workspace_selector(kind: &CompositorKind, workspace: &Workspace) -> String {
    if !workspace.selector.is_empty() {
        return workspace.target();
    }
    match kind {
        CompositorKind::Sway if !workspace.name.is_empty() => workspace.name.clone(),
        _ => workspace.id.to_string(),
    }
}

pub fn parse_niri_windows(json_text: &str) -> Vec<LiveWindow> {
    try_niri_windows(json_text).unwrap_or_default()
}

fn try_niri_windows(json_text: &str) -> Option<Vec<LiveWindow>> {
    let Ok(value) = serde_json::from_str::<Value>(json_text) else {
        return None;
    };
    let items = value
        .as_array()
        .or_else(|| value.get("windows").and_then(Value::as_array))
        .or_else(|| {
            value
                .get("Ok")
                .and_then(|ok| ok.get("Windows"))
                .and_then(Value::as_array)
        })?;
    Some(
        items
            .iter()
            .filter_map(|window| {
                Some(LiveWindow {
                    urgent: window["is_urgent"].as_bool().unwrap_or(false),
                    id: window.get("id")?.as_u64()?.to_string(),
                    app_id: window
                        .get("app_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    title: window
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    workspace: window
                        .get("workspace_id")
                        .and_then(Value::as_u64)
                        .map(|id| id.to_string())
                        .unwrap_or_default(),
                    focused: window
                        .get("is_focused")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                })
            })
            .collect(),
    )
}

pub fn parse_niri_workspaces(json_text: &str) -> Vec<Workspace> {
    parse_niri_workspace_snapshot(json_text).0
}

pub fn parse_niri_workspace_snapshot(
    json_text: &str,
) -> (Vec<Workspace>, HashMap<i32, String>, String) {
    let Ok(value) = serde_json::from_str::<Value>(json_text) else {
        return (Vec::new(), HashMap::new(), String::new());
    };
    let Some(items) = value
        .as_array()
        .or_else(|| value.get("workspaces").and_then(Value::as_array))
        .or_else(|| {
            value
                .get("Ok")
                .and_then(|ok| ok.get("Workspaces"))
                .and_then(Value::as_array)
        })
    else {
        return (Vec::new(), HashMap::new(), String::new());
    };
    let mut workspace_outputs = HashMap::new();
    let mut focused_output = String::new();
    let mut indexed = Vec::new();
    let mut used = HashSet::new();
    for item in items {
        let Some(id_u64) = item.get("id").and_then(Value::as_u64) else {
            continue;
        };
        let Some(index) = item
            .get("idx")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
        else {
            continue;
        };
        let id = workspace_handle(&id_u64.to_string(), i32::try_from(id_u64).ok(), &mut used);
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| index.to_string());
        let active = item
            .get("is_active")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let focused = item
            .get("is_focused")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(output) = item.get("output").and_then(Value::as_str) {
            if !output.is_empty() {
                workspace_outputs.insert(id, output.to_owned());
                if focused || (focused_output.is_empty() && active) {
                    focused_output = output.to_owned();
                }
            }
        }
        indexed.push((
            index,
            Workspace {
                id,
                name,
                active,
                selector: id_u64.to_string(),
                occupied: item["active_window_id"].is_u64(),
                urgent: item["is_urgent"].as_bool().unwrap_or(false),
                coordinate: Some(index),
            },
        ));
    }
    indexed.sort_by_key(|(index, ws)| (*index, ws.id));
    let workspaces = indexed.into_iter().map(|(_, ws)| ws).collect();
    (workspaces, workspace_outputs, focused_output)
}

pub fn parse_sway_workspaces(json_text: &str) -> Vec<Workspace> {
    parse_sway_workspace_snapshot(json_text).0
}

pub fn parse_sway_workspace_snapshot(
    json_text: &str,
) -> (Vec<Workspace>, HashMap<i32, String>, String) {
    let Ok(Value::Array(items)) = serde_json::from_str(json_text) else {
        return (Vec::new(), HashMap::new(), String::new());
    };
    let mut workspace_outputs = HashMap::new();
    let mut focused_output = String::new();
    let mut workspaces = Vec::new();
    let mut used = HashSet::new();
    for item in items {
        let Some(name) = item.get("name").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        let id = item
            .get("num")
            .and_then(Value::as_i64)
            .and_then(|value| i32::try_from(value).ok())
            .unwrap_or_else(|| name.parse::<i32>().unwrap_or(-1));
        let coordinate = u32::try_from(id).ok();
        let id = workspace_handle(&name, Some(id), &mut used);
        let focused = item
            .get("focused")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let active = focused
            || item
                .get("visible")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        if let Some(output) = item.get("output").and_then(Value::as_str) {
            if !output.is_empty() {
                workspace_outputs.insert(id, output.to_owned());
                if focused || (focused_output.is_empty() && active) {
                    focused_output = output.to_owned();
                }
            }
        }
        workspaces.push(Workspace {
            id,
            selector: name.clone(),
            name,
            active,
            coordinate,
            urgent: item["urgent"].as_bool().unwrap_or(false),
            ..Default::default()
        });
    }
    workspaces.sort_by_key(|ws| ws.coordinate.unwrap_or(u32::MAX));
    (workspaces, workspace_outputs, focused_output)
}

fn connect_event_stream(kind: &CompositorKind) -> Option<EventStream> {
    match kind {
        CompositorKind::Hyprland => HyprlandEventStream::connect().map(EventStream::Hyprland),
        CompositorKind::Niri => {
            let path = std::env::var_os("NIRI_SOCKET")?;
            let mut stream = UnixStream::connect(path).ok()?;
            stream.set_nonblocking(true).ok()?;
            stream.write_all(b"\"EventStream\"\n").ok()?;
            Some(EventStream::Unix(UnixEventStream {
                stream,
                pending: Vec::new(),
                closed: false,
                discarding_oversized: false,
            }))
        }
        CompositorKind::Sway => {
            let path = std::env::var_os("SWAYSOCK")?;
            let mut stream = UnixStream::connect(path).ok()?;
            stream.set_nonblocking(true).ok()?;
            let payload = br#"["workspace","window","output","input"]"#;
            let mut request = Vec::from(&b"i3-ipc"[..]);
            request.extend_from_slice(&(payload.len() as u32).to_ne_bytes());
            request.extend_from_slice(&2_u32.to_ne_bytes());
            request.extend_from_slice(payload);
            stream.write_all(&request).ok()?;
            Some(EventStream::Unix(UnixEventStream {
                stream,
                pending: Vec::new(),
                closed: false,
                discarding_oversized: false,
            }))
        }
        CompositorKind::Unknown => None,
    }
}

fn hyprland_workspaces(
    workspaces: &str,
    monitors: &str,
    active: &str,
) -> (Vec<Workspace>, HashMap<i32, String>, String) {
    let fallback = serde_json::from_str::<Value>(active).unwrap_or_default();
    let mut focused = fallback["monitor"].as_str().unwrap_or_default().to_owned();
    let mut selected = HashSet::new();
    if let Some(key) = workspace_selector(&fallback) {
        selected.insert((focused.clone(), key));
    }
    for monitor in serde_json::from_str::<Vec<Value>>(monitors).unwrap_or_default() {
        let Some(output) = monitor["name"].as_str() else {
            continue;
        };
        if monitor["focused"] == true {
            focused = output.to_owned();
        }
        if let Some(key) = workspace_selector(&monitor["activeWorkspace"]) {
            selected.retain(|(name, _)| name != output);
            selected.insert((output.to_owned(), key));
        }
        if let Some(key) = workspace_selector(&monitor["specialWorkspace"])
            .filter(|key| key.starts_with("special"))
        {
            selected.insert((output.to_owned(), key));
        }
    }
    let mut outputs = HashMap::new();
    let mut used = HashSet::new();
    let mut parsed = Vec::new();
    for item in serde_json::from_str::<Vec<Value>>(workspaces).unwrap_or_default() {
        let Some(selector) = workspace_selector(&item) else {
            continue;
        };
        let coordinate = selector.parse::<u32>().ok();
        let id = workspace_handle(&selector, selector.parse().ok(), &mut used);
        let output = item["monitor"].as_str().unwrap_or_default().to_owned();
        let active = selected.contains(&(output.clone(), selector.clone()))
            || selected.contains(&(String::new(), selector.clone()));
        if !output.is_empty() {
            outputs.insert(id, output);
        }
        let name = item["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| item["address"].as_str())
            .unwrap_or(&selector)
            .to_owned();
        parsed.push(Workspace {
            id,
            selector,
            name,
            coordinate,
            active,
            occupied: item["windows"].as_u64().is_some_and(|n| n > 0),
            ..Default::default()
        });
    }
    parsed.sort_by_key(|ws| ws.coordinate.unwrap_or(u32::MAX));
    (parsed, outputs, focused)
}

type CompositorSnapshot = (
    Vec<Workspace>,
    HashMap<i32, String>,
    String,
    String,
    Option<Vec<LiveWindow>>,
);

fn hyprland_snapshot(previous: &[LiveWindow]) -> CompositorSnapshot {
    let Some(workspaces) = hyprland_request("j/workspaces") else {
        return (
            Vec::new(),
            HashMap::new(),
            String::new(),
            String::new(),
            None,
        );
    };
    let active_workspace = hyprland_request("j/activeworkspace").unwrap_or_default();
    let monitors = hyprland_request("j/monitors").unwrap_or_default();
    let (parsed_workspaces, workspace_outputs, focused_output) =
        hyprland_workspaces(&workspaces, &monitors, &active_workspace);
    let active_window = hyprland_request("j/activewindow").unwrap_or_default();
    let title = serde_json::from_str::<Value>(&active_window)
        .ok()
        .and_then(|value| {
            value
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default();
    let windows =
        hyprland_request("j/clients").and_then(|value| try_hyprland_clients(&value, previous));
    (
        parsed_workspaces,
        workspace_outputs,
        focused_output,
        title,
        windows,
    )
}

fn niri_snapshot() -> CompositorSnapshot {
    let workspaces_json = niri_request_value(&json!("Workspaces")).unwrap_or_default();
    let (workspaces, workspace_outputs, focused_output) =
        parse_niri_workspace_snapshot(&workspaces_json);
    let windows_json = niri_request_value(&json!("Windows")).unwrap_or_default();
    let windows = try_niri_windows(&windows_json);
    let title = windows
        .as_deref()
        .unwrap_or_default()
        .iter()
        .find(|window| window.focused)
        .map(|window| window.title.clone())
        .unwrap_or_default();
    (
        workspaces,
        workspace_outputs,
        focused_output,
        title,
        windows,
    )
}

fn sway_snapshot() -> CompositorSnapshot {
    let Some(path) = std::env::var_os("SWAYSOCK").map(PathBuf::from) else {
        return (
            Vec::new(),
            HashMap::new(),
            String::new(),
            String::new(),
            None,
        );
    };
    let workspaces_json = sway_request(&path, 1, b"").unwrap_or_default();
    let (workspaces, workspace_outputs, focused_output) =
        parse_sway_workspace_snapshot(&workspaces_json);
    let tree_json = sway_request(&path, 4, b"").unwrap_or_default();
    let tree = serde_json::from_str::<Value>(&tree_json).ok();
    let mut windows = Vec::new();
    if let Some(tree) = tree.as_ref() {
        sway_windows(tree, "", &mut windows);
    }
    let title = windows
        .iter()
        .find(|window| window.focused)
        .map(|window| window.title.clone())
        .unwrap_or_default();
    (
        workspaces,
        workspace_outputs,
        focused_output,
        title,
        tree.filter(|tree| tree.is_object()).map(|_| windows),
    )
}

fn apply_workspace_event(
    wl: &mut kaze_compositors::wayland_workspaces::WaylandWorkspaces,
    event: kaze_wayland::shell_wl::workspace_protocols::Event,
) -> bool {
    use kaze_compositors::{
        dwl::dwl_workspace_backend::Event as Dwl,
        ext_workspace::ext_workspace_backend::Event as Ext,
    };
    use kaze_wayland::shell_wl::workspace_protocols::Event;
    match event {
        Event::Output(k, name) => {
            wl.set_output(k, name);
            true
        }
        Event::RemovedOutput(k) => {
            wl.remove_output(k);
            true
        }
        Event::Ext => {
            wl.ext.bind();
            false
        }
        Event::Group(k) => wl.ext.event(Ext::Group(k)).0,
        Event::Workspace(k) => wl.ext.event(Ext::Workspace(k)).0,
        Event::OutputEnter(k, o) => wl.ext.event(Ext::OutputEnter(k, o)).0,
        Event::OutputLeave(k, o) => wl.ext.event(Ext::OutputLeave(k, o)).0,
        Event::WorkspaceEnter(k, w) => wl.ext.event(Ext::WorkspaceEnter(k, w)).0,
        Event::WorkspaceLeave(k, w) => wl.ext.event(Ext::WorkspaceLeave(k, w)).0,
        Event::Id(k, s) => wl.ext.event(Ext::Id(k, s)).0,
        Event::Name(k, s) => wl.ext.event(Ext::Name(k, s)).0,
        Event::Coordinates(k, c) => wl.ext.event(Ext::Coordinates(k, c)).0,
        Event::State(k, s) => wl.ext.event(Ext::State(k, s)).0,
        Event::WorkspaceRemoved(k) => wl.ext.event(Ext::WorkspaceRemoved(k)).0,
        Event::GroupRemoved(k) => wl.ext.event(Ext::GroupRemoved(k)).0,
        Event::Done => wl.ext.event(Ext::Done).0,
        Event::Finished => wl.ext.event(Ext::Finished).0,

        Event::Tags(n) => {
            wl.set_dwl_available(true);
            wl.dwl.tag_count(n);
            true
        }
        Event::DwlOutput(k, name, h) => {
            wl.dwl.add_output(k, name, h);
            false
        }
        Event::Active(k, b) => wl.dwl.event(k, Dwl::Active(b)),
        Event::Title(k, s) => wl.dwl.event(k, Dwl::Title(s)),
        Event::App(k, s) => wl.dwl.event(k, Dwl::AppId(s)),
        Event::Tag(k, index, flags, clients) => wl.dwl.event(
            k,
            Dwl::Tag {
                index,
                flags,
                clients,
            },
        ),
        Event::Frame(k) => wl.dwl.event(k, Dwl::Frame),
        Event::Kde(v) => {
            wl.kde.bind(v);
            false
        }
        Event::Created(s, p, h) => {
            wl.kde.created(&s, p);
            wl.kde.bind_desktop(&s, h)
        }
        Event::Removed(s) => wl.kde.removed(&s).is_some(),
        Event::DesktopRemoved(k) => wl.kde.remove_handle(k).is_some(),
        Event::Rows(n) => {
            wl.kde.rows(n);
            true
        }
        Event::DesktopId(k, s) => {
            wl.kde.set_id(k, s);
            true
        }
        Event::DesktopName(k, s) => {
            wl.kde.set_name(k, s);
            true
        }
        Event::DesktopActive(k, b) => {
            wl.kde.active(k, b);
            true
        }
        Event::Position(k, p) => {
            wl.kde.set_position(k, p);
            true
        }
        Event::Entered(k, name) => {
            wl.kde.output_entered(k, &name);
            true
        }
    }
}

fn platform_targets(
    platform: &Platform,
) -> Vec<(Option<u64>, kaze_compositors::workspace_backend::Workspace)> {
    let mut rows = Vec::new();
    if platform.wayland.backend(platform.kind()).is_some() {
        for output in platform.wayland.output_ids() {
            rows.extend(
                platform
                    .workspaces(Some(output))
                    .into_iter()
                    .map(|ws| (Some(output), ws)),
            );
        }
    }
    if rows.is_empty() {
        rows.extend(
            platform
                .workspaces_for_output(None)
                .into_iter()
                .map(|ws| (None, ws)),
        );
    }
    rows
}

fn platform_selector(
    output: Option<u64>,
    ws: &kaze_compositors::workspace_backend::Workspace,
) -> String {
    match output {
        Some(handle) => format!("wl:{handle}:{}:{}", ws.id, ws.name),
        None => ws.id.clone(),
    }
}

fn platform_snapshot(platform: Option<&Platform>) -> CompositorSnapshot {
    let Some(platform) = platform else {
        return (
            Vec::new(),
            HashMap::new(),
            String::new(),
            String::new(),
            None,
        );
    };
    let focused_output = platform.focused_output().unwrap_or_default().to_owned();
    let focused = platform.focused_record();
    let title = focused
        .as_ref()
        .map(|w| w.title.clone())
        .unwrap_or_default();
    let mut used = HashSet::new();
    let mut workspace_outputs = HashMap::new();
    let mut workspaces: Vec<Workspace> = platform_targets(platform)
        .into_iter()
        .map(|(output, ws)| {
            let selector = platform_selector(output, &ws);
            let id = workspace_handle(&selector, ws.id.parse().ok(), &mut used);
            if !ws.output.is_empty() {
                workspace_outputs.insert(id, ws.output);
            }
            Workspace {
                id,
                name: ws.name,
                selector,
                coordinate: Some(ws.index),
                urgent: ws.urgent,
                occupied: ws.occupied,
                active: ws.active,
            }
        })
        .collect();
    workspaces.sort_by_key(|ws| ws.coordinate.unwrap_or(u32::MAX));
    let focused_win = focused.as_ref().map(|win| win.window_id.clone());
    let mut records = platform.windows_for_output(None);
    if let Some(focus) = focused {
        if let Some(w) = records.iter_mut().find(|w| w.window_id == focus.window_id) {
            w.title = focus.title;
            w.app_id = focus.app_id;
        } else {
            records.push(focus);
        }
    }
    let windows: Vec<_> = records
        .into_iter()
        .map(|w| LiveWindow {
            urgent: w.urgent,
            id: w.window_id.clone(),
            app_id: w.app_id,
            title: w.title,
            workspace: w.workspace_key,
            focused: focused_win.as_deref().is_some_and(|fw| fw == w.window_id),
        })
        .collect();
    (
        workspaces,
        workspace_outputs,
        focused_output,
        title,
        (!windows.is_empty()).then_some(windows),
    )
}

fn finish_platform_request(
    request: &mut kaze_compositors::compositor_runtime::Request,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("compositor request timed out".to_owned());
        }
        let mut pollfd = [libc::pollfd {
            fd: request.as_fd().as_raw_fd(),
            events: request.interests(),
            revents: 0,
        }];
        let timeout_ms = remaining.as_millis().min(250) as i32;
        let rc = unsafe { libc::poll(pollfd.as_mut_ptr(), 1, timeout_ms) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err.to_string());
        }
        if let Some(bytes) = request
            .dispatch(pollfd[0].revents, Instant::now())
            .map_err(|e| e.to_string())?
        {
            let _ = bytes;
            return Ok(());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_niri_stream_line(
    line: &str,
    workspaces: &mut Vec<Workspace>,
    workspace_outputs: &mut HashMap<i32, String>,
    focused_output: &mut String,
    windows: &mut Vec<LiveWindow>,
    windows_known: &mut bool,
    active_window_title: &mut String,
    keyboard: &mut KeyboardLayoutState,
    overview: &mut bool,
    alerts: &mut WorkspaceAlertService,
) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    if let Some(ws_changed) = value.get("WorkspacesChanged") {
        let (next_ws, next_outputs, next_focused) =
            parse_niri_workspace_snapshot(&ws_changed.to_string());
        *workspaces = next_ws;
        *workspace_outputs = next_outputs;
        if !next_focused.is_empty() {
            *focused_output = next_focused;
        }
        return true;
    }
    if let Some(ws_act) = value.get("WorkspaceActivated") {
        let target_id = ws_act.get("id").and_then(Value::as_u64).and_then(|id| {
            workspaces
                .iter()
                .find(|ws| ws.selector == id.to_string())
                .map(|ws| ws.id)
        });
        let focused = ws_act
            .get("focused")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(tid) = target_id {
            activate_on_output(workspaces, workspace_outputs, tid);
            if focused {
                if let Some(out) = workspace_outputs.get(&tid) {
                    *focused_output = out.clone();
                }
            }
            return true;
        }
    }
    if let Some(ws_urg) = value.get("WorkspaceUrgencyChanged") {
        if let Some(tid) = ws_urg
            .get("id")
            .and_then(Value::as_u64)
            .and_then(|v| i32::try_from(v).ok())
        {
            let urgent = ws_urg
                .get("urgent")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if let Some(ws) = workspaces.iter().find(|w| w.id == tid) {
                if urgent {
                    alerts.add(&ws.name);
                } else {
                    alerts.clear(&ws.name);
                }
                return true;
            }
        }
    }
    if let Some(wins_changed) = value.get("WindowsChanged") {
        let Some(next) = try_niri_windows(&wins_changed.to_string()) else {
            return false;
        };
        *windows = next;
        *windows_known = true;
        *active_window_title = windows
            .iter()
            .find(|w| w.focused)
            .map(|w| w.title.clone())
            .unwrap_or_default();
        return true;
    }
    if let Some(win_opened) = value
        .get("WindowOpenedOrChanged")
        .and_then(|v| v.get("window"))
    {
        if let Some(id) = win_opened.get("id").and_then(Value::as_u64) {
            let id_str = id.to_string();
            let win = LiveWindow {
                urgent: win_opened["is_urgent"].as_bool().unwrap_or(false),
                id: id_str.clone(),
                app_id: win_opened
                    .get("app_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                title: win_opened
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                workspace: win_opened
                    .get("workspace_id")
                    .and_then(Value::as_u64)
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
                focused: win_opened
                    .get("is_focused")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
            if win.focused {
                for existing in windows.iter_mut() {
                    existing.focused = false;
                }
                *active_window_title = win.title.clone();
            }
            if let Some(slot) = windows.iter_mut().find(|w| w.id == id_str) {
                *slot = win;
            } else {
                windows.push(win);
            }
            return true;
        }
    }
    if let Some(win_closed) = value.get("WindowClosed") {
        if let Some(id) = win_closed.get("id").and_then(Value::as_u64) {
            let id_str = id.to_string();
            windows.retain(|w| w.id != id_str);
            *active_window_title = windows
                .iter()
                .find(|w| w.focused)
                .map(|w| w.title.clone())
                .unwrap_or_default();
            return true;
        }
    }
    if let Some(win_focus) = value.get("WindowFocusChanged") {
        let focused_id = win_focus
            .get("id")
            .and_then(Value::as_u64)
            .map(|id| id.to_string());
        for w in windows.iter_mut() {
            w.focused = focused_id.as_deref() == Some(w.id.as_str());
        }
        *active_window_title = windows
            .iter()
            .find(|w| w.focused)
            .map(|w| w.title.clone())
            .unwrap_or_default();
        return true;
    }
    if let Some(open) = value["OverviewOpenedOrClosed"]["is_open"].as_bool() {
        *overview = open;
        return true;
    }
    if let Some(layout) = kaze_compositors::niri::niri_keyboard_backend::layout(
        &value["KeyboardLayoutsChanged"]["keyboard_layouts"],
    ) {
        *keyboard = layout;
        return true;
    }
    if let Some(index) = value["KeyboardLayoutSwitched"]["idx"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|&n| n < keyboard.names.len())
    {
        keyboard.current_index = index;
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn apply_sway_stream_frame(
    frame_kind: u32,
    text: &str,
    workspaces: &mut [Workspace],
    workspace_outputs: &HashMap<i32, String>,
    keyboard: &mut KeyboardLayoutState,
    focused_output: &mut String,
    windows: &mut [LiveWindow],
    active_window_title: &mut String,
    alerts: &mut WorkspaceAlertService,
) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let event_kind = frame_kind & 0x7fff_ffff;
    match event_kind {
        21 => apply_sway_keyboard(&value["input"], keyboard),
        0 => {
            let change = value.get("change").and_then(Value::as_str).unwrap_or("");
            if change == "focus" {
                if let Some(curr) = value.get("current") {
                    let target_name = curr.get("name").and_then(Value::as_str).unwrap_or("");
                    if !target_name.is_empty() {
                        let Some(id) = workspaces
                            .iter()
                            .find(|ws| ws.name == target_name)
                            .map(|ws| ws.id)
                        else {
                            return false;
                        };
                        activate_on_output(workspaces, workspace_outputs, id);
                        if let Some(out) = curr.get("output").and_then(Value::as_str) {
                            if !out.is_empty() {
                                *focused_output = out.to_owned();
                            }
                        }
                        return true;
                    }
                }
            } else if change == "urgent" {
                if let Some(curr) = value.get("current") {
                    let target_name = curr.get("name").and_then(Value::as_str).unwrap_or("");
                    if !target_name.is_empty() {
                        if curr.get("urgent").and_then(Value::as_bool) == Some(true) {
                            alerts.add(target_name);
                        } else {
                            alerts.clear(target_name);
                        }
                        return true;
                    }
                }
            }
            false
        }
        3 => {
            let change = value.get("change").and_then(Value::as_str).unwrap_or("");
            if matches!(change, "focus" | "title") {
                if let Some(container) = value.get("container") {
                    if let Some(id) = container.get("id").and_then(Value::as_u64) {
                        let id_str = id.to_string();
                        let title = container
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        if change == "focus" {
                            for w in windows.iter_mut() {
                                w.focused = w.id == id_str;
                            }
                            *active_window_title = title.clone();
                        }
                        if let Some(w) = windows.iter_mut().find(|w| w.id == id_str) {
                            w.title = title;
                            if w.focused {
                                *active_window_title = w.title.clone();
                            }
                            return true;
                        }
                    }
                }
            }
            false
        }
        _ => false,
    }
}

fn sway_windows(node: &Value, workspace: &str, windows: &mut Vec<LiveWindow>) {
    let workspace = if node.get("type").and_then(Value::as_str) == Some("workspace") {
        node.get("name")
            .and_then(Value::as_str)
            .unwrap_or(workspace)
    } else {
        workspace
    };
    if node.get("type").and_then(Value::as_str) == Some("con")
        && node.get("id").and_then(Value::as_u64).is_some()
        && !workspace.is_empty()
    {
        let app_id = node
            .get("app_id")
            .and_then(Value::as_str)
            .or_else(|| {
                node.get("window_properties")
                    .and_then(|value| value.get("class"))
                    .and_then(Value::as_str)
            })
            .unwrap_or_default()
            .to_owned();
        windows.push(LiveWindow {
            urgent: node["urgent"].as_bool().unwrap_or(false),
            id: node
                .get("id")
                .and_then(Value::as_u64)
                .map(|id| id.to_string())
                .unwrap_or_default(),
            app_id,
            title: node
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            workspace: workspace.to_owned(),
            focused: node
                .get("focused")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        });
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(children) = node.get(key).and_then(Value::as_array) {
            for child in children {
                sway_windows(child, workspace, windows);
            }
        }
    }
}

fn hyprland_request(command: &str) -> Option<String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let path = PathBuf::from(runtime)
        .join("hypr")
        .join(signature)
        .join(".socket.sock");
    let mut stream = timed_stream(&path)?;
    stream.write_all(command.as_bytes()).ok()?;
    stream.shutdown(std::net::Shutdown::Write).ok()?;
    let mut response = String::new();
    stream
        .take(1024 * 1024)
        .read_to_string(&mut response)
        .ok()?;
    Some(response)
}

fn niri_request_value(request: &Value) -> Option<String> {
    let mut stream = timed_stream(&PathBuf::from(std::env::var_os("NIRI_SOCKET")?))?;
    stream.write_all(format!("{request}\n").as_bytes()).ok()?;
    stream.shutdown(std::net::Shutdown::Write).ok()?;
    let mut response = String::new();
    stream
        .take(1024 * 1024)
        .read_to_string(&mut response)
        .ok()?;
    Some(response)
}

fn sway_request(path: &std::path::Path, kind: u32, payload: &[u8]) -> Option<String> {
    let mut stream = timed_stream(path)?;
    let mut request = Vec::from(&b"i3-ipc"[..]);
    request.extend_from_slice(&(payload.len() as u32).to_ne_bytes());
    request.extend_from_slice(&kind.to_ne_bytes());
    request.extend_from_slice(payload);
    stream.write_all(&request).ok()?;
    let mut header = [0; 14];
    stream.read_exact(&mut header).ok()?;
    if &header[..6] != b"i3-ipc" {
        return None;
    }
    let length = u32::from_ne_bytes(header[6..10].try_into().ok()?) as usize;
    if length > 1024 * 1024 {
        return None;
    }
    let mut response = vec![0; length];
    stream.read_exact(&mut response).ok()?;
    String::from_utf8(response).ok()
}

fn timed_stream(path: &std::path::Path) -> Option<UnixStream> {
    let stream = UnixStream::connect(path).ok()?;
    let timeout = Some(Duration::from_millis(250));
    stream.set_read_timeout(timeout).ok()?;
    stream.set_write_timeout(timeout).ok()?;
    Some(stream)
}

fn hyprland_command(command: &str) -> Result<bool, String> {
    hyprland_request(command)
        .map(|response| response.trim() == "ok")
        .ok_or_else(|| "Hyprland IPC unavailable".to_owned())
}

fn accepted(accepted: bool) -> Result<(), String> {
    if accepted {
        Ok(())
    } else {
        Err("compositor rejected command".to_owned())
    }
}

fn niri_command(command: &Value) -> Result<(), String> {
    let response = niri_request_value(command).ok_or_else(|| "Niri IPC unavailable".to_owned())?;
    let value = serde_json::from_str::<Value>(&response).map_err(|error| error.to_string())?;
    accepted(value.get("Ok").is_some())
}

fn sway_command(command: &str) -> Result<(), String> {
    let path = PathBuf::from(
        std::env::var_os("SWAYSOCK").ok_or_else(|| "Sway IPC unavailable".to_owned())?,
    );
    let response = sway_request(&path, 0, command.as_bytes())
        .ok_or_else(|| "Sway IPC unavailable".to_owned())?;
    let value = serde_json::from_str::<Value>(&response).map_err(|error| error.to_string())?;
    accepted(value.as_array().is_some_and(|items| {
        !items.is_empty()
            && items
                .iter()
                .all(|item| item.get("success").and_then(Value::as_bool) == Some(true))
    }))
}

fn validate_ipc_arg(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err(format!("{label} is empty"));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("{label} contains control characters"));
    }
    Ok(())
}

fn sway_quote(value: &str) -> Result<String, String> {
    if value.is_empty() || value.chars().any(char::is_control) {
        return Err("invalid workspace target".to_owned());
    }
    Ok(format!(
        "\"{}\"",
        value.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hyprland_clients() {
        let windows = parse_hyprland_clients(
            r#"[{"address":"0xabc","class":"foot","title":"terminal","workspace":{"name":"2"},"focusHistoryID":0}]"#,
        );
        assert_eq!(
            windows,
            vec![LiveWindow {
                urgent: false,
                id: "0xabc".into(),
                app_id: "foot".into(),
                title: "terminal".into(),
                workspace: "2".into(),
                focused: true
            }]
        );
    }

    #[test]
    fn parses_niri_workspaces() {
        let workspaces = parse_niri_workspaces(
            r#"{"workspaces":[{"id":3,"idx":2,"name":"chat","is_active":true}]}"#,
        );
        assert_eq!(
            workspaces,
            vec![Workspace {
                selector: "3".into(),
                coordinate: Some(2),
                urgent: false,
                occupied: false,
                id: 3,
                name: "chat".into(),
                active: true
            }]
        );
    }

    #[test]
    fn parses_sway_workspaces() {
        let workspaces = parse_sway_workspaces(r#"[{"num":4,"name":"4:web","focused":true}]"#);
        assert_eq!(
            workspaces,
            vec![Workspace {
                selector: "4:web".into(),
                coordinate: Some(4),
                urgent: false,
                occupied: false,
                id: 4,
                name: "4:web".into(),
                active: true
            }]
        );
    }

    #[test]
    fn alerts_add_clear_and_report_status() {
        let mut service = WorkspaceAlertService::default();
        let workspace = kaze_compositors::workspace_backend::Workspace {
            id: "5".into(),
            name: "five".into(),
            index: 5,
            active: false,
            ..Default::default()
        };
        assert!(service.add("five"));
        assert!(!service.add("five"));
        assert!(service.is_alerted(&workspace));
        let mut workspaces = vec![workspace];
        service.apply(&mut workspaces);
        assert!(workspaces[0].urgent);
        assert!(service.clear("five"));
        assert!(!service.contains("five"));
    }

    #[test]
    fn construction_is_safe_without_compositor_sockets() {
        let compositor = LiveCompositor::new();
        assert!(matches!(
            compositor.kind(),
            CompositorKind::Unknown
                | CompositorKind::Hyprland
                | CompositorKind::Niri
                | CompositorKind::Sway
        ));
        let _ = compositor.event_fd();
        let _ = compositor.workspaces();
        let _ = compositor.active_window_title();
        let _ = compositor.windows();
    }

    #[test]
    fn parses_niri_and_sway_workspace_outputs() {
        let (niri_ws, niri_outputs, niri_focused) = parse_niri_workspace_snapshot(
            r#"{"workspaces":[{"id":3,"idx":2,"name":"chat","output":"DP-1","is_active":true,"is_focused":true}]}"#,
        );
        assert_eq!(niri_ws.len(), 1);
        assert_eq!(niri_outputs.get(&3).map(String::as_str), Some("DP-1"));
        assert_eq!(niri_focused, "DP-1");

        let (sway_ws, sway_outputs, sway_focused) = parse_sway_workspace_snapshot(
            r#"[{"num":4,"name":"4:web","output":"HDMI-A-1","focused":true,"visible":true}]"#,
        );
        assert_eq!(sway_ws.len(), 1);
        assert_eq!(sway_outputs.get(&4).map(String::as_str), Some("HDMI-A-1"));
        assert_eq!(sway_focused, "HDMI-A-1");
    }

    #[test]
    fn workspace_snapshots_sort_deterministically() {
        let (niri_ws, _, _) = parse_niri_workspace_snapshot(
            r#"{"workspaces":[{"id":9,"idx":2,"name":"two","is_active":false},{"id":3,"idx":1,"name":"one","is_active":true}]}"#,
        );
        let niri_ids: Vec<i32> = niri_ws.iter().map(|ws| ws.id).collect();
        assert_eq!(niri_ids, vec![3, 9]);

        let (sway_ws, _, _) = parse_sway_workspace_snapshot(
            r#"[{"num":5,"name":"5:five","focused":false},{"num":2,"name":"2:two","focused":true}]"#,
        );
        let sway_ids: Vec<i32> = sway_ws.iter().map(|ws| ws.id).collect();
        assert_eq!(sway_ids, vec![2, 5]);
    }

    #[test]
    fn rejects_control_characters_in_ipc_targets_and_ids() {
        let mut compositor = LiveCompositor {
            kind: CompositorKind::Hyprland,
            event_stream: None,
            platform: None,
            alerts: WorkspaceAlertService::default(),
            workspaces: Vec::new(),
            workspace_outputs: HashMap::new(),
            focused_output: String::new(),
            fullscreen_active: false,
            active_submap: String::new(),
            keyboard: Default::default(),
            overview: false,
            wayland_actions: Vec::new(),
            windows_known: false,
            lock_keys_dirty: false,
            active_window_title: String::new(),
            windows: Vec::new(),
            minimized_ids: HashSet::new(),
            last_reconnect_attempt: None,
            reconnect_backoff_secs: 1,
        };
        for bad in ["", "1\nexec evil", "0x12\r\n", "bad\0id", "\x1b[31m"] {
            assert!(compositor.switch_workspace(bad).is_err());
            assert!(compositor.focus_window(bad).is_err());
            assert!(compositor.close_window(bad).is_err());
            assert!(compositor.minimize_window(bad).is_err());
        }
    }

    #[test]
    fn unix_event_stream_bounds_oversized_niri_and_sway_frames() -> std::io::Result<()> {
        let (mut writer, reader) = UnixStream::pair()?;
        reader.set_nonblocking(true)?;
        let mut niri = LiveCompositor {
            kind: CompositorKind::Niri,
            event_stream: Some(EventStream::Unix(UnixEventStream {
                stream: reader,
                pending: Vec::new(),
                closed: false,
                discarding_oversized: false,
            })),
            platform: None,
            alerts: WorkspaceAlertService::default(),
            workspaces: Vec::new(),
            workspace_outputs: HashMap::new(),
            focused_output: String::new(),
            fullscreen_active: false,
            active_submap: String::new(),
            keyboard: Default::default(),
            overview: false,
            wayland_actions: Vec::new(),
            windows_known: false,
            lock_keys_dirty: false,
            active_window_title: String::new(),
            windows: Vec::new(),
            minimized_ids: HashSet::new(),
            last_reconnect_attempt: None,
            reconnect_backoff_secs: 1,
        };
        let writer_thread = std::thread::spawn(move || -> std::io::Result<()> {
            let chunk = vec![b'a'; 16 * 1024];
            for _ in 0..18 {
                writer.write_all(&chunk)?;
            }
            writer.write_all(b"\n{\"KeyboardLayoutsChanged\":{\"keyboard_layouts\":{\"names\":[\"US\",\"FR\",\"DE\"],\"current_idx\":0}}}\n{\"KeyboardLayoutSwitched\":{\"idx\":2}}\n")?;
            writer.flush()
        });
        for _ in 0..64 {
            let _ = niri.dispatch_events();
            if niri.active_layout() == Some("DE") {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        writer_thread
            .join()
            .map_err(|_| std::io::Error::other("writer thread panicked"))??;
        let _ = niri.dispatch_events();
        assert_eq!(niri.active_layout(), Some("DE"));
        if let Some(EventStream::Unix(unix)) = niri.event_stream.as_ref() {
            assert!(unix.pending.len() <= MAX_UNIX_PENDING_BYTES);
        }

        let (mut sway_writer, sway_reader) = UnixStream::pair()?;
        sway_reader.set_nonblocking(true)?;
        let mut sway = LiveCompositor {
            kind: CompositorKind::Sway,
            event_stream: Some(EventStream::Unix(UnixEventStream {
                stream: sway_reader,
                pending: Vec::new(),
                closed: false,
                discarding_oversized: false,
            })),
            platform: None,
            alerts: WorkspaceAlertService::default(),
            workspaces: Vec::new(),
            workspace_outputs: HashMap::new(),
            focused_output: String::new(),
            fullscreen_active: false,
            active_submap: String::new(),
            keyboard: Default::default(),
            overview: false,
            wayland_actions: Vec::new(),
            windows_known: false,
            lock_keys_dirty: false,
            active_window_title: String::new(),
            windows: Vec::new(),
            minimized_ids: HashSet::new(),
            last_reconnect_attempt: None,
            reconnect_backoff_secs: 1,
        };
        let mut oversized_hdr = Vec::from(&b"i3-ipc"[..]);
        oversized_hdr.extend_from_slice(&((MAX_UNIX_PENDING_BYTES as u32) + 64).to_ne_bytes());
        oversized_hdr.extend_from_slice(&0_u32.to_ne_bytes());
        sway_writer.write_all(&oversized_hdr)?;
        sway_writer.flush()?;
        let _ = sway.dispatch_events();
        if let Some(EventStream::Unix(unix)) = sway.event_stream.as_ref() {
            assert!(unix.pending.is_empty());
        }
        Ok(())
    }

    #[test]
    fn hyprland_typed_named_special_and_monitor_activity() {
        let (ws, _, focused) = hyprland_workspaces(
            r#"[{"id":-2,"name":"dev","monitor":"A"},{"address":"notes","type":"named","monitor":"B"},{"address":"special:x","type":"special","monitor":"A"},{"address":"2","type":"numbered","monitor":"B"}]"#,
            r#"[{"name":"A","activeWorkspace":{"id":-2,"name":"dev"},"specialWorkspace":{"address":"special:x","type":"special"}},{"name":"B","focused":true,"activeWorkspace":{"type":"named","address":"notes"}}]"#,
            "",
        );
        assert_eq!(focused, "B");
        assert_eq!(ws[0].coordinate, Some(2));
        assert_eq!(
            ws.iter()
                .filter(|w| w.active)
                .map(Workspace::target)
                .collect::<Vec<_>>(),
            ["name:dev", "name:notes", "special:x"]
        );
    }
    #[test]
    fn named_sway_targets_do_not_collide_or_clear_other_outputs() {
        let (mut ws, map, _) = parse_sway_workspace_snapshot(
            r#"[{"num":-1,"name":"dev","output":"A","visible":true},{"num":-1,"name":"chat","output":"A"},{"num":1,"name":"1:web","output":"B","visible":true}]"#,
        );
        assert_eq!(map.len(), 3);
        let mut focus = String::new();
        assert!(apply_sway_stream_frame(
            0,
            r#"{"change":"focus","current":{"name":"chat","output":"A"}}"#,
            &mut ws,
            &map,
            &mut Default::default(),
            &mut focus,
            &mut [],
            &mut String::new(),
            &mut Default::default()
        ));
        assert_eq!(
            ws.iter()
                .filter(|w| w.active)
                .map(Workspace::target)
                .collect::<Vec<_>>(),
            ["1:web", "chat"]
        );
        assert_eq!(focus, "A");
    }
    #[test]
    fn urgent_client_survives_missing_field_until_explicit_clear() {
        let prev = parse_hyprland_clients(r#"[{"address":"0X000ABC","urgent":true}]"#);
        let next = hyprland_clients(r#"[{"address":"abc"}]"#, &prev);
        assert!(next[0].urgent);
        assert!(!hyprland_clients(r#"[{"address":"abc","urgent":false}]"#, &next)[0].urgent);
    }
    #[test]
    fn sway_keyboard_uses_real_layout_count() {
        let mut kb = KeyboardLayoutState::default();
        assert!(apply_sway_keyboard(
            &json!({"xkb_active_layout_name":"French","xkb_layout_names":["English","French"]}),
            &mut kb
        ));
        assert_eq!(kb.current_name(), Some("French"));
        assert_eq!(kb.names.len(), 2);
    }
    #[test]
    fn protocol_batches_map_output_and_route_activation() {
        use kaze_compositors::compositor_detect::CompositorKind as Kind;
        use kaze_wayland::shell_wl::workspace_protocols::Event::*;
        let mut platform = Platform::new(Kind::Labwc);
        for e in [
            Output(1, "DP".into()),
            Ext,
            Group(2),
            Workspace(3),
            OutputEnter(2, 1),
            WorkspaceEnter(2, 3),
            Id(3, "desk".into()),
            Name(3, "Work".into()),
            State(3, 1),
            Done,
        ] {
            apply_workspace_event(&mut platform.wayland, e);
        }
        let (list, map, _, _, _) = platform_snapshot(Some(&platform));
        assert_eq!(map[&list[0].id], "DP");
        let (out, ws) = platform_targets(&platform).remove(0);
        assert!(matches!(
            platform.activate_workspace(out, &ws),
            Ok(Activation::Wayland(WorkspaceRequest::Ext(_)))
        ));
        for (kind, events) in [
            (
                Kind::Kde,
                vec![Kde(4), Created("d".into(), 0, 4), DesktopActive(4, true)],
            ),
            (
                Kind::Dwl,
                vec![
                    Tags(2),
                    DwlOutput(1, "DP".into(), 9),
                    Tag(9, 0, 1, 2),
                    Frame(9),
                ],
            ),
        ] {
            let mut platform = Platform::new(kind);
            apply_workspace_event(&mut platform.wayland, Output(1, "DP".into()));
            for e in events {
                apply_workspace_event(&mut platform.wayland, e);
            }
            let (out, ws) = platform_targets(&platform).remove(0);
            assert!(ws.active);
            assert!(matches!(
                platform.activate_workspace(out, &ws),
                Ok(Activation::Wayland(_))
            ));
        }
    }
}

#[test]
fn wave2b_niri_layout_names_and_per_output_activation() {
    let (mut ws, mut outputs, mut focus) = parse_niri_workspace_snapshot(
        r#"{"workspaces":[{"id":1,"idx":1,"output":"A","is_active":true,"is_focused":true},{"id":2,"idx":2,"output":"B","is_active":true},{"id":3,"idx":3,"output":"B"}]}"#,
    );
    let mut kb = KeyboardLayoutState::default();
    let mut overview = false;
    for line in [
        r#"{"WorkspaceActivated":{"id":3,"focused":false}}"#,
        r#"{"KeyboardLayoutsChanged":{"keyboard_layouts":{"names":["US","French"],"current_idx":0}}}"#,
        r#"{"KeyboardLayoutSwitched":{"idx":1}}"#,
        r#"{"OverviewOpenedOrClosed":{"is_open":true}}"#,
    ] {
        assert!(apply_niri_stream_line(
            line,
            &mut ws,
            &mut outputs,
            &mut focus,
            &mut Vec::new(),
            &mut false,
            &mut String::new(),
            &mut kb,
            &mut overview,
            &mut Default::default()
        ));
    }
    assert_eq!(focus, "A");
    assert_eq!(
        ws.iter()
            .filter(|w| w.active)
            .map(|w| w.id)
            .collect::<Vec<_>>(),
        [1, 3]
    );
    assert!(overview);
    assert_eq!(kb.current_name(), Some("French"));
}
