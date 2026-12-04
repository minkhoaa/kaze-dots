use toml::{Table, Value};

use crate::color_spec::color_spec_to_config_string;
use crate::config_types::{
    BarCapsuleGroupStyle, ConfigOverrideValue, DesktopWidgetState, DesktopWidgetsGridState,
    IdleBehaviorConfig, NotificationFilterConfig, PluginSourceConfig, SessionPanelActionConfig,
};
use crate::widget_setting_value::WidgetSettingValue;

use super::ensure_path;

pub(super) fn strings<'a>(values: impl IntoIterator<Item = &'a str>) -> Value {
    Value::Array(values.into_iter().map(Value::from).collect())
}

pub(super) fn plugin_source(source: &PluginSourceConfig) -> Value {
    let mut table = Table::from_iter([
        ("name".into(), source.name.as_str().into()),
        ("kind".into(), source.kind.as_str().into()),
        ("location".into(), source.location.as_str().into()),
    ]);
    if !source.enabled {
        table.insert("enabled".into(), false.into());
    }
    Value::Table(table)
}

pub(super) fn capsule_groups<'a>(
    groups: impl IntoIterator<Item = &'a BarCapsuleGroupStyle>,
) -> Value {
    Value::Array(
        groups
            .into_iter()
            .filter(|group| !group.id.is_empty())
            .map(|group| {
                let mut table = Table::from_iter([
                    ("id".into(), group.id.as_str().into()),
                    ("enabled".into(), group.enabled.into()),
                    (
                        "members".into(),
                        strings(group.members.iter().map(String::as_str)),
                    ),
                    (
                        "fill".into(),
                        color_spec_to_config_string(&group.fill).into(),
                    ),
                    ("border_width".into(), f64::from(group.border_width).into()),
                    ("padding".into(), f64::from(group.padding).into()),
                    ("opacity".into(), f64::from(group.opacity).into()),
                    ("accordion".into(), group.accordion.into()),
                    (
                        "accordion_direction".into(),
                        group.accordion_direction.as_str().into(),
                    ),
                ]);
                if group.border.is_specified() {
                    let color = group
                        .border
                        .color()
                        .map_or_else(String::new, |color| color_spec_to_config_string(&color));
                    table.insert("border".into(), color.into());
                }
                if let Some(color) = &group.foreground {
                    table.insert(
                        "foreground".into(),
                        color_spec_to_config_string(color).into(),
                    );
                }
                if let Some(radius) = group.radius {
                    table.insert("radius".into(), f64::from(radius).into());
                }
                for (key, value) in [
                    ("accordion_duration", group.accordion_duration_ms),
                    ("accordion_delay_ms", group.accordion_delay_ms),
                    ("widget_spacing", group.widget_spacing),
                ] {
                    if let Some(value) = value {
                        table.insert(key.into(), i64::from(value).into());
                    }
                }
                Value::Table(table)
            })
            .collect(),
    )
}

fn session_action(item: &SessionPanelActionConfig) -> Value {
    let mut table = Table::from_iter([
        ("action".into(), item.action.as_str().into()),
        ("enabled".into(), item.enabled.into()),
        ("variant".into(), item.variant.as_str().into()),
        ("countdown_seconds".into(), item.countdown_seconds.into()),
    ]);
    for (key, value) in [
        ("command", &item.command),
        ("label", &item.label),
        ("glyph", &item.glyph),
    ] {
        if let Some(value) = value.as_deref().filter(|text| !text.is_empty()) {
            table.insert(key.into(), value.into());
        }
    }
    for (key, value) in [
        ("shortcut", &item.shortcut),
        ("lockscreen_shortcut", &item.lockscreen_shortcut),
    ] {
        if let Some(value) = value {
            table.insert(key.into(), value.to_string().into());
        }
    }
    Value::Table(table)
}

