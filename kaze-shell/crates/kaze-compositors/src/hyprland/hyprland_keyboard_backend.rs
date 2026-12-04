use serde_json::Value;

use super::hyprland_event_handler::Event;
use crate::keyboard_backend::KeyboardLayoutState;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keyboard {
    pub main_device: Option<String>,
    pub layout: Option<KeyboardLayoutState>,
}

impl Keyboard {
    pub fn seed(&mut self, devices: &Value) -> bool {
        let Some(keyboards) = devices["keyboards"].as_array() else {
            return false;
        };
        let main = keyboards
            .iter()
            .find(|kb| kb["main"].as_bool() == Some(true));
        let next = Self {
            main_device: main.and_then(|v| v["name"].as_str()).map(str::to_owned),
            layout: main
                .and_then(|v| v["active_keymap"].as_str())
                .filter(|name| !name.is_empty())
                .map(KeyboardLayoutState::single),
        };
        let changed = *self != next;
        *self = next;
        changed
    }

    pub fn event(&mut self, event: Event<'_>) -> bool {
        if event.name != "activelayout" {
            return false;
        }
        let [device, layout] = event.args();
        if device.is_empty()
            || layout.is_empty()
            || self
                .main_device
                .as_deref()
                .is_some_and(|main| main != device)
        {
            return false;
        }
        let next = Some(KeyboardLayoutState::single(layout));
        let changed = self.layout != next;
        self.layout = next;
        changed
    }
}

pub const CYCLE_LAYOUT: &str = "switchxkblayout all next";
