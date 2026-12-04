use serde_json::{json, Value};

use super::{niri_output_backend::name, niri_runtime::action};
use crate::wire::{coord, flag, single_line, text};
use crate::workspace_backend::{Workspace, WorkspaceSnapshot, WorkspaceWindow};

pub fn workspaces(state: &mut WorkspaceSnapshot, value: &Value) -> Option<Option<String>> {
    let items = value
        .as_array()
        .or_else(|| value["workspaces"].as_array())?;
    let mut focused = None;
    state.workspaces = items
        .iter()
        .filter_map(|item| {
            let id = item["id"].as_u64()?.to_string();
            let index = u32::try_from(item["idx"].as_u64()?).ok()?;
            let output = name(&item["output"]).unwrap_or_default().to_owned();
            if flag(item, "is_focused") && !output.is_empty() {
                focused = Some(output.clone());
            }
            let display = text(item, "name");
            Some(Workspace {
                id,
                index,
                output,
                name: if display.is_empty() {
                    index.to_string()
                } else {
                    display
                },
                coordinates: vec![index.saturating_sub(1)],
                active: flag(item, "is_active"),
                urgent: flag(item, "is_urgent"),
                ..Default::default()
            })
        })
        .collect();
    state
        .workspaces
        .sort_by_key(|w| (w.output.clone(), w.index));
    reconcile(state);
    Some(focused)
}

pub fn apply_metadata(
    workspaces: &mut [Workspace],
    state: &WorkspaceSnapshot,
    output: Option<&str>,
) {
    let mut candidates: Vec<_> = state.for_output(output).collect();
    candidates.sort_by_key(|w| (w.index, w.id.as_str()));
    let mut used = std::collections::BTreeSet::new();
    let mut matches = Vec::with_capacity(workspaces.len());
    for workspace in &*workspaces {
        let numeric = workspace.id.parse::<u64>().ok();
        let leading = |value: &str| {
            value
                .get(..value.bytes().take_while(u8::is_ascii_digit).count())
                .and_then(|n| n.parse::<u32>().ok())
                .filter(|n| *n != 0)
        };
        let index = leading(&workspace.id).or_else(|| leading(&workspace.name));
        let find = |f: &dyn Fn(&Workspace) -> bool| {
            candidates
                .iter()
                .copied()
                .find(|w| !used.contains(&w.id) && f(w))
        };
        let selected = numeric
            .and_then(|n| find(&|w| w.id.parse::<u64>().ok() == Some(n)))
            .or_else(|| find(&|w| !workspace.name.is_empty() && w.name == workspace.name))
            .or_else(|| index.and_then(|index| find(&|w| w.index == index)));
        if let Some(selected) = selected {
            used.insert(&selected.id);
        }
        matches.push(selected);
    }
    let mut remaining = candidates.into_iter().filter(|w| !used.contains(&w.id));
    for (workspace, matched) in workspaces.iter_mut().zip(matches) {
        let matched = matched.or_else(|| output.and_then(|_| remaining.next()));
        workspace.index = matched.map_or(0, |w| w.index);
        workspace.occupied = matched.is_some_and(|w| w.occupied);
    }
}

pub fn windows(state: &WorkspaceSnapshot, output: Option<&str>) -> Vec<WorkspaceWindow> {
    state
        .windows_for_output(output)
        .into_iter()
        .filter_map(|window| {
            let workspace = state
                .workspaces
                .iter()
                .find(|w| w.id == window.workspace_key)?;
            Some(WorkspaceWindow {
                workspace_key: workspace.name.clone(),
                ..window.clone()
            })
        })
        .collect()
}

pub fn reconcile(state: &mut WorkspaceSnapshot) {
    for ws in &mut state.workspaces {
        ws.occupied = false;
    }
    for window in state.windows.values_mut() {
        window.output.clear();
        if let Some(ws) = state
            .workspaces
            .iter_mut()
            .find(|ws| ws.id == window.workspace_key)
        {
            window.output.clone_from(&ws.output);
            ws.occupied = true;
        }
    }
}

pub fn update_window(state: &mut WorkspaceSnapshot, item: &Value) -> Option<()> {
    let id = item["id"].as_u64()?.to_string();
    let win = state
        .windows
        .entry(id.clone())
        .or_insert_with(|| WorkspaceWindow {
            window_id: id.clone(),
            ..Default::default()
        });
    if let Some(workspace) = item["workspace_id"].as_u64() {
        win.workspace_key = workspace.to_string();
    }
    if item.get("app_id").is_some() || item.get("class").is_some() {
        win.app_id = item["app_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| item["class"].as_str())
            .unwrap_or_default()
            .into();
    }
    if let Some(title) = item.get("title") {
        win.title = single_line(title.as_str().unwrap_or_default());
    }
    if let Some(urgent) = item["is_urgent"].as_bool() {
        win.urgent = urgent;
    }
    update_layout(win, &item["layout"]);
    match item["is_focused"].as_bool() {
        Some(true) => state.focused_window = Some(id),
        Some(false) if state.focused_window.as_deref() == Some(&id) => state.focused_window = None,
        _ => (),
    }
    Some(())
}

pub fn update_layout(win: &mut WorkspaceWindow, value: &Value) {
    if let Some(pos) = value["pos_in_scrolling_layout"]
        .as_array()
        .filter(|v| v.len() >= 2)
    {
        win.x = coord(&pos[0]);
        win.y = coord(&pos[1]);
    }
}

pub fn activate(id: &str) -> Option<Value> {
    Some(action(
        json!({"FocusWorkspace": {"reference": {"Id": id.parse::<u64>().ok()?}}}),
    ))
}
pub fn focus_window(id: &str) -> Option<Value> {
    Some(action(
        json!({"FocusWindow": {"id": id.parse::<u64>().ok()?}}),
    ))
}
pub fn close_window(id: &str) -> Option<Value> {
    Some(action(
        json!({"CloseWindow": {"id": id.parse::<u64>().ok()?}}),
    ))
}
