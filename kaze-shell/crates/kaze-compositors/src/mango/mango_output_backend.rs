use super::mango_runtime::dispatch;

pub(crate) fn connector(value: &str) -> Option<&str> {
    crate::hyprland::hyprland_runtime::safe_argument(value)?;
    (!value.contains(',')).then_some(value)
}

pub fn set_power(output: &str, on: bool) -> Option<String> {
    let action = if on {
        "wakeup_monitor"
    } else {
        "sleep_monitor"
    };
    Some(dispatch(&format!("{action},{}", connector(output)?)))
}
