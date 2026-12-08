use serde_json::Value;

use super::sway_runtime::quote;
use crate::output_backend::OutputState;
use crate::wire::flag;

pub fn outputs(json: &Value) -> Option<OutputState> {
    let mut next = OutputState::default();
    for item in json.as_array()? {
        let Some(name) = item["name"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        if flag(item, "focused") {
            next.focused = Some(name.into());
        }
        if let Some(power) = item["power"].as_bool().or_else(|| item["dpms"].as_bool()) {
            next.power.insert(name.into(), power);
        }
    }
    Some(next)
}

pub fn set_power(on: bool) -> &'static str {
    if on {
        "output * power on"
    } else {
        "output * power off"
    }
}
pub fn focus_output(output: &str) -> Option<String> {
    Some(format!("focus output {}", quote(output)?))
}
pub fn move_window_to_output(id: &str, output: &str) -> Option<String> {
    Some(format!(
        "[con_id={}] move container to output {}",
        id.parse::<u64>().ok()?,
        quote(output)?
    ))
}
