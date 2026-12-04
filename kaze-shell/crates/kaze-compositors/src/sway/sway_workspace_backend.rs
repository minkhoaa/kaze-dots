use serde_json::Value;

use super::sway_runtime::quote;
use crate::wire::{coord, flag, single_line, text};
use crate::workspace_backend::{Workspace, WorkspaceSnapshot, WorkspaceWindow};

pub fn load_workspaces(state: &mut WorkspaceSnapshot, json: &Value) -> Option<()> {
    let mut values: Vec<_> = json
        .as_array()?
        .iter()
        .enumerate()
        .filter_map(|(ordinal, item)| {
            let name = item["name"].as_str().filter(|s| !s.is_empty())?;
            let num = item["num"].as_u64().and_then(|n| u32::try_from(n).ok());
            let coord = num.map(|n| n.saturating_sub(1)).unwrap_or(ordinal as u32);
            Some((
                num.is_none(),
                num,
                ordinal,
                Workspace {
                    id: name.into(),
                    name: name.into(),
                    output: text(item, "output"),
                    index: num.unwrap_or_default(),
                    coordinates: vec![coord],
                    active: flag(item, "visible"),
                    urgent: flag(item, "urgent"),
                    occupied: state.windows.values().any(|win| win.workspace_key == name),
                },
            ))
        })
        .collect();
    values.sort_by_key(|row| (row.0, row.1, row.2));
    state.workspaces = values.into_iter().map(|row| row.3).collect();
    Some(())
}

pub fn load_tree(state: &mut WorkspaceSnapshot, root: &Value) -> Option<()> {
    root.as_object()?;
    state.windows.clear();
    state.focused_window = None;
    state.focused_ext_identifier = None;
    let mut stack = vec![(root, "", "")];
    while let Some((node, mut workspace, mut output)) = stack.pop() {
        match node["type"].as_str() {
            Some("output") => output = node["name"].as_str().unwrap_or_default(),
            Some("workspace") => workspace = node["name"].as_str().unwrap_or_default(),
            _ => (),
        }
        let mut leaf = true;
        for key in ["nodes", "floating_nodes"] {
            if let Some(children) = node[key].as_array() {
                leaf &= children.is_empty();
                stack.extend(children.iter().map(|child| (child, workspace, output)));
            }
        }
        let app = node["app_id"]
            .as_str()
            .or_else(|| node["window_properties"]["class"].as_str())
            .unwrap_or_default();
        if !leaf || workspace.is_empty() || (app.is_empty() && node["window"].is_null()) {
            continue;
        }
        let Some(id) = node["id"].as_u64().map(|id| id.to_string()) else {
            continue;
        };
        let ext = node["foreign_toplevel_identifier"]
            .as_str()
            .filter(|s| !s.is_empty());
        state.publishes_ext_identifier |= ext.is_some();
        if flag(node, "focused") {
            state.focused_window = Some(id.clone());
            state.focused_ext_identifier = ext.map(str::to_owned);
        }
        state.windows.insert(
            id.clone(),
            WorkspaceWindow {
                window_id: id,
                workspace_key: workspace.into(),
                app_id: app.into(),
                output: output.into(),
                title: single_line(node["name"].as_str().unwrap_or_default()),
                x: coord(&node["rect"]["x"]),
                y: coord(&node["rect"]["y"]),
                urgent: flag(node, "urgent"),
                ..Default::default()
            },
        );
    }
    for workspace in &mut state.workspaces {
        workspace.occupied = state
            .windows
            .values()
            .any(|win| win.workspace_key == workspace.id);
    }
    Some(())
}

pub fn activate(name: &str) -> Option<String> {
    Some(format!("workspace {}", quote(name)?))
}
pub fn focus_window(id: &str) -> Option<String> {
    Some(format!("[con_id={}] focus", id.parse::<u64>().ok()?))
}
pub fn close_window(id: &str) -> Option<String> {
    Some(format!("[con_id={}] kill", id.parse::<u64>().ok()?))
}
