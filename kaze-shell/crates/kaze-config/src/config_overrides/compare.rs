use std::collections::BTreeMap;

use crate::config_types::{
    default_keybind_set, BarConfig, BarMonitorOverride, Config, ConfigChangeSet,
    DesktopWidgetState, DesktopWidgetsConfig, KeybindAction, KeybindsConfig,
    LockscreenWidgetsConfig, PluginsConfig, WidgetConfig,
};
use crate::widget_setting_value::WidgetSettingValue;

pub fn compute_config_change_set(prev: &Config, next: &Config) -> ConfigChangeSet {
    ConfigChangeSet {
        bars: !ordered_equal(&prev.bars, &next.bars, bars_equal),
        widgets: !map_equal(&prev.widgets, &next.widgets, widgets_equal),
        desktop_widgets: !desktop_widgets_equal(&prev.desktop_widgets, &next.desktop_widgets),
        lockscreen_widgets: !lockscreen_widgets_equal(
            &prev.lockscreen_widgets,
            &next.lockscreen_widgets,
        ),
        wallpaper: prev.wallpaper != next.wallpaper,
        backdrop: prev.backdrop != next.backdrop,
        lockscreen: prev.lockscreen != next.lockscreen,
        dock: prev.dock != next.dock,
        shell: prev.shell != next.shell,
        osd: prev.osd != next.osd,
        island: prev.island != next.island,
        notification: prev.notification != next.notification,
        weather: prev.weather != next.weather,
        calendar: prev.calendar != next.calendar,
        system: prev.system != next.system,
        audio: prev.audio != next.audio,
        brightness: prev.brightness != next.brightness,
        battery: prev.battery != next.battery,
        bluetooth: prev.bluetooth != next.bluetooth,
        keybinds: !keybinds_equal(&prev.keybinds, &next.keybinds),
        nightlight: prev.nightlight != next.nightlight,
        location: prev.location != next.location,
        idle: prev.idle != next.idle,
        hooks: prev.hooks != next.hooks,
        theme: prev.theme != next.theme,
        control_center: prev.control_center != next.control_center,
        plugins: !plugins_equal(&prev.plugins, &next.plugins),
        hot_corners: prev.hot_corners != next.hot_corners,
        storage: prev.storage != next.storage,
        accessibility: prev.accessibility != next.accessibility,
    }
}

pub(super) fn configs_equal(a: &Config, b: &Config) -> bool {
    let mut changes = compute_config_change_set(a, b);
    changes.storage = false;
    !changes.any()
}

fn ordered_equal<T>(a: &[T], b: &[T], equal: impl Fn(&T, &T) -> bool) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| equal(a, b))
}

fn map_equal<T>(
    a: &BTreeMap<String, T>,
    b: &BTreeMap<String, T>,
    equal: impl Fn(&T, &T) -> bool,
) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|((a_key, a_value), (b_key, b_value))| a_key == b_key && equal(a_value, b_value))
}

fn numeric_setting(value: &WidgetSettingValue) -> Option<f64> {
    match value {
        WidgetSettingValue::Integer(value) => Some(*value as f64),
        WidgetSettingValue::Float(value) => Some(*value),
        _ => None,
    }
}

fn settings_equal(a: &WidgetSettingValue, b: &WidgetSettingValue) -> bool {
    match (numeric_setting(a), numeric_setting(b)) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

pub(super) fn effective_settings_equal(
    a: Option<&WidgetSettingValue>,
    b: Option<&WidgetSettingValue>,
) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => match (numeric_setting(a), numeric_setting(b)) {
            (Some(a), Some(b)) => (a - b).abs() <= 1e-5,
            _ => a == b,
        },
        (None, None) => true,
        _ => false,
    }
}

fn plugins_equal(a: &PluginsConfig, b: &PluginsConfig) -> bool {
    a.sources == b.sources
        && a.enabled == b.enabled
        && a.auto_update == b.auto_update
        && map_equal(&a.plugin_settings, &b.plugin_settings, |a, b| {
            map_equal(a, b, settings_equal)
        })
}

