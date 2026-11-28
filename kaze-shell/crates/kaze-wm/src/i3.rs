use super::{
    active_workspace, wire, Capabilities, CompositorBackend, EventStream, Kind, Snapshot, Update,
    WmAction,
};
use kaze_core::{WindowGeometry, WorkspaceState};
use serde::Deserialize;
use serde_json::Value;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

const MAGIC: &[u8; 6] = b"i3-ipc";
const HEADER: usize = 14;
const COMMAND: u32 = 0;
const GET_WORKSPACES: u32 = 1;
const SUBSCRIBE: u32 = 2;
const GET_TREE: u32 = 4;

pub(crate) struct I3 {
    pub path: PathBuf,
    pub kind: Kind,
}

impl CompositorBackend for I3 {
    fn kind(&self) -> Kind {
        self.kind
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            workspaces: true,
            toplevels: true,
            window_focus: true,
            window_close: true,
            window_minimize: true,
            window_fullscreen: true,
            window_float: true,
            window_pin: true,
            session_exit: true,
            output_management: true,
            ..Default::default()
        }
    }
    fn connect(&self) -> Result<Option<Box<dyn EventStream>>, String> {
        let mut stream = wire::connect(&self.path).map_err(|err| err.to_string())?;
        send(
            &mut stream,
            SUBSCRIBE,
            br#"["workspace","window","output"]"#,
        )
        .map_err(|err| err.to_string())?;
        let result: Value = decode(&response(&mut stream, SUBSCRIBE)?)?;
        if result["success"] != true {
            return Err("i3 IPC rejected event subscription".into());
        }
        stream
            .set_nonblocking(true)
            .map_err(|err| err.to_string())?;
        Ok(Some(Box::new(Stream {
            stream,
            pending: Vec::new(),
        })))
    }
    fn snapshot(&self) -> Result<Option<Snapshot>, String> {
        let workspaces: Vec<RawWorkspace> = decode(&self.request(GET_WORKSPACES, b"")?)?;
        let tree = decode(&self.request(GET_TREE, b"")?)?;
        Ok(Some(snapshot(workspaces, tree)))
    }
    fn output_power(&self, on: bool) -> Result<bool, String> {
        self.command(if on {
            "output * power on"
        } else {
            "output * power off"
        })
    }
    fn perform(&self, action: &WmAction, workspaces: &[WorkspaceState]) -> Result<bool, String> {
        let window = |address: &str| {
            address
                .strip_prefix("i3:")
                .and_then(|val| val.parse::<u64>().ok())
                .ok_or("unknown i3 container id")
        };
        let cmd = match action {
            WmAction::Workspace(id) => {
                let ws = workspaces
                    .iter()
                    .find(|ws| &ws.id == id)
                    .ok_or("unknown i3 workspace")?;
                if ws.name.chars().any(char::is_control) {
                    return Err("invalid workspace name".into());
                }
                format!(
                    "workspace \"{}\"",
                    ws.name.replace('\\', "\\\\").replace('"', "\\\"")
                )
            }
            WmAction::CycleWorkspace { forward: true, .. } => "workspace next_on_output".into(),
            WmAction::CycleWorkspace { forward: false, .. } => "workspace prev_on_output".into(),
            WmAction::Focus(address) => format!("[con_id={}] focus", window(address)?),
            WmAction::Close(address) => format!("[con_id={}] kill", window(address)?),
            WmAction::Minimize(address) => format!("[con_id={}] move scratchpad", window(address)?),
            WmAction::Floating => "floating toggle".into(),
            WmAction::Fullscreen => "fullscreen toggle".into(),
            WmAction::Pin => "sticky toggle".into(),
            WmAction::Exit => "exit".into(),
        };
        self.command(&cmd)
    }
}

impl I3 {
    fn command(&self, cmd: &str) -> Result<bool, String> {
        let replies: Vec<Value> = decode(&self.request(COMMAND, cmd.as_bytes())?)?;
        if replies.is_empty() || replies.iter().any(|r| r["success"] != true) {
            return Err("compositor refused the requested action".into());
        }
        Ok(true)
    }
    fn request(&self, ty: u32, body: &[u8]) -> Result<Vec<u8>, String> {
        let mut stream = wire::connect(&self.path).map_err(|err| err.to_string())?;
        send(&mut stream, ty, body).map_err(|err| err.to_string())?;
        response(&mut stream, ty)
    }
}

fn send(stream: &mut UnixStream, ty: u32, body: &[u8]) -> io::Result<()> {
    let mut header = [0; HEADER];
    header[..6].copy_from_slice(MAGIC);
    header[6..10].copy_from_slice(&(body.len() as u32).to_ne_bytes());
    header[10..14].copy_from_slice(&ty.to_ne_bytes());
    stream.write_all(&header)?;
    stream.write_all(body)
}

fn header(header: &[u8]) -> io::Result<(usize, u32)> {
    if header.get(..6) != Some(MAGIC) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid i3-ipc magic",
        ));
    }
    let len = u32::from_ne_bytes(header[6..10].try_into().map_err(io::Error::other)?) as usize;
    if len > wire::LIMIT - HEADER {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "i3 IPC frame too large",
        ));
    }
    let ty = u32::from_ne_bytes(header[10..14].try_into().map_err(io::Error::other)?);
    Ok((len, ty))
}
fn response(stream: &mut UnixStream, required: u32) -> Result<Vec<u8>, String> {
    let mut bytes = [0; HEADER];
    stream
        .read_exact(&mut bytes)
        .map_err(|err| err.to_string())?;
    let (len, ty) = header(&bytes).map_err(|err| err.to_string())?;
    if ty != required {
        return Err("unexpected i3 IPC response type".into());
    }
    let mut body = vec![0; len];
    stream
        .read_exact(&mut body)
        .map_err(|err| err.to_string())?;
    Ok(body)
}
fn decode<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, String> {
    serde_json::from_slice(body).map_err(|err| err.to_string())
}

