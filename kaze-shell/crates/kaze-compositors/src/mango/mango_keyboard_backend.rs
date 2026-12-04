use serde_json::Value;

use crate::keyboard_backend::KeyboardLayoutState;

pub const GET_LAYOUT: &str = "get keyboardlayout";
pub const CYCLE_LAYOUT: &str = "dispatch switch_keyboard_layout";

pub fn layout(value: &Value) -> Option<KeyboardLayoutState> {
    value["layout"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(KeyboardLayoutState::single)
}
