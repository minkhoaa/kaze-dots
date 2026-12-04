use std::io::{Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use kaze_compositors::workspace_alert_service::WorkspaceAlerts;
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
    pub id: String,
    pub app_id: String,
    pub title: String,
    pub workspace: String,
    pub focused: bool,
}

enum EventStream {
    Hyprland(HyprlandEventStream),
    Unix(UnixStream, Vec<u8>, bool),
}

pub struct LiveCompositor {
    kind: CompositorKind,
    event_stream: Option<EventStream>,
    alerts: WorkspaceAlertService,
    workspaces: Vec<Workspace>,
    active_window_title: String,
    windows: Vec<LiveWindow>,
}

impl Default for LiveCompositor {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveCompositor {
    pub fn new() -> Self {
        let kind = if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            CompositorKind::Hyprland
        } else if std::env::var_os("NIRI_SOCKET").is_some() {
            CompositorKind::Niri
        } else if std::env::var_os("SWAYSOCK").is_some() {
            CompositorKind::Sway
        } else {
            CompositorKind::Unknown
        };
        let event_stream = connect_event_stream(&kind);
        let mut compositor = Self {
            kind,
            event_stream,
            alerts: WorkspaceAlertService::default(),
            workspaces: Vec::new(),
            active_window_title: String::new(),
            windows: Vec::new(),
        };
        compositor.refresh();
        compositor
    }

    pub fn kind(&self) -> CompositorKind {
        self.kind.clone()
    }

    pub fn event_fd(&self) -> Option<RawFd> {
        match self.event_stream.as_ref()? {
            EventStream::Hyprland(stream) if !stream.is_closed() => Some(stream.raw_fd()),
            EventStream::Unix(stream, _, false) => Some(stream.as_raw_fd()),
            _ => None,
        }
    }