struct Stream {
    stream: UnixStream,
    pending: Vec<u8>,
}
impl AsFd for Stream {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}
impl EventStream for Stream {
    fn read_events(&mut self) -> io::Result<Option<Vec<Update>>> {
        let eof = wire::receive(&mut self.stream, &mut self.pending)?;
        let mut refresh = false;
        let mut pos = 0;
        while let Some(bytes) = self.pending.get(pos..pos + HEADER) {
            let (len, ty) = header(bytes)?;
            if self.pending.len() < pos + HEADER + len {
                break;
            }
            pos += HEADER + len;
            refresh |= matches!(ty, 0x8000_0000 | 0x8000_0001 | 0x8000_0003);
        }
        self.pending.drain(..pos);
        if eof && !refresh {
            Ok(None)
        } else {
            Ok(Some(if refresh {
                vec![Update::Resync]
            } else {
                Vec::new()
            }))
        }
    }
}

#[derive(Deserialize)]
struct RawWorkspace {
    id: u64,
    name: String,
    output: String,
    focused: bool,
    visible: bool,
    urgent: bool,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Rect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Node {
    id: u64,
    #[serde(rename = "type")]
    ty: String,
    name: Option<String>,
    app_id: Option<String>,
    pid: Option<i32>,
    window: Option<u64>,
    window_properties: Option<Properties>,
    rect: Rect,
    focused: bool,
    fullscreen_mode: u8,
    nodes: Vec<Node>,
    floating_nodes: Vec<Node>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Properties {
    class: Option<String>,
    instance: Option<String>,
}

fn snapshot(raw: Vec<RawWorkspace>, root: Node) -> Snapshot {
    let mut snapshot = Snapshot::default();
    for ws in raw {
        let Ok(id) = i32::try_from(ws.id) else {
            continue;
        };
        if ws.visible || ws.focused {
            active_workspace(&mut snapshot, id, &ws.output, ws.focused);
        }
        snapshot.workspaces.push(WorkspaceState {
            id,
            name: ws.name,
            monitor: ws.output,
            urgent: ws.urgent,
            windows: 0,
        });
    }
    windows(root, "", 0, false, &mut snapshot.windows);
    for window in &snapshot.windows {
        if window.focused {
            snapshot.active_window = Some(window.address.clone());
        }
        if let Some(workspace) = snapshot
            .workspaces
            .iter_mut()
            .find(|ws| ws.id == window.workspace_id)
        {
            workspace.windows += 1;
        }
    }
    snapshot
}

fn windows(
    node: Node,
    monitor: &str,
    mut workspace: i32,
    floating: bool,
    into: &mut Vec<WindowGeometry>,
) {
    let monitor = if node.ty == "output" {
        node.name.as_deref().unwrap_or("")
    } else {
        monitor
    };
    if monitor.starts_with("__i3") {
        return;
    }
    if node.ty == "workspace" {
        workspace = i32::try_from(node.id).unwrap_or(0);
    }
    if node.app_id.is_some()
        || node.window.is_some()
        || node.pid.is_some() && node.nodes.is_empty() && node.ty == "con"
    {
        let properties = node.window_properties.unwrap_or_default();
        into.push(WindowGeometry {
            address: format!("i3:{}", node.id),
            class: node.app_id.or(properties.class).unwrap_or_default(),
            initial_class: properties.instance.unwrap_or_default(),
            title: node.name.clone().unwrap_or_default(),
            workspace_id: workspace,
            monitor: monitor.into(),
            x: node.rect.x,
            y: node.rect.y,
            w: node.rect.width,
            h: node.rect.height,
            focused: node.focused,
            floating,
            fullscreen: node.fullscreen_mode > 0,
            pid: node.pid.unwrap_or_default(),
            ..Default::default()
        });
        return;
    }
    for child in node.nodes {
        windows(child, monitor, workspace, floating, into);
    }
    for child in node.floating_nodes {
        windows(child, monitor, workspace, true, into);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn binary_wire_is_bounded_and_scroll_uses_the_same_protocol() {
        let (mut writer, mut reader) = UnixStream::pair().expect("mock socket pair");
        send(&mut writer, GET_TREE, b"{}").expect("send i3 frame");
        assert_eq!(
            response(&mut reader, GET_TREE).expect("decode i3 frame"),
            b"{}"
        );
        let mut malformed = [0xff; HEADER];
        malformed[..6].copy_from_slice(MAGIC);
        assert!(header(&malformed).is_err());
        let workspaces = decode(br#"[{"id":12,"num":5,"name":"5:web","output":"DP-1","focused":true,"visible":true,"urgent":false}]"#).expect("workspace result");
        let tree = decode(br#"{"type":"output","name":"DP-1","nodes":[{"type":"workspace","id":12,"floating_nodes":[{"id":28,"type":"con","app_id":"foot","focused":true,"fullscreen_mode":1}]}]}"#).expect("tree result");
        let state = snapshot(workspaces, tree);
        assert_eq!(state.active_workspace_id, 12);
        assert_eq!(state.workspaces[0].windows, 1);
        assert_eq!(state.active_window.as_deref(), Some("i3:28"));
        assert!(state.windows[0].floating && state.windows[0].fullscreen);
    }
}
