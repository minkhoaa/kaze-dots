use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub output: String,
    pub coordinates: Vec<u32>,
    pub index: u32,
    pub active: bool,
    pub urgent: bool,
    pub occupied: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowMinimizeState {
    pub minimized: bool,
    pub minimizable: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceWindow {
    pub window_id: String,
    pub workspace_key: String,
    pub app_id: String,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub output: String,
    pub minimize_state: Option<WindowMinimizeState>,
    pub urgent: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceSnapshot {
    pub workspaces: Vec<Workspace>,
    pub windows: BTreeMap<String, WorkspaceWindow>,
    pub focused_window: Option<String>,
    pub overlay_by_output: BTreeMap<String, String>,
    pub focused_ext_identifier: Option<String>,
    pub publishes_ext_identifier: bool,
    pub overview: Option<bool>,
}

impl WorkspaceSnapshot {
    pub fn for_output<'a>(
        &'a self,
        output: Option<&'a str>,
    ) -> impl Iterator<Item = &'a Workspace> {
        self.workspaces
            .iter()
            .filter(move |ws| output.is_none_or(|out| out == ws.output))
    }

    pub fn windows_for_output(&self, output: Option<&str>) -> Vec<&WorkspaceWindow> {
        let mut windows: Vec<_> = self
            .windows
            .values()
            .filter(|win| output.is_none_or(|out| out == win.output))
            .collect();
        windows.sort_by(|a, b| {
            (&a.workspace_key, a.x, a.y, &a.window_id).cmp(&(
                &b.workspace_key,
                b.x,
                b.y,
                &b.window_id,
            ))
        });
        windows
    }

    pub fn app_ids_by_workspace(&self, output: Option<&str>) -> BTreeMap<&str, BTreeSet<&str>> {
        let mut result = BTreeMap::<_, BTreeSet<_>>::new();
        for win in self.windows_for_output(output) {
            if !win.app_id.is_empty() {
                result
                    .entry(win.workspace_key.as_str())
                    .or_default()
                    .insert(win.app_id.as_str());
            }
        }
        result
    }
}
