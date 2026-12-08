use serde_json::Value;

use super::hyprland_event_handler::Event;
use super::hyprland_runtime::{lua_string, safe_argument};
use crate::output_backend::OutputState;

pub fn parse_outputs(monitors: &Value) -> Option<OutputState> {
    let mut state = OutputState::default();
    for item in monitors.as_array()? {
        let Some(name) = item["name"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        if item["focused"].as_bool() == Some(true) && state.focused.is_none() {
            state.focused = Some(name.trim().to_owned());
        }
        if let Some(power) = item["dpmsStatus"].as_bool() {
            state.power.insert(name.to_owned(), power);
        }
    }
    Some(state)
}

pub fn focused_monitor(event: Event<'_>) -> Option<&str> {
    if event.name != "focusedmonv2" {
        return None;
    }
    let [name, _] = event.args();
    let name = name.trim();
    (!name.is_empty()).then_some(name)
}

pub fn set_power(on: bool, lua: bool) -> String {
    match (on, lua) {
        (true, true) => "dispatch hl.dsp.dpms({ action = \"enable\"})",
        (false, true) => "dispatch hl.dsp.dpms({ action = \"disable\"})",
        (true, false) => "dispatch dpms on",
        (false, false) => "dispatch dpms off",
    }
    .to_owned()
}

pub fn focus_output(name: &str, lua: bool) -> Option<String> {
    safe_argument(name)?;
    Some(if lua {
        format!(
            "dispatch hl.dsp.focus({{ monitor = {} }})",
            lua_string(name)
        )
    } else {
        format!("dispatch focusmonitor {name}")
    })
}

pub fn move_window_to_output(window: &str, output: &str, lua: bool) -> Option<String> {
    safe_argument(window)?;
    safe_argument(output)?;
    Some(if lua {
        format!(
            "dispatch hl.dsp.window.move({{ monitor = {}, window = {}, follow = false }})",
            lua_string(output),
            lua_string(window)
        )
    } else {
        if output.contains(',') || window.contains(',') {
            return None;
        }
        format!("dispatch movetoworkspacesilent mon:{output},{window}")
    })
}
