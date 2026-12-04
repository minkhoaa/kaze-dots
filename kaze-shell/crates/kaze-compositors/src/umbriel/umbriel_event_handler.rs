use std::{collections::BTreeSet, io};

use serde_json::Value;

use super::{
    umbriel_keyboard_backend::layout,
    umbriel_output_backend::{focused, power},
    umbriel_workspace_backend::{occupancy, Windows},
};
use crate::compositor_event_subscriptions::Changes;
use crate::compositor_runtime::LineProtocol;
use crate::keyboard_backend::KeyboardLayoutState;
use crate::output_backend::OutputState;
use crate::unix_socket::invalid;
use crate::workspace_backend::Workspace;

#[derive(Debug, Default)]
pub struct State {
    pub occupied: BTreeSet<String>,
    pub windows: Windows,
    pub outputs: OutputState,
    pub overview: Option<bool>,
    pub keyboard: Option<KeyboardLayoutState>,
}

impl LineProtocol for State {
    const SUBSCRIBE: &'static [u8] = b"{\"cmd\":\"subscribe\",\"events\":[\"windows\",\"overview\",\"keyboard_layout\",\"workspaces\",\"outputs\"]}\n";

    fn receive(&mut self, line: &str) -> io::Result<Changes> {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return Ok(Changes::empty());
        };
        if value.get("err").is_some() {
            return Err(invalid("Umbriel refused event stream"));
        }
        if let Some(event) = value["event"].as_str() {
            Ok(self.event(event, &value["data"]))
        } else if value.get("ok").is_some() {
            Ok(Changes::CONNECTION)
        } else {
            Ok(Changes::empty())
        }
    }
}

impl State {
    pub fn event(&mut self, event: &str, value: &Value) -> Changes {
        let mut changes = Changes::empty();
        match event {
            "workspaces" => {
                if let Some(next) = occupancy(value).filter(|next| *next != self.occupied) {
                    self.occupied = next;
                    changes |= Changes::WORKSPACES;
                }
                let next = focused(value);
                if value.is_array() && next != self.outputs.focused {
                    self.outputs.focused = next;
                    changes |= Changes::OUTPUTS;
                }
            }
            "windows" => match Windows::load(value) {
                Some(next) if next != self.windows => {
                    self.windows = next;
                    changes |= Changes::WINDOWS | Changes::WORKSPACES;
                }
                None => {
                    for window in self.windows.entries.values_mut() {
                        if window.minimize_state.take().is_some() {
                            changes |= Changes::WINDOWS;
                        }
                    }
                }
                _ => (),
            },
            "overview" => {
                if let Some(open) = value["open"]
                    .as_bool()
                    .filter(|open| self.overview != Some(*open))
                {
                    self.overview = Some(open);
                    changes |= Changes::OVERVIEW;
                }
            }
            "outputs" => {
                if let Some(next) = power(value).filter(|next| *next != self.outputs.power) {
                    self.outputs.power = next;
                    changes |= Changes::OUTPUTS;
                }
            }
            "keyboard_layout" => {
                if let Some(next) = layout(value) {
                    self.keyboard = Some(next);
                }
                changes |= Changes::KEYBOARD;
            }
            _ => (),
        }
        changes
    }

    pub fn apply(&self, workspaces: &mut [Workspace]) {
        for ws in workspaces {
            ws.occupied = self.occupied.contains(&ws.id);
        }
    }
}
