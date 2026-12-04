use crate::plugin_manifest::{ManifestField, ManifestFieldType, PluginEntry, PluginEntryKind};
use kaze_config::widget_setting_value::{WidgetSettingValue, WidgetSettings};

pub const PANEL_POSITIONS: &[&str] = &[
    "auto",
    "center",
    "top_left",
    "top_center",
    "top_right",
    "center_left",
    "center_right",
    "bottom_left",
    "bottom_center",
    "bottom_right",
];
pub const PANEL_LAYERS: &[&str] = &["follow", "top", "overlay"];
pub const PANEL_FOCUS_MODES: &[&str] = &["on_demand", "exclusive", "none"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginPanelShellConfig {
    pub placement: String,
    pub position: String,
    pub open_near_click: bool,
    pub layer: String,
}

impl Default for PluginPanelShellConfig {
    fn default() -> Self {
        Self {
            placement: "floating".into(),
            position: "auto".into(),
            open_near_click: false,
            layer: "follow".into(),
        }
    }
}

pub fn panel_shell_setting_key(id: &str, suffix: &str) -> String {
    format!("{id}_{suffix}")
}

pub fn is_panel_shell_setting_key(id: &str, key: &str) -> bool {
    key.strip_prefix(id).is_some_and(|suffix| {
        matches!(
            suffix,
            "_placement" | "_position" | "_layer" | "_open_near_click"
        )
    })
}

pub fn inject_standard_panel_shell_settings(entry: &mut PluginEntry) {
    if entry.kind != PluginEntryKind::Panel {
        return;
    }
    for (suffix, kind, default) in [
        (
            "placement",
            ManifestFieldType::Select,
            WidgetSettingValue::String(entry.panel.shell.placement.clone()),
        ),
        (
            "position",
            ManifestFieldType::Select,
            WidgetSettingValue::String(entry.panel.shell.position.clone()),
        ),
        (
            "layer",
            ManifestFieldType::Select,
            WidgetSettingValue::String(entry.panel.shell.layer.clone()),
        ),
        (
            "open_near_click",
            ManifestFieldType::Bool,
            WidgetSettingValue::Bool(entry.panel.shell.open_near_click),
        ),
    ] {
        if entry.panel.persistent && matches!(suffix, "placement" | "open_near_click") {
            continue;
        }
        let key = panel_shell_setting_key(&entry.id, suffix);
        if !entry.settings.iter().any(|field| field.key == key) {
            entry.settings.push(ManifestField {
                key,
                kind,
                default,
                ..ManifestField::default()
            });
        }
    }
}

pub fn resolve_plugin_panel_shell_config(
    entry: &PluginEntry,
    settings: &WidgetSettings,
) -> PluginPanelShellConfig {
    let defaults = &entry.panel.shell;
    let get = |key| settings.get(&panel_shell_setting_key(&entry.id, key));
    let string = |key, options: &[&str], fallback: &str| {
        get(key)
            .and_then(WidgetSettingValue::as_str)
            .filter(|s| options.contains(s))
            .unwrap_or(fallback)
            .to_owned()
    };
    PluginPanelShellConfig {
        placement: if entry.panel.persistent {
            "floating".into()
        } else {
            string("placement", &["attached", "floating"], &defaults.placement)
        },
        position: string("position", PANEL_POSITIONS, &defaults.position),
        layer: string("layer", PANEL_LAYERS, &defaults.layer),
        open_near_click: !entry.panel.persistent
            && get("open_near_click")
                .and_then(|v| match v {
                    WidgetSettingValue::Integer(n) => Some(*n != 0),
                    _ => v.as_bool(),
                })
                .unwrap_or(defaults.open_near_click),
    }
}