fn idle_behavior(item: &IdleBehaviorConfig) -> Value {
    let mut table = Table::from_iter([
        ("enabled".into(), item.enabled.into()),
        ("timeout".into(), item.timeout_seconds.into()),
    ]);
    if item.locked_timeout_seconds > 0.0 {
        table.insert("locked_timeout".into(), item.locked_timeout_seconds.into());
    }
    for (key, value) in [
        ("action", &item.action),
        ("command", &item.command),
        ("resume_command", &item.resume_command),
    ] {
        if !value.is_empty() {
            table.insert(key.into(), value.as_str().into());
        }
    }
    if item.action == "suspend" && !item.lock_before_suspend {
        table.insert("lock_before_suspend".into(), false.into());
    }
    Value::Table(table)
}

fn notification_filter(item: &NotificationFilterConfig) -> Value {
    let mut table = Table::from_iter([
        ("enabled".into(), item.enabled.into()),
        ("show_toast".into(), item.show_toast.into()),
        ("save_history".into(), item.save_history.into()),
        ("play_sound".into(), item.play_sound.into()),
        ("bypass_dnd".into(), item.bypass_dnd.into()),
        ("allow_permanent".into(), item.allow_permanent.into()),
    ]);
    for (key, value) in [
        ("match", &item.r#match),
        ("match_content", &item.match_content),
    ] {
        if !value.is_empty() {
            table.insert(key.into(), value.as_str().into());
        }
    }
    if let Some(duration) = item.override_duration {
        table.insert("override_duration".into(), i64::from(duration).into());
    }
    if !item.allowed_urgencies.is_empty() {
        table.insert(
            "allowed_urgencies".into(),
            strings(item.allowed_urgencies.iter().map(String::as_str)),
        );
    }
    Value::Table(table)
}

pub(super) struct EncodedValue {
    value: Value,
    order: Option<(&'static str, Value)>,
}

impl EncodedValue {
    pub(super) fn plain(value: Value) -> Self {
        Self { value, order: None }
    }

    pub(super) fn from_typed(path: &[&str], value: &ConfigOverrideValue) -> Self {
        let value = match value {
            ConfigOverrideValue::Bool(value) => (*value).into(),
            ConfigOverrideValue::Integer(value) => (*value).into(),
            ConfigOverrideValue::Float(value) => (*value).into(),
            ConfigOverrideValue::String(value) => value.as_str().into(),
            ConfigOverrideValue::Strings(values) => strings(values.iter().map(String::as_str)),
            ConfigOverrideValue::Shortcuts(values) => Value::Array(
                values
                    .iter()
                    .filter(|item| !item.r#type.is_empty())
                    .map(|item| {
                        Value::Table(Table::from_iter([(
                            "type".into(),
                            item.r#type.as_str().into(),
                        )]))
                    })
                    .collect(),
            ),
            ConfigOverrideValue::SessionActions(values) => Value::Array(
                values
                    .iter()
                    .filter(|item| !item.action.is_empty())
                    .map(session_action)
                    .collect(),
            ),
            ConfigOverrideValue::IdleBehaviors(values) => {
                let order_key = (path.last() == Some(&"behavior")).then_some("behavior_order");
                return Self::ordered(
                    order_key,
                    values.iter().map(|item| (&item.name, item)),
                    idle_behavior,
                );
            }
            ConfigOverrideValue::NotificationFilters(values) => {
                let order_key = (path.last() == Some(&"filter")).then_some("filter_order");
                return Self::ordered(
                    order_key,
                    values.iter().map(|item| (&item.name, item)),
                    notification_filter,
                );
            }
            ConfigOverrideValue::KeyChords(values) => Value::Array(
                values
                    .iter()
                    .map(ToString::to_string)
                    .filter(|chord| !chord.is_empty())
                    .map(Value::String)
                    .collect(),
            ),
            ConfigOverrideValue::CapsuleGroups(values) => capsule_groups(values),
        };
        Self::plain(value)
    }

    fn ordered<'a, T: 'a>(
        order_key: Option<&'static str>,
        entries: impl IntoIterator<Item = (&'a String, &'a T)>,
        encode: impl Fn(&T) -> Value,
    ) -> Self {
        let mut order = Vec::new();
        let mut table = Table::new();
        for (name, item) in entries.into_iter().filter(|(name, _)| !name.is_empty()) {
            if order_key.is_some() {
                order.push(Value::String(name.clone()));
            }
            table.insert(name.clone(), encode(item));
        }
        Self {
            value: Value::Table(table),
            order: order_key.map(|key| (key, Value::Array(order))),
        }
    }

    pub(super) fn insert(self, table: &mut Table, path: &[&str]) -> Result<(), String> {
        let (&key, parent) = path.split_last().ok_or("invalid empty setting path")?;
        let table = ensure_path(table, parent);
        table.insert(key.into(), self.value);
        if let Some((key, value)) = self.order {
            table.insert(key.into(), value);
        }
        Ok(())
    }
}

pub(super) fn widgets_placement(
    table: &mut Table,
    grid: &DesktopWidgetsGridState,
    widgets: &[DesktopWidgetState],
) {
    let grid = Table::from_iter([
        ("visible".into(), grid.visible.into()),
        ("cell_size".into(), i64::from(grid.cell_size).into()),
        (
            "major_interval".into(),
            i64::from(grid.major_interval).into(),
        ),
    ]);
    let mut placements = Table::new();
    let mut order = Vec::new();
    for widget in widgets
        .iter()
        .filter(|widget| !widget.id.is_empty() && !widget.r#type.is_empty())
    {
        placements.insert(widget.id.clone(), Value::Table(widget_placement(widget)));
        order.push(Value::String(widget.id.clone()));
    }
    table.insert("grid".into(), Value::Table(grid));
    table.insert("widget".into(), Value::Table(placements));
    table.insert("widget_order".into(), Value::Array(order));
}

fn widget_placement(widget: &DesktopWidgetState) -> Table {
    let mut table = Table::from_iter([
        ("type".into(), widget.r#type.as_str().into()),
        ("output".into(), widget.output_name.as_str().into()),
        ("cx".into(), f64::from(widget.cx).into()),
        ("cy".into(), f64::from(widget.cy).into()),
        (
            "placement_width".into(),
            f64::from(widget.placement_width).into(),
        ),
        (
            "placement_height".into(),
            f64::from(widget.placement_height).into(),
        ),
        ("box_width".into(), f64::from(widget.box_width).into()),
        ("box_height".into(), f64::from(widget.box_height).into()),
        ("rotation".into(), f64::from(widget.rotation_rad).into()),
    ]);
    for (key, value, default) in [
        ("flip_x", widget.flip_x, false),
        ("flip_y", widget.flip_y, false),
        ("enabled", widget.enabled, true),
    ] {
        if value != default {
            table.insert(key.into(), value.into());
        }
    }
    if !widget.settings.is_empty() {
        table.insert(
            "settings".into(),
            Value::Table(
                widget
                    .settings
                    .iter()
                    .map(|(key, value)| (key.clone(), widget_value(value)))
                    .collect(),
            ),
        );
    }
    table
}

fn widget_value(value: &WidgetSettingValue) -> Value {
    match value {
        WidgetSettingValue::Bool(value) => (*value).into(),
        WidgetSettingValue::Integer(value) => (*value).into(),
        WidgetSettingValue::Float(value) => (*value).into(),
        WidgetSettingValue::String(value) => value.as_str().into(),
        WidgetSettingValue::Strings(values) => strings(values.iter().map(String::as_str)),
        WidgetSettingValue::StringMap(values) => Value::Table(
            values
                .iter()
                .map(|(key, value)| (key.clone(), value.as_str().into()))
                .collect(),
        ),
    }
}
