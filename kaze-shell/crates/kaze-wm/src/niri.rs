use super::{
    active_workspace, wire, Capabilities, CompositorBackend, EventStream, Kind, Snapshot, Update,
    WmAction,
};
use kaze_core::{WindowGeometry, WorkspaceState};
use serde::Deserialize;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{self, BufReader, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(crate) struct Niri {
    path: PathBuf,
    ids: Rc<RefCell<Ids>>,
}

impl Niri {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            ids: Rc::default(),
        }
    }
}

#[derive(Default)]
struct Ids {
    next: i32,
    by_wire: BTreeMap<u64, i32>,
    workspaces: Vec<(u64, String, String)>,
}

impl CompositorBackend for Niri {
    fn kind(&self) -> Kind {
        Kind::Niri
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            workspaces: true,
            toplevels: true,
            window_focus: true,
            window_close: true,
            window_fullscreen: true,
            window_float: true,
            session_exit: true,
            overview_events: true,
            output_management: true,
            ..Default::default()
        }
    }
    fn connect(&self) -> Result<Option<Box<dyn EventStream>>, String> {
        let (stream, pending) = request(&self.path, json!("EventStream"))?;
        stream
            .set_nonblocking(true)
            .map_err(|err| err.to_string())?;
        Ok(Some(Box::new(Stream {
            stream,
            pending,
            state: State::default(),
            ids: self.ids.clone(),
        })))
    }
    fn output_power(&self, on: bool) -> Result<bool, String> {
        let action = if on {
            json!({"PowerOnMonitors":{}})
        } else {
            json!({"PowerOffMonitors":{}})
        };
        request(&self.path, json!({"Action":action})).map(|_| true)
    }
    fn perform(&self, action: &WmAction, workspaces: &[WorkspaceState]) -> Result<bool, String> {
        let id = |address: &str| {
            address
                .strip_prefix("niri:")
                .and_then(|id| id.parse::<u64>().ok())
                .ok_or("unknown Niri window id")
        };
        let action = match action {
            WmAction::Workspace(id) => {
                let ids = self.ids.borrow();
                if let Some(raw) = ids
                    .by_wire
                    .iter()
                    .find_map(|(raw, mapped)| (mapped == id).then_some(*raw))
                {
                    json!({"FocusWorkspace":{"reference":{"Id":raw}}})
                } else {
                    let ws = workspaces
                        .iter()
                        .find(|ws| ws.id == *id)
                        .ok_or("unknown Niri workspace")?;
                    if ws.name.is_empty() {
                        return Err("unknown Niri workspace".into());
                    }
                    if ws.name.chars().any(char::is_control) {
                        return Err("invalid workspace name".into());
                    }
                    let by_monitor = (!ws.monitor.is_empty())
                        .then(|| {
                            let mut matches = ids.workspaces.iter().filter(|(_, name, monitor)| {
                                name == &ws.name && monitor == &ws.monitor
                            });
                            matches
                                .next()
                                .filter(|_| matches.next().is_none())
                                .map(|(raw, _, _)| *raw)
                        })
                        .flatten();
                    let by_name = || {
                        let mut matches = ids
                            .workspaces
                            .iter()
                            .filter(|(_, name, _)| name == &ws.name);
                        matches
                            .next()
                            .filter(|_| matches.next().is_none())
                            .map(|(raw, _, _)| *raw)
                    };
                    if let Some(raw) = by_monitor.or_else(by_name) {
                        json!({"FocusWorkspace":{"reference":{"Id":raw}}})
                    } else {
                        json!({"FocusWorkspace":{"reference":{"Name":ws.name}}})
                    }
                }
            }
            WmAction::CycleWorkspace { forward: true, .. } => json!({"FocusWorkspaceDown":{}}),
            WmAction::CycleWorkspace { forward: false, .. } => json!({"FocusWorkspaceUp":{}}),
            WmAction::Focus(address) => json!({"FocusWindow":{"id":id(address)?}}),
            WmAction::Close(address) => json!({"CloseWindow":{"id":id(address)?}}),
            WmAction::Fullscreen => json!({"FullscreenWindow":{"id":null}}),
            WmAction::Floating => json!({"ToggleWindowFloating":{"id":null}}),
            WmAction::Exit => json!({"Quit":{"skip_confirmation":true}}),
            _ => return Ok(false),
        };
        request(&self.path, json!({"Action":action}))?;
        Ok(true)
    }
}

