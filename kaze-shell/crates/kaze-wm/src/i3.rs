use super::{
    active_workspace, wire, Capabilities, CompositorBackend, EventStream, Kind, Snapshot, Update,
    WmAction,
};
use kaze_core::{WindowGeometry, WorkspaceState};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

const MAGIC: &[u8; 6] = b"i3-ipc";
const HEADER: usize = 14;
const COMMAND: u32 = 0;
const GET_WORKSPACES: u32 = 1;
const SUBSCRIBE: u32 = 2;
const GET_TREE: u32 = 4;
const IPC_EVENT_SCROLLER: u32 = 0x8000_0014;
const BASE_EVENTS: &[u8] = br#"["workspace","window","output"]"#;
const SCROLL_EVENTS: &[u8] = br#"["workspace","window","output","scroller"]"#;

pub(crate) struct I3 {
    pub path: PathBuf,
    pub kind: Kind,
    scroller: AtomicBool,
}

impl I3 {
    pub(crate) fn new(path: PathBuf, kind: Kind) -> Self {
        Self {
            path,
            kind,
            scroller: AtomicBool::new(false),
        }
    }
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
            overview_events: self.kind == Kind::Scroll && self.scroller.load(Ordering::Relaxed),
            output_management: true,
            ..Default::default()
        }
    }
    fn connect(&self) -> Result<Option<Box<dyn EventStream>>, String> {
        self.scroller.store(false, Ordering::Relaxed);
        let stream = if self.kind == Kind::Scroll {
            match self.subscribe(SCROLL_EVENTS) {
                Ok(stream) => {
                    self.scroller.store(true, Ordering::Relaxed);
                    stream
                }
                Err(_) => self.subscribe(BASE_EVENTS)?,
            }
        } else {
            self.subscribe(BASE_EVENTS)?
        };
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
                .unwrap_or(address)
                .parse::<u64>()
                .map_err(|_| "unknown i3 container id")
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
    fn subscribe(&self, payload: &[u8]) -> Result<UnixStream, String> {
        let mut stream = wire::connect(&self.path).map_err(|err| err.to_string())?;
        send(&mut stream, SUBSCRIBE, payload).map_err(|err| err.to_string())?;
        let result: Value = decode(&response(&mut stream, SUBSCRIBE)?)?;
        if result["success"] != true {
            return Err("i3 IPC rejected event subscription".into());
        }
        stream
            .set_nonblocking(true)
            .map_err(|err| err.to_string())?;
        Ok(stream)
    }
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
        let mut updates = Vec::new();
        let mut resync = false;
        let mut pos = 0;
        while let Some(bytes) = self.pending.get(pos..pos + HEADER) {
            let (len, ty) = header(bytes)?;
            if self.pending.len() < pos + HEADER + len {
                break;
            }
            let payload = &self.pending[pos + HEADER..pos + HEADER + len];
            pos += HEADER + len;
            match ty {
                0x8000_0000 | 0x8000_0001 | 0x8000_0003 => resync = true,
                IPC_EVENT_SCROLLER => {
                    if let Ok(event) = serde_json::from_slice::<Value>(payload) {
                        if let Some(open) = event.get("overview").and_then(Value::as_bool) {
                            updates.push(Update::Overview(open));
                        }
                    }
                }
                _ => {}
            }
        }
        self.pending.drain(..pos);
        if resync {
            updates.push(Update::Resync);
        }
        if eof && updates.is_empty() {
            Ok(None)
        } else {
            Ok(Some(updates))
        }
    }
}

