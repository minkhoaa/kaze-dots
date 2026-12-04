use std::collections::{BTreeMap, BTreeSet};

use crate::workspace_backend::{WindowMinimizeState, Workspace, WorkspaceWindow};

#[derive(Debug, Clone)]
pub struct Toplevel {
    pub handle: u64,
    pub mapped: bool,
    pub activated: bool,
    pub minimized: bool,
    pub app_id: String,
    pub title: String,
}

#[derive(Debug, Default)]
pub struct Backend {
    windows: BTreeMap<u64, WorkspaceWindow>,
}

fn leading(value: &str) -> Option<u64> {
    let len = value.bytes().take_while(u8::is_ascii_digit).count();
    value.get(..len)?.parse().ok().filter(|n| *n != 0)
}

pub fn key(workspace: &Workspace, index: usize) -> String {
    if let Some(n) = leading(&workspace.id).or_else(|| leading(&workspace.name)) {
        return n.to_string();
    }
    if !workspace.id.is_empty() {
        return workspace.id.clone();
    }
    if !workspace.name.is_empty() {
        return workspace.name.clone();
    }
    workspace
        .coordinates
        .first()
        .map(|n| u64::from(*n) + 1)
        .unwrap_or(index as u64 + 1)
        .to_string()
}

impl Backend {
    pub fn sync(&mut self, workspaces: &[Workspace], windows: &[Toplevel]) -> bool {
        let mut active = workspaces.iter().enumerate().filter(|(_, ws)| ws.active);
        let first = active.next();
        let single_active = first.is_some() && active.next().is_none();
        let Some((index, ws)) = first.or_else(|| workspaces.first().map(|ws| (0, ws))) else {
            return false;
        };
        let active_key = key(ws, index);
        let mut changed = false;
        let mut seen = BTreeSet::new();
        for window in windows.iter().filter(|w| w.handle != 0) {
            seen.insert(window.handle);
            let previous = self.windows.get(&window.handle);
            let workspace_key =
                if window.mapped && window.activated && !window.minimized && single_active {
                    active_key.clone()
                } else if let Some(previous) = previous {
                    previous.workspace_key.clone()
                } else if window.mapped && (window.minimized || single_active) {
                    active_key.clone()
                } else {
                    continue;
                };
            changed |= previous.is_none_or(|old| old.workspace_key != workspace_key);
            self.windows.insert(
                window.handle,
                WorkspaceWindow {
                    window_id: format!("wlr:{:x}", window.handle),
                    workspace_key,
                    app_id: window.app_id.clone(),
                    title: window.title.clone(),
                    minimize_state: Some(WindowMinimizeState {
                        minimized: window.minimized,
                        minimizable: true,
                    }),
                    ..Default::default()
                },
            );
        }
        let count = self.windows.len();
        self.windows.retain(|id, _| seen.contains(id));
        changed || count != self.windows.len()
    }

    pub fn apply(&self, workspaces: &mut [Workspace]) {
        let occupied: BTreeSet<_> = self.windows.values().map(|w| &w.workspace_key).collect();
        for (i, ws) in workspaces.iter_mut().enumerate() {
            ws.occupied = occupied.contains(&key(ws, i));
        }
    }

    pub fn windows(&self) -> impl Iterator<Item = &WorkspaceWindow> {
        self.windows.values()
    }
}
