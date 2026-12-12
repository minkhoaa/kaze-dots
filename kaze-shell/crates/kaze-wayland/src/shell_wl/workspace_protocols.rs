use super::{
    protocols::{
        dwl::{
            zdwl_ipc_manager_v2::{self as dwl, ZdwlIpcManagerV2 as Dwl},
            zdwl_ipc_output_v2::{self as tags, ZdwlIpcOutputV2 as Tags},
        },
        kde::{
            org_kde_plasma_virtual_desktop::{
                self as desktop, OrgKdePlasmaVirtualDesktop as Desktop,
            },
            org_kde_plasma_virtual_desktop_management::{
                self as kde, OrgKdePlasmaVirtualDesktopManagement as Kde,
            },
        },
    },
    state::ShellState,
};
use crate::core_wl::wayland_connection::WaylandConnection;
use std::collections::HashMap;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::{self as group, ExtWorkspaceGroupHandleV1 as Group},
    ext_workspace_handle_v1::{self as workspace, ExtWorkspaceHandleV1 as Workspace},
    ext_workspace_manager_v1::{self as ext, ExtWorkspaceManagerV1 as Ext},
};

#[derive(Debug)]
pub enum Event {
    Output(u64, String),
    RemovedOutput(u64),
    Ext,
    Group(u64),
    Workspace(u64),
    OutputEnter(u64, u64),
    OutputLeave(u64, u64),
    WorkspaceEnter(u64, u64),
    WorkspaceLeave(u64, u64),
    Id(u64, String),
    Name(u64, String),
    Coordinates(u64, Vec<u32>),
    State(u64, u32),
    WorkspaceRemoved(u64),
    GroupRemoved(u64),
    Done,
    Finished,
    Tags(u32),
    DwlOutput(u64, String, u64),
    Active(u64, bool),
    Title(u64, String),
    App(u64, String),
    Tag(u64, u32, u32, u32),
    Frame(u64),
    Kde(u32),
    Created(String, u32, u64),
    Removed(String),
    Rows(u32),
    DesktopId(u64, String),
    DesktopName(u64, String),
    DesktopActive(u64, bool),
    Position(u64, u32),
    Entered(u64, String),
    DesktopRemoved(u64),
}

fn id<P: Proxy>(p: &P) -> u64 {
    u64::from(p.id().protocol_id())
}

#[derive(Default)]
pub struct WorkspaceProtocols {
    ext: Option<Ext>,
    dwl: Option<Dwl>,
    kde: Option<Kde>,
    groups: HashMap<u64, Group>,
    workspaces: HashMap<u64, Workspace>,
    outputs: HashMap<u64, String>,
    tags: HashMap<u64, Tags>,
    desktops: HashMap<u64, Desktop>,
    pub events: Vec<Event>,
}

impl WorkspaceProtocols {
    pub fn synchronize(&mut self, core: &WaylandConnection, q: &QueueHandle<ShellState>) {
        let Some(reg) = core.registry() else { return };
        let globals = core.advertised_globals();
        if self.ext.is_none() {
            self.ext = super::bind(reg, globals, q, 1, 1);
            if self.ext.is_some() {
                self.events.push(Event::Ext);
            }
        }
        if self.dwl.is_none() {
            self.dwl = super::bind(reg, globals, q, 2, 2);
        }
        if self.kde.is_none() {
            self.kde = super::bind(reg, globals, q, 1, 4);
            if let Some(kde) = &self.kde {
                self.events.push(Event::Kde(kde.version()));
            }
        }
        let mut old = std::mem::take(&mut self.outputs);
        for out in core.outputs() {
            let Some(output) = core.live_output(out.id) else {
                continue;
            };
            let key = id(output);
            let name = out.connector_name.clone();
            if old.remove(&key).as_ref() != Some(&name) {
                self.events.push(Event::Output(key, name.clone()));
            }
            if let Some(manager) = &self.dwl {
                if !self.tags.contains_key(&key) {
                    let tags = manager.get_output(output, q, ());
                    self.events
                        .push(Event::DwlOutput(key, name.clone(), id(&tags)));
                    self.tags.insert(key, tags);
                }
            }
            self.outputs.insert(key, name);
        }
        for key in old.keys() {
            self.events.push(Event::RemovedOutput(*key));
            if let Some(tags) = self.tags.remove(key) {
                tags.release();
            }
        }
    }
    pub fn activate(&self, key: u64) {
        if let Some(ws) = self.workspaces.get(&key) {
            ws.activate();
        }
    }
    pub fn commit(&self) {
        if let Some(ext) = &self.ext {
            ext.commit();
        }
    }
    pub fn set_tags(&self, handle: u64, mask: u32, toggle: u32) {
        if let Some(tags) = self.tags.values().find(|p| id(*p) == handle) {
            tags.set_tags(mask, toggle);
        }
    }
    pub fn desktop(&self, handle: u64, output: Option<String>) {
        if let Some(d) = self.desktops.get(&handle) {
            if let Some(name) = output {
                d.request_enter_output(name);
            } else {
                d.request_activate();
            }
        }
    }
}

