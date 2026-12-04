use std::collections::BTreeSet;

use crate::workspace_backend::{Workspace, WorkspaceWindow};

#[derive(Debug, Default)]
pub struct WorkspaceAlerts {
    alerts: BTreeSet<String>,
}

fn identifiers(workspace: &Workspace) -> impl Iterator<Item = String> {
    [
        workspace.id.clone(),
        workspace.name.clone(),
        if workspace.index > 0 {
            workspace.index.to_string()
        } else {
            String::new()
        },
    ]
    .into_iter()
    .filter(|token| !token.is_empty())
}

impl WorkspaceAlerts {
    pub fn add(&mut self, token: &str) -> bool {
        !token.is_empty() && self.alerts.insert(token.into())
    }
    pub fn clear(&mut self, token: &str) -> bool {
        self.alerts.remove(token)
    }
    pub fn clear_all(&mut self) {
        self.alerts.clear();
    }
    pub fn contains(&self, token: &str) -> bool {
        self.alerts.contains(token)
    }
    pub fn tokens(&self) -> impl Iterator<Item = &str> {
        self.alerts.iter().map(String::as_str)
    }
    pub fn is_alerted(&self, workspace: &Workspace) -> bool {
        identifiers(workspace).any(|token| self.contains(&token))
    }
    pub fn apply(&self, workspaces: &mut [Workspace]) {
        for ws in workspaces {
            ws.urgent |= !ws.active && self.is_alerted(ws);
        }
    }
    pub fn clear_active(&mut self, workspaces: &[Workspace]) -> usize {
        let previous = self.alerts.len();
        for token in workspaces
            .iter()
            .filter(|ws| ws.active)
            .flat_map(identifiers)
        {
            self.clear(&token);
        }
        previous - self.alerts.len()
    }
}

pub fn is_known(token: &str, workspaces: &[Workspace]) -> bool {
    !token.is_empty()
        && workspaces
            .iter()
            .flat_map(identifiers)
            .any(|candidate| candidate == token)
}

pub fn workspace_token_for_window<'a>(id: &str, windows: &'a [WorkspaceWindow]) -> Option<&'a str> {
    if id.is_empty() {
        return None;
    }
    windows
        .iter()
        .find(|window| window.window_id == id && !window.workspace_key.is_empty())
        .map(|window| window.workspace_key.as_str())
}
