use std::collections::BTreeMap;

use kaze_config::{
    color_spec::ColorSpec,
    config_types::{
        resolve_widget_bar_capsule_spec, BarConfig, WidgetBarCapsuleSpec, WidgetConfig,
    },
};

use crate::{
    widget_action::{WidgetAction, WidgetActionBindings},
    widget_gesture::Gesture,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GlyphPosition {
    #[default]
    Before,
    After,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommonWidgetOptions {
    pub glyph_position: GlyphPosition,
    pub show_icon: bool,
    pub show_label: bool,
    pub custom_label: Option<String>,
    pub color: Option<ColorSpec>,
    pub icon_color: Option<ColorSpec>,
    pub show_tooltip: bool,
    pub peek: bool,
    pub peek_delay_ms: u32,
    pub non_interactive: bool,
    pub capsule: WidgetBarCapsuleSpec,
}

impl Default for CommonWidgetOptions {
    fn default() -> Self {
        Self {
            glyph_position: GlyphPosition::Before,
            show_icon: true,
            show_label: true,
            custom_label: None,
            color: None,
            icon_color: None,
            show_tooltip: true,
            peek: false,
            peek_delay_ms: 0,
            non_interactive: false,
            capsule: WidgetBarCapsuleSpec::default(),
        }
    }
}

pub fn resolve_common_options(
    bar: &BarConfig,
    widget: Option<&WidgetConfig>,
) -> CommonWidgetOptions {
    let capsule = resolve_widget_bar_capsule_spec(bar, widget).unwrap_or_default();
    let mut options = CommonWidgetOptions {
        show_tooltip: bar.show_tooltip,
        capsule,
        ..CommonWidgetOptions::default()
    };
    let Some(config) = widget else { return options };
    options.glyph_position = match config.get_string("glyph_position", "before") {
        "after" => GlyphPosition::After,
        _ => GlyphPosition::Before,
    };
    options.show_icon = config.get_bool("show_icon", config.get_bool("show_glyph", true));
    options.show_label = config.get_bool("show_label", true);
    options.custom_label = match config.get_string("custom_label", "") {
        "" => None,
        label => Some(label.to_owned()),
    };
    options.color = config.get_optional_color_spec("color").ok().flatten();
    options.icon_color = config.get_optional_color_spec("icon_color").ok().flatten();
    options.show_tooltip = config.get_bool("show_tooltip", options.show_tooltip);
    options.peek = config.get_bool("peek", false);
    options.peek_delay_ms = config
        .get_double("peek_delay", 0.0)
        .clamp(0.0, f64::from(u32::MAX)) as u32;
    options.non_interactive = !config.get_bool("interactive", true);
    options
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkspaceSnapshot {
    pub id: i32,
    pub name: String,
    pub active: bool,
    pub occupied: bool,
    pub urgent: bool,
    pub alerted: bool,
    pub window_count: u32,
    pub monitor: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowSnapshot {
    pub id: String,
    pub title: String,
    pub app_id: String,
    pub workspace_id: i32,
    pub active: bool,
    pub urgent: bool,
    pub minimized: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayItemSnapshot {
    pub id: String,
    pub title: String,
    pub icon_name: String,
    pub tooltip: String,
    pub has_menu: bool,
    pub attention: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginWidgetSnapshot {
    pub icon: String,
    pub label: String,
    pub tooltip: String,
    pub active: bool,
    pub visible: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AbsorbedOsdSnapshot {
    pub kind: String,
    pub icon: String,
    pub label: String,
    pub value: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IslandActivityView {
    pub id: String,
    pub label: String,
    pub mode: String,
    pub detail: String,
    pub gif: bool,
    pub count: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BarSnapshot {
    pub windows_known: bool,
    pub workspaces: Vec<WorkspaceSnapshot>,
    pub windows: Vec<WindowSnapshot>,
    pub active_window_title: String,
    pub active_window_class: String,
    pub clock: String,
    pub clock_time_format: String,
    pub date: String,
    pub unix_seconds: i64,
    pub clock_utc_offset_secs: i64,
    pub cpu_percent: f32,
    pub ram_percent: f32,
    pub temp_celsius: Option<f32>,
    pub disk_percent: f32,
    pub gpu_percent: Option<f32>,
    pub net_rx_kbps: f32,
    pub net_tx_kbps: f32,
    pub net_rx_bps: Option<f64>,
    pub net_tx_bps: Option<f64>,
    pub volume_percent: u8,
    pub volume_muted: bool,
    pub mic_percent: u8,
    pub mic_muted: bool,
    pub brightness_percent: Option<u8>,
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
    pub battery_plugged: bool,
    pub battery_time_remaining: String,
    pub power_profile: String,
    pub network_connected: bool,
    pub network_kind: String,
    pub network_ssid: String,
    pub network_signal: u8,
    pub network_vpn: bool,
    pub network_status: String,
    pub bluetooth_adapter_present: bool,
    pub bluetooth_powered: bool,
    pub bluetooth_connected: bool,
    pub bluetooth_connected_count: u32,
    pub bluetooth_device_name: String,
    pub media_playing: bool,
    pub media_title: String,
    pub media_artist: String,
    pub media_player: String,
    pub media_bus_name: String,
    pub media_art_path: String,
    pub media_position_us: i64,
    pub media_length_us: i64,
    pub media_has_player: bool,
    pub audio_spectrum: Vec<f32>,
    pub tray_items: Vec<TrayItemSnapshot>,
    pub notification_count: u32,
    pub notification_unread_count: u32,
    pub notifications_panel_open: bool,
    pub do_not_disturb: bool,
    pub keyboard_layout: String,
    pub keyboard_layout_count: usize,
    pub keyboard_input_method: Option<String>,
    pub caps_lock: bool,
    pub num_lock: bool,
    pub scroll_lock: bool,
    pub privacy_mic: bool,
    pub privacy_camera: bool,
    pub privacy_screen: bool,
    pub privacy_mic_apps: Vec<String>,
    pub privacy_camera_apps: Vec<String>,
    pub privacy_screen_apps: Vec<String>,
    pub weather_temp: Option<String>,
    pub weather_icon: String,
    pub weather_desc: String,
    pub nightlight_active: bool,
    pub nightlight_forced: bool,
    pub caffeine_active: bool,
    pub idle_inhibited: bool,
    pub dark_mode: bool,
    pub clipboard_count: u32,
    pub wallpaper_name: String,
    pub plugin_outputs: BTreeMap<String, PluginWidgetSnapshot>,
    pub monitor_name: String,
    pub window_workspaces: BTreeMap<String, String>,
    pub taskbar_pinned_apps: Vec<String>,
    pub app_icon_paths: BTreeMap<String, String>,
    pub marquee_time_ms: u64,
    pub marquee_hover_time_ms: Option<u64>,
    pub passive_tray_ids: Vec<String>,
    pub vm_running_count: u32,
    pub vm_status_detail: String,
    pub display_status_mode: String,
    pub display_status_detail: String,
    pub island_activities: Vec<IslandActivityView>,
    pub recording_elapsed_secs: Option<u64>,
    pub timer_active: bool,
    pub timer_paused: bool,
    pub timer_remaining_secs: u64,
    pub timer_label: String,
    pub absorbed_osd: Option<AbsorbedOsdSnapshot>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WidgetSubItemKind {
    Workspace {
        id: i32,
        active: bool,
        occupied: bool,
        urgent: bool,
        alerted: bool,
    },
    Task {
        id: String,
        active: bool,
        urgent: bool,
    },
    Tray {
        id: String,
        has_menu: bool,
        attention: bool,
        prefer_native_icon: bool,
    },
    SpectrumBar {
        level: f32,
    },
    ProgressBar {
        fraction: f32,
        muted: bool,
    },
    LockKey {
        active: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct WidgetSubItem {
    pub id: String,
    pub icon: Option<String>,
    pub label: String,
    pub tooltip: String,
    pub kind: WidgetSubItemKind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WidgetView {
    pub visible: bool,
    pub icon: Option<String>,
    pub label: Option<String>,
    pub badge: Option<String>,
    pub tooltip: String,
    pub active: bool,
    pub urgent: bool,
    pub accent_override: Option<ColorSpec>,
    pub sub_items: Vec<WidgetSubItem>,
    pub expands_in_lane: bool,
    pub no_gap_around_me: bool,
    pub wants_hover_highlight: bool,
    pub click_through: bool,
    pub wants_second_ticks: bool,
    pub tooltip_second_ticks: bool,
    pub min_length: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BarEvent {
    WidgetAction {
        widget_name: String,
        action: WidgetAction,
        anchor_x: f32,
        anchor_y: f32,
    },
    SwitchWorkspace(i32),
    FocusWindow(String),
    CloseWindow(String),
    TrayActivate(String),
    TrayContextMenu {
        id: String,
        x: f32,
        y: f32,
    },
    ScreenshotMenu {
        x: f32,
        y: f32,
    },
    DeadZoneAction {
        action: WidgetAction,
        anchor_x: f32,
        anchor_y: f32,
    },
}

pub trait BarWidget: Send {
    fn config_name(&self) -> &str;
    fn widget_type(&self) -> &str;
    fn options(&self) -> &CommonWidgetOptions;
    fn bindings(&self) -> &WidgetActionBindings;
    fn view(&self, snapshot: &BarSnapshot) -> WidgetView;
    fn on_sub_item_gesture(
        &self,
        _sub_item_id: &str,
        _gesture: Gesture,
        _x: f32,
        _y: f32,
    ) -> Option<BarEvent> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_config::widget_setting_value::WidgetSettingValue;

    #[test]
    fn resolves_bar_and_widget_common_options() {
        let bar = BarConfig {
            show_tooltip: false,
            ..BarConfig::default()
        };
        let mut widget = WidgetConfig::default();
        widget.settings.insert(
            "glyph_position".into(),
            WidgetSettingValue::String("after".into()),
        );
        widget
            .settings
            .insert("show_icon".into(), WidgetSettingValue::Bool(false));
        widget.settings.insert(
            "custom_label".into(),
            WidgetSettingValue::String("Test".into()),
        );
        widget
            .settings
            .insert("peek".into(), WidgetSettingValue::Bool(true));
        widget
            .settings
            .insert("peek_delay".into(), WidgetSettingValue::Integer(250));
        widget
            .settings
            .insert("interactive".into(), WidgetSettingValue::Bool(false));
        let options = resolve_common_options(&bar, Some(&widget));
        assert_eq!(options.glyph_position, GlyphPosition::After);
        assert!(
            !options.show_icon && !options.show_tooltip && options.peek && options.non_interactive
        );
        assert_eq!(options.custom_label.as_deref(), Some("Test"));
        assert_eq!(options.peek_delay_ms, 250);
    }
}