impl Dispatch<Ext, ()> for ShellState {
    fn event(
        state: &mut Self,
        _: &Ext,
        event: ext::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let w = &mut state.workspaces;
        w.events.push(match event {
            ext::Event::WorkspaceGroup { workspace_group } => {
                let key = id(&workspace_group);
                w.groups.insert(key, workspace_group);
                Event::Group(key)
            }
            ext::Event::Workspace { workspace } => {
                let key = id(&workspace);
                w.workspaces.insert(key, workspace);
                Event::Workspace(key)
            }
            ext::Event::Done => Event::Done,
            ext::Event::Finished => {
                w.groups.clear();
                w.workspaces.clear();
                Event::Finished
            }
            _ => return,
        });
    }
    wayland_client::event_created_child!(ShellState,Ext,[ext::EVT_WORKSPACE_GROUP_OPCODE=>(Group,()),ext::EVT_WORKSPACE_OPCODE=>(Workspace,())]);
}

impl Dispatch<Group, ()> for ShellState {
    fn event(
        state: &mut Self,
        proxy: &Group,
        event: group::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let w = &mut state.workspaces;
        let k = id(proxy);
        w.events.push(match event {
            group::Event::OutputEnter { output } => Event::OutputEnter(k, id(&output)),
            group::Event::OutputLeave { output } => Event::OutputLeave(k, id(&output)),
            group::Event::WorkspaceEnter { workspace } => Event::WorkspaceEnter(k, id(&workspace)),
            group::Event::WorkspaceLeave { workspace } => Event::WorkspaceLeave(k, id(&workspace)),
            group::Event::Removed => {
                w.groups.remove(&k);
                proxy.destroy();
                Event::GroupRemoved(k)
            }
            _ => return,
        });
    }
}
impl Dispatch<Workspace, ()> for ShellState {
    fn event(
        state: &mut Self,
        proxy: &Workspace,
        event: workspace::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let w = &mut state.workspaces;
        let k = id(proxy);
        w.events.push(match event {
            workspace::Event::Id { id } => Event::Id(k, id),
            workspace::Event::Name { name } => Event::Name(k, name),
            workspace::Event::Coordinates { coordinates } => Event::Coordinates(
                k,
                coordinates
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| u32::from_ne_bytes(*b))
                    .collect(),
            ),
            workspace::Event::State { state } => Event::State(k, state.into()),
            workspace::Event::Removed => {
                w.workspaces.remove(&k);
                proxy.destroy();
                Event::WorkspaceRemoved(k)
            }
            _ => return,
        });
    }
}
impl Dispatch<Dwl, ()> for ShellState {
    fn event(
        state: &mut Self,
        _: &Dwl,
        event: dwl::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let dwl::Event::Tags { amount } = event {
            state.workspaces.events.push(Event::Tags(amount));
        }
    }
}
impl Dispatch<Tags, ()> for ShellState {
    fn event(
        state: &mut Self,
        proxy: &Tags,
        event: tags::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let k = id(proxy);
        state.workspaces.events.push(match event {
            tags::Event::Active { active } => Event::Active(k, active != 0),
            tags::Event::Title { title } => Event::Title(k, title),
            tags::Event::Appid { appid } => Event::App(k, appid),
            tags::Event::Tag {
                tag,
                state,
                clients,
                ..
            } => Event::Tag(k, tag, state.into(), clients),
            tags::Event::Frame => Event::Frame(k),
            _ => return,
        });
    }
}
impl Dispatch<Kde, ()> for ShellState {
    fn event(
        state: &mut Self,
        proxy: &Kde,
        event: kde::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        let w = &mut state.workspaces;
        w.events.push(match event {
            kde::Event::DesktopCreated {
                desktop_id,
                position,
            } => {
                let desktop = proxy.get_virtual_desktop(desktop_id.clone(), q, ());
                let key = id(&desktop);
                w.desktops.insert(key, desktop);
                Event::Created(desktop_id, position, key)
            }
            kde::Event::DesktopRemoved { desktop_id } => Event::Removed(desktop_id),
            kde::Event::Rows { rows } => Event::Rows(rows),
            kde::Event::Done => return,
        });
    }
}
impl Dispatch<Desktop, ()> for ShellState {
    fn event(
        state: &mut Self,
        proxy: &Desktop,
        event: desktop::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let w = &mut state.workspaces;
        let k = id(proxy);
        w.events.push(match event {
            desktop::Event::DesktopId { desktop_id } => Event::DesktopId(k, desktop_id),
            desktop::Event::Name { name } => Event::DesktopName(k, name),
            desktop::Event::Activated => Event::DesktopActive(k, true),
            desktop::Event::Deactivated => Event::DesktopActive(k, false),
            desktop::Event::Position { index } => Event::Position(k, index),
            desktop::Event::OutputEntered { output_name } => Event::Entered(k, output_name),
            desktop::Event::Removed => {
                w.desktops.remove(&k);
                Event::DesktopRemoved(k)
            }
            desktop::Event::Done => return,
        });
    }
}
