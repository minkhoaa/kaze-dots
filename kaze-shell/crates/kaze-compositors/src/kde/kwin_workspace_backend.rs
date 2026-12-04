use std::collections::{BTreeMap, BTreeSet};

use crate::workspace_backend::Workspace;

#[derive(Debug, Default)]
struct Desktop {
    id: String,
    name: String,
    position: u32,
    globally_active: bool,
    active_outputs: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    GetDesktop(String),
    Activate(u64),
    EnterOutput(u64, String),
    ReleaseDesktop(u64),
}

#[derive(Debug, Default)]
pub struct Backend {
    version: u32,
    rows: u32,
    pending: BTreeMap<String, u32>,
    desktops: BTreeMap<u64, Desktop>,
}

impl Backend {
    pub fn bind(&mut self, version: u32) {
        *self = Self {
            version,
            rows: 1,
            ..Default::default()
        };
    }

    pub fn available(&self) -> bool {
        self.version > 0
    }

    pub fn created(&mut self, id: &str, position: u32) -> Option<Request> {
        if !self.available()
            || id.is_empty()
            || self.pending.contains_key(id)
            || self.desktops.values().any(|desktop| desktop.id == id)
        {
            return None;
        }
        self.pending.insert(id.into(), position);
        Some(Request::GetDesktop(id.into()))
    }

    pub fn bind_desktop(&mut self, id: &str, handle: u64) -> bool {
        let Some(position) = self.pending.remove(id) else {
            return false;
        };
        self.desktops.insert(
            handle,
            Desktop {
                id: id.into(),
                position,
                ..Default::default()
            },
        );
        true
    }

    pub fn removed(&mut self, id: &str) -> Option<Request> {
        self.pending.remove(id);
        let (handle, _) = self.desktops.iter().find(|(_, desktop)| desktop.id == id)?;
        self.remove_handle(*handle)
    }

    pub fn remove_handle(&mut self, handle: u64) -> Option<Request> {
        self.desktops
            .remove(&handle)
            .map(|_| Request::ReleaseDesktop(handle))
    }

    pub fn rows(&mut self, rows: u32) {
        if rows > 0 {
            self.rows = rows;
        }
    }

    pub fn set_id(&mut self, handle: u64, id: String) {
        if let Some(desktop) = self.desktops.get_mut(&handle) {
            desktop.id = id;
        }
    }

    pub fn set_name(&mut self, handle: u64, name: String) {
        if let Some(desktop) = self.desktops.get_mut(&handle) {
            desktop.name = name;
        }
    }

    pub fn set_position(&mut self, handle: u64, position: u32) {
        if let Some(desktop) = self.desktops.get_mut(&handle) {
            desktop.position = position;
        }
    }

    pub fn active(&mut self, handle: u64, active: bool) {
        if let Some(desktop) = self.desktops.get_mut(&handle) {
            desktop.globally_active = active;
        }
    }

    pub fn output_entered(&mut self, handle: u64, name: &str) {
        if name.is_empty() || !self.desktops.contains_key(&handle) {
            return;
        }
        for (id, desktop) in &mut self.desktops {
            if *id == handle {
                desktop.active_outputs.insert(name.into());
            } else {
                desktop.active_outputs.remove(name);
            }
        }
    }

    pub fn activate(&self, id: &str, output: Option<&str>) -> Option<Request> {
        let (&handle, _) = self.desktops.iter().find(|(_, desktop)| desktop.id == id)?;
        Some(
            match output.filter(|s| !s.is_empty() && self.version >= 4) {
                Some(output) => Request::EnterOutput(handle, output.into()),
                None => Request::Activate(handle),
            },
        )
    }

    pub fn workspaces(&self, output: Option<&str>) -> Vec<Workspace> {
        let columns = (self.desktops.len() as u32)
            .div_ceil(self.rows.max(1))
            .max(1);
        let mut result: Vec<_> = self
            .desktops
            .values()
            .filter(|d| !d.id.is_empty())
            .map(|d| Workspace {
                id: d.id.clone(),
                name: if d.name.is_empty() {
                    format!("Desktop {}", d.position.saturating_add(1))
                } else {
                    d.name.clone()
                },
                output: output.unwrap_or_default().into(),
                coordinates: vec![d.position % columns, d.position / columns],
                index: d.position.saturating_add(1),
                active: output
                    .filter(|_| !d.active_outputs.is_empty())
                    .map_or(d.globally_active, |out| d.active_outputs.contains(out)),
                ..Default::default()
            })
            .collect();
        result.sort_by(|a, b| a.coordinates.cmp(&b.coordinates));
        result
    }
}
