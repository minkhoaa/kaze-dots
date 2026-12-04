use std::collections::HashSet;

use toml::Value;

use crate::config_types::{is_valid_plugin_id, is_valid_plugin_source_name};

use super::config_fields::string_at;
use super::field::ANY_VALUE;
use super::{join_path, Diagnostics, Field};

const SOURCE: Field = Field::table(
    "",
    &[
        Field::string("name"),
        Field::choices("kind", &["git", "path"]),
        Field::string("location"),
        Field::bool("enabled"),
    ],
)
.checked(check_source);

pub(super) const PLUGINS: Field = Field::table(
    "plugins",
    &[
        Field::array("source", &SOURCE),
        Field::strings("enabled"),
        Field::choices("auto_update", &["all", "official", "none"]).hard(),
    ],
)
.checked(check_plugins);

const PLUGIN_TABLE: Field = Field::named_table("", &[], &ANY_VALUE);

pub(super) const PLUGIN_SETTINGS: Field = Field::named_table("plugin_settings", &[], &PLUGIN_TABLE);

fn check_source(value: &Value, path: &str, diag: &mut Diagnostics) {
    let Some(table) = value.as_table() else {
        return;
    };
    let name = string_at(table, "name");
    if !name.is_empty() && !is_valid_plugin_source_name(name) {
        diag.warn(
            join_path(path, "name"),
            "invalid plugin source name; use letters, digits, '.', '_' or '-', starting with a letter or digit",
        );
    }
}

fn check_plugins(value: &Value, path: &str, diag: &mut Diagnostics) {
    let Some(table) = value.as_table() else {
        return;
    };
    if let Some(enabled) = table.get("enabled").and_then(Value::as_array) {
        for entry in enabled {
            if let Some(id) = entry.as_str() {
                if !is_valid_plugin_id(id) {
                    diag.warn(
                        join_path(path, "enabled"),
                        format!("invalid plugin id \"{id}\"; expected author/plugin"),
                    );
                }
            }
        }
    }
    if let Some(sources) = table.get("source").and_then(Value::as_array) {
        let mut seen = HashSet::new();
        for entry in sources {
            let Some(source) = entry.as_table() else {
                continue;
            };
            let name = string_at(source, "name");
            if is_valid_plugin_source_name(name) && !seen.insert(name) {
                diag.error(
                    join_path(path, "source"),
                    format!("duplicate plugin source name \"{name}\"; source names must be unique"),
                );
            }
        }
    }
}
