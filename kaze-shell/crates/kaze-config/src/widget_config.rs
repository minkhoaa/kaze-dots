use std::collections::BTreeMap;

use serde::{ser::SerializeMap, Deserialize, Deserializer, Serialize, Serializer};

use crate::{
    color_spec::{ColorSpec, InvalidColorSpec},
    config_types::Config,
    toml_util::{Table, Value},
    widget_setting_value::{
        read_widget_setting_value, WidgetSettingStringMap, WidgetSettingValue, WidgetSettings,
    },
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WidgetConfig {
    pub r#type: String,
    pub settings: WidgetSettings,
    pub tables: BTreeMap<String, WidgetSettingStringMap>,
}

impl WidgetConfig {
    pub fn find_setting(&self, key: &str) -> Option<&WidgetSettingValue> {
        self.settings.get(key)
    }

    pub fn has_setting(&self, key: &str) -> bool {
        self.settings.contains_key(key)
    }

    pub fn get_string<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        self.find_setting(key)
            .and_then(WidgetSettingValue::as_str)
            .unwrap_or(fallback)
    }

    pub fn get_double(&self, key: &str, fallback: f64) -> f64 {
        self.find_setting(key)
            .and_then(WidgetSettingValue::as_f64)
            .unwrap_or(fallback)
    }

    pub fn get_bool(&self, key: &str, fallback: bool) -> bool {
        self.find_setting(key)
            .and_then(WidgetSettingValue::as_bool)
            .unwrap_or(fallback)
    }

    pub fn get_color_spec(
        &self,
        key: &str,
        fallback: ColorSpec,
    ) -> Result<ColorSpec, InvalidColorSpec> {
        match self.find_setting(key) {
            Some(value) => Ok(value.as_color_spec()?.unwrap_or(fallback)),
            None => Ok(fallback),
        }
    }

    pub fn get_optional_color_spec(
        &self,
        key: &str,
    ) -> Result<Option<ColorSpec>, InvalidColorSpec> {
        self.find_setting(key)
            .and_then(WidgetSettingValue::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::parse)
            .transpose()
    }
}

impl Serialize for WidgetConfig {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        if !self.r#type.is_empty() {
            map.serialize_entry("type", &self.r#type)?;
        }
        for (key, value) in &self.settings {
            if key != "type" && !self.tables.contains_key(key) {
                map.serialize_entry(key, value)?;
            }
        }
        for (key, value) in &self.tables {
            if key != "type" {
                map.serialize_entry(key, value)?;
            }
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for WidgetConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(read_widget_config(
            "",
            &Table::deserialize(deserializer)?,
            None,
        ))
    }
}

pub fn builtin_widget_type(name: &str) -> &str {
    match name {
        "cpu" | "temp" | "ram" | "network_tx" | "network_rx" => "sysmon",
        "output_volume" | "input_volume" => "volume",
        "date" => "clock",
        _ => name,
    }
}

pub fn builtin_widgets() -> BTreeMap<String, WidgetConfig> {
    use WidgetSettingValue::{Bool, Integer};

    fn text(value: &str) -> WidgetSettingValue {
        WidgetSettingValue::String(value.to_owned())
    }

    fn insert<const N: usize>(
        widgets: &mut BTreeMap<String, WidgetConfig>,
        name: &str,
        widget_type: &str,
        settings: [(&str, WidgetSettingValue); N],
    ) {
        widgets
            .entry(name.to_owned())
            .or_insert_with(|| WidgetConfig {
                r#type: widget_type.to_owned(),
                settings: settings
                    .into_iter()
                    .map(|(key, value)| (key.to_owned(), value))
                    .collect(),
                tables: BTreeMap::new(),
            });
    }

    let mut widgets = BTreeMap::new();
    for (name, stat) in [
        ("cpu", "cpu_usage"),
        ("temp", "cpu_temp"),
        ("ram", "ram_used"),
        ("network_tx", "net_tx"),
        ("network_rx", "net_rx"),
    ] {
        insert(&mut widgets, name, "sysmon", [("stat", text(stat))]);
    }
    for (name, device) in [("output_volume", "output"), ("input_volume", "input")] {
        insert(&mut widgets, name, "volume", [("device", text(device))]);
    }
    insert(
        &mut widgets,
        "date",
        "clock",
        [("format", text("{:%a %d %b}"))],
    );
    insert(
        &mut widgets,
        "active_window",
        "active_window",
        [
            ("max_length", Integer(260)),
            ("min_length", Integer(80)),
            ("icon_size", Integer(16)),
            ("title_scroll", text("none")),
        ],
    );
    insert(
        &mut widgets,
        "media",
        "media",
        [
            ("max_length", Integer(220)),
            ("min_length", Integer(80)),
            ("art_size", Integer(16)),
            ("title_scroll", text("none")),
        ],
    );
    insert(
        &mut widgets,
        "keyboard_layout",
        "keyboard_layout",
        [("hide_when_single_layout", Bool(false))],
    );
    insert(
        &mut widgets,
        "lock_keys",
        "lock_keys",
        [
            ("show_caps_lock", Bool(true)),
            ("show_num_lock", Bool(true)),
            ("show_scroll_lock", Bool(false)),
            ("hide_when_off", Bool(false)),
            ("display", text("short")),
        ],
    );
    insert(
        &mut widgets,
        "spacer",
        "spacer",
        [("interactive", Bool(false))],
    );
    widgets
}

pub fn seed_builtin_widgets(config: &mut Config) {
    for (name, widget) in builtin_widgets() {
        config.widgets.entry(name).or_insert(widget);
    }
}

pub fn read_bar_widget_config(name: &str, table: &Table, config: &Config) -> WidgetConfig {
    read_widget_config(name, table, config.widgets.get(name))
}

fn read_widget_config(name: &str, table: &Table, base: Option<&WidgetConfig>) -> WidgetConfig {
    let explicit_type = table.get("type").and_then(Value::as_str);
    let mut widget = match base {
        Some(widget) if explicit_type.is_none_or(|kind| kind == widget.r#type) => widget.clone(),
        _ => WidgetConfig {
            r#type: explicit_type.unwrap_or(name).to_owned(),
            ..WidgetConfig::default()
        },
    };
    for (key, value) in table {
        if key == "type" {
            continue;
        }
        match value {
            Value::Table(values) => {
                let strings = values
                    .iter()
                    .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                    .collect();
                widget.tables.insert(key.clone(), strings);
            }
            value => {
                if let Some(parsed) = read_widget_setting_value(value) {
                    widget.settings.insert(key.clone(), parsed);
                }
            }
        }
    }
    widget
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_a_builtin_widget_type_discards_its_inherited_settings(
    ) -> Result<(), toml::de::Error> {
        let config = Config::default();
        let same: Table = "enabled = false\n[actions]\nclick = 'toggle'\nignored = 1".parse()?;
        let changed: Table = "type = 'clock'".parse()?;
        let cpu = read_bar_widget_config("cpu", &same, &config);
        assert_eq!(cpu.r#type, "sysmon");
        assert_eq!(cpu.get_string("stat", ""), "cpu_usage");
        assert_eq!(
            cpu.tables["actions"].get("click").map(String::as_str),
            Some("toggle")
        );
        assert!(!cpu.tables["actions"].contains_key("ignored"));
        let clock = read_bar_widget_config("cpu", &changed, &config);
        assert_eq!(clock.r#type, "clock");
        assert!(!clock.has_setting("stat"));
        Ok(())
    }
}
