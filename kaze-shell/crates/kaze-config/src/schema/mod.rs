mod bar;
mod config_fields;
mod control_center;
mod desktop;
mod diagnostics;
mod dock;
mod engine;
mod field;
mod notifications;
mod plugins;
pub mod ranges;
mod sections;
mod shell;
mod system;
mod theme;
mod widget_schema;

#[cfg(test)]
mod tests;

use toml::Value;

pub use diagnostics::{join_path, Diagnostic, Diagnostics, RecoveryScope, Severity, SourceOrigin};
pub use engine::{get, lookup, normalize, set, validate};
pub use field::{Field, Kind};
pub use ranges::Range;
pub use sections::is_known_root_key;
pub use widget_schema::{
    validate_widget_shape, validate_widget_value, WidgetSettingField, WidgetSettingSchema,
    WidgetSettingType,
};

pub fn validate_include_shape(value: &Value, diag: &mut Diagnostics) {
    engine::validate_value(
        &sections::INCLUDE,
        value,
        &mut String::from("include"),
        diag,
    );
}

pub fn is_known_config_path(path: &[&str]) -> bool {
    if path.first() == Some(&"desktop_widgets") {
        if path.len() == 2 && ["enabled", "schema_version", "widget_order"].contains(&path[1]) {
            return true;
        }
        if path.len() == 3
            && path[1] == "grid"
            && ["visible", "cell_size", "major_interval"].contains(&path[2])
        {
            return true;
        }
        if path.len() < 2 || path[1] != "widget" {
            return false;
        }
        if path.len() <= 3 {
            return true;
        }
        let widget_fields = [
            "id",
            "type",
            "output",
            "cx",
            "cy",
            "placement_width",
            "placement_height",
            "box_width",
            "box_height",
            "rotation",
            "flip_x",
            "flip_y",
            "enabled",
            "settings",
        ];
        if !widget_fields.contains(&path[3]) {
            return false;
        }
        return path.len() == 4 || path[3] == "settings";
    }
    let Some((&section, _)) = path.split_first() else {
        return false;
    };
    if section == "bar" && path.len() <= 2 {
        return true;
    }
    if section == "bar" && path.len() >= 3 && path[2] == "monitor" && path.len() <= 4 {
        return true;
    }
    if section == "plugin_settings" {
        return path.len() <= 3;
    }
    if path.len() < 2 {
        return false;
    }
    if lookup(path).is_some() {
        return true;
    }
    (2..path.len()).any(|end| lookup(&path[..end]).is_some_and(|field| !field.kind.accepts_table()))
}
