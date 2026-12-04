use std::io;

use serde_json::Value;

use super::{niri_keyboard_backend::layout, niri_workspace_backend::*};
use crate::compositor_event_subscriptions::Changes;
use crate::compositor_runtime::LineProtocol;
use crate::keyboard_backend::KeyboardLayoutState;
use crate::output_backend::OutputState;
use crate::unix_socket::invalid;
use crate::workspace_backend::WorkspaceSnapshot;

#[derive(Debug, Default)]
pub struct State {
    pub workspaces: WorkspaceSnapshot,
    pub keyboard: Option<KeyboardLayoutState>,
    pub outputs: OutputState,
}

impl LineProtocol for State {
    const SUBSCRIBE: &'static [u8] = b"\"EventStream\"\n";

    fn receive(&mut self, line: &str) -> io::Result<Changes> {
        let Ok(Value::Object(value)) = serde_json::from_str(line) else {
            return Ok(Changes::empty());
        };
        if value.contains_key("Err") {
            return Err(invalid("niri refused event stream"));
        }
        if value.len() != 1 {
            return Ok(Changes::empty());
        }
        Ok(value
            .iter()
            .next()
            .map(|(key, value)| self.event(key, value))
            .unwrap_or_default())
    }
}

impl State {
    pub fn event(&mut self, key: &str, value: &Value) -> Changes {
        let state = &mut self.workspaces;
        match key {
            "Ok" => Changes::CONNECTION,
            "WorkspacesChanged" => {
                if let Some(focused) = workspaces(state, value) {
                    let mut change = Changes::WORKSPACES | Changes::WINDOWS;
                    if focused != self.outputs.focused {
                        self.outputs.focused = focused;
                        change |= Changes::OUTPUTS;
                    }
                    change
                } else {
                    Changes::empty()
                }
            }
            "WorkspaceActivated" => {
                let Some(id) = value["id"].as_u64().map(|n| n.to_string()) else {
                    return Changes::empty();
                };
                let Some(output) = state
                    .workspaces
                    .iter()
                    .find(|ws| ws.id == id)
                    .map(|ws| ws.output.clone())
                else {
                    return Changes::empty();
                };
                for ws in &mut state.workspaces {
                    if ws.output == output {
                        ws.active = ws.id == id;
                    }
                }
                if value["focused"].as_bool() == Some(true)
                    && !output.is_empty()
                    && self.outputs.focused.as_deref() != Some(&output)
                {
                    self.outputs.focused = Some(output);
                    Changes::WORKSPACES | Changes::OUTPUTS
                } else {
                    Changes::WORKSPACES
                }
            }
            "WorkspaceUrgencyChanged" => {
                let Some(id) = value["id"].as_u64().map(|n| n.to_string()) else {
                    return Changes::empty();
                };
                if let Some(ws) = state.workspaces.iter_mut().find(|ws| ws.id == id) {
                    ws.urgent = value["urgent"].as_bool().unwrap_or_default();
                    Changes::WORKSPACES
                } else {
                    Changes::empty()
                }
            }
            "WindowsChanged" => {
                let Some(windows) = value.as_array().or_else(|| value["windows"].as_array()) else {
                    return Changes::empty();
                };
                let mut previous = std::mem::take(&mut state.windows);
                state.focused_window = None;
                for window in windows {
                    if let Some(id) = window["id"].as_u64().map(|n| n.to_string()) {
                        if let Some(old) = previous.remove(&id) {
                            state.windows.insert(id, old);
                        }
                        update_window(state, window);
                    }
                }
                reconcile(state);
                Changes::WINDOWS | Changes::WORKSPACES
            }
            "WindowOpenedOrChanged" => {
                if update_window(state, value.get("window").unwrap_or(value)).is_none() {
                    return Changes::empty();
                }
                reconcile(state);
                Changes::WINDOWS | Changes::WORKSPACES
            }
            "WindowClosed" => {
                let Some(id) = value
                    .as_u64()
                    .or_else(|| value["id"].as_u64())
                    .or_else(|| value["window_id"].as_u64())
                    .map(|n| n.to_string())
                else {
                    return Changes::empty();
                };
                state.windows.remove(&id);
                if state.focused_window.as_deref() == Some(&id) {
                    state.focused_window = None;
                }
                reconcile(state);
                Changes::WINDOWS | Changes::WORKSPACES
            }
            "WindowFocusChanged" => {
                state.focused_window = value["id"]
                    .as_u64()
                    .or_else(|| value.as_u64())
                    .map(|n| n.to_string());
                Changes::WINDOWS
            }
            "WindowLayoutsChanged" => {
                let Some(items) = value.as_array().or_else(|| value["changes"].as_array()) else {
                    return Changes::empty();
                };
                for item in items {
                    if let Some(win) = item[0]
                        .as_u64()
                        .and_then(|id| state.windows.get_mut(&id.to_string()))
                    {
                        update_layout(win, &item[1]);
                    }
                }
                Changes::WINDOWS
            }
            "OverviewOpenedOrClosed" | "OverviewOpened" | "OverviewClosed" => {
                let open = match key {
                    "OverviewOpened" => Some(true),
                    "OverviewClosed" => Some(false),
                    _ => value
                        .as_bool()
                        .or_else(|| {
                            ["is_open", "isOpen", "open"]
                                .into_iter()
                                .find_map(|key| value[key].as_bool())
                        })
                        .or_else(|| match value.as_str()? {
                            "opened" | "open" | "true" => Some(true),
                            "closed" | "false" => Some(false),
                            _ => None,
                        }),
                };
                if open.is_some() && state.overview != open {
                    state.overview = open;
                    Changes::OVERVIEW
                } else {
                    Changes::empty()
                }
            }
            "KeyboardLayoutsChanged" => {
                self.keyboard = layout(value.get("keyboard_layouts").unwrap_or(value));
                Changes::KEYBOARD
            }
            "KeyboardLayoutSwitched" => {
                if let Some((state, index)) = self.keyboard.as_mut().zip(
                    value["idx"]
                        .as_u64()
                        .and_then(|id| usize::try_from(id).ok()),
                ) {
                    if index < state.names.len() {
                        state.current_index = index;
                    }
                }
                Changes::KEYBOARD
            }
            _ => Changes::empty(),
        }
    }
}