    pub fn dispatch_events(&mut self) -> bool {
        let relevant = match self.event_stream.as_mut() {
            Some(EventStream::Hyprland(stream)) => stream.drain_events().into_iter().any(|event| {
                matches!(
                    event,
                    HyprlandEvent::WorkspaceChanged(_)
                        | HyprlandEvent::ActiveWindowChanged(_, _)
                        | HyprlandEvent::MonitorChanged(_, _)
                        | HyprlandEvent::Urgent(_)
                )
            }),
            Some(EventStream::Unix(stream, pending, closed)) => {
                let mut buffer = [0; 8192];
                let mut received = false;
                loop {
                    match stream.read(&mut buffer) {
                        Ok(0) => {
                            *closed = true;
                            break;
                        }
                        Ok(count) => {
                            received = true;
                            pending.extend_from_slice(&buffer[..count]);
                            if pending.len() > 1024 * 1024 {
                                pending.clear();
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => {
                            *closed = true;
                            break;
                        }
                    }
                }
                received
            }
            None => false,
        };
        relevant && self.refresh()
    }

    pub fn refresh(&mut self) -> bool {
        let (workspaces, title, windows) = match self.kind {
            CompositorKind::Hyprland => hyprland_snapshot(),
            CompositorKind::Niri => niri_snapshot(),
            CompositorKind::Sway => sway_snapshot(),
            CompositorKind::Unknown => (Vec::new(), String::new(), Vec::new()),
        };
        let changed = self.workspaces != workspaces
            || self.active_window_title != title
            || self.windows != windows;
        self.workspaces = workspaces;
        self.active_window_title = title;
        self.windows = windows;
        changed
    }

    pub fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    pub fn active_window_title(&self) -> &str {
        &self.active_window_title
    }

    pub fn windows(&self) -> &[LiveWindow] {
        &self.windows
    }

    pub fn switch_workspace_relative(&mut self, delta: i32) -> Result<(), String> {
        if self.workspaces.is_empty() {
            return self.switch_workspace(if delta < 0 { "prev" } else { "next" });
        }
        let active = self
            .workspaces
            .iter()
            .position(|workspace| workspace.active)
            .unwrap_or(0);
        let next = (active as i64 + i64::from(delta)).rem_euclid(self.workspaces.len() as i64);
        let selector = relative_workspace_selector(&self.kind, &self.workspaces[next as usize]);
        self.switch_workspace(&selector)
    }

    pub fn switch_workspace(&mut self, target: &str) -> Result<(), String> {
        match self.kind {
            CompositorKind::Hyprland => {
                let selector = match target {
                    "next" => "+1",
                    "prev" => "-1",
                    other => other,
                };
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
            CompositorKind::Sway => sway_command(&format!("workspace {}", sway_quote(target)?)),
            CompositorKind::Unknown => Err("compositor unavailable".to_owned()),
        }
    }

    pub fn focus_window(&mut self, id: &str) -> Result<(), String> {
        if id.is_empty() {
            return Err("window id is empty".to_owned());
        }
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
            CompositorKind::Unknown => Err("compositor unavailable".to_owned()),
        }
    }

    pub fn close_window(&mut self, id: &str) -> Result<(), String> {
        if id.is_empty() {
            return Err("window id is empty".to_owned());
        }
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
            CompositorKind::Unknown => Err("compositor unavailable".to_owned()),
        }
    }

    pub fn alerts(&self) -> &WorkspaceAlertService {
        &self.alerts
    }

    pub fn alerts_mut(&mut self) -> &mut WorkspaceAlertService {
        &mut self.alerts
    }
}

pub fn parse_hyprland_clients(json_text: &str) -> Vec<LiveWindow> {
    let Ok(Value::Array(clients)) = serde_json::from_str(json_text) else {
        return Vec::new();
    };
    clients
        .iter()
        .filter_map(|client| {
            let id = client.get("address")?.as_str()?.to_owned();
            Some(LiveWindow {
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
                workspace: client
                    .get("workspace")
                    .and_then(|value| value.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                focused: client.get("focusHistoryID").and_then(Value::as_i64) == Some(0),
            })
        })
        .collect()
}

pub fn relative_workspace_selector(kind: &CompositorKind, workspace: &Workspace) -> String {
    match kind {
        CompositorKind::Sway if !workspace.name.is_empty() => workspace.name.clone(),
        _ => workspace.id.to_string(),
    }
}

pub fn parse_niri_windows(json_text: &str) -> Vec<LiveWindow> {
    let Ok(value) = serde_json::from_str::<Value>(json_text) else {
        return Vec::new();
    };
    let Some(items) = value
        .as_array()
        .or_else(|| value.get("windows").and_then(Value::as_array))
        .or_else(|| {
            value
                .get("Ok")
                .and_then(|ok| ok.get("Windows"))
                .and_then(Value::as_array)
        })
    else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|window| {
            Some(LiveWindow {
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
        .collect()
}

pub fn parse_niri_workspaces(json_text: &str) -> Vec<Workspace> {
    let Ok(value) = serde_json::from_str::<Value>(json_text) else {
        return Vec::new();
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
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = item.get("id")?.as_u64()?;
            let index = item
                .get("idx")?
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())?;
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| index.to_string());
            Some(Workspace {
                id: i32::try_from(id).unwrap_or(i32::MAX),
                name,
                active: item
                    .get("is_active")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect()
}

pub fn parse_sway_workspaces(json_text: &str) -> Vec<Workspace> {
    let Ok(Value::Array(items)) = serde_json::from_str(json_text) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.to_owned();
            let id = item
                .get("num")
                .and_then(Value::as_i64)
                .and_then(|value| i32::try_from(value).ok())
                .unwrap_or_else(|| name.parse::<i32>().unwrap_or_default());
            Some(Workspace {
                id,
                name,
                active: item
                    .get("focused")
                    .or_else(|| item.get("visible"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect()
}

fn connect_event_stream(kind: &CompositorKind) -> Option<EventStream> {
    match kind {
        CompositorKind::Hyprland => HyprlandEventStream::connect().map(EventStream::Hyprland),
        CompositorKind::Niri => {
            let path = std::env::var_os("NIRI_SOCKET")?;
            let mut stream = UnixStream::connect(path).ok()?;
            stream.set_nonblocking(true).ok()?;
            stream.write_all(b"\"EventStream\"\n").ok()?;
            Some(EventStream::Unix(stream, Vec::new(), false))
        }
        CompositorKind::Sway => {
            let path = std::env::var_os("SWAYSOCK")?;
            let mut stream = UnixStream::connect(path).ok()?;
            stream.set_nonblocking(true).ok()?;
            let payload = br#"["workspace","window","output"]"#;
            let mut request = Vec::from(&b"i3-ipc"[..]);
            request.extend_from_slice(&(payload.len() as u32).to_ne_bytes());
            request.extend_from_slice(&2_u32.to_ne_bytes());
            request.extend_from_slice(payload);
            stream.write_all(&request).ok()?;
            Some(EventStream::Unix(stream, Vec::new(), false))
        }
        CompositorKind::Unknown => None,
    }
}

fn hyprland_snapshot() -> (Vec<Workspace>, String, Vec<LiveWindow>) {
    let Some(workspaces) = hyprland_request("j/workspaces") else {
        return (Vec::new(), String::new(), Vec::new());
    };
    let active_workspace = hyprland_request("j/activeworkspace").unwrap_or_default();
    let active_id = serde_json::from_str::<Value>(&active_workspace)
        .ok()
        .and_then(|value| value.get("id").and_then(Value::as_i64));
    let workspaces = serde_json::from_str::<Value>(&workspaces)
        .ok()
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|value| {
            let id = value
                .get("id")?
                .as_i64()
                .and_then(|id| i32::try_from(id).ok())?;
            Some(Workspace {
                id,
                name: value
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                active: active_id == Some(i64::from(id)),
            })
        })
        .collect();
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
    let windows = hyprland_request("j/clients")
        .map(|value| parse_hyprland_clients(&value))
        .unwrap_or_default();
    (workspaces, title, windows)
}

fn niri_snapshot() -> (Vec<Workspace>, String, Vec<LiveWindow>) {
    let workspaces_json = niri_request_value(&json!("Workspaces")).unwrap_or_default();
    let workspaces = parse_niri_workspaces(&workspaces_json);
    let windows_json = niri_request_value(&json!("Windows")).unwrap_or_default();
    let windows = parse_niri_windows(&windows_json);
    let title = windows
        .iter()
        .find(|window| window.focused)
        .map(|window| window.title.clone())
        .unwrap_or_default();
    (workspaces, title, windows)
}

fn sway_snapshot() -> (Vec<Workspace>, String, Vec<LiveWindow>) {
    let Some(path) = std::env::var_os("SWAYSOCK").map(PathBuf::from) else {
        return (Vec::new(), String::new(), Vec::new());
    };
    let workspaces_json = sway_request(&path, 1, b"").unwrap_or_default();
    let workspaces = parse_sway_workspaces(&workspaces_json);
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
    (workspaces, title, windows)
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
}
