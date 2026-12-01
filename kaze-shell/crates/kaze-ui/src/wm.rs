#[path = "cosmic.rs"]
mod cosmic;

use crate::UiState;
use cosmic::{CosmicManager, CosmicWorkspace};
use kaze_core::{MonitorState, SystemEvent, WindowGeometry, WorkspaceState};
use kaze_wm::{Capabilities, Snapshot, WmAction};
use smithay_client_toolkit::reexports::client::{
    backend::ObjectId, globals::GlobalList, protocol::wl_output::WlOutput, Connection, Dispatch,
    Proxy, QueueHandle, WEnum,
};
use std::collections::{HashMap, HashSet};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::{self as group, ExtWorkspaceGroupHandleV1},
    ext_workspace_handle_v1::{self as workspace, ExtWorkspaceHandleV1},
    ext_workspace_manager_v1::{self as manager, ExtWorkspaceManagerV1},
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self as toplevel, ZwlrForeignToplevelManagerV1},
};

#[derive(Default)]
pub(crate) struct WaylandWm {
    workspace: Option<ExtWorkspaceManagerV1>,
    cosmic: Option<CosmicManager>,
    groups: HashMap<ObjectId, Group>,
    workspaces: HashMap<ObjectId, Workspace>,
    toplevel: Option<ZwlrForeignToplevelManagerV1>,
    windows: HashMap<ObjectId, Window>,
    pub dwl: super::dwl::Dwl,
}

#[derive(Default)]
struct Group {
    outputs: Vec<WlOutput>,
    workspaces: HashSet<ObjectId>,
}
enum WorkspaceHandle {
    Ext(ExtWorkspaceHandleV1),
    Cosmic(CosmicWorkspace),
}
struct Workspace {
    handle: WorkspaceHandle,
    name: String,
    coordinate: Option<u32>,
    flags: workspace::State,
    activate: bool,
}
struct Window {
    handle: ZwlrForeignToplevelHandleV1,
    app_id: String,
    title: String,
    outputs: Vec<WlOutput>,
    fullscreen: bool,
    active: bool,
    ready: bool,
}

impl WaylandWm {
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<UiState>) -> Self {
        let workspace = globals.bind(qh, 1..=1, ()).ok();
        Self {
            cosmic: if workspace.is_none() {
                globals.bind(qh, 1..=1, ()).ok()
            } else {
                None
            },
            workspace,
            toplevel: globals.bind(qh, 1..=3, ()).ok(),
            dwl: super::dwl::Dwl::bind(globals, qh),
            ..Self::default()
        }
    }

    pub fn dwl_available(&self) -> bool {
        self.dwl.is_available()
    }
}

impl UiState {
    pub fn has_dwl_workspace(&self) -> bool {
        self.wm.dwl_available()
    }
    pub fn wm_wayland_capabilities(&self) -> Capabilities {
        Capabilities {
            workspaces: self.wm.workspace.is_some()
                || self.wm.cosmic.is_some()
                || self.wm.dwl_available(),
            toplevels: self.wm.toplevel.is_some() || self.toplevel_capture.has_list(),
            window_focus: self.wm.toplevel.is_some() && self.seat_state.seats().next().is_some(),
            window_close: self.wm.toplevel.is_some(),
            window_minimize: self.wm.toplevel.is_some(),
            window_preview: self.has_toplevel_capture(),
            ..Default::default()
        }
    }

