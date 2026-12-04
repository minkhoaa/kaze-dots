use serde_json::Value;

use super::umbriel_runtime::simple_action;
use crate::keyboard_backend::KeyboardLayoutState;

pub fn layout(value: &Value) -> Option<KeyboardLayoutState> {
    KeyboardLayoutState::from_json(value)
}

pub fn cycle_layout() -> Value {
    simple_action("keyboard-layout-next")
}