#[derive(Deserialize)]
struct RawWorkspace {
    id: u64,
    name: String,
    output: String,
    #[serde(default)]
    focused: bool,
    #[serde(default)]
    visible: bool,
    #[serde(default)]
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

fn mix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

// Keep positive 31-bit i3/sway IDs intact while deterministically folding 64-bit con_ids above i32::MAX.
fn map_workspace_id(ids: &mut BTreeMap<u64, i32>, raw: u64) -> i32 {
    if let Some(&id) = ids.get(&raw) {
        return id;
    }
    let mut candidate = i32::try_from(raw)
        .ok()
        .filter(|&id| id > 0)
        .unwrap_or_else(|| 0x4000_0000 | ((mix64(raw) as i32) & 0x3fff_ffff));
    while ids.values().any(|&used| used == candidate) {
        candidate = if candidate == i32::MAX {
            1
        } else {
            candidate + 1
        };
    }
    ids.insert(raw, candidate);
    candidate
}

fn snapshot(raw: Vec<RawWorkspace>, root: Node) -> Snapshot {
    let mut snapshot = Snapshot::default();
    let mut ids = BTreeMap::new();
    for ws in &raw {
        if let Ok(id) = i32::try_from(ws.id) {
            if id > 0 {
                ids.insert(ws.id, id);
            }
        }
    }
    for ws in raw {
        let id = map_workspace_id(&mut ids, ws.id);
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
    windows(root, "", 0, false, &mut ids, &mut snapshot.windows);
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
    ids: &mut BTreeMap<u64, i32>,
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
        workspace = map_workspace_id(ids, node.id);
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
        windows(child, monitor, workspace, floating, ids, into);
    }
    for child in node.floating_nodes {
        windows(child, monitor, workspace, true, ids, into);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

    struct TempSock(PathBuf);

    impl TempSock {
        fn new(label: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "kaze-wm-i3-test-{label}-{}-{n}.sock",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&path);
            Self(path)
        }
    }

    impl Drop for TempSock {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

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

    #[test]
    fn sway_and_scroll_send_binary_focus_and_close_commands_for_tree_ids() {
        for kind in [Kind::Sway, Kind::Scroll] {
            let sock = TempSock::new("toplevel-actions");
            let listener = UnixListener::bind(&sock.0).expect("bind private i3 socket");
            let server = thread::spawn(move || {
                for (request, payload, reply) in [
                    (
                        GET_WORKSPACES,
                        "",
                        r#"[{"id":3,"name":"web","output":"DP-1","focused":true}]"#,
                    ),
                    (
                        GET_TREE,
                        "",
                        r#"{"type":"output","name":"DP-1","nodes":[{"type":"workspace","id":3,"nodes":[{"type":"con","id":5000000000,"app_id":"browser","focused":true}]}]}"#,
                    ),
                    (
                        COMMAND,
                        "[con_id=5000000000] focus",
                        r#"[{"success":true}]"#,
                    ),
                    (COMMAND, "[con_id=5000000000] kill", r#"[{"success":true}]"#),
                ] {
                    let (mut stream, _) = listener.accept().expect("mock i3 request");
                    stream
                        .set_read_timeout(Some(std::time::Duration::from_secs(1)))
                        .expect("read timeout");
                    assert_eq!(
                        response(&mut stream, request).expect("request frame"),
                        payload.as_bytes()
                    );
                    send(&mut stream, request, reply.as_bytes()).expect("i3 response frame");
                }
            });
            let backend = I3::new(sock.0.clone(), kind);
            let state = backend
                .snapshot()
                .expect("get native snapshot")
                .expect("snapshot");
            let address = state.windows[0].address.clone();
            for action in [WmAction::Focus(address.clone()), WmAction::Close(address)] {
                assert!(backend
                    .perform(&action, &state.workspaces)
                    .expect("send RUN_COMMAND"));
            }
            assert!(backend
                .perform(&WmAction::Close("wlr:8".into()), &state.workspaces)
                .is_err());
            server.join().expect("mock server exited");
        }
    }

    #[test]
    fn maps_large_u64_workspace_ids_consistently_and_switches_by_mapped_id() {
        let large_id = u64::from(u32::MAX) + 77;
        let ws_json = format!(
            r#"[{{"id":{large_id},"num":1,"name":"1:term","output":"DP-1","focused":true,"visible":true,"urgent":false}}]"#
        );
        let tree_json = format!(
            r#"{{"type":"output","name":"DP-1","nodes":[{{"type":"workspace","id":{large_id},"nodes":[{{"id":99,"type":"con","app_id":"foot","focused":true}}]}}]}}"#
        );
        let state = snapshot(
            decode(ws_json.as_bytes()).expect("workspace result"),
            decode(tree_json.as_bytes()).expect("tree result"),
        );
        assert_eq!(state.workspaces.len(), 1);
        let mapped = state.workspaces[0].id;
        assert!(mapped > 0);
        assert_eq!(state.active_workspace_id, mapped);
        assert_eq!(state.windows[0].workspace_id, mapped);
        assert_eq!(state.workspaces[0].windows, 1);

        let sock = TempSock::new("switch");
        let listener = UnixListener::bind(&sock.0).expect("bind mock socket");
        let server = thread::spawn(move || {
            let (mut conn, _) = listener.accept().expect("accept switch command");
            let body = response(&mut conn, COMMAND).expect("command payload");
            assert_eq!(String::from_utf8_lossy(&body), "workspace \"1:term\"");
            send(&mut conn, COMMAND, br#"[{"success":true}]"#).expect("command reply");
        });
        let backend = I3::new(sock.0.clone(), Kind::Scroll);
        assert!(backend
            .perform(&WmAction::Workspace(mapped), &state.workspaces)
            .expect("perform workspace switch"));
        server.join().expect("server thread");
    }

    #[test]
    fn scroll_subscribes_to_scroller_and_emits_overview_events_across_partial_reads() {
        let sock = TempSock::new("scroll-overview");
        let listener = UnixListener::bind(&sock.0).expect("bind mock scroll socket");
        let server = thread::spawn(move || {
            let (mut conn, _) = listener.accept().expect("accept scroll connect");
            let sub = response(&mut conn, SUBSCRIBE).expect("subscribe body");
            assert_eq!(sub, SCROLL_EVENTS);
            send(&mut conn, SUBSCRIBE, br#"{"success":true}"#).expect("subscribe reply");

            // Frame 1: split payload across two writes to test partial reads.
            let mut frame = Vec::new();
            let body = br#"{"change":"overview","overview":true}"#;
            frame.extend_from_slice(MAGIC);
            frame.extend_from_slice(&(body.len() as u32).to_ne_bytes());
            frame.extend_from_slice(&IPC_EVENT_SCROLLER.to_ne_bytes());
            frame.extend_from_slice(body);
            conn.write_all(&frame[..HEADER + 8])
                .expect("write first half");
            thread::sleep(std::time::Duration::from_millis(15));
            conn.write_all(&frame[HEADER + 8..])
                .expect("write second half");

            // Frame 2: malformed JSON and missing boolean overview are ignored without failing stream.
            send(&mut conn, IPC_EVENT_SCROLLER, b"{not-json").expect("send invalid json");
            send(&mut conn, IPC_EVENT_SCROLLER, br#"{"change":"mode"}"#)
                .expect("send non-overview");

            // Frame 3 + 4: overview close and workspace resync coalesced before EOF.
            send(
                &mut conn,
                IPC_EVENT_SCROLLER,
                br#"{"change":"overview","overview":false}"#,
            )
            .expect("send overview false");
            send(&mut conn, 0x8000_0000, br#"{"change":"focus"}"#).expect("send workspace event");
        });

        let backend = I3::new(sock.0.clone(), Kind::Scroll);
        assert!(!backend.capabilities().overview_events);
        let mut stream = backend
            .connect()
            .expect("connect scroll")
            .expect("scroll stream");
        assert!(backend.capabilities().overview_events);

        let mut collected = Vec::new();
        for _ in 0..40 {
            match stream.read_events().expect("read_events") {
                Some(events) => collected.extend(events),
                None => break,
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        server.join().expect("server thread");

        assert!(matches!(
            collected.as_slice(),
            [
                Update::Overview(true),
                Update::Overview(false),
                Update::Resync
            ]
        ));
    }

    #[test]
    fn scroll_falls_back_to_base_subscription_when_scroller_is_rejected() {
        let sock = TempSock::new("scroll-fallback");
        let listener = UnixListener::bind(&sock.0).expect("bind mock fallback socket");
        let server = thread::spawn(move || {
            // First attempt with "scroller": server rejects and closes the connection immediately.
            let (mut first, _) = listener.accept().expect("accept first attempt");
            let sub1 = response(&mut first, SUBSCRIBE).expect("first subscribe");
            assert_eq!(sub1, SCROLL_EVENTS);
            send(&mut first, SUBSCRIBE, br#"{"success":false}"#).expect("reject scroller");
            drop(first);

            // Second attempt falls back to base events on a fresh UnixStream.
            let (mut second, _) = listener.accept().expect("accept fallback attempt");
            let sub2 = response(&mut second, SUBSCRIBE).expect("fallback subscribe");
            assert_eq!(sub2, BASE_EVENTS);
            send(&mut second, SUBSCRIBE, br#"{"success":true}"#).expect("accept base events");
            send(&mut second, 0x8000_0001, br#"{"change":"new"}"#).expect("send window event");
        });

        let backend = I3::new(sock.0.clone(), Kind::Scroll);
        assert!(!backend.capabilities().overview_events);
        let mut stream = backend
            .connect()
            .expect("fallback connect succeeds")
            .expect("event stream");
        assert!(!backend.capabilities().overview_events);
        let mut collected = Vec::new();
        for _ in 0..40 {
            match stream.read_events().expect("read_events") {
                Some(events) => collected.extend(events),
                None => break,
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        server.join().expect("server thread");
        assert!(matches!(collected.as_slice(), [Update::Resync]));
    }

    #[test]
    fn scroll_resets_overview_capability_on_reconnect_and_sway_never_subscribes_scroller() {
        let sock = TempSock::new("scroll-reconnect-sway");
        let listener = UnixListener::bind(&sock.0).expect("bind mock reconnect socket");
        let server = thread::spawn(move || {
            // 1. Scroll accepts scroller initially.
            let (mut conn1, _) = listener.accept().expect("accept scroll initial");
            assert_eq!(
                response(&mut conn1, SUBSCRIBE).expect("sub1"),
                SCROLL_EVENTS
            );
            send(&mut conn1, SUBSCRIBE, br#"{"success":true}"#).expect("reply1");
            drop(conn1);

            // 2. Scroll reconnects to a server that now rejects scroller and falls back to base.
            let (mut conn2, _) = listener.accept().expect("accept scroll reconnect");
            assert_eq!(
                response(&mut conn2, SUBSCRIBE).expect("sub2"),
                SCROLL_EVENTS
            );
            send(&mut conn2, SUBSCRIBE, br#"{"success":false}"#).expect("reject2");
            drop(conn2);

            let (mut conn3, _) = listener.accept().expect("accept scroll fallback");
            assert_eq!(response(&mut conn3, SUBSCRIBE).expect("sub3"), BASE_EVENTS);
            send(&mut conn3, SUBSCRIBE, br#"{"success":true}"#).expect("reply3");
            drop(conn3);

            // 3. Sway subscribes only to base events.
            let (mut conn4, _) = listener.accept().expect("accept sway");
            assert_eq!(response(&mut conn4, SUBSCRIBE).expect("sub4"), BASE_EVENTS);
            send(&mut conn4, SUBSCRIBE, br#"{"success":true}"#).expect("reply4");
        });

        let scroll = I3::new(sock.0.clone(), Kind::Scroll);
        let _stream1 = scroll.connect().expect("initial scroll").expect("stream1");
        assert!(scroll.capabilities().overview_events);

        let _stream2 = scroll.connect().expect("fallback scroll").expect("stream2");
        assert!(!scroll.capabilities().overview_events);

        let sway = I3::new(sock.0.clone(), Kind::Sway);
        let _stream3 = sway.connect().expect("sway connect").expect("stream3");
        assert!(!sway.capabilities().overview_events);

        server.join().expect("server thread");
    }
}
