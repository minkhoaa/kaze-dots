use std::collections::{BTreeMap, BTreeSet};

use crate::workspace_backend::Workspace;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Group {
    outputs: BTreeSet<u64>,
    workspaces: BTreeSet<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Snapshot {
    groups: BTreeMap<u64, Group>,
    workspaces: BTreeMap<u64, Workspace>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Activate(u64),
    Commit,
    DestroyWorkspace(u64),
    DestroyGroup(u64),
    Stop,
}

#[derive(Debug, Default)]
pub struct Backend {
    pending: Snapshot,
    published: Snapshot,
    available: bool,
}

impl Backend {
    pub fn bind(&mut self) {
        *self = Self {
            available: true,
            ..Self::default()
        };
    }

    pub fn available(&self) -> bool {
        self.available
    }

    pub fn event(&mut self, event: Event) -> (bool, Option<Request>) {
        if !self.available {
            return (false, None);
        }
        match event {
            Event::Group(id) => {
                self.pending.groups.entry(id).or_default();
            }
            Event::Workspace(id) => {
                self.pending.workspaces.entry(id).or_default();
            }
            Event::OutputEnter(group, id) => {
                if let Some(g) = self.pending.groups.get_mut(&group) {
                    g.outputs.insert(id);
                }
            }
            Event::OutputLeave(group, id) => {
                if let Some(g) = self.pending.groups.get_mut(&group) {
                    g.outputs.remove(&id);
                }
            }
            Event::WorkspaceEnter(group, id) => {
                if let Some(g) = self.pending.groups.get_mut(&group) {
                    g.workspaces.insert(id);
                }
            }
            Event::WorkspaceLeave(group, id) => {
                if let Some(g) = self.pending.groups.get_mut(&group) {
                    g.workspaces.remove(&id);
                }
            }
            Event::Id(id, value) => {
                if let Some(ws) = self.pending.workspaces.get_mut(&id) {
                    ws.id = value;
                }
            }
            Event::Name(id, value) => {
                if let Some(ws) = self.pending.workspaces.get_mut(&id) {
                    ws.name = value;
                }
            }
            Event::Coordinates(id, value) => {
                if let Some(ws) = self.pending.workspaces.get_mut(&id) {
                    ws.coordinates = value;
                }
            }
            Event::State(id, value) => {
                if let Some(ws) = self.pending.workspaces.get_mut(&id) {
                    ws.active = value & 1 != 0;
                    ws.urgent = value & 2 != 0;
                }
            }
            Event::WorkspaceRemoved(id) => {
                for g in self.pending.groups.values_mut() {
                    g.workspaces.remove(&id);
                }
                return (
                    false,
                    self.pending
                        .workspaces
                        .remove(&id)
                        .map(|_| Request::DestroyWorkspace(id)),
                );
            }
            Event::GroupRemoved(id) => {
                return (
                    false,
                    self.pending
                        .groups
                        .remove(&id)
                        .map(|_| Request::DestroyGroup(id)),
                )
            }
            Event::Done => {
                let changed = self.pending != self.published;
                self.published.clone_from(&self.pending);
                return (changed, None);
            }
            Event::Finished => {
                *self = Self::default();
                return (true, None);
            }
        }
        (false, None)
    }

    fn ids(&self, output: Option<u64>) -> BTreeSet<u64> {
        match output {
            None => self.published.workspaces.keys().copied().collect(),
            Some(out) => self
                .published
                .groups
                .values()
                .filter(|g| g.outputs.contains(&out))
                .flat_map(|g| g.workspaces.iter().copied())
                .collect(),
        }
    }

    pub fn workspaces(&self, output: Option<u64>) -> Vec<Workspace> {
        let mut result: Vec<_> = self
            .ids(output)
            .into_iter()
            .filter_map(|id| self.published.workspaces.get(&id))
            .filter(|ws| !ws.name.is_empty())
            .cloned()
            .collect();
        result.sort_by(|a, b| a.coordinates.cmp(&b.coordinates));
        result
    }

    pub fn activate(&self, output: Option<u64>, target: &Workspace) -> Option<[Request; 2]> {
        if !self.available {
            return None;
        }
        let same = |ws: &Workspace| !target.id.is_empty() && ws.id == target.id;
        let handles = self.ids(output);
        let find = |f: &dyn Fn(&Workspace) -> bool| {
            handles.iter().copied().find(|id| {
                self.pending.workspaces.contains_key(id)
                    && self.published.workspaces.get(id).is_some_and(f)
            })
        };
        let id = find(&|ws| {
            ws.id == target.id
                && ws.name == target.name
                && coordinates(&ws.coordinates) == coordinates(&target.coordinates)
        })
        .or_else(|| find(&same))
        .or_else(|| {
            find(&|ws| {
                coordinates(&target.coordinates)
                    .first()
                    .is_some_and(|idx| coordinates(&ws.coordinates).first() == Some(idx))
            })
        })
        .or_else(|| {
            self.pending
                .workspaces
                .iter()
                .find(|(_, ws)| same(ws))
                .map(|(id, _)| *id)
        })?;
        Some([Request::Activate(id), Request::Commit])
    }

    pub fn clear(&mut self) -> Vec<Request> {
        let mut result: Vec<_> = self
            .pending
            .workspaces
            .keys()
            .copied()
            .map(Request::DestroyWorkspace)
            .collect();
        result.extend(
            self.pending
                .groups
                .keys()
                .copied()
                .map(Request::DestroyGroup),
        );
        if self.available {
            result.push(Request::Stop);
        }
        *self = Self::default();
        result
    }
}

fn coordinates(coords: &[u32]) -> &[u32] {
    &coords[..coords.iter().rposition(|n| *n != 0).map_or(0, |i| i + 1)]
}
