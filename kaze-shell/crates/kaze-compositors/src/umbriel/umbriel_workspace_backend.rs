use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use super::umbriel_runtime::action;
use crate::wire::{coord, flag, single_line, text};
use crate::workspace_backend::{WindowMinimizeState, Workspace, WorkspaceWindow};

pub fn occupancy(value: &Value) -> Option<BTreeSet<String>> {
    let mut result = BTreeSet::new();
    for ws in value.as_array()? {
        let id = ws["id"].as_str().filter(|s| !s.is_empty())?;
        if ws["occupied"].as_bool()? {
            result.insert(id.into());
        }
    }
    Some(result)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Windows {
    pub entries: BTreeMap<String, WorkspaceWindow>,
    pub visible_scratchpad: BTreeSet<String>,
    pub focused: Option<String>,
}

impl Windows {
    pub fn load(value: &Value) -> Option<Self> {
        let mut next = Self::default();
        for item in value.as_array()? {
            let Some(id) = item["id"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            if next.focused.is_none() && flag(item, "active") {
                next.focused = Some(id.into());
            }
            let output = text(item, "output");
            if flag(item, "visible") && item["scratchpad"].as_str().is_some_and(|s| !s.is_empty()) {
                next.visible_scratchpad.insert(output.clone());
            }
            let minimize_state = item["minimized"]
                .as_bool()
                .zip(item["minimizable"].as_bool())
                .map(|(minimized, minimizable)| WindowMinimizeState {
                    minimized,
                    minimizable,
                });
            next.entries.insert(
                id.into(),
                WorkspaceWindow {
                    window_id: id.into(),
                    workspace_key: text(item, "workspace"),
                    app_id: text(item, "app_id"),
                    title: single_line(item["title"].as_str().unwrap_or_default()),
                    x: coord(&item["x"]),
                    y: coord(&item["y"]),
                    output,
                    minimize_state,
                    ..Default::default()
                },
            );
        }
        Some(next)
    }

    pub fn workspace_windows(
        &self,
        ext: &[Workspace],
        output: Option<&str>,
    ) -> Vec<WorkspaceWindow> {
        self.entries
            .values()
            .filter(|w| {
                !w.workspace_key.is_empty()
                    && output.is_none_or(|name| {
                        w.output == name
                            || w.workspace_key
                                .split_once(':')
                                .is_some_and(|(prefix, _)| prefix == name)
                    })
            })
            .map(|w| {
                let mut w = w.clone();
                if let Some(ws) = ext
                    .iter()
                    .find(|ws| ws.id == w.workspace_key && !ws.name.is_empty())
                {
                    w.workspace_key.clone_from(&ws.name);
                }
                w
            })
            .collect()
    }
}

fn window_action(name: &str, id: &str) -> Option<Value> {
    if id.is_empty() {
        return None;
    }
    Some(action(
        name,
        Map::from_iter([("window".into(), Value::String(id.into()))]),
    ))
}

pub fn focus_window(id: &str, warp: bool) -> Option<Value> {
    window_action(
        if warp {
            "window-focus-warp"
        } else {
            "window-focus"
        },
        id,
    )
}
pub fn minimize_window(id: &str) -> Option<Value> {
    window_action("window-minimize", id)
}
pub fn close_window(id: &str) -> Option<Value> {
    window_action("window-close", id)
}
