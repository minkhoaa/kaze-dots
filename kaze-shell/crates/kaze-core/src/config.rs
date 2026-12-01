use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::design::{DesignOverrides, RadiusTokens};
use crate::layout::{xdg_state_home, LayoutPreset};
use crate::state::ThemeMode;
use crate::surface::Color;

mod settings;
pub use settings::{SettingEdit, SettingsUndo};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BarPosition {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
}

impl BarPosition {
    pub fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub mode: ThemeMode,
    pub palette: String,
    pub palettes_dir: Option<PathBuf>,
    pub font: String,
    pub clock_font: String,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Dark,
            palette: "Kanagawa".to_string(),
            palettes_dir: None,
            font: "Rubik".to_string(),
            clock_font: "Rubik".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BarLayerMode {
    Top,
    Overlay,
    #[default]
    Auto,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarInstanceConfig {
    pub id: String,
    pub enabled: bool,
    pub position: BarPosition,
    pub monitor: String,
    pub layer: BarLayerMode,
    pub section_mode: String,
    pub island_mode: bool,
    pub thickness: u32,
    pub length: u32,
    pub margin_edge: i32,
    pub margin_ends: i32,
    pub corner_radius: f32,
    pub border_width: f32,
    pub background_opacity: f32,
    pub exclusive: bool,
    pub start_slots: Vec<String>,
    pub center_slots: Vec<String>,
    pub end_slots: Vec<String>,
}

impl Default for BarInstanceConfig {
    fn default() -> Self {
        Self {
            id: "main".to_string(),
            enabled: true,
            position: BarPosition::Left,
            monitor: String::new(),
            layer: BarLayerMode::Auto,
            section_mode: "solid".to_string(),
            island_mode: false,
            thickness: 42,
            length: 0,
            margin_edge: 8,
            margin_ends: 8,
            corner_radius: 0.0,
            border_width: 2.0,
            background_opacity: 0.94,
            exclusive: true,
            start_slots: Vec::new(),
            center_slots: Vec::new(),
            end_slots: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BarMonitorOverride {
    pub enabled: Option<bool>,
    pub position: Option<BarPosition>,
    pub thickness: Option<u32>,
    pub length: Option<u32>,
    pub margin_edge: Option<i32>,
    pub margin_ends: Option<i32>,
    pub corner_radius: Option<f32>,
    pub exclusive: Option<bool>,
    pub layer: Option<BarLayerMode>,
    pub section_mode: Option<String>,
    pub start_slots: Option<Vec<String>>,
    pub center_slots: Option<Vec<String>>,
    pub end_slots: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WidgetInstanceConfig {
    #[serde(rename = "type")]
    pub widget_type: String,
    pub label: String,
    pub icon: String,
    pub format: String,
    pub timezone: String,
    pub peek: bool,
    pub visualizer_style: String,
    pub sysmon_metric: String,
    pub group_by_workspace: bool,
    pub exec: String,
    pub exec_interval_secs: u64,
    pub on_left_click: String,
    pub on_right_click: String,
    pub on_middle_click: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarConfig {
    pub enabled: bool,
    pub position: BarPosition,
    pub layer: BarLayerMode,
    /// `"solid"` (continuous bar), `"island"` / `"pills"` (click-through gaps between clusters).
    pub section_mode: String,
    /// When `true`, renders a floating island pill (`kaze-island` namespace) with explicit `length`.
    pub island_mode: bool,
    pub thickness: u32,
    /// Length along the main axis (`0` spans the full output edge; `> 0` centers a floating pill).
    pub length: u32,
    pub margin_edge: i32,
    pub margin_ends: i32,
    pub corner_radius: f32,
    pub border_width: f32,
    pub background_opacity: f32,
    pub exclusive: bool,
    pub persistent_workspaces: u32,
    pub font: String,
    pub start_slots: Vec<String>,
    pub center_slots: Vec<String>,
    pub end_slots: Vec<String>,
    pub bars: Vec<BarInstanceConfig>,
    pub monitors: BTreeMap<String, BarMonitorOverride>,
    pub keyboard_aliases: BTreeMap<String, String>,
}

impl BarConfig {
    pub const DEFAULT_END_SLOTS: [&'static str; 7] = [
        "tray",
        "display",
        "net",
        "vol",
        "bat",
        "notifications",
        "cc",
    ];
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            position: BarPosition::Left,
            layer: BarLayerMode::Auto,
            section_mode: "solid".to_string(),
            island_mode: false,
            thickness: 42,
            length: 0,
            margin_edge: 8,
            margin_ends: 8,
            corner_radius: 0.0,
            border_width: 2.0,
            background_opacity: 0.94,
            exclusive: true,
            persistent_workspaces: 5,
            font: "CaskaydiaCove Nerd Font".to_string(),
            start_slots: Vec::new(),
            center_slots: Vec::new(),
            end_slots: Self::DEFAULT_END_SLOTS
                .into_iter()
                .map(str::to_owned)
                .collect(),
            bars: Vec::new(),
            monitors: BTreeMap::new(),
            keyboard_aliases: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DockHideMode {
    Never,
    Always,
    #[default]
    DodgeActive,
    DodgeAny,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockConfig {
    pub enabled: bool,
    pub position: BarPosition,
    pub monitor: String,
    pub icon_size: u32,
    pub magnification: f32,
    pub hide_mode: DockHideMode,
    pub smart_auto_hide: bool,
    pub reveal_delay_ms: u64,
    pub margin_edge: i32,
    pub corner_radius: f32,
    pub background_opacity: f32,
    pub icon_shadow: bool,
    pub icon_saturation: f32,
    pub app_icon_colorize: bool,
    pub pinned_apps: Vec<String>,
    pub compositor_blur: BTreeMap<String, bool>,
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            position: BarPosition::Bottom,
            monitor: String::new(),
            icon_size: 40,
            magnification: 1.45,
            hide_mode: DockHideMode::default(),
            smart_auto_hide: false,
            reveal_delay_ms: 180,
            margin_edge: 8,
            corner_radius: RadiusTokens::DEFAULT.xl.0,
            background_opacity: 0.90,
            icon_shadow: true,
            icon_saturation: 0.88,
            app_icon_colorize: false,
            pinned_apps: Vec::new(),
            compositor_blur: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OsdConfig {
    pub enabled: bool,
    pub position: String,
    pub width: u32,
    pub height: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub timeout_ms: u64,
    pub show_keyboard_layout: bool,
    pub show_lock_keys: bool,
}

impl Default for OsdConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            position: "top_right".to_string(),
            width: 224,
            height: 48,
            offset_x: 12,
            offset_y: 12,
            timeout_ms: 1500,
            show_keyboard_layout: true,
            show_lock_keys: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifyConfig {
    pub enabled: bool,
    pub position: String,
    pub width: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub gap: i32,
    pub max_visible: usize,
    pub history_limit: usize,
    pub default_timeout_ms: u64,
    pub low_timeout_ms: u64,
    pub group_by_app: bool,
    pub newest_on_edge: bool,
    pub show_progress_bar: bool,
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            position: "top_right".to_string(),
            width: 340,
            offset_x: 12,
            offset_y: 12,
            gap: 8,
            max_visible: 4,
            history_limit: 50,
            default_timeout_ms: 5000,
            low_timeout_ms: 3500,
            group_by_app: false,
            newest_on_edge: true,
            show_progress_bar: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SwitcherConfig {
    pub enabled: bool,
    pub layout: String,
    pub hold_mode: bool,
    pub show_previews: bool,
    pub current_workspace_only: bool,
    pub current_monitor_only: bool,
    pub max_preview_width: u32,
}

impl Default for SwitcherConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            layout: "carousel".to_string(),
            hold_mode: true,
            show_previews: true,
            current_workspace_only: false,
            current_monitor_only: false,
            max_preview_width: 260,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotCornerActionConfig {
    pub command: String,
    pub ipc: String,
    pub dwell_ms: u64,
    pub cooldown_ms: u64,
    pub disable_in_fullscreen: bool,
}

impl Default for HotCornerActionConfig {
    fn default() -> Self {
        Self {
            command: String::new(),
            ipc: String::new(),
            dwell_ms: 180,
            cooldown_ms: 600,
            disable_in_fullscreen: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControlCenterConfig {
    pub sidebar_mode: String,
    pub default_tab: String,
    pub width: Option<u32>,
    pub height: u32,
}

impl Default for ControlCenterConfig {
    fn default() -> Self {
        Self {
            sidebar_mode: "full".to_string(),
            default_tab: "home".to_string(),
            width: None,
            height: 560,
        }
    }
}

impl ControlCenterConfig {
    pub fn effective_width(&self) -> u32 {
        self.width.map_or_else(
            || match self.sidebar_mode.trim().to_ascii_lowercase().as_str() {
                "compact" => 504,
                "none" => 456,
                _ => 600,
            },
            |width| width.clamp(368, 900),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherConfig {
    pub enabled: bool,
    pub latitude: f64,
    pub longitude: f64,
    pub city: String,
    pub unit: String,
    pub refresh_interval_mins: u64,
    #[serde(alias = "endpoint_url", alias = "api_url")]
    pub endpoint: String,
    pub cache_ttl_secs: Option<u64>,
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            latitude: 21.0285,
            longitude: 105.8542,
            city: "Hanoi".to_string(),
            unit: "c".to_string(),
            refresh_interval_mins: 30,
            endpoint: "https://api.open-meteo.com/v1/forecast".into(),
            cache_ttl_secs: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenTimeConfig {
    pub enabled: bool,
    pub retention_days: u32,
    pub ignore_apps: Vec<String>,
}

impl Default for ScreenTimeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            retention_days: 14,
            ignore_apps: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarConfig {
    pub enabled: bool,
    pub caldav_urls: Vec<String>,
    pub ca_cert: Option<String>,
    pub client_cert: Option<String>,
    pub client_key: Option<String>,
    pub caldav_client_cert: String,
    pub caldav_client_key: String,
    pub ics_urls: Vec<String>,
    pub vdir_paths: Vec<String>,
    pub google_oauth_client_id: String,
    pub sync_interval_mins: u64,
    pub reminder_lead_mins: u32,
}

impl Default for CalendarConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            caldav_urls: Vec::new(),
            ca_cert: None,
            client_cert: None,
            client_key: None,
            caldav_client_cert: String::new(),
            caldav_client_key: String::new(),
            ics_urls: Vec::new(),
            vdir_paths: Vec::new(),
            google_oauth_client_id: String::new(),
            sync_interval_mins: 30,
            reminder_lead_mins: 10,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CornersConfig {
    pub hot_enabled: bool,
    pub top_left: HotCornerActionConfig,
    pub top_right: HotCornerActionConfig,
    pub bottom_left: HotCornerActionConfig,
    pub bottom_right: HotCornerActionConfig,
    pub screen_corners_enabled: bool,
    pub screen_corners_radius: f32,
}

impl Default for CornersConfig {
    fn default() -> Self {
        Self {
            hot_enabled: false,
            top_left: HotCornerActionConfig::default(),
            top_right: HotCornerActionConfig::default(),
            bottom_left: HotCornerActionConfig::default(),
            bottom_right: HotCornerActionConfig::default(),
            screen_corners_enabled: false,
            screen_corners_radius: 12.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LauncherProvider {
    Apps,
    Calculator,
    Panels,
    Wallpaper,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    pub enabled: bool,
    pub width: u32,
    pub max_rows: usize,
    pub offset_y: i32,
    pub grid_mode: bool,
    pub providers: Vec<LauncherProvider>,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            width: 560,
            max_rows: 9,
            offset_y: 120,
            grid_mode: false,
            providers: vec![
                LauncherProvider::Apps,
                LauncherProvider::Calculator,
                LauncherProvider::Panels,
                LauncherProvider::Wallpaper,
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    pub left_click_cmd: Vec<String>,
    pub right_click_cmd: Vec<String>,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            left_click_cmd: vec!["kaze-display".to_string(), "--menu".to_string()],
            right_click_cmd: vec![
                "kaze-display".to_string(),
                "toggle-window-share".to_string(),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum IslandStyle {
    #[default]
    Floating,
    Notch,
}

impl IslandStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Floating => "floating",
            Self::Notch => "notch",
        }
    }

    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "floating" | "pill" => Some(Self::Floating),
            "notch" | "concave" => Some(Self::Notch),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IslandConfig {
    /// Forces Dynamic Island visible even outside the `island` layout preset.
    pub enabled: bool,
    pub style: IslandStyle,
    pub corner_radius: f32,
    pub margin_top: i32,
    /// `None` follows Island visibility; explicit `true` can raise Island just for an OSD.
    pub absorb_osd: Option<bool>,
    /// `None` follows Island visibility; `Some(true)` can show a transient Island.
    pub absorb_notify: Option<bool>,
    pub auto_collapse_ms: u64,
}

impl Default for IslandConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            style: IslandStyle::Floating,
            corner_radius: 20.0,
            margin_top: 8,
            absorb_osd: None,
            absorb_notify: None,
            auto_collapse_ms: 4500,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LayoutConfig {
    pub preset: LayoutPreset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WallpaperFillMode {
    #[default]
    Fill,
    Fit,
    Stretch,
    Center,
    Tile,
    Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WallpaperTransition {
    None,
    #[default]
    Fade,
    Wipe,
    Disc,
    Stripes,
    Zoom,
    Honeycomb,
    Vortex,
    Pixel,
    Diamond,
    Golden,
    Melt,
    Crt,
}

impl WallpaperTransition {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "none" => Ok(Self::None),
            "fade" => Ok(Self::Fade),
            "wipe" => Ok(Self::Wipe),
            "disc" => Ok(Self::Disc),
            "stripes" => Ok(Self::Stripes),
            "zoom" => Ok(Self::Zoom),
            "honeycomb" => Ok(Self::Honeycomb),
            "vortex" => Ok(Self::Vortex),
            "pixel" => Ok(Self::Pixel),
            "diamond" => Ok(Self::Diamond),
            "golden" => Ok(Self::Golden),
            "melt" => Ok(Self::Melt),
            "crt" => Ok(Self::Crt),
            _ => Err(format!("unknown wallpaper transition '{value}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperEasing {
    Linear,
    EaseIn,
    EaseOut,
    #[default]
    EaseInOut,
}

impl WallpaperEasing {
    pub fn sample(self, progress: f32) -> f32 {
        let t = progress.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseIn => t * t,
            Self::EaseOut => t * (2.0 - t),
            Self::EaseInOut => t * t * (3.0 - 2.0 * t),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperConfig {
    pub enabled: bool,
    pub path: Option<PathBuf>,
    pub directory: Option<PathBuf>,
    pub dynamic_palette: bool,
    pub fill_mode: WallpaperFillMode,
    pub fill_background: String,
    pub transition: WallpaperTransition,
    pub duration_ms: u64,
    pub easing: WallpaperEasing,
    pub angle_deg: f32,
    pub disc_follow_pointer: bool,
    pub interval_secs: u64,
    pub pause_on_fullscreen: bool,
}

impl Default for WallpaperConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            path: None,
            directory: None,
            dynamic_palette: true,
            fill_mode: WallpaperFillMode::Fill,
            fill_background: "#000000".into(),
            transition: WallpaperTransition::Fade,
            duration_ms: 450,
            easing: WallpaperEasing::EaseInOut,
            angle_deg: 0.0,
            disc_follow_pointer: false,
            interval_secs: 0,
            pause_on_fullscreen: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FirefoxThemeConfig {
    pub enabled: bool,
    pub extension_id: String,
}

impl Default for FirefoxThemeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            extension_id: "kaze-shell-theme@kaze-shell".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemingConfig {
    pub templates: Vec<String>,
    pub firefox: FirefoxThemeConfig,
}

impl Default for ThemingConfig {
    fn default() -> Self {
        Self {
            templates: ["hyprland", "foot", "gtk3", "gtk4", "btop"]
                .into_iter()
                .map(String::from)
                .collect(),
            firefox: FirefoxThemeConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NetworkConfig {
    pub offline_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum HookCommands {
    One(String),
    Many(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HooksConfig {
    pub timeout_secs: u64,
    started: Option<HookCommands>,
    stopping: Option<HookCommands>,
    wallpaper_changed: Option<HookCommands>,
    theme_mode_changed: Option<HookCommands>,
    layout_changed: Option<HookCommands>,
    session_locked: Option<HookCommands>,
    session_unlocked: Option<HookCommands>,
    battery_percentage_changed: Option<HookCommands>,
    ac_state_changed: Option<HookCommands>,
    power_profile_changed: Option<HookCommands>,
    dnd_changed: Option<HookCommands>,
    rebooting: Option<HookCommands>,
    suspending: Option<HookCommands>,
}

impl Default for HooksConfig {
    fn default() -> Self {
        Self {
            timeout_secs: 10,
            started: None,
            stopping: None,
            wallpaper_changed: None,
            theme_mode_changed: None,
            layout_changed: None,
            session_locked: None,
            session_unlocked: None,
            battery_percentage_changed: None,
            ac_state_changed: None,
            power_profile_changed: None,
            dnd_changed: None,
            rebooting: None,
            suspending: None,
        }
    }
}

impl HooksConfig {
    pub fn commands_for(&self, event: &str) -> impl Iterator<Item = &str> {
        let commands = match event {
            "started" => self.started.as_ref(),
            "stopping" => self.stopping.as_ref(),
            "wallpaper_changed" => self.wallpaper_changed.as_ref(),
            "theme_mode_changed" => self.theme_mode_changed.as_ref(),
            "layout_changed" => self.layout_changed.as_ref(),
            "session_locked" => self.session_locked.as_ref(),
            "session_unlocked" => self.session_unlocked.as_ref(),
            "battery_percentage_changed" => self.battery_percentage_changed.as_ref(),
            "ac_state_changed" => self.ac_state_changed.as_ref(),
            "power_profile_changed" => self.power_profile_changed.as_ref(),
            "dnd_changed" => self.dnd_changed.as_ref(),
            "rebooting" => self.rebooting.as_ref(),
            "suspending" => self.suspending.as_ref(),
            _ => None,
        };
        let commands = match commands {
            Some(HookCommands::One(command)) => std::slice::from_ref(command),
            Some(HookCommands::Many(commands)) => commands,
            None => &[],
        };
        commands.iter().map(|s| s.trim()).filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccessibilityConfig {
    pub font_scale: f32,
    pub high_contrast: bool,
    pub sync_gnome_text_scale: bool,
    pub reduced_motion: bool,
}

impl Default for AccessibilityConfig {
    fn default() -> Self {
        Self {
            font_scale: 1.0,
            high_contrast: false,
            sync_gnome_text_scale: false,
            reduced_motion: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputKeybindsConfig {
    pub select_all: String,
    pub copy: String,
    pub paste: String,
    pub cut: String,
    pub word_left: String,
    pub word_right: String,
    pub clear_line: String,
    pub kill_to_end: String,
    pub delete_word: String,
    pub toggle_layout: String,
}

impl Default for InputKeybindsConfig {
    fn default() -> Self {
        Self {
            select_all: "Ctrl+A".into(),
            copy: "Ctrl+C".into(),
            paste: "Ctrl+V".into(),
            cut: "Ctrl+X".into(),
            word_left: "Ctrl+Left".into(),
            word_right: "Ctrl+Right".into(),
            clear_line: "Ctrl+U".into(),
            kill_to_end: "Ctrl+K".into(),
            delete_word: "Ctrl+W".into(),
            toggle_layout: "Ctrl+G".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct InputConfig {
    pub keybinds: InputKeybindsConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipboardConfig {
    pub enabled: bool,
    pub persist: bool,
    pub max_items: usize,
    pub max_item_bytes: usize,
    pub ignore_mimes: Vec<String>,
}

impl Default for ClipboardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            persist: true,
            max_items: 200,
            max_item_bytes: 10 * 1024 * 1024,
            ignore_mimes: vec![
                "x-kde-passwordManagerHint".into(),
                "application/x-keepassxc-secret".into(),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BrightnessMonitorConfig {
    pub min_pct: u8,
    pub max_pct: u8,
    pub i2c_bus: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrightnessConfig {
    pub step_pct: u8,
    pub monitors: BTreeMap<String, BrightnessMonitorConfig>,
}

impl Default for BrightnessConfig {
    fn default() -> Self {
        Self {
            step_pct: 5,
            monitors: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocationConfig {
    pub lat: f64,
    pub lon: f64,
    pub auto_nightlight: bool,
    pub auto_brightness: bool,
    pub day_temp_k: u32,
    pub night_temp_k: u32,
    pub day_brightness: u8,
    pub night_brightness: u8,
    pub fallback_sunrise: String,
    pub fallback_sunset: String,
}

impl Default for LocationConfig {
    fn default() -> Self {
        Self {
            lat: 21.0285,
            lon: 105.8542,
            auto_nightlight: false,
            auto_brightness: false,
            day_temp_k: 6500,
            night_temp_k: 4000,
            day_brightness: 90,
            night_brightness: 45,
            fallback_sunrise: "06:30".into(),
            fallback_sunset: "18:00".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub spectrum_frame_rate: u32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            spectrum_frame_rate: 30,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyConfig {
    pub hide_on_share: Vec<String>,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            hide_on_share: vec!["KeePassXC".into(), "org.keepassxc.KeePassXC".into()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct IdleCustomStage {
    pub timeout_secs: u64,
    pub on_timeout: String,
    pub on_resume: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IdleStageProfileConfig {
    pub dim_timeout_secs: u64,
    pub dim_percent: u8,
    pub lock_timeout_secs: u64,
    pub dpms_timeout_secs: u64,
    pub suspend_timeout_secs: u64,
    pub custom_stages: Vec<IdleCustomStage>,
}

impl Default for IdleStageProfileConfig {
    fn default() -> Self {
        Self {
            dim_timeout_secs: 150,
            dim_percent: 15,
            lock_timeout_secs: 300,
            dpms_timeout_secs: 330,
            suspend_timeout_secs: 0,
            custom_stages: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IdleBehaviorConfig {
    pub ac: IdleStageProfileConfig,
    pub battery: IdleStageProfileConfig,
}

impl Default for IdleBehaviorConfig {
    fn default() -> Self {
        Self {
            ac: IdleStageProfileConfig {
                dim_timeout_secs: 240,
                dim_percent: 20,
                lock_timeout_secs: 420,
                dpms_timeout_secs: 450,
                suspend_timeout_secs: 0,
                custom_stages: Vec::new(),
            },
            battery: IdleStageProfileConfig {
                dim_timeout_secs: 120,
                dim_percent: 15,
                lock_timeout_secs: 240,
                dpms_timeout_secs: 270,
                suspend_timeout_secs: 600,
                custom_stages: Vec::new(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IdleConfig {
    pub enabled: bool,
    pub lock_before_sleep: bool,
    pub inhibit_on_fullscreen: bool,
    pub inhibit_on_audio: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_secs: Option<u64>,
    pub behavior: IdleBehaviorConfig,
}

impl Default for IdleConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            lock_before_sleep: true,
            inhibit_on_fullscreen: true,
            inhibit_on_audio: true,
            lock_secs: None,
            behavior: IdleBehaviorConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LockscreenConfig {
    pub pam_service: String,
    pub fprintd: bool,
    pub grace_secs: u64,
    pub dnd: bool,
    pub media_controls: bool,
    pub media_keys: bool,
    pub blur: bool,
    pub background_color: String,
}

impl LockscreenConfig {
    pub const AUTO_BACKGROUND: &str = "auto";
}

impl Default for LockscreenConfig {
    fn default() -> Self {
        Self {
            pam_service: "kaze-shell".into(),
            fprintd: true,
            grace_secs: 0,
            dnd: true,
            media_controls: true,
            media_keys: true,
            blur: true,
            background_color: Self::AUTO_BACKGROUND.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionConfig {
    pub confirm: bool,
    pub countdown_secs: u64,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            confirm: true,
            countdown_secs: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureConfig {
    pub auto_copy_on_close: bool,
    pub save_dir: Option<PathBuf>,
    pub backdrop_padding: u32,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            auto_copy_on_close: false,
            save_dir: None,
            backdrop_padding: 32,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CanvasConfig {
    pub enabled: bool,
    pub grid_size: u32,
    pub snap_to_grid: bool,
    pub smart_guides: bool,
    pub show_lockscreen_widgets: bool,
    pub widgets: Vec<crate::canvas::CanvasWidget>,
}

impl Default for CanvasConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            grid_size: 16,
            snap_to_grid: true,
            smart_guides: true,
            show_lockscreen_widgets: true,
            widgets: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginConfig {
    pub enabled: bool,
}

impl Default for PluginConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GreeterConfig {
    pub enabled: bool,
    pub avatar: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CompositorConfig {
    pub backend: Option<crate::compositor::CompositorKind>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub network: NetworkConfig,
    pub layout: LayoutConfig,
    pub theme: ThemeConfig,
    pub design: DesignOverrides,
    pub theming: ThemingConfig,
    pub bar: BarConfig,
    pub island: IslandConfig,
    pub osd: OsdConfig,
    pub notifications: NotifyConfig,
    pub launcher: LauncherConfig,
    pub display: DisplayConfig,
    pub wallpaper: WallpaperConfig,
    pub hooks: HooksConfig,
    pub accessibility: AccessibilityConfig,
    pub input: InputConfig,
    pub clipboard: ClipboardConfig,
    pub brightness: BrightnessConfig,
    pub location: LocationConfig,
    pub audio: AudioConfig,
    pub privacy: PrivacyConfig,
    pub idle: IdleConfig,
    pub lockscreen: LockscreenConfig,
    pub session: SessionConfig,
    pub capture: CaptureConfig,
    pub dock: DockConfig,
    pub switcher: SwitcherConfig,
    pub corners: CornersConfig,
    pub control_center: ControlCenterConfig,
    pub weather: WeatherConfig,
    pub screentime: ScreenTimeConfig,
    pub calendar: CalendarConfig,
    pub canvas: CanvasConfig,
    pub plugins: PluginConfig,
    pub greeter: GreeterConfig,
    pub compositor: CompositorConfig,
    pub widget: BTreeMap<String, WidgetInstanceConfig>,
}

pub fn xdg_config_home() -> Result<PathBuf, String> {
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        let path = PathBuf::from(xdg);
        return if path.is_absolute() {
            Ok(path)
        } else {
            Err("XDG_CONFIG_HOME must be an absolute path".into())
        };
    }
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(".config"))
        .ok_or_else(|| "set HOME or XDG_CONFIG_HOME to an absolute path".into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ValidationSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub severity: ValidationSeverity,
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationReport {
    pub file: String,
    pub ok: bool,
    pub errors: Vec<ValidationIssue>,
    pub warnings: Vec<ValidationIssue>,
}

impl ValidationReport {
    pub fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }

    pub fn has_warnings(&self) -> bool {
        !self.warnings.is_empty()
    }
}

/// Comment- and order-preserving writer for `$XDG_STATE_HOME/kaze/settings.toml` (Layer 2).
pub struct SettingsStore;

impl SettingsStore {
    pub fn set_override(
        config: &Path,
        path: &Path,
        dotted_key: &str,
        raw: &str,
    ) -> Result<(), String> {
        let mut value = format!("v = {raw}")
            .parse::<toml::Table>()
            .ok()
            .filter(|table| table.len() == 1)
            .and_then(|mut table| table.remove("v"))
            .unwrap_or_else(|| toml::Value::String(raw.to_owned()));
        if dotted_key == "accessibility.font_scale" {
            let scale = match value {
                toml::Value::Float(scale) => Some(scale),
                toml::Value::Integer(scale) => Some(scale as f64),
                _ => None,
            };
            if let Some(scale) = scale.filter(|scale| scale.is_finite()) {
                value = toml::Value::Float(scale.clamp(0.75, 2.0));
            }
        }
        Self::edit(
            config,
            path,
            SettingEdit {
                key: parse_dotted_key(dotted_key)?,
                value: Some(value),
            },
        )?;
        Ok(())
    }

    pub fn remove_override(config: &Path, path: &Path, dotted_key: &str) -> Result<bool, String> {
        let removed = Self::edit(
            config,
            path,
            SettingEdit {
                key: parse_dotted_key(dotted_key)?,
                value: None,
            },
        )?;
        Ok(removed.is_some())
    }

    pub fn set_canvas_widgets(
        config: &Path,
        path: &Path,
        widgets: &[crate::canvas::CanvasWidget],
    ) -> Result<(), String> {
        let value = toml::Value::try_from(widgets).map_err(|err| err.to_string())?;
        Self::edit(
            config,
            path,
            SettingEdit {
                key: vec!["canvas".into(), "widgets".into()],
                value: Some(value),
            },
        )
        .map(|_| ())
    }
}

fn parse_dotted_key(dotted_key: &str) -> Result<Vec<String>, String> {
    dotted_key
        .split('.')
        .map(|part| {
            let part = part.trim();
            if part.is_empty() {
                Err(format!("invalid dotted config key '{dotted_key}'"))
            } else {
                Ok(part.to_owned())
            }
        })
        .collect()
}

fn parse_config_table(raw: &str) -> Result<toml::Table, toml::de::Error> {
    let mut table = raw.parse::<toml::Table>()?;
    if let Some(general) = table.get_mut("general").and_then(toml::Value::as_table_mut) {
        general.remove("locale");
        if general.is_empty() {
            table.remove("general");
        }
    }
    if let Some(providers) = table
        .get_mut("launcher")
        .and_then(|launcher| launcher.get_mut("providers"))
        .and_then(toml::Value::as_array_mut)
    {
        providers.retain(|provider| provider.as_str() != Some("emoji"));
    }
    // Normalize each layer before merging so an override can use either spelling.
    if let Some(offline) = table.remove("offline_mode") {
        let network = table
            .entry("network")
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let Some(network) = network.as_table_mut() {
            network.entry("offline_mode").or_insert(offline);
        }
    }
    if let Some(widgets) = table.remove("widgets") {
        match (widgets, table.get_mut("widget")) {
            (toml::Value::Table(mut aliases), Some(toml::Value::Table(widgets))) => {
                merge_toml_tables(&mut aliases, std::mem::take(widgets));
                *widgets = aliases;
            }
            (widgets, None) => {
                table.insert("widget".into(), widgets);
            }
            _ => {}
        }
    }
    if let Some(bar) = table.get_mut("bar").and_then(toml::Value::as_table_mut) {
        normalize_bar_slots(bar);
        if let Some(bars) = bar.get_mut("bars").and_then(toml::Value::as_array_mut) {
            for instance in bars.iter_mut().filter_map(toml::Value::as_table_mut) {
                normalize_bar_slots(instance);
            }
        }
        if let Some(monitors) = bar.get_mut("monitors").and_then(toml::Value::as_table_mut) {
            for monitor in monitors
                .iter_mut()
                .filter_map(|(_, value)| value.as_table_mut())
            {
                normalize_bar_slots(monitor);
            }
        }
    }
    if let Some(widgets) = table.get_mut("widget").and_then(toml::Value::as_table_mut) {
        for widget in widgets
            .iter_mut()
            .filter_map(|(_, value)| value.as_table_mut())
        {
            if let Some(style) = widget.remove("style") {
                widget.entry("visualizer_style").or_insert(style);
            }
        }
    }
    if let Some(dock) = table.get_mut("dock").and_then(toml::Value::as_table_mut) {
        if let Some(mode) = dock.remove("auto_hide") {
            let mode = match mode {
                toml::Value::Boolean(true) => "dodge_active".into(),
                toml::Value::Boolean(false) => "never".into(),
                mode => mode,
            };
            dock.entry("hide_mode").or_insert(mode);
        }
    }
    normalize_corners(&mut table);
    if let Some(lock) = table
        .get_mut("lockscreen")
        .and_then(toml::Value::as_table_mut)
    {
        if let Some(grace) = lock.remove("grace_period_secs") {
            lock.entry("grace_secs").or_insert(grace);
        }
    }
    if let Some(hooks) = table.get_mut("hooks").and_then(toml::Value::as_table_mut) {
        for (key, event) in [
            ("on_start", "started"),
            ("on_stop", "stopping"),
            ("on_wallpaper_change", "wallpaper_changed"),
            ("on_theme_mode_change", "theme_mode_changed"),
            ("on_layout_change", "layout_changed"),
            ("on_session_lock", "session_locked"),
            ("on_session_unlock", "session_unlocked"),
            ("on_battery_percentage_change", "battery_percentage_changed"),
            ("on_ac_state_change", "ac_state_changed"),
            ("on_power_profile_change", "power_profile_changed"),
            ("on_dnd_change", "dnd_changed"),
            ("on_reboot", "rebooting"),
            ("on_suspend", "suspending"),
        ] {
            if let Some(value) = hooks.remove(key) {
                hooks.insert(event.into(), value);
            }
        }
    }
    Ok(table)
}

fn normalize_bar_slots(bar: &mut toml::Table) {
    for (alias, canonical) in [
        ("widgets_left", "start_slots"),
        ("widgets_center", "center_slots"),
        ("widgets_right", "end_slots"),
    ] {
        if let Some(slots) = bar.remove(alias) {
            bar.entry(canonical).or_insert(slots);
        }
    }
}

fn normalize_corners(table: &mut toml::Table) {
    let mut corners = toml::Table::new();
    for (section, enabled, radius) in [
        ("screen_corners", "screen_corners_enabled", true),
        ("hot_corners", "hot_enabled", false),
        ("corners", "hot_enabled", false),
    ] {
        match table.remove(section) {
            Some(toml::Value::Table(mut fields)) => {
                if let Some(value) = fields.remove("enabled") {
                    fields.entry(enabled).or_insert(value);
                }
                if radius {
                    if let Some(value) = fields.remove("radius") {
                        fields.entry("screen_corners_radius").or_insert(value);
                    }
                }
                merge_toml_tables(&mut corners, fields);
            }
            Some(value) => {
                table.insert("corners".into(), value);
                return;
            }
            None => {}
        }
    }
    let defaults: Vec<_> = [
        ("dwell_ms", "dwell_ms"),
        ("cooldown_ms", "cooldown_ms"),
        ("disable_on_fullscreen", "disable_in_fullscreen"),
    ]
    .into_iter()
    .filter_map(|(key, field)| corners.remove(key).map(|value| (field, value)))
    .collect();
    let mut has_action = false;
    for key in ["top_left", "top_right", "bottom_left", "bottom_right"] {
        if let Some(toml::Value::String(action)) = corners.get_mut(key) {
            let action = std::mem::take(action);
            let (command, ipc) = if action.contains(['>', '<', '|', '&', ';', '\n']) {
                (action, String::new())
            } else {
                (String::new(), action)
            };
            corners.insert(
                key.into(),
                toml::Table::from_iter([
                    ("command".into(), command.into()),
                    ("ipc".into(), ipc.into()),
                ])
                .into(),
            );
        }
        if let Some(fields) = corners.get_mut(key).and_then(toml::Value::as_table_mut) {
            if let Some(value) = fields.remove("action") {
                if !fields.contains_key("command") {
                    fields.entry("ipc").or_insert(value);
                }
            }
            has_action |= fields.contains_key("ipc") || fields.contains_key("command");
        }
        if !defaults.is_empty() {
            if let Some(fields) = corners
                .entry(key)
                .or_insert_with(|| toml::Table::new().into())
                .as_table_mut()
            {
                for (field, value) in &defaults {
                    fields.entry(*field).or_insert_with(|| value.clone());
                }
            }
        }
    }
    if has_action {
        corners.entry("hot_enabled").or_insert(true.into());
    }
    if !corners.is_empty() {
        table.insert("corners".into(), corners.into());
    }
}

fn enable_configured_calendar(table: &mut toml::Table) {
    if let Some(calendar) = table
        .get_mut("calendar")
        .and_then(toml::Value::as_table_mut)
    {
        if !calendar.contains_key("enabled")
            && ["vdir_paths", "ics_urls", "caldav_urls"].iter().any(|key| {
                calendar
                    .get(*key)
                    .and_then(toml::Value::as_array)
                    .is_some_and(|urls| !urls.is_empty())
            })
        {
            calendar.insert("enabled".into(), true.into());
        }
    }
}

fn merge_toml_tables(
    base: &mut toml::map::Map<String, toml::Value>,
    overlay: toml::map::Map<String, toml::Value>,
) {
    for (k, v) in overlay {
        match (base.get_mut(&k), v) {
            (Some(toml::Value::Table(base_sub)), toml::Value::Table(ov_sub)) => {
                merge_toml_tables(base_sub, ov_sub);
            }
            (_, ov_val) => {
                base.insert(k, ov_val);
            }
        }
    }
}

impl Config {
    pub fn default_dir() -> Result<PathBuf, String> {
        Ok(xdg_config_home()?.join("kaze-shell"))
    }

    pub fn default_path() -> Result<PathBuf, String> {
        Ok(Self::default_dir()?.join("config.toml"))
    }

    pub fn settings_path() -> Result<PathBuf, String> {
        Ok(xdg_state_home()?.join("kaze").join("settings.toml"))
    }

    pub fn load_from_path(path: &Path) -> Result<Self, String> {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(format!("failed reading {}: {err}", path.display())),
        };
        Self::parse_toml(&raw).map_err(|e| format!("invalid config {}: {e}", path.display()))
    }

    /// Loads the 2-layer stack (`Defaults < config.toml < settings.toml`).
    pub fn load_layered(config_path: &Path, settings_path: Option<&Path>) -> Result<Self, String> {
        let overlay = match settings_path.map(fs::read_to_string).transpose() {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(format!("failed reading settings overrides: {err}")),
        };
        Self::with_settings(config_path, overlay.as_deref())
    }

    fn with_settings(config_path: &Path, overlay: Option<&str>) -> Result<Self, String> {
        let mut merged = match fs::read_to_string(config_path) {
            Ok(raw) => parse_config_table(&raw)
                .map_err(|e| format!("invalid config {}: {e}", config_path.display()))?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => toml::Table::new(),
            Err(err) => return Err(format!("failed reading {}: {err}", config_path.display())),
        };

        if let Some(raw) = overlay {
            let overlay =
                parse_config_table(raw).map_err(|e| format!("invalid settings overrides: {e}"))?;
            merge_toml_tables(&mut merged, overlay);
        }

        enable_configured_calendar(&mut merged);
        let mut cfg: Self = toml::Value::Table(merged)
            .try_into()
            .map_err(|e: toml::de::Error| format!("invalid layered config: {e}"))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn parse_toml(raw: &str) -> Result<Self, String> {
        let mut table = parse_config_table(raw).map_err(|err| err.to_string())?;
        enable_configured_calendar(&mut table);
        let mut cfg: Self = toml::Value::Table(table)
            .try_into()
            .map_err(|err: toml::de::Error| err.to_string())?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&mut self) -> Result<(), String> {
        self.design.validate()?;
        if !self.wallpaper.angle_deg.is_finite() || self.wallpaper.duration_ms > 60_000 {
            return Err("wallpaper requires a finite angle and duration_ms <= 60000".into());
        }
        if Color::from_hex(&self.wallpaper.fill_background).is_none() {
            return Err("wallpaper.fill_background must be a hex color".into());
        }
        if self.bar.thickness < 16 || self.bar.thickness > 256 {
            return Err(format!(
                "bar.thickness={} out of range (16..=256)",
                self.bar.thickness
            ));
        }
        if !self.bar.background_opacity.is_finite() {
            return Err("bar.background_opacity must be finite".to_string());
        }
        self.bar.background_opacity = self.bar.background_opacity.clamp(0.0, 1.0);
        if !self.bar.corner_radius.is_finite() || self.bar.corner_radius < 0.0 {
            return Err("bar.corner_radius must be finite and >= 0".to_string());
        }
        if !self.bar.border_width.is_finite() || self.bar.border_width < 0.0 {
            return Err("bar.border_width must be finite and >= 0".to_string());
        }
        self.bar.persistent_workspaces = self.bar.persistent_workspaces.clamp(1, 20);
        if !self.accessibility.font_scale.is_finite()
            || !(0.75..=2.0).contains(&self.accessibility.font_scale)
        {
            return Err(format!(
                "accessibility.font_scale={} out of range (0.75..=2.0)",
                self.accessibility.font_scale
            ));
        }
        if self.hooks.timeout_secs == 0 {
            return Err("hooks.timeout_secs must be > 0".to_string());
        }
        if self.lockscreen.background_color != LockscreenConfig::AUTO_BACKGROUND
            && Color::from_hex(&self.lockscreen.background_color).is_none()
        {
            return Err(format!(
                "lockscreen.background_color='{}' must be auto, #RRGGBB or #RRGGBBAA",
                self.lockscreen.background_color
            ));
        }
        if !self.location.lat.is_finite() || !(-90.0..=90.0).contains(&self.location.lat) {
            return Err(format!(
                "location.lat={} out of range (-90.0..=90.0)",
                self.location.lat
            ));
        }
        if !self.location.lon.is_finite() || !(-180.0..=180.0).contains(&self.location.lon) {
            return Err(format!(
                "location.lon={} out of range (-180.0..=180.0)",
                self.location.lon
            ));
        }
        self.notifications.width = self.notifications.width.clamp(220, 640);
        self.notifications.gap = self.notifications.gap.clamp(0, 32);
        self.notifications.max_visible = self.notifications.max_visible.clamp(1, 10);
        self.notifications.history_limit = self.notifications.history_limit.clamp(1, 200);
        self.launcher.width = self.launcher.width.clamp(320, 960);
        self.launcher.max_rows = self.launcher.max_rows.clamp(4, 16);
        self.launcher.offset_y = self.launcher.offset_y.clamp(0, 600);
        if !self.island.corner_radius.is_finite() {
            self.island.corner_radius = 20.0;
        }
        self.island.corner_radius = self.island.corner_radius.clamp(12.0, 26.0);
        self.island.margin_top = self.island.margin_top.clamp(0, 32);
        self.audio.spectrum_frame_rate = self.audio.spectrum_frame_rate.clamp(5, 60);
        self.clipboard.max_items = self.clipboard.max_items.clamp(1, 2000);
        self.clipboard.max_item_bytes = self.clipboard.max_item_bytes.clamp(1024, 64 * 1024 * 1024);
        self.dock.icon_size = self.dock.icon_size.clamp(24, 96);
        if !self.dock.magnification.is_finite() {
            self.dock.magnification = 1.45;
        }
        self.dock.magnification = self.dock.magnification.clamp(1.0, 2.2);
        if !self.dock.icon_saturation.is_finite() {
            self.dock.icon_saturation = DockConfig::default().icon_saturation;
        }
        self.dock.icon_saturation = self.dock.icon_saturation.clamp(0.0, 1.0);
        if !self.dock.background_opacity.is_finite() {
            self.dock.background_opacity = 0.9;
        }
        self.dock.background_opacity = self.dock.background_opacity.clamp(0.0, 1.0);
        self.switcher.max_preview_width = self.switcher.max_preview_width.clamp(96, 640);
        if !matches!(
            self.switcher.layout.trim().to_ascii_lowercase().as_str(),
            "carousel" | "compact" | "grid" | "icons"
        ) {
            return Err(format!(
                "switcher.layout='{}' must be carousel|compact|grid|icons",
                self.switcher.layout
            ));
        }
        if !self.corners.screen_corners_radius.is_finite() {
            self.corners.screen_corners_radius = 12.0;
        }
        self.corners.screen_corners_radius = self.corners.screen_corners_radius.clamp(0.0, 64.0);
        self.control_center.width = self.control_center.width.map(|width| width.clamp(320, 900));
        self.control_center.height = self.control_center.height.clamp(320, 900);
        if !matches!(
            self.control_center
                .sidebar_mode
                .trim()
                .to_ascii_lowercase()
                .as_str(),
            "full" | "compact" | "none"
        ) {
            return Err(format!(
                "control_center.sidebar_mode='{}' must be full|compact|none",
                self.control_center.sidebar_mode
            ));
        }
        if !self.weather.latitude.is_finite() || !(-90.0..=90.0).contains(&self.weather.latitude) {
            return Err("weather.latitude out of range (-90..=90)".to_string());
        }
        if !self.weather.longitude.is_finite()
            || !(-180.0..=180.0).contains(&self.weather.longitude)
        {
            return Err("weather.longitude out of range (-180..=180)".to_string());
        }
        if self.weather.enabled {
            let endpoint = self.weather.endpoint.trim();
            if !(endpoint.starts_with("https://") || endpoint.starts_with("http://"))
                || endpoint.chars().any(char::is_whitespace)
            {
                return Err("weather.endpoint must be an HTTP(S) URL".into());
            }
            self.weather.endpoint = endpoint.to_owned();
        }
        self.screentime.retention_days = self.screentime.retention_days.clamp(1, 90);
        self.canvas.grid_size = self.canvas.grid_size.clamp(4, 64);
        for w in &mut self.canvas.widgets {
            w.normalize();
        }
        for (id, w) in &self.widget {
            if w.exec_interval_secs > 0 && w.exec_interval_secs < 5 {
                return Err(format!(
                    "widget.{id}.exec_interval_secs={} must be 0 or >= 5",
                    w.exec_interval_secs
                ));
            }
        }
        for bar in &self.bar.bars {
            if bar.thickness < 16 || bar.thickness > 256 {
                return Err(format!(
                    "bar.bars[id={}].thickness={} out of range (16..=256)",
                    bar.id, bar.thickness
                ));
            }
        }
        Ok(())
    }

    pub fn validate_file(path: &Path) -> ValidationReport {
        let mut errors = Vec::new();
        let mut warnings = Vec::new();
        let file = path.display().to_string();

        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return ValidationReport {
                    file,
                    ok: true,
                    errors,
                    warnings,
                };
            }
            Err(err) => {
                errors.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    path: String::new(),
                    message: format!("failed reading {}: {err}", path.display()),
                });
                return ValidationReport {
                    file,
                    ok: false,
                    errors,
                    warnings,
                };
            }
        };

        let table = match parse_config_table(&raw) {
            Ok(t) => t,
            Err(err) => {
                errors.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    path: String::new(),
                    message: format!("TOML syntax error: {err}"),
                });
                return ValidationReport {
                    file,
                    ok: false,
                    errors,
                    warnings,
                };
            }
        };

        let mut cfg: Self = match toml::Value::Table(table.clone()).try_into() {
            Ok(c) => c,
            Err(err) => {
                errors.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    path: String::new(),
                    message: format!("type/schema mismatch: {err}"),
                });
                return ValidationReport {
                    file,
                    ok: false,
                    errors,
                    warnings,
                };
            }
        };

        collect_schema_warnings(&table, "", &mut warnings);

        if !(0.0..=1.0).contains(&cfg.bar.background_opacity)
            && cfg.bar.background_opacity.is_finite()
        {
            warnings.push(ValidationIssue {
                severity: ValidationSeverity::Warning,
                path: "bar.background_opacity".into(),
                message: format!(
                    "bar.background_opacity={} out of range 0.0..=1.0 (clamped at runtime)",
                    cfg.bar.background_opacity
                ),
            });
        }
        if !(1..=20).contains(&cfg.bar.persistent_workspaces) {
            warnings.push(ValidationIssue {
                severity: ValidationSeverity::Warning,
                path: "bar.persistent_workspaces".into(),
                message: format!(
                    "bar.persistent_workspaces={} out of range 1..=20 (clamped at runtime)",
                    cfg.bar.persistent_workspaces
                ),
            });
        }

        if cfg.osd.timeout_ms == 0 {
            errors.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                path: "osd.timeout_ms".into(),
                message: "osd.timeout_ms must be > 0".into(),
            });
        }
        if cfg.notifications.default_timeout_ms == 0 {
            errors.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                path: "notifications.default_timeout_ms".into(),
                message: "notifications.default_timeout_ms must be > 0".into(),
            });
        }
        for (path, value) in [
            ("theme.font", cfg.theme.font.as_str()),
            ("theme.clock_font", cfg.theme.clock_font.as_str()),
            ("bar.font", cfg.bar.font.as_str()),
        ] {
            if value.trim().is_empty() {
                errors.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    path: path.into(),
                    message: format!("{path} must not be empty"),
                });
            }
        }
        if let Some(ref p) = cfg.wallpaper.path {
            if p.as_os_str().is_empty() {
                errors.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    path: "wallpaper.path".into(),
                    message: "wallpaper.path must not be empty".into(),
                });
            }
        }
        if let Some(ref dir) = cfg.wallpaper.directory {
            if dir.as_os_str().is_empty() {
                errors.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    path: "wallpaper.directory".into(),
                    message: "wallpaper.directory must not be empty".into(),
                });
            }
        }

        if let Err(err) = cfg.validate() {
            errors.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                path: String::new(),
                message: err,
            });
        }

        ValidationReport {
            file,
            ok: errors.is_empty(),
            errors,
            warnings,
        }
    }
}

fn collect_schema_warnings(
    table: &toml::map::Map<String, toml::Value>,
    prefix: &str,
    warnings: &mut Vec<ValidationIssue>,
) {
    let schema = toml::Value::try_from(Config::default()).ok();
    let Some(toml::Value::Table(ref root_schema)) = schema else {
        return;
    };
    walk_against_schema(table, root_schema, prefix, warnings);
}

fn walk_against_schema(
    actual: &toml::map::Map<String, toml::Value>,
    schema: &toml::map::Map<String, toml::Value>,
    prefix: &str,
    warnings: &mut Vec<ValidationIssue>,
) {
    for (k, val) in actual {
        let full = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        if let Some(dep_msg) = deprecated_key_message(&full) {
            warnings.push(ValidationIssue {
                severity: ValidationSeverity::Warning,
                path: full,
                message: dep_msg.to_string(),
            });
            continue;
        }
        // `Option<T>` / dynamic map fields skip deep unknown-key traversal.
        if is_dynamic_section(&full) {
            continue;
        }
        match schema.get(k) {
            None => {
                if !is_optional_config_key(&full) {
                    warnings.push(ValidationIssue {
                        severity: ValidationSeverity::Warning,
                        path: full,
                        message: "unknown configuration key".into(),
                    });
                }
            }
            Some(toml::Value::Table(sub_schema)) => {
                if let toml::Value::Table(sub_actual) = val {
                    walk_against_schema(sub_actual, sub_schema, &full, warnings);
                }
            }
            Some(_) => {}
        }
    }
}

fn deprecated_key_message(full: &str) -> Option<&'static str> {
    match full {
        "theme.custom_palette" => Some("deprecated key: use `theme.palette` instead"),
        "bar.auto_hide" => Some("deprecated key: use `layout.preset = \"ghost\"` instead"),
        "bar.reserve_space" => Some("deprecated key: use `bar.exclusive` instead"),
        _ => None,
    }
}

fn is_dynamic_section(full: &str) -> bool {
    matches!(
        full,
        "brightness.monitors"
            | "idle.behavior.ac.custom_stages"
            | "idle.behavior.battery.custom_stages"
            | "bar.bars"
            | "bar.monitors"
            | "bar.keyboard_aliases"
            | "dock.compositor_blur"
            | "widget"
    ) || full.starts_with("widget.")
        || full.starts_with("bar.monitors.")
}

fn is_optional_config_key(full: &str) -> bool {
    matches!(
        full,
        "design.accent.max_chroma"
            | "design.interactive.selection_tint"
            | "design.elevation.blur_opacity"
            | "design.components.button.primary.min_width"
            | "theme.palettes_dir"
            | "wallpaper.path"
            | "wallpaper.directory"
            | "capture.save_dir"
            | "island.absorb_osd"
            | "control_center.width"
            | "compositor.backend"
            | "idle.lock_secs"
            | "greeter.avatar"
            | "calendar.ca_cert"
            | "calendar.client_cert"
            | "calendar.client_key"
            | "hooks.started"
            | "hooks.stopping"
            | "hooks.wallpaper_changed"
            | "hooks.theme_mode_changed"
            | "hooks.layout_changed"
            | "hooks.session_locked"
            | "hooks.session_unlocked"
            | "hooks.battery_percentage_changed"
            | "hooks.ac_state_changed"
            | "hooks.power_profile_changed"
            | "hooks.dnd_changed"
            | "hooks.rebooting"
            | "hooks.suspending"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_lock_secs_is_an_optional_override_for_both_profiles() {
        let cfg: Config = toml::from_str("[idle]\nlock_secs = 0").expect("idle config");
        assert_eq!(cfg.idle.lock_secs, Some(0));
        assert_eq!(cfg.idle.behavior, IdleBehaviorConfig::default());
        assert_eq!(Config::default().idle.lock_secs, None);
    }

    #[test]
    fn default_config_matches_omarchy_vertical_rail() {
        let cfg = Config::default();
        assert_eq!(cfg.bar.position, BarPosition::Left);
        assert_eq!(cfg.bar.thickness, 42);
        assert_eq!(cfg.bar.margin_edge, 8);
        assert_eq!(cfg.bar.corner_radius, 0.0);
        assert_eq!(cfg.theme.mode, ThemeMode::Dark);
        assert_eq!(cfg.theme.palette, "Kanagawa");
    }

    #[test]
    fn lockscreen_background_uses_auto_by_default_and_accepts_legacy_hex() {
        for (raw, expected) in [
            ("", "auto"),
            ("[lockscreen]\nbackground_color = 'auto'", "auto"),
            ("[lockscreen]\nbackground_color = '#1f1f28'", "#1f1f28"),
            ("[lockscreen]\nbackground_color = '#12345678'", "#12345678"),
        ] {
            let config = Config::parse_toml(raw).expect("valid lockscreen background");
            assert_eq!(config.lockscreen.background_color, expected);
        }
        assert!(
            Config::parse_toml("[lockscreen]\nbackground_color = 'broken'")
                .expect_err("invalid lockscreen background")
                .contains("lockscreen.background_color")
        );
    }

    #[test]
    fn reduced_motion_is_opt_in() {
        assert!(!Config::default().accessibility.reduced_motion);
        let parsed = Config::parse_toml("[accessibility]\nreduced_motion = true")
            .expect("reduced motion preference");
        assert!(parsed.accessibility.reduced_motion);
    }

    #[test]
    fn named_widgets_offline_and_lock_grace_normalize_before_merging() {
        let dir = std::env::temp_dir().join(format!("kaze-config-alias-{}", std::process::id()));
        fs::create_dir(&dir).expect("isolated configuration");
        let base = dir.join("config.toml");
        fs::write(
            &base,
            "offline_mode = true\n[lockscreen]\ngrace_secs = 4\n[widget.world]\ntype = 'clock'\n",
        )
        .expect("base config");
        let config = Config::load_from_path(&base).expect("base config parses");
        assert!(config.network.offline_mode);
        let layered = Config::with_settings(&base, Some("[network]\noffline_mode = false\n[lockscreen]\ngrace_period_secs = 2\n[widgets.world]\nformat = '%T'\n")).expect("overlay parses");
        assert!(!layered.network.offline_mode);
        assert_eq!(layered.lockscreen.grace_secs, 2);
        assert_eq!(layered.widget["world"].widget_type, "clock");
        assert_eq!(layered.widget["world"].format, "%T");
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn layered_bar_slot_aliases_override_canonical_base_slots() {
        let mut base = parse_config_table(
            "[bar]\ncenter_slots = ['clock']\n[widget.audio_visualizer]\nvisualizer_style = 'wave'",
        )
        .expect("base config");
        let settings = parse_config_table(
            "[bar]\nwidgets_center = ['audio_visualizer']\n[[bar.bars]]\nid = 'top'\nwidgets_right = ['clock-utc', 'clock-local']\n[widgets.audio_visualizer]\nstyle = 'bars'",
        )
        .expect("settings");
        merge_toml_tables(&mut base, settings);
        let cfg: Config = toml::Value::Table(base).try_into().expect("merged config");
        assert_eq!(cfg.bar.center_slots, ["audio_visualizer"]);
        assert_eq!(cfg.bar.bars[0].end_slots, ["clock-utc", "clock-local"]);
        assert_eq!(cfg.widget["audio_visualizer"].visualizer_style, "bars");
    }

    #[test]
    fn corner_aliases_merge_into_layer_two_and_share_dwell_defaults() {
        let dir = std::env::temp_dir().join(format!("kaze-corner-config-{}", std::process::id()));
        fs::create_dir(&dir).expect("isolated settings");
        let base = dir.join("config.toml");
        fs::write(
            &base,
            "[corners]\nhot_enabled = false\nscreen_corners_enabled = false\n",
        )
        .expect("base config");
        let cfg = Config::with_settings(
            &base,
            Some(
                r#"
[hot_corners]
dwell_ms = 275
cooldown_ms = 1500
disable_on_fullscreen = true
top_left = "cc-toggle"
bottom_left = "echo 1 >> /tmp/corner"
bottom_right = { action = "launcher-toggle", dwell_ms = 400, disable_in_fullscreen = false }
[screen_corners]
enabled = true
radius = 14
"#,
            ),
        )
        .expect("corner settings")
        .corners;
        assert!(cfg.hot_enabled && cfg.screen_corners_enabled);
        assert_eq!(cfg.screen_corners_radius, 14.0);
        assert_eq!(cfg.top_left.ipc, "cc-toggle");
        assert_eq!(cfg.top_left.dwell_ms, 275);
        assert_eq!(cfg.bottom_left.command, "echo 1 >> /tmp/corner");
        assert!(cfg.bottom_left.ipc.is_empty());
        assert_eq!(cfg.bottom_left.cooldown_ms, 1500);
        assert!(cfg.bottom_left.disable_in_fullscreen);
        assert!(!cfg.bottom_right.disable_in_fullscreen);
        assert_eq!(cfg.bottom_right.ipc, "launcher-toggle");
        assert_eq!(cfg.bottom_right.dwell_ms, 400);
        assert!(cfg.top_right.ipc.is_empty());
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn hook_overrides_accept_legacy_and_on_change_keys() {
        let dir = std::env::temp_dir().join(format!("kaze-hook-config-{}", std::process::id()));
        fs::create_dir(&dir).expect("isolated settings");
        let base = dir.join("config.toml");
        let settings = dir.join("settings.toml");
        fs::write(
            &base,
            "[hooks]\non_layout_change = 'old-layout'\ndnd_changed = 'old-dnd'\n",
        )
        .expect("base config");
        fs::write(
            &settings,
            "[hooks]\nlayout_changed = 'new-layout'\non_dnd_change = ['new-dnd', 'next-dnd']\n",
        )
        .expect("settings override");
        let cfg = Config::load_layered(&base, Some(&settings)).expect("layered config");
        assert_eq!(
            cfg.hooks.commands_for("layout_changed").next(),
            Some("new-layout")
        );
        assert_eq!(
            cfg.hooks.commands_for("dnd_changed").collect::<Vec<_>>(),
            ["new-dnd", "next-dnd"]
        );
        assert!(Config::validate_file(&settings).warnings.is_empty());
        fs::remove_dir_all(dir).expect("test cleanup");
    }

    #[test]
    fn explicit_island_osd_absorption_works_in_both_config_layers() {
        let dir = std::env::temp_dir().join(format!("kaze-island-config-{}", std::process::id()));
        fs::create_dir(&dir).expect("isolated settings");
        let base = dir.join("config.toml");
        let settings = dir.join("settings.toml");
        std::fs::write(&base, "[island]\nabsorb_osd = true\n").expect("base config");
        let cfg = Config::load_layered(&base, None).expect("config");
        assert_eq!(cfg.island.absorb_osd, Some(true));
        assert!(Config::validate_file(&base).warnings.is_empty());
        fs::write(&base, "[island]\nabsorb_osd = false\n").expect("disabled in base config");
        fs::write(&settings, "[island]\nabsorb_osd = true\n").expect("settings override");
        let cfg = Config::load_layered(&base, Some(&settings)).expect("layered config");
        assert_eq!(cfg.island.absorb_osd, Some(true));
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn partial_and_unknown_keys_parse_cleanly() {
        let raw = r#"
[theme]
mode = "light"
future_option = true

[bar]
position = "top"
island_mode = true
thickness = 36
length = 480
corner_radius = 18.0

[display]
left_click_cmd = ["example"]
"#;
        let cfg = Config::parse_toml(raw).expect("valid partial config");
        assert_eq!(cfg.theme.mode, ThemeMode::Light);
        assert_eq!(cfg.bar.position, BarPosition::Top);
        assert!(cfg.bar.island_mode);
        assert_eq!(cfg.bar.length, 480);
        assert_eq!(cfg.bar.corner_radius, 18.0);
        assert_eq!(cfg.theme.palette, ThemeConfig::default().palette);
        assert_eq!(cfg.display.left_click_cmd, ["example"]);
        assert_eq!(
            cfg.display.right_click_cmd,
            DisplayConfig::default().right_click_cmd
        );
    }

    #[test]
    fn legacy_numeric_bounds_are_normalized() {
        let cfg = Config::parse_toml("[bar]\nbackground_opacity=2.0\npersistent_workspaces=0")
            .expect("normalized config");
        assert_eq!(cfg.bar.background_opacity, 1.0);
        assert_eq!(cfg.bar.persistent_workspaces, 1);
    }

    #[test]
    fn broken_toml_returns_err() {
        let err = Config::parse_toml("[bar\nthickness = oops");
        assert!(err.is_err());
    }

    #[test]
    fn layered_config_merges_and_unset_falls_back_preserving_comments() {
        let dir = std::env::temp_dir().join(format!("kaze-layered-cfg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let cfg_path = dir.join("config.toml");
        let settings_path = dir.join("settings.toml");

        let original_cfg = "# Hand-written comment\n[theme]\nmode = \"dark\"\npalette = \"Kanagawa\"\n\n[bar]\nthickness = 48\n";
        fs::write(&cfg_path, original_cfg).expect("write config");
        fs::write(
            &settings_path,
            "# Runtime override\n[theme]\nmode = \"light\"\n\n[bar]\n# keep bar comment\nthickness = 36\n",
        )
        .expect("write settings");

        let merged = Config::load_layered(&cfg_path, Some(&settings_path)).expect("load layered");
        assert_eq!(merged.theme.mode, ThemeMode::Light);
        assert_eq!(merged.theme.palette, "Kanagawa");
        assert_eq!(merged.bar.thickness, 36);

        // Removing `bar.thickness` from settings.toml returns immediately to config.toml's 48
        // while preserving comments and untouched keys in both files.
        let removed = SettingsStore::remove_override(&cfg_path, &settings_path, "bar.thickness")
            .expect("remove override");
        assert!(removed);
        assert_eq!(
            fs::read_to_string(&cfg_path).expect("read config"),
            original_cfg
        );
        let settings_after = fs::read_to_string(&settings_path).expect("read settings");
        assert!(settings_after.contains("# Runtime override"));
        assert!(settings_after.contains("mode = \"light\""));

        let after_unset =
            Config::load_layered(&cfg_path, Some(&settings_path)).expect("load after unset");
        assert_eq!(after_unset.bar.thickness, 48);
        assert_eq!(after_unset.theme.mode, ThemeMode::Light);

        for (raw, expected) in [("0.05", 0.75), ("10.0", 2.0)] {
            SettingsStore::set_override(&cfg_path, &settings_path, "accessibility.font_scale", raw)
                .expect("clamp font scale");
            assert_eq!(
                Config::load_layered(&cfg_path, Some(&settings_path))
                    .expect("load scale")
                    .accessibility
                    .font_scale,
                expected
            );
        }
        SettingsStore::set_override(&cfg_path, &settings_path, "network.offline_mode", "true")
            .expect("set offline override");
        let after_set =
            Config::load_layered(&cfg_path, Some(&settings_path)).expect("load after set");
        assert!(after_set.network.offline_mode);
        SettingsStore::remove_override(&cfg_path, &settings_path, "network.offline_mode")
            .expect("remove offline override");
        let after_reset =
            Config::load_layered(&cfg_path, Some(&settings_path)).expect("load after reset");
        assert!(!after_reset.network.offline_mode);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_file_detects_unknown_deprecated_and_range_issues() {
        let dir = std::env::temp_dir().join(format!("kaze-validate-cfg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");

        let clean = dir.join("clean.toml");
        fs::write(&clean, "[theme]\nmode = \"dark\"\n").expect("write clean");
        let rep = Config::validate_file(&clean);
        assert!(rep.ok && !rep.has_errors() && !rep.has_warnings());

        let warn = dir.join("warn.toml");
        fs::write(
            &warn,
            "[theme]\ncustom_palette = \"Old\"\nunknown_flag = 1\n",
        )
        .expect("write warn");
        let rep_warn = Config::validate_file(&warn);
        assert!(rep_warn.ok && !rep_warn.has_errors() && rep_warn.warnings.len() == 2);

        let bad = dir.join("bad.toml");
        fs::write(&bad, "[accessibility]\nfont_scale = 9.5\n").expect("write bad");
        let rep_bad = Config::validate_file(&bad);
        assert!(!rep_bad.ok && rep_bad.has_errors());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_store_persists_canvas_widgets_preserving_comments() {
        let dir = std::env::temp_dir().join(format!("kaze-canvas-cfg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let cfg_path = dir.join("config.toml");
        let settings_path = dir.join("settings.toml");
        fs::write(&cfg_path, "[canvas]\ngrid_size = 16\n").expect("write cfg");
        fs::write(
            &settings_path,
            "# Keep my comment\n[theme]\nmode = \"dark\"\n\n[[canvas.widgets]] # widget header\n# widget note\nid = \"clock-1\" # chosen ID\n",
        )
        .expect("write settings");

        let mut w = crate::canvas::CanvasWidget {
            id: "clock-1".into(),
            kind: crate::canvas::CanvasWidgetKind::Clock,
            layer: crate::canvas::CanvasLayer::Lockscreen,
            x: 120.0,
            y: 80.0,
            width: 240.0,
            height: 112.0,
            rotation_deg: 15.0,
            flip_x: true,
            ..Default::default()
        };
        w.normalize();
        SettingsStore::set_canvas_widgets(&cfg_path, &settings_path, std::slice::from_ref(&w))
            .expect("persist canvas");

        let raw = fs::read_to_string(&settings_path).expect("read settings");
        for comment in [
            "# Keep my comment",
            "# widget header",
            "# widget note",
            "# chosen ID",
        ] {
            assert_eq!(raw.matches(comment).count(), 1, "{raw}");
        }
        let loaded = Config::load_layered(&cfg_path, Some(&settings_path)).expect("load layered");
        assert_eq!(loaded.canvas.grid_size, 16);
        assert_eq!(loaded.canvas.widgets.len(), 1);
        assert_eq!(loaded.canvas.widgets[0], w);

        let _ = fs::remove_dir_all(&dir);
    }
}
