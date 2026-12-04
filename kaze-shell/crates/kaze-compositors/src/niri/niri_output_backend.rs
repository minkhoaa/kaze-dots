use serde_json::{json, Value};

use super::niri_runtime::action;

pub fn name(value: &Value) -> Option<&str> {
    let name = value.as_str().or_else(|| value["name"].as_str())?.trim();
    (!name.is_empty()).then_some(name)
}

pub fn set_power(on: bool) -> Value {
    let command = if on {
        "PowerOnMonitors"
    } else {
        "PowerOffMonitors"
    };
    action(json!({(command): {}}))
}

pub fn focus_output(name: &str) -> Value {
    action(json!({"FocusMonitor": {"output": name}}))
}

pub fn move_window_to_output(id: &str, name: &str) -> Option<Value> {
    Some(action(
        json!({"MoveWindowToMonitor": {"id": id.parse::<u64>().ok()?, "output": name, "focus": false}}),
    ))
}