    pub fn wm_wayland_snapshot(&self, focused: Option<&str>) -> Snapshot {
        let mut out = Snapshot::default();
        let name_of = |output: &WlOutput| self.output_state.info(output).and_then(|info| info.name);
        for (id, workspace) in &self.wm.workspaces {
            if workspace.flags.contains(workspace::State::Hidden) {
                continue;
            }
            let numeric = ws_id(id);
            let mut outputs = self
                .wm
                .groups
                .values()
                .filter(|group| group.workspaces.contains(id))
                .flat_map(|group| group.outputs.iter().filter_map(name_of))
                .collect::<Vec<_>>();
            outputs.sort();
            outputs.dedup();
            if workspace.flags.contains(workspace::State::Active) {
                for output in &outputs {
                    out.monitors.push(MonitorState {
                        name: output.clone(),
                        active_workspace_id: numeric,
                        focused: focused == Some(output),
                        ..Default::default()
                    });
                }
                if out.active_workspace_id == 0
                    || focused.is_some_and(|focused| outputs.iter().any(|name| name == focused))
                {
                    out.active_workspace_id = numeric;
                }
            }
            out.workspaces.push(WorkspaceState {
                id: numeric,
                name: workspace.name.clone(),
                monitor: if outputs.len() == 1 {
                    outputs.remove(0)
                } else {
                    String::new()
                },
                windows: 0,
                urgent: workspace.flags.contains(workspace::State::Urgent),
            });
        }
        out.workspaces.sort_by_key(|ws| {
            let position = self
                .wm
                .workspaces
                .iter()
                .find(|(id, _)| ws_id(id) == ws.id)
                .and_then(|(_, entry)| entry.coordinate);
            (
                ws.monitor.clone(),
                position.unwrap_or(u32::MAX),
                ws.name.parse::<i32>().unwrap_or(i32::MAX),
                ws.id,
            )
        });
        if out.workspaces.is_empty() {
            self.wm.dwl.snapshot(&mut out, name_of);
        }
        if self.wm.toplevel.is_some() || self.toplevel_capture.has_list() {
            out.windows.clear();
            out.active_window = None;
        }
        for (id, window) in &self.wm.windows {
            if !window.ready {
                continue;
            }
            let address = format!("wlr:{}", id.protocol_id());
            let monitor = window.outputs.iter().find_map(name_of).unwrap_or_default();
            if window.active {
                out.active_window = Some(address.clone());
                if !monitor.is_empty() {
                    out.focused_monitor = Some(monitor.clone());
                }
            }
            out.windows.push(WindowGeometry {
                address,
                monitor,
                title: window.title.clone(),
                class: window.app_id.clone(),
                focused: window.active,
                fullscreen: window.fullscreen,
                ..Default::default()
            });
        }
        if self.wm.toplevel.is_none() && self.toplevel_capture.has_list() {
            out.windows = self.toplevel_capture.list_windows();
        }
        if let Some(focused) = out.focused_monitor.as_deref() {
            for monitor in &mut out.monitors {
                monitor.focused = monitor.name == focused;
                if monitor.focused && monitor.active_workspace_id != 0 {
                    out.active_workspace_id = monitor.active_workspace_id;
                }
            }
        }
        out.windows
            .sort_unstable_by(|a, b| a.address.cmp(&b.address));
        out
    }

