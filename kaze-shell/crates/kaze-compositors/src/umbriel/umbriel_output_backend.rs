use std::collections::BTreeMap;

use serde_json::Value;

use super::umbriel_runtime::simple_action;
use crate::wire::flag;

pub fn power(value: &Value) -> Option<BTreeMap<String, bool>> {
    Some(
        value
            .as_array()?
            .iter()
            .filter_map(|item| {
                Some((
                    item["name"].as_str().filter(|s| !s.is_empty())?.to_owned(),
                    item["powered"].as_bool()?,
                ))
            })
            .collect(),
    )
}

pub fn focused(value: &Value) -> Option<String> {
    value
        .as_array()?
        .iter()
        .find(|item| flag(item, "focused"))?["output"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub fn set_power(on: bool) -> Value {
    simple_action(if on { "dpms-on" } else { "dpms-off" })
}