fn widgets_equal(a: &WidgetConfig, b: &WidgetConfig) -> bool {
    a.r#type == b.r#type
        && a.tables == b.tables
        && map_equal(&a.settings, &b.settings, settings_equal)
}

fn desktop_widget_equal(a: &DesktopWidgetState, b: &DesktopWidgetState) -> bool {
    a.id == b.id
        && a.r#type == b.r#type
        && a.output_name == b.output_name
        && a.cx == b.cx
        && a.cy == b.cy
        && a.placement_width == b.placement_width
        && a.placement_height == b.placement_height
        && a.box_width == b.box_width
        && a.box_height == b.box_height
        && a.rotation_rad == b.rotation_rad
        && a.flip_x == b.flip_x
        && a.flip_y == b.flip_y
        && a.enabled == b.enabled
        && map_equal(&a.settings, &b.settings, settings_equal)
}

fn desktop_widgets_equal(a: &DesktopWidgetsConfig, b: &DesktopWidgetsConfig) -> bool {
    a.enabled == b.enabled
        && a.schema_version == b.schema_version
        && a.grid == b.grid
        && ordered_equal(&a.widgets, &b.widgets, desktop_widget_equal)
}

fn lockscreen_widgets_equal(a: &LockscreenWidgetsConfig, b: &LockscreenWidgetsConfig) -> bool {
    a.enabled == b.enabled
        && a.schema_version == b.schema_version
        && a.grid == b.grid
        && ordered_equal(&a.widgets, &b.widgets, desktop_widget_equal)
}

fn keybinds_equal(a: &KeybindsConfig, b: &KeybindsConfig) -> bool {
    macro_rules! keybinds {
        ($($field:ident => $action:ident),+ $(,)?) => {
            true $(&& (a.$field == b.$field
                || (a.$field.is_empty() && b.$field == default_keybind_set(KeybindAction::$action))
                || (b.$field.is_empty() && a.$field == default_keybind_set(KeybindAction::$action))))+
        };
    }

    keybinds!(
        validate => Validate,
        cancel => Cancel,
        left => Left,
        right => Right,
        up => Up,
        down => Down,
        tab_next => TabNext,
        tab_previous => TabPrevious,
        category_next => CategoryNext,
        category_previous => CategoryPrevious,
        delete_entry => Delete,
        copy => Copy,
        save => Save,
        select_all => SelectAll,
    )
}

fn bar_bases_equal(a: &BarConfig, b: &BarConfig) -> bool {
    macro_rules! fields {
        ($($field:ident),+ $(,)?) => {{
            let BarConfig { $($field,)+ monitor_overrides: _ } = a;
            true $(&& $field == &b.$field)+
        }};
    }

    fields!(
        actions,
        name,
        position,
        enabled,
        auto_hide,
        auto_hide_delay_ms,
        smart_auto_hide,
        auto_hide_reserve_space,
        show_on_workspace_switch,
        reserve_space,
        layer,
        thickness,
        background_opacity,
        compositor_blur,
        border,
        border_width,
        radius,
        radius_top_left,
        radius_top_right,
        radius_bottom_left,
        radius_bottom_right,
        concave_edge_corners,
        margin_ends,
        margin_edge,
        margin_opposite_edge,
        padding,
        widget_spacing,
        shadow,
        contact_shadow,
        panel_overlap,
        capsule_thickness,
        scale,
        font_scale,
        font_weight,
        font_family,
        start_widgets,
        center_widgets,
        end_widgets,
        widget_capsule_default,
        widget_capsule_fill,
        widget_capsule_foreground,
        widget_color,
        widget_icon_color,
        widget_capsule_groups,
        widget_capsule_padding,
        widget_capsule_radius,
        widget_capsule_opacity,
        widget_capsule_border,
        widget_capsule_border_width,
        hover_highlight,
        show_tooltip,
        dead_zone,
    )
}