    pub fn wm_wayland_action(&self, action: &WmAction) -> bool {
        if let WmAction::Workspace(id) = action {
            if let Some((_, workspace)) = self
                .wm
                .workspaces
                .iter()
                .find(|(oid, ws)| ws_id(oid) == *id && ws.activate)
            {
                match &workspace.handle {
                    WorkspaceHandle::Ext(handle) => {
                        if let Some(manager) = &self.wm.workspace {
                            handle.activate();
                            manager.commit();
                            return true;
                        }
                    }
                    WorkspaceHandle::Cosmic(handle) => {
                        if let Some(manager) = &self.wm.cosmic {
                            handle.activate();
                            manager.commit();
                            return true;
                        }
                    }
                }
            }
            return self.wm.dwl.activate(*id);
        }
        let find = |address: &str| {
            let number = address.strip_prefix("wlr:")?.parse::<u32>().ok()?;
            self.wm
                .windows
                .iter()
                .find(|(id, _)| id.protocol_id() == number)
                .map(|(_, window)| window)
        };
        match action {
            WmAction::Focus(address) => {
                let Some((window, seat)) = find(address).zip(self.seat_state.seats().next()) else {
                    return false;
                };
                window.handle.activate(&seat);
            }
            WmAction::Close(address) => {
                let Some(window) = find(address) else {
                    return false;
                };
                window.handle.close();
            }
            WmAction::Minimize(address) => {
                let Some(window) = find(address) else {
                    return false;
                };
                window.handle.set_minimized();
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn notify_wm(&mut self) {
        if !matches!(
            self.pending_events.last(),
            Some(SystemEvent::WaylandCompositorChanged)
        ) {
            self.pending_events
                .push(SystemEvent::WaylandCompositorChanged);
        }
    }
}

fn ws_id(id: &ObjectId) -> i32 {
    // High bits are reserved for Wayland's server-generated IDs; keep native IDs separate.
    0x3000_0000 | (id.protocol_id() as i32 & 0x0fff_ffff)
}

impl Dispatch<ExtWorkspaceManagerV1, ()> for UiState {
    fn event(
        state: &mut Self,
        _: &ExtWorkspaceManagerV1,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            manager::Event::WorkspaceGroup { workspace_group } => {
                state
                    .wm
                    .groups
                    .insert(workspace_group.id(), Group::default());
            }
            manager::Event::Workspace { workspace } => {
                state.wm.workspaces.insert(
                    workspace.id(),
                    Workspace {
                        handle: WorkspaceHandle::Ext(workspace),
                        name: String::new(),
                        coordinate: None,
                        flags: workspace::State::empty(),
                        activate: false,
                    },
                );
            }
            manager::Event::Done => state.notify_wm(),
            manager::Event::Finished => {
                state.wm.workspace = None;
                state.wm.workspaces.clear();
                state.wm.groups.clear();
                state.notify_wm();
            }
            _ => {}
        }
    }
    wayland_client::event_created_child!(UiState, ExtWorkspaceManagerV1, [
        manager::EVT_WORKSPACE_GROUP_OPCODE => (ExtWorkspaceGroupHandleV1, ()),
        manager::EVT_WORKSPACE_OPCODE => (ExtWorkspaceHandleV1, ())
    ]);
}

impl Dispatch<ExtWorkspaceGroupHandleV1, ()> for UiState {
    fn event(
        state: &mut Self,
        proxy: &ExtWorkspaceGroupHandleV1,
        event: group::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(group) = state.wm.groups.get_mut(&proxy.id()) else {
            return;
        };
        match event {
            group::Event::OutputEnter { output } if !group.outputs.contains(&output) => {
                group.outputs.push(output)
            }
            group::Event::OutputLeave { output } => group.outputs.retain(|known| known != &output),
            group::Event::WorkspaceEnter { workspace } => {
                group.workspaces.insert(workspace.id());
            }
            group::Event::WorkspaceLeave { workspace } => {
                group.workspaces.remove(&workspace.id());
            }
            group::Event::Removed => {
                state.wm.groups.remove(&proxy.id());
                proxy.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtWorkspaceHandleV1, ()> for UiState {
    fn event(
        state: &mut Self,
        proxy: &ExtWorkspaceHandleV1,
        event: workspace::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(w) = state.wm.workspaces.get_mut(&proxy.id()) else {
            return;
        };
        match event {
            workspace::Event::Name { name } => w.name = name,
            workspace::Event::Coordinates { coordinates } => {
                w.coordinate = coordinates
                    .get(..4)
                    .and_then(|v| v.try_into().ok())
                    .map(u32::from_ne_bytes)
            }
            workspace::Event::State {
                state: WEnum::Value(flags),
            } => w.flags = flags,
            workspace::Event::Capabilities {
                capabilities: WEnum::Value(caps),
            } => w.activate = caps.contains(workspace::WorkspaceCapabilities::Activate),
            workspace::Event::Removed => {
                state.wm.workspaces.remove(&proxy.id());
                for group in state.wm.groups.values_mut() {
                    group.workspaces.remove(&proxy.id());
                }
                proxy.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for UiState {
    fn event(
        state: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        event: toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            toplevel::Event::Toplevel { toplevel } => {
                state.wm.windows.insert(
                    toplevel.id(),
                    Window {
                        handle: toplevel,
                        app_id: String::new(),
                        title: String::new(),
                        outputs: Vec::new(),
                        fullscreen: false,
                        active: false,
                        ready: false,
                    },
                );
            }
            toplevel::Event::Finished => {
                state.wm.toplevel = None;
                state.wm.windows.clear();
                state.notify_wm();
            }
            _ => {}
        }
    }
    wayland_client::event_created_child!(UiState, ZwlrForeignToplevelManagerV1, [
        toplevel::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ())
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for UiState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrForeignToplevelHandleV1,
        event: handle::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(window) = state.wm.windows.get_mut(&proxy.id()) else {
            return;
        };
        match event {
            handle::Event::Title { title } => window.title = title,
            handle::Event::AppId { app_id } => window.app_id = app_id,
            handle::Event::OutputEnter { output } if !window.outputs.contains(&output) => {
                window.outputs.push(output)
            }
            handle::Event::OutputLeave { output } => {
                window.outputs.retain(|known| known != &output)
            }
            handle::Event::State { state } => {
                window.active = state
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|word| u32::from_ne_bytes(*word) == handle::State::Activated as u32);
                window.fullscreen = state
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|word| u32::from_ne_bytes(*word) == handle::State::Fullscreen as u32);
            }
            handle::Event::Done => {
                window.ready = true;
                state.notify_wm();
            }
            handle::Event::Closed => {
                state.wm.windows.remove(&proxy.id());
                proxy.destroy();
                state.notify_wm();
            }
            _ => {}
        }
    }
}