fn request(path: &Path, request: Value) -> Result<(UnixStream, Vec<u8>), String> {
    let mut stream = wire::connect(path).map_err(|err| err.to_string())?;
    serde_json::to_writer(&mut stream, &request).map_err(|err| err.to_string())?;
    stream.write_all(b"\n").map_err(|err| err.to_string())?;
    // Read the acknowledgement without discarding the first events if they are coalesced.
    let mut reader = BufReader::new(stream);
    let response: Result<Value, String> = wire::read_json_line(&mut reader)?;
    response?;
    let pending = reader.buffer().to_vec();
    Ok((reader.into_inner(), pending))
}

struct Stream {
    stream: UnixStream,
    pending: Vec<u8>,
    state: State,
    ids: Rc<RefCell<Ids>>,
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
        let mut changed = false;
        if let Some(last) = self.pending.iter().rposition(|byte| *byte == b'\n') {
            for line in self.pending[..last].split(|byte| *byte == b'\n') {
                if let Ok(event) = serde_json::from_slice(line) {
                    changed |= self.state.apply(event, &mut updates);
                }
            }
            self.pending.drain(..=last);
        }
        if changed {
            updates.push(Update::Snapshot(Box::new(
                self.state.snapshot(&mut self.ids.borrow_mut()),
            )));
        }
        if eof && updates.is_empty() {
            Ok(None)
        } else {
            Ok(Some(updates))
        }
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Workspace {
    id: u64,
    idx: u8,
    name: Option<String>,
    output: Option<String>,
    is_active: bool,
    is_focused: bool,
    is_urgent: bool,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Layout {
    window_size: (i32, i32),
    tile_pos_in_workspace_view: Option<(f64, f64)>,
    window_offset_in_tile: (f64, f64),
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Window {
    id: u64,
    title: Option<String>,
    app_id: Option<String>,
    pid: Option<i32>,
    workspace_id: Option<u64>,
    is_focused: bool,
    is_floating: bool,
    is_fullscreen: bool,
    layout: Layout,
}
#[derive(Deserialize)]
struct Keyboard {
    names: Vec<String>,
    current_idx: usize,
}
#[derive(Deserialize)]
enum Event {
    WorkspacesChanged { workspaces: Vec<Workspace> },
    WorkspaceActivated { id: u64, focused: bool },
    WorkspaceUrgencyChanged { id: u64, urgent: bool },
    WindowsChanged { windows: Vec<Window> },
    WindowOpenedOrChanged { window: Window },
    WindowClosed { id: u64 },
    WindowFocusChanged { id: Option<u64> },
    WindowLayoutsChanged { changes: Vec<(u64, Layout)> },
    KeyboardLayoutsChanged { keyboard_layouts: Keyboard },
    KeyboardLayoutSwitched { idx: usize },
    OverviewOpenedOrClosed { is_open: bool },
}
#[derive(Default)]
struct State {
    workspaces: Vec<Workspace>,
    windows: BTreeMap<u64, Window>,
    keyboards: Vec<String>,
    active: Option<u64>,
}

impl State {
    fn apply(&mut self, event: Event, events: &mut Vec<Update>) -> bool {
        match event {
            Event::WorkspacesChanged { workspaces } => self.workspaces = workspaces,
            Event::WorkspaceActivated { id, focused } => {
                let output = self
                    .workspaces
                    .iter()
                    .find(|ws| ws.id == id)
                    .and_then(|ws| ws.output.clone());
                for ws in &mut self.workspaces {
                    if ws.output == output {
                        ws.is_active = ws.id == id;
                    }
                    if focused {
                        ws.is_focused = ws.id == id;
                    }
                }
            }
            Event::WorkspaceUrgencyChanged { id, urgent } => {
                if let Some(ws) = self.workspaces.iter_mut().find(|ws| ws.id == id) {
                    ws.is_urgent = urgent;
                }
            }
            Event::WindowsChanged { windows } => {
                self.active = windows.iter().find(|w| w.is_focused).map(|w| w.id);
                self.windows = windows.into_iter().map(|w| (w.id, w)).collect();
            }
            Event::WindowOpenedOrChanged { window } => {
                if window.is_focused {
                    self.active = Some(window.id);
                } else if self.active == Some(window.id) {
                    self.active = None;
                }
                self.windows.insert(window.id, window);
            }
            Event::WindowClosed { id } => {
                self.windows.remove(&id);
                if self.active == Some(id) {
                    self.active = None;
                }
            }
            Event::WindowFocusChanged { id } => self.active = id,
            Event::WindowLayoutsChanged { changes } => {
                for (id, layout) in changes {
                    if let Some(window) = self.windows.get_mut(&id) {
                        window.layout = layout;
                    }
                }
            }
            Event::KeyboardLayoutsChanged { keyboard_layouts } => {
                self.keyboards = keyboard_layouts.names;
                return self.apply(
                    Event::KeyboardLayoutSwitched {
                        idx: keyboard_layouts.current_idx,
                    },
                    events,
                );
            }
            Event::KeyboardLayoutSwitched { idx } => {
                if let Some(name) = self.keyboards.get(idx) {
                    events.push(Update::KeyboardLayout(name.clone()));
                }
                return false;
            }
            Event::OverviewOpenedOrClosed { is_open } => {
                events.push(Update::Overview(is_open));
                return false;
            }
        }
        true
    }

    fn snapshot(&self, ids: &mut Ids) -> Snapshot {
        ids.by_wire
            .retain(|raw, _| self.workspaces.iter().any(|ws| *raw == ws.id));
        ids.workspaces.clear();
        let mut snap = Snapshot::default();
        let mut ordered: Vec<_> = self.workspaces.iter().collect();
        ordered.sort_by_key(|ws| (ws.output.as_deref(), ws.idx));
        for ws in ordered {
            let id = *ids.by_wire.entry(ws.id).or_insert_with(|| {
                ids.next += 1;
                ids.next
            });
            let monitor = ws.output.as_deref().unwrap_or("");
            let name = ws.name.clone().unwrap_or_else(|| ws.idx.to_string());
            ids.workspaces.push((ws.id, name.clone(), monitor.into()));
            if ws.is_active {
                active_workspace(&mut snap, id, monitor, ws.is_focused);
            }
            snap.workspaces.push(WorkspaceState {
                id,
                name,
                monitor: monitor.into(),
                windows: self
                    .windows
                    .values()
                    .filter(|win| win.workspace_id == Some(ws.id))
                    .count() as u32,
                urgent: ws.is_urgent,
            });
        }
        for window in self.windows.values() {
            let workspace_id = window
                .workspace_id
                .and_then(|ws| ids.by_wire.get(&ws))
                .copied()
                .unwrap_or(0);
            let monitor = snap
                .workspaces
                .iter()
                .find(|ws| ws.id == workspace_id)
                .map(|ws| ws.monitor.clone())
                .unwrap_or_default();
            let position = window.layout.tile_pos_in_workspace_view.unwrap_or_default();
            snap.windows.push(WindowGeometry {
                address: format!("niri:{}", window.id),
                title: window.title.clone().unwrap_or_default(),
                class: window.app_id.clone().unwrap_or_default(),
                workspace_id,
                monitor,
                w: window.layout.window_size.0,
                h: window.layout.window_size.1,
                x: (position.0 + window.layout.window_offset_in_tile.0).round() as i32,
                y: (position.1 + window.layout.window_offset_in_tile.1).round() as i32,
                focused: self.active == Some(window.id),
                floating: window.is_floating,
                fullscreen: window.is_fullscreen,
                pid: window.pid.unwrap_or(0),
                ..Default::default()
            });
        }
        snap.active_window = self.active.map(|id| format!("niri:{id}"));
        snap
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

    struct TempSock(PathBuf);

    impl TempSock {
        fn new(label: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "kaze-wm-niri-test-{label}-{}-{n}.sock",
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
    fn live_focus_and_overview_derive_from_the_stream() {
        let mut state = State::default();
        let mut events = Vec::new();
        for json in [
            r#"{"WorkspacesChanged":{"workspaces":[{"id":48571839,"idx":1,"output":"DP-1","is_focused":true,"is_active":true},{"id":2345,"idx":2,"output":"DP-1"}]}}"#,
            r#"{"WindowOpenedOrChanged":{"window":{"id":42,"title":"test","app_id":"foot","workspace_id":2345}}}"#,
            r#"{"WorkspaceActivated":{"id":2345,"focused":true}}"#,
            r#"{"WindowFocusChanged":{"id":42}}"#,
            r#"{"OverviewOpenedOrClosed":{"is_open":true}}"#,
        ] {
            state.apply(
                serde_json::from_str(json).expect("Niri JSON event"),
                &mut events,
            );
        }
        let snapshot = state.snapshot(&mut Ids::default());
        assert_eq!(
            snapshot.active_workspace_id,
            snapshot.windows[0].workspace_id
        );
        assert_eq!(snapshot.focused_monitor.as_deref(), Some("DP-1"));
        assert_eq!(snapshot.active_window.as_deref(), Some("niri:42"));
        assert!(matches!(events.as_slice(), [Update::Overview(true)]));
    }

    #[test]
    fn workspace_fallback_resolves_ext_workspace_ids_and_rejects_control_chars() {
        let sock = TempSock::new("fallback");
        let listener = UnixListener::bind(&sock.0).expect("bind mock niri socket");
        let server = thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..2 {
                let (mut conn, _) = listener.accept().expect("accept niri action");
                let mut line = String::new();
                BufReader::new(&conn)
                    .read_line(&mut line)
                    .expect("read niri request");
                requests.push(serde_json::from_str::<Value>(&line).expect("valid JSON request"));
                conn.write_all(br#"{"Ok":"Handled"}"#).expect("write ack");
                conn.write_all(b"\n").expect("write newline");
            }
            requests
        });

        let niri = Niri::new(sock.0.clone());
        // Case 1: ext-workspace-v1 ID before Niri stream has populated ids -> Name fallback.
        let workspaces = vec![WorkspaceState {
            id: 0x3000_0001,
            name: "web".into(),
            monitor: "DP-1".into(),
            windows: 1,
            urgent: false,
        }];
        assert!(niri
            .perform(&WmAction::Workspace(0x3000_0001), &workspaces)
            .expect("name fallback perform"));

        // Case 2: Niri stream populated duplicate "1" across monitors -> (name, monitor) resolves Id.
        let mut state = State::default();
        let mut updates = Vec::new();
        state.apply(
            serde_json::from_str(
                r#"{"WorkspacesChanged":{"workspaces":[{"id":1001,"idx":1,"output":"DP-1"},{"id":2002,"idx":1,"output":"HDMI-A-1"}]}}"#,
            )
            .expect("workspaces event"),
            &mut updates,
        );
        state.snapshot(&mut niri.ids.borrow_mut());
        let ext_workspaces = vec![WorkspaceState {
            id: 0x3000_0001,
            name: "1".into(),
            monitor: "HDMI-A-1".into(),
            windows: 0,
            urgent: false,
        }];
        assert!(niri
            .perform(&WmAction::Workspace(0x3000_0001), &ext_workspaces)
            .expect("monitor+name id fallback perform"));

        let recorded = server.join().expect("server thread");
        assert_eq!(
            recorded[0],
            json!({"Action":{"FocusWorkspace":{"reference":{"Name":"web"}}}})
        );
        assert_eq!(
            recorded[1],
            json!({"Action":{"FocusWorkspace":{"reference":{"Id":2002}}}})
        );

        // Case 3: control characters in fallback workspace name and unknown IDs are rejected.
        for bad_name in ["bad\nws", "bad\0ws", ""] {
            let bad = vec![WorkspaceState {
                id: 0x3000_0002,
                name: bad_name.into(),
                monitor: "DP-1".into(),
                windows: 0,
                urgent: false,
            }];
            assert!(niri
                .perform(&WmAction::Workspace(0x3000_0002), &bad)
                .is_err());
        }
        assert!(niri
            .perform(&WmAction::Workspace(0x3000_9999), &ext_workspaces)
            .is_err());
    }
}
