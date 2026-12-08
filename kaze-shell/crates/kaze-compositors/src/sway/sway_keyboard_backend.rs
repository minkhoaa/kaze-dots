use serde_json::Value;

use crate::keyboard_backend::KeyboardLayoutState;

pub const CYCLE_LAYOUT: &str = "input type:keyboard xkb_switch_layout next";

pub fn layout(inputs: &Value) -> Option<KeyboardLayoutState> {
    inputs
        .as_array()?
        .iter()
        .filter(|item| item["type"].as_str() == Some("keyboard"))
        .find_map(|item| {
            item["xkb_active_layout_name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(KeyboardLayoutState::single)
        })
}

pub fn layout_change(event: &Value) -> bool {
    matches!(
        event["change"].as_str(),
        Some("xkb_layout" | "xkb_keymap" | "added" | "removed")
    )
}
