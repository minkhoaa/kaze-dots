use std::collections::BTreeMap;

use kaze_config::{
    config_types::{BarConfig, WidgetConfig},
    widget_setting_value::WidgetSettings,
};

use crate::bar_layout::ConfiguredBar;
use crate::widget::BarWidget;
use crate::widgets_rich::{create_plugin_widget, create_rich_widget};
use crate::widgets_shell::create_shell_widget;
use crate::widgets_system::create_system_widget;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginWidgetSpec {
    pub full_id: String,
    pub short_id: String,
    pub hover_highlight: bool,
    pub default_actions: Vec<(String, String)>,
    pub seeded_settings: WidgetSettings,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WidgetFactoryContext {
    pub clipboard_enabled: bool,
    pub screenshots_available: bool,
    pub lock_keys_available: bool,
    pub plugin_widgets: BTreeMap<String, PluginWidgetSpec>,
}

impl Default for WidgetFactoryContext {
    fn default() -> Self {
        Self {
            clipboard_enabled: true,
            screenshots_available: true,
            lock_keys_available: true,
            plugin_widgets: BTreeMap::new(),
        }
    }
}

pub fn create_widget(
    name: &str,
    bar: &BarConfig,
    widgets: &BTreeMap<String, WidgetConfig>,
) -> Option<Box<dyn BarWidget>> {
    create_widget_with_context(name, bar, widgets, &WidgetFactoryContext::default())
}

pub fn create_widget_with_context(
    name: &str,
    bar: &BarConfig,
    widgets: &BTreeMap<String, WidgetConfig>,
    context: &WidgetFactoryContext,
) -> Option<Box<dyn BarWidget>> {
    let config = widgets.get(name);
    let dynamic_status = matches!(name, "record" | "present" | "live_activity" | "timer");
    if !dynamic_status && config.is_some_and(|entry| !entry.get_bool("enabled", true)) {
        return None;
    }
    let widget_type = config
        .map(|entry| entry.r#type.as_str())
        .filter(|value| !value.is_empty())
        .unwrap_or(match name {
            "ws" => "workspaces",
            "vclock" | "hclock" | "island_clock" | "clock_minimal" => "clock",
            "net" => "network",
            "vol" => "volume",
            "bat" => "battery",
            "cc" => "control-center",
            "notif" => "notifications",
            "sys" => "sysmon",
            "kb" => "keyboard_layout",
            "bt" => "bluetooth",
            "pwr" => "power_profile",
            "display" | "record" | "present" | "mirror" | "vm" | "theme" => "custom_button",
            other => other,
        });
    match widget_type {
        "clipboard" if !context.clipboard_enabled => return None,
        "color_picker" | "screenshot" if !context.screenshots_available => return None,
        "lock_keys" if !context.lock_keys_available => return None,
        _ => {}
    }
    create_shell_widget(name, widget_type, bar, config)
        .or_else(|| create_system_widget(name, widget_type, bar, config))
        .or_else(|| create_rich_widget(name, widget_type, bar, config))
        .or_else(|| {
            let spec = context
                .plugin_widgets
                .get(widget_type)
                .or_else(|| context.plugin_widgets.get(name))?;
            Some(create_plugin_widget(name, spec, bar, config))
        })
}

pub fn expand_lane_tokens(names: &[String], bar: &BarConfig) -> Vec<String> {
    let mut expanded = Vec::new();
    for name in names {
        if let Some(group_id) = name.strip_prefix("group:") {
            if let Some(group) = bar
                .widget_capsule_groups
                .iter()
                .find(|entry| entry.id == group_id && entry.enabled)
            {
                expanded.extend(group.members.iter().cloned());
            }
        } else {
            expanded.push(name.clone());
        }
    }
    expanded
}

pub fn build_configured_bar(
    bar: &BarConfig,
    widgets: &BTreeMap<String, WidgetConfig>,
    width: u32,
    height: u32,
) -> ConfiguredBar {
    build_configured_bar_with_context(
        bar,
        widgets,
        width,
        height,
        &WidgetFactoryContext::default(),
    )
}

pub fn build_configured_bar_with_context(
    bar: &BarConfig,
    widgets: &BTreeMap<String, WidgetConfig>,
    width: u32,
    height: u32,
    context: &WidgetFactoryContext,
) -> ConfiguredBar {
    let build_lane = |names: &[String]| -> Vec<Box<dyn BarWidget>> {
        expand_lane_tokens(names, bar)
            .into_iter()
            .filter_map(|name| create_widget_with_context(&name, bar, widgets, context))
            .collect()
    };
    ConfiguredBar::new(
        bar.clone(),
        width,
        height,
        build_lane(&bar.start_widgets),
        build_lane(&bar.center_widgets),
        build_lane(&bar.end_widgets),
    )
    .with_widget_configs(widgets.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_config::config_types::Config;
    use kaze_theme::color::RgbaColor;
    use kaze_ui::ThemeStyle;

    #[test]
    fn default_config_builds_nonempty_lanes_and_renders() {
        let config = Config::default();
        let bar_cfg = config.bars.first().cloned().unwrap_or_default();
        let mut bar = build_configured_bar(&bar_cfg, &config.widgets, 1920, 38);
        assert!(!bar.start.is_empty());
        assert!(!bar.center.is_empty());
        assert!(!bar.end.is_empty());
        assert_eq!(bar.widget_configs, config.widgets);
        let style = ThemeStyle {
            surface: RgbaColor::rgb_hex(0x202020),
            surface_variant: RgbaColor::rgb_hex(0x303030),
            primary: RgbaColor::rgb_hex(0x6080ff),
            on_primary: RgbaColor::rgb_hex(0xffffff),
            text: RgbaColor::rgb_hex(0xffffff),
            muted: RgbaColor::rgb_hex(0xaaaaaa),
            outline: RgbaColor::rgb_hex(0x666666),
            danger: RgbaColor::rgb_hex(0xff0000),
            radius: 6.0,
            spacing: 6.0,
            elevation: 2.0,
            typography_scale: 1.0,
            resolved_palette: None,
        };
        let scene = bar.scene(&crate::widget::BarSnapshot::default(), &style);
        assert_eq!((scene.width, scene.height), (1920, 38));
    }

    #[test]
    fn short_widget_aliases_build_without_explicit_widget_type() {
        let bar_cfg = BarConfig {
            position: "left".into(),
            thickness: 42,
            start_widgets: vec!["launcher".into(), "ws".into()],
            center_widgets: vec!["vclock".into()],
            end_widgets: vec![
                "tray".into(),
                "display".into(),
                "net".into(),
                "vol".into(),
                "bat".into(),
                "notifications".into(),
                "control-center".into(),
                "session".into(),
            ],
            ..BarConfig::default()
        };
        let mut widgets = BTreeMap::new();
        widgets.insert("ws".into(), WidgetConfig::default());
        let bar = build_configured_bar(&bar_cfg, &widgets, 42, 1080);
        assert_eq!(bar.start.len(), 2);
        assert_eq!(bar.start[1].widget_type(), "workspaces");
        assert_eq!(bar.center.len(), 1);
        assert_eq!(bar.center[0].widget_type(), "clock");
        assert_eq!(bar.end.len(), 8);
    }
}
