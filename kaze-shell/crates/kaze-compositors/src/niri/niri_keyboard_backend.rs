use serde_json::{json, Value};

use super::niri_runtime::action;
use crate::keyboard_backend::KeyboardLayoutState;

pub fn layout(value: &Value) -> Option<KeyboardLayoutState> {
    KeyboardLayoutState::from_json(value)
}

pub fn cycle_layout() -> Value {
    action(json!({"SwitchLayout": {"layout": "Next"}}))
}