fn bars_equal(a: &BarConfig, b: &BarConfig) -> bool {
    bar_bases_equal(a, b)
        && ordered_equal(&a.monitor_overrides, &b.monitor_overrides, |left, right| {
            bar_monitors_equal(a, left, right)
        })
}

fn bar_monitors_equal(base: &BarConfig, a: &BarMonitorOverride, b: &BarMonitorOverride) -> bool {
    macro_rules! inherited {
        ($($field:ident),+ $(,)?) => {
            true $(&& a.$field.as_ref().unwrap_or(&base.$field)
                == b.$field.as_ref().unwrap_or(&base.$field))+
        };
    }
    macro_rules! optional {
        ($($field:ident),+ $(,)?) => {
            true $(&& a.$field.as_ref().or(base.$field.as_ref())
                == b.$field.as_ref().or(base.$field.as_ref()))+
        };
    }
    macro_rules! corners {
        ($($field:ident),+ $(,)?) => {
            true $(&& a.$field.or(a.radius).unwrap_or(base.$field)
                == b.$field.or(b.radius).unwrap_or(base.$field))+
        };
    }

    let border = |value: &BarMonitorOverride| {
        if value.widget_capsule_border.is_specified() {
            value.widget_capsule_border
        } else {
            base.widget_capsule_border
        }
    };
    let padding = |value: Option<f64>| {
        value.map_or(base.widget_capsule_padding, |value| {
            (value as f32).clamp(0.0, 48.0)
        })
    };
    let radius = |value: Option<f64>| {
        value
            .map(|value| value.clamp(0.0, 80.0))
            .or(base.widget_capsule_radius)
    };
    let opacity = |value: Option<f64>| {
        value.map_or(base.widget_capsule_opacity, |value| {
            (value as f32).clamp(0.0, 1.0)
        })
    };
    let border_width = |value: Option<f32>| {
        value.map_or(base.widget_capsule_border_width, |value| {
            value.clamp(0.0, 8.0)
        })
    };

    a.r#match == b.r#match
        && inherited!(
            position,
            enabled,
            auto_hide,
            auto_hide_delay_ms,
            smart_auto_hide,
            auto_hide_reserve_space,
            show_on_workspace_switch,
            reserve_space,
            thickness,
            background_opacity,
            compositor_blur,
            border,
            border_width,
            radius,
            concave_edge_corners,
            margin_ends,
            margin_edge,
            margin_opposite_edge,
            padding,
            widget_spacing,
            shadow,
            contact_shadow,
            panel_overlap,
            capsule_thickness,
            start_widgets,
            center_widgets,
            end_widgets,
            scale,
            font_scale,
            widget_capsule_default,
            widget_capsule_fill,
            widget_capsule_groups,
            hover_highlight,
            show_tooltip,
        )
        && optional!(
            font_family,
            widget_capsule_foreground,
            widget_color,
            widget_icon_color,
        )
        && corners!(
            radius_top_left,
            radius_top_right,
            radius_bottom_left,
            radius_bottom_right
        )
        && border(a) == border(b)
        && padding(a.widget_capsule_padding) == padding(b.widget_capsule_padding)
        && radius(a.widget_capsule_radius) == radius(b.widget_capsule_radius)
        && opacity(a.widget_capsule_opacity) == opacity(b.widget_capsule_opacity)
        && border_width(a.widget_capsule_border_width)
            == border_width(b.widget_capsule_border_width)
        && a.dead_zone
            .actions
            .as_ref()
            .unwrap_or(&base.dead_zone.actions)
            == b.dead_zone
                .actions
                .as_ref()
                .unwrap_or(&base.dead_zone.actions)
        && a.dead_zone
            .click_through
            .unwrap_or(base.dead_zone.click_through)
            == b.dead_zone
                .click_through
                .unwrap_or(base.dead_zone.click_through)
}
