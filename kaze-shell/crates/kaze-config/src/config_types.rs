use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use serde::{de, ser::SerializeMap, Deserialize, Deserializer, Serialize, Serializer};

use crate::{
    color_spec::{ColorRole, ColorSpec, InvalidColorSpec},
    config_limits::{CLIPBOARD_HISTORY_DEFAULT_ENTRIES, NOTIFICATION_MAX_VISIBLE_DEFAULT},
    toml_util::{config_enum, Table, Value},
    widget_config::{builtin_widgets, read_bar_widget_config},
    widget_setting_value::{
        read_widget_setting_value, WidgetSettingStringMap, WidgetSettingValue, WidgetSettings,
    },
};

pub use crate::widget_config::WidgetConfig;

pub const BAR_REVEAL_DELAY_MS: i32 = 100;
pub const BAR_REVEAL_DURATION_MS: i32 = 200;
pub const CAPSULE_GROUP_TOKEN_PREFIX: &str = "group:";

const BORDER_WIDTH: f32 = 1.0;
const BAR_CAPSULE_PADDING: f32 = 6.0;
const BAR_RADIUS: i32 = 12;
const DOCK_RADIUS: i32 = 16;
const OFFICIAL_SOURCE: &str = "https://github.com/kaze-shell/official-plugins";
const COMMUNITY_SOURCE: &str = "https://github.com/kaze-shell/community-plugins";

macro_rules! config_struct {
    ($name:ident { $($(#[$attr:meta])* $field:ident: $ty:ty $(= $value:expr)?,)* }) => {
        #[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
        #[serde(default)]
        pub struct $name {
            $($(#[$attr])* pub $field: $ty,)*
        }

        impl Default for $name {
            fn default() -> Self {
                Self { $($field: config_struct!(@default $($value)?),)* }
            }
        }
    };
    (@default $value:expr) => { $value };
    (@default) => { Default::default() };
}

config_enum! { BarAccordionDirection = End { End => "end", Start => "start" } }
config_enum! {
    SessionActionButtonVariant = Default {
        Default => "default", Primary => "primary", Secondary => "secondary",
        Destructive => "destructive", Outline => "outline", Ghost => "ghost",
    }
}
config_enum! {
    WallpaperFillMode = Crop {
        Center => "center", Crop => "crop", Fit => "fit", Stretch => "stretch", Repeat => "repeat", Span => "span",
    }
}

macro_rules! transition_enum {
    ($name:ident) => {
        config_enum! {
            $name = Fade {
                Fade => "fade", Wipe => "wipe", Disc => "disc", Stripes => "stripes", Zoom => "zoom",
                Honeycomb => "honeycomb", Vortex => "vortex", Pixel => "pixel", Diamond => "diamond",
                Golden => "golden", Melt => "melt", Crt => "crt",
            }
        }
    };
}
transition_enum!(WallpaperTransition);
transition_enum!(LockscreenTransition);

config_enum! { WallpaperAutomationOrder = Random { Random => "random", Alphabetical => "alphabetical" } }
config_enum! { DockEdge = Bottom { Top => "top", Bottom => "bottom", Left => "left", Right => "right" } }
config_enum! { DockLauncherPosition = None { None => "none", Start => "start", End => "end" } }
config_enum! {
    ClipboardAutoPasteMode = Auto {
        Off => "off", Auto => "auto", CtrlV => "ctrl_v", CtrlShiftV => "ctrl_shift_v", ShiftInsert => "shift_insert",
    }
}
config_enum! { StorageKeySource = SecretService { SecretService => "secret-service", File => "file" } }
config_enum! { PasswordMaskStyle = CircleFilled { CircleFilled => "default", RandomIcons => "random" } }
config_enum! {
    ShadowDirection = Down {
        Center => "center", Down => "down", Up => "up", Left => "left", Right => "right",
        DownLeft => "down_left", DownRight => "down_right", UpLeft => "up_left", UpRight => "up_right",
    }
}
config_enum! { PanelTransparencyMode = Solid { Solid => "solid", Soft => "soft", Glass => "glass" } }
config_enum! { PanelPlacement = Attached { Attached => "attached", Floating => "floating" } }
config_enum! {
    ScreenshotRegionModifier = None {
        None => "none", Super => "super", Ctrl => "ctrl", Alt => "alt", Shift => "shift", Space => "space",
    }
}
config_enum! { ScreenshotFormat = Png { Png => "png", Jpeg => "jpeg", Webp => "webp", Jxl => "jxl" } }
config_enum! { LauncherSearchPosition = Bottom { Top => "top", Bottom => "bottom" } }
config_enum! { LauncherLayout = Full { Full => "full", Simple => "simple" } }
config_enum! {
    LauncherDefaultView = Recent { Recent => "recent", Pinned => "pinned", All => "all", Categories => "categories" }
}
config_enum! {
    WindowSwitcherStyle = Carousel { Carousel => "carousel", Compact => "compact", Icons => "icons", Grid => "grid" }
}
config_enum! { CalendarCredentialSource = SecretService { SecretService => "secret-service", File => "file" } }
config_enum! {
    BrightnessBackendPreference = Auto { Auto => "auto", None => "none", Backlight => "backlight", Ddcutil => "ddcutil" }
}
config_enum! {
    KeybindAction {
        Validate => "validate", Cancel => "cancel", Left => "left", Right => "right", Up => "up", Down => "down",
        TabNext => "tab_next", TabPrevious => "tab_previous", CategoryNext => "category_next",
        CategoryPrevious => "category_previous", Delete => "delete", Copy => "copy", Save => "save",
        SelectAll => "select_all",
    }
}
config_enum! {
    HookKind {
        Started => "started", WallpaperChanged => "wallpaper_changed", ColorsChanged => "colors_changed",
        ThemeModeChanged => "theme_mode_changed", SessionLocked => "session_locked", SessionUnlocked => "session_unlocked",
        LoggingOut => "logging_out", Rebooting => "rebooting", ShuttingDown => "shutting_down", WifiEnabled => "wifi_enabled",
        WifiDisabled => "wifi_disabled", BluetoothEnabled => "bluetooth_enabled", BluetoothDisabled => "bluetooth_disabled",
        BatteryCharging => "battery_charging", BatteryDischarging => "battery_discharging", BatteryPlugged => "battery_plugged",
        BatteryPercentageChanged => "battery_percentage_changed", PowerProfileChanged => "power_profile_changed",
        OnDndChange => "on_dnd_change", OnLayoutChange => "on_layout_change",
    }
}
config_enum! { PaletteSource = Builtin { Builtin => "builtin", Wallpaper => "wallpaper", Community => "community", Custom => "custom" } }
config_enum! { ThemeMode = Dark { Dark => "dark", Light => "light", Auto => "auto" } }
config_enum! { ShellThemeMode = Follow { Follow => "follow", Dark => "dark", Light => "light", Auto => "auto" } }
config_enum! { TerminalColors = Palette { Palette => "palette", Standard => "standard" } }
config_enum! { ControlCenterSidebarMode = Compact { Full => "full", Compact => "compact", None => "none" } }
config_enum! { PluginSourceKind = Git { Git => "git", Path => "path" } }
config_enum! { PluginAutoUpdateMode = All { None => "none", Official => "official", All => "all" } }

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LengthUnit {
    #[default]
    Pixels,
    Percent,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LengthSpec {
    pub value: i32,
    pub unit: LengthUnit,
}

impl LengthSpec {
    pub const fn from_pixels(value: i32) -> Self {
        Self {
            value,
            unit: LengthUnit::Pixels,
        }
    }

    pub const fn from_percent(value: i32) -> Self {
        Self {
            value,
            unit: LengthUnit::Percent,
        }
    }

    pub const fn resolve(self, axis_length: i32) -> i32 {
        match self.unit {
            LengthUnit::Pixels => self.value,
            LengthUnit::Percent => (axis_length as i64 * self.value as i64 / 100) as i32,
        }
    }

    pub const fn px(self) -> i32 {
        match self.unit {
            LengthUnit::Pixels => self.value,
            LengthUnit::Percent => 0,
        }
    }
}

pub fn parse_percent_length(text: &str) -> Option<LengthSpec> {
    let digits = text.trim().strip_suffix('%')?;
    if digits.starts_with('+') {
        return None;
    }
    digits.parse().ok().map(LengthSpec::from_percent)
}

impl fmt::Display for LengthSpec {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.value.fmt(out)?;
        if self.unit == LengthUnit::Percent {
            out.write_str("%")?;
        }
        Ok(())
    }
}

pub fn format_length(length: &LengthSpec) -> String {
    length.to_string()
}

impl Serialize for LengthSpec {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.unit {
            LengthUnit::Pixels => serializer.serialize_i32(self.value),
            LengthUnit::Percent => serializer.collect_str(self),
        }
    }
}

impl<'de> Deserialize<'de> for LengthSpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Pixels(i32),
            Percent(String),
        }

        match Wire::deserialize(deserializer)? {
            Wire::Pixels(value) => Ok(Self::from_pixels(value)),
            Wire::Percent(text) => parse_percent_length(&text)
                .ok_or_else(|| de::Error::custom("expected a whole percentage")),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CapsuleBorder {
    #[default]
    Unspecified,
    None,
    Color(ColorSpec),
}

impl CapsuleBorder {
    pub const fn is_specified(&self) -> bool {
        !matches!(self, Self::Unspecified)
    }

    pub const fn color(self) -> Option<ColorSpec> {
        match self {
            Self::Color(color) => Some(color),
            _ => None,
        }
    }

    fn is_unspecified(&self) -> bool {
        !self.is_specified()
    }
}

impl Serialize for CapsuleBorder {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Unspecified => serializer.serialize_none(),
            Self::None => serializer.serialize_str(""),
            Self::Color(color) => color.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for CapsuleBorder {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.trim().is_empty() {
            Ok(Self::None)
        } else {
            text.parse().map(Self::Color).map_err(de::Error::custom)
        }
    }
}

config_struct! {
    BarCapsuleGroupStyle {
        id: String,
        members: Vec<String>,
        enabled: bool = true,
        fill: ColorSpec = ColorSpec::Role(ColorRole::SurfaceContainer),
        #[serde(skip_serializing_if = "CapsuleBorder::is_unspecified")]
        border: CapsuleBorder,
        border_width: f32 = BORDER_WIDTH,
        foreground: Option<ColorSpec>,
        padding: f32 = BAR_CAPSULE_PADDING,
        radius: Option<f32>,
        opacity: f32 = 1.0,
        accordion: bool,
        accordion_direction: BarAccordionDirection,
        #[serde(rename = "accordion_duration")]
        accordion_duration_ms: Option<i32>,
        accordion_delay_ms: Option<i32>,
        widget_spacing: Option<i32>,
    }
}

config_struct! {
    BarDeadZoneOverride {
        actions: Option<WidgetSettingStringMap>,
        click_through: Option<bool>,
    }
}

impl BarDeadZoneOverride {
    fn is_empty(&self) -> bool {
        self.actions.is_none() && self.click_through.is_none()
    }
}

config_struct! {
    BarMonitorOverride {
        #[serde(skip)]
        table_name: String,
        r#match: String,
        position: Option<String>,
        enabled: Option<bool>,
        auto_hide: Option<bool>,
        auto_hide_delay_ms: Option<i32>,
        smart_auto_hide: Option<bool>,
        auto_hide_reserve_space: Option<bool>,
        show_on_workspace_switch: Option<bool>,
        reserve_space: Option<bool>,
        layer: Option<String>,
        thickness: Option<i32>,
        background_opacity: Option<f32>,
        compositor_blur: Option<bool>,
        border: Option<ColorSpec>,
        border_width: Option<f32>,
        radius: Option<i32>,
        radius_top_left: Option<i32>,
        radius_top_right: Option<i32>,
        radius_bottom_left: Option<i32>,
        radius_bottom_right: Option<i32>,
        concave_edge_corners: Option<bool>,
        margin_ends: Option<LengthSpec>,
        margin_edge: Option<i32>,
        margin_opposite_edge: Option<i32>,
        padding: Option<i32>,
        widget_spacing: Option<i32>,
        shadow: Option<bool>,
        contact_shadow: Option<bool>,
        panel_overlap: Option<i32>,
        capsule_thickness: Option<f32>,
        #[serde(deserialize_with = "deserialize_trimmed_optional")]
        font_family: Option<String>,
        scale: Option<f32>,
        font_scale: Option<f32>,
        #[serde(rename = "start")]
        start_widgets: Option<Vec<String>>,
        #[serde(rename = "center")]
        center_widgets: Option<Vec<String>>,
        #[serde(rename = "end")]
        end_widgets: Option<Vec<String>>,
        #[serde(rename = "capsule")]
        widget_capsule_default: Option<bool>,
        #[serde(rename = "capsule_fill")]
        widget_capsule_fill: Option<ColorSpec>,
        #[serde(rename = "capsule_border", skip_serializing_if = "CapsuleBorder::is_unspecified")]
        widget_capsule_border: CapsuleBorder,
        #[serde(rename = "capsule_foreground")]
        widget_capsule_foreground: Option<ColorSpec>,
        #[serde(rename = "color")]
        widget_color: Option<ColorSpec>,
        #[serde(rename = "icon_color")]
        widget_icon_color: Option<ColorSpec>,
        #[serde(rename = "capsule_group")]
        widget_capsule_groups: Option<Vec<BarCapsuleGroupStyle>>,
        #[serde(rename = "capsule_padding")]
        widget_capsule_padding: Option<f64>,
        #[serde(rename = "capsule_radius")]
        widget_capsule_radius: Option<f64>,
        #[serde(rename = "capsule_opacity")]
        widget_capsule_opacity: Option<f64>,
        #[serde(rename = "capsule_border_width")]
        widget_capsule_border_width: Option<f32>,
        hover_highlight: Option<bool>,
        show_tooltip: Option<bool>,
        #[serde(skip_serializing_if = "BarDeadZoneOverride::is_empty")]
        dead_zone: BarDeadZoneOverride,
    }
}

config_struct! {
    BarDeadZoneConfig {
        actions: WidgetSettingStringMap,
        click_through: bool,
    }
}

config_struct! {
    BarConfig {
        actions: WidgetSettingStringMap,
        #[serde(skip)]
        name: String = "default".into(),
        position: String = "top".into(),
        enabled: bool = true,
        auto_hide: bool,
        auto_hide_delay_ms: i32,
        smart_auto_hide: bool,
        auto_hide_reserve_space: bool,
        show_on_workspace_switch: bool = true,
        reserve_space: bool = true,
        layer: String = "top".into(),
        thickness: i32 = 34,
        background_opacity: f32 = 1.0,
        compositor_blur: bool = true,
        border: ColorSpec = ColorSpec::Role(ColorRole::OutlineVariant),
        border_width: f32,
        radius: i32 = BAR_RADIUS,
        radius_top_left: i32 = BAR_RADIUS,
        radius_top_right: i32 = BAR_RADIUS,
        radius_bottom_left: i32 = BAR_RADIUS,
        radius_bottom_right: i32 = BAR_RADIUS,
        concave_edge_corners: bool = true,
        margin_ends: LengthSpec = LengthSpec::from_pixels(100),
        margin_edge: i32,
        margin_opposite_edge: i32,
        padding: i32 = 14,
        widget_spacing: i32 = 6,
        shadow: bool = true,
        contact_shadow: bool,
        panel_overlap: i32 = 1,
        capsule_thickness: f32 = 0.76,
        scale: f32 = 1.0,
        font_scale: f32 = 1.0,
        font_weight: i32 = 700,
        #[serde(deserialize_with = "deserialize_trimmed_optional")]
        font_family: Option<String>,
        #[serde(rename = "start")]
        start_widgets: Vec<String> = strings(["launcher", "wallpaper", "workspaces"]),
        #[serde(rename = "center")]
        center_widgets: Vec<String> = strings(["clock"]),
        #[serde(rename = "end")]
        end_widgets: Vec<String> = strings([
            "media", "tray", "notifications", "clipboard", "network", "bluetooth", "volume",
            "brightness", "battery", "control-center", "session",
        ]),
        #[serde(rename = "capsule")]
        widget_capsule_default: bool,
        #[serde(rename = "capsule_fill")]
        widget_capsule_fill: ColorSpec = ColorSpec::Role(ColorRole::SurfaceContainer),
        #[serde(rename = "capsule_foreground")]
        widget_capsule_foreground: Option<ColorSpec>,
        #[serde(rename = "color")]
        widget_color: Option<ColorSpec>,
        #[serde(rename = "icon_color")]
        widget_icon_color: Option<ColorSpec>,
        #[serde(rename = "capsule_group")]
        widget_capsule_groups: Vec<BarCapsuleGroupStyle>,
        #[serde(rename = "capsule_padding")]
        widget_capsule_padding: f32 = BAR_CAPSULE_PADDING,
        #[serde(rename = "capsule_radius")]
        widget_capsule_radius: Option<f64>,
        #[serde(rename = "capsule_opacity")]
        widget_capsule_opacity: f32 = 1.0,
        #[serde(rename = "capsule_border", skip_serializing_if = "CapsuleBorder::is_unspecified")]
        widget_capsule_border: CapsuleBorder,
        #[serde(rename = "capsule_border_width")]
        widget_capsule_border_width: f32 = BORDER_WIDTH,
        hover_highlight: bool = false,
        show_tooltip: bool = true,
        dead_zone: BarDeadZoneConfig,
        #[serde(rename = "monitor", with = "named_map", skip_serializing_if = "Vec::is_empty")]
        monitor_overrides: Vec<BarMonitorOverride>,
    }
}

config_struct! { ShortcutConfig { r#type: String, } }

config_struct! {
    SessionPanelActionConfig {
        #[serde(deserialize_with = "deserialize_trimmed_lowercase")]
        action: String,
        enabled: bool = true,
        #[serde(deserialize_with = "deserialize_trimmed_optional", serialize_with = "serialize_optional_display")]
        command: Option<String>,
        #[serde(deserialize_with = "deserialize_trimmed_optional", serialize_with = "serialize_optional_display")]
        label: Option<String>,
        #[serde(deserialize_with = "deserialize_trimmed_optional", serialize_with = "serialize_optional_display")]
        glyph: Option<String>,
        variant: SessionActionButtonVariant,
        #[serde(deserialize_with = "deserialize_optional_chord", serialize_with = "serialize_optional_display")]
        shortcut: Option<KeyChord>,
        #[serde(deserialize_with = "deserialize_lockscreen_chord", serialize_with = "serialize_optional_display")]
        lockscreen_shortcut: Option<KeyChord>,
        countdown_seconds: f64,
    }
}

config_struct! {
    ShellSessionPowerConfig {
        #[serde(deserialize_with = "deserialize_trimmed_optional")]
        suspend: Option<String>,
        #[serde(deserialize_with = "deserialize_trimmed_optional")]
        reboot: Option<String>,
        #[serde(deserialize_with = "deserialize_trimmed_optional")]
        shutdown: Option<String>,
    }
}

config_struct! {
    ShellSessionConfig {
        actions: Vec<SessionPanelActionConfig> = default_session_panel_actions(),
        grid: bool,
        grid_columns: i32 = 3,
        show_shortcuts: bool = true,
        power: ShellSessionPowerConfig,
    }
}

config_struct! {
    ShellGreeterSyncConfig {
        #[serde(deserialize_with = "deserialize_trimmed", skip_serializing_if = "String::is_empty")]
        privilege_command: String,
        auto_sync: bool,
    }
}

config_struct! {
    IdleBehaviorConfig {
        #[serde(skip)]
        name: String,
        enabled: bool = true,
        #[serde(rename = "timeout")]
        timeout_seconds: f64,
        #[serde(deserialize_with = "deserialize_trimmed")]
        action: String,
        command: String,
        resume_command: String,
        #[serde(skip_serializing_if = "is_true")]
        lock_before_suspend: bool = true,
        #[serde(rename = "locked_timeout")]
        locked_timeout_seconds: f64,
    }
}

config_struct! {
    IdleConfig {
        #[serde(flatten, with = "idle_wire")]
        behaviors: Vec<IdleBehaviorConfig> = default_idle_behaviors(),
        pre_action_fade_seconds: f32 = 2.0,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IdleActionKind {
    #[default]
    None,
    Command,
    Lock,
    ScreenOff,
    ScreenOn,
    Suspend,
    LockAndSuspend,
}

config_struct! {
    IdleActionRequest {
        kind: IdleActionKind,
        command: String,
        lock_before_suspend: bool = true,
    }
}

config_struct! {
    ResolvedIdleBehavior {
        idle_action: IdleActionRequest,
        resume_action: IdleActionRequest,
        resume_command: String,
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ConfigOverrideValue {
    Bool(bool),
    Integer(i64),
    Float(f64),
    String(String),
    Strings(Vec<String>),
    Shortcuts(Vec<ShortcutConfig>),
    SessionActions(Vec<SessionPanelActionConfig>),
    IdleBehaviors(Vec<IdleBehaviorConfig>),
    NotificationFilters(Vec<NotificationFilterConfig>),
    KeyChords(Vec<KeyChord>),
    CapsuleGroups(Vec<BarCapsuleGroupStyle>),
}

config_struct! {
    WidgetBarCapsuleSpec {
        enabled: bool,
        fill: ColorSpec = ColorSpec::Role(ColorRole::SurfaceContainer),
        group: String,
        border: Option<ColorSpec>,
        border_width: f32 = BORDER_WIDTH,
        foreground: Option<ColorSpec>,
        padding: f32 = BAR_CAPSULE_PADDING,
        radius: Option<f32>,
        opacity: f32 = 1.0,
        hover_highlight: bool = false,
        accordion: bool,
        accordion_direction: BarAccordionDirection,
        accordion_duration_ms: Option<f32>,
        accordion_delay_ms: Option<f32>,
        widget_spacing: Option<f32>,
    }
}

config_struct! {
    CommonWidgetOptions {
        enabled: bool = true,
        anchor: bool,
        interactive: bool = true,
        content_scale: f32 = 1.0,
        font_scale: f32 = 1.0,
        show_tooltip: bool = true,
        color: Option<ColorSpec>,
        icon_color: Option<ColorSpec>,
        label_font_weight: Option<i64>,
        label_font_family: String,
        custom_label: String,
        show_glyph: bool = true,
        capsule: WidgetBarCapsuleSpec,
        scroll_repeat: String = "auto".into(),
        enable_scroll: bool = true,
    }
}

config_struct! {
    WallpaperMonitorOverride {
        r#match: String,
        enabled: Option<bool>,
        #[serde(deserialize_with = "deserialize_optional_color")]
        fill_color: Option<ColorSpec>,
        directory: Option<String>,
        directory_light: Option<String>,
        directory_dark: Option<String>,
    }
}

config_struct! {
    WallpaperAutomationConfig {
        enabled: bool,
        interval_seconds: i32 = 1800,
        order: WallpaperAutomationOrder,
        recursive: bool,
        pause_on_fullscreen: bool,
    }
}

config_struct! {
    WallpaperConfig {
        enabled: bool = true,
        fill_mode: WallpaperFillMode,
        #[serde(deserialize_with = "deserialize_optional_color", serialize_with = "serialize_optional_display")]
        fill_color: Option<ColorSpec>,
        #[serde(rename = "transition")]
        transitions: Vec<WallpaperTransition> = WallpaperTransition::VALUES.to_vec(),
        #[serde(rename = "transition_duration")]
        transition_duration_ms: f32 = 1500.0,
        edge_smoothness: f32 = 0.3,
        transition_on_startup: bool,
        sync_transitions: bool = true,
        directory: String,
        directory_light: String,
        directory_dark: String,
        per_monitor_directories: bool,
        automation: WallpaperAutomationConfig,
        #[serde(rename = "monitor", with = "named_map", skip_serializing_if = "Vec::is_empty")]
        monitor_overrides: Vec<WallpaperMonitorOverride>,
    }
}

config_struct! {
    BackdropConfig {
        enabled: bool,
        blur_intensity: f32 = 0.5,
        tint_intensity: f32 = 0.3,
    }
}

config_struct! {
    LockscreenConfig {
        enabled: bool = true,
        lock_before_suspend: bool = true,
        dnd: bool,
        auto_dnd: bool,
        grace_period_seconds: i32,
        fingerprint: bool = true,
        allow_empty_password: bool,
        blurred_desktop: bool,
        #[serde(rename = "transition")]
        transitions: Vec<LockscreenTransition> = LockscreenTransition::VALUES.to_vec(),
        #[serde(rename = "transition_duration")]
        transition_duration_ms: f32 = 1500.0,
        edge_smoothness: f32 = 0.3,
        blur_intensity: f32 = 0.5,
        tint_intensity: f32 = 0.3,
        tint_color: ColorSpec = ColorSpec::Role(ColorRole::Surface),
        wallpaper: String,
        monitors: Vec<String>,
    }
}

config_struct! {
    DockMonitorOverride {
        #[serde(skip)]
        table_name: String,
        r#match: String,
        enabled: Option<bool>,
        position: Option<DockEdge>,
        active_monitor_only: Option<bool>,
        icon_size: Option<i32>,
        icon_shadow: Option<bool>,
        icon_saturation: Option<f32>,
        colorize_icons: Option<bool>,
        main_axis_padding: Option<i32>,
        cross_axis_padding: Option<i32>,
        item_spacing: Option<i32>,
        background_opacity: Option<f32>,
        compositor_blur: Option<bool>,
        border: Option<ColorSpec>,
        border_width: Option<f32>,
        radius: Option<i32>,
        radius_top_left: Option<i32>,
        radius_top_right: Option<i32>,
        radius_bottom_left: Option<i32>,
        radius_bottom_right: Option<i32>,
        concave_edge_corners: Option<bool>,
        margin_ends: Option<i32>,
        margin_edge: Option<i32>,
        shadow: Option<bool>,
        show_running: Option<bool>,
        auto_hide: Option<bool>,
        smart_auto_hide: Option<bool>,
        auto_hide_reveal_delay_ms: Option<i32>,
        layer: Option<String>,
        reserve_space: Option<bool>,
        active_scale: Option<f32>,
        inactive_scale: Option<f32>,
        magnification: Option<bool>,
        magnification_scale: Option<f32>,
        active_opacity: Option<f32>,
        inactive_opacity: Option<f32>,
        show_dots: Option<bool>,
        show_instance_count: Option<bool>,
        launcher_position: Option<DockLauncherPosition>,
        launcher_icon: Option<String>,
        launcher_custom_image: Option<String>,
        launcher_custom_image_colorize: Option<bool>,
        pinned: Option<Vec<String>>,
    }
}

config_struct! {
    DockConfig {
        enabled: bool,
        position: DockEdge,
        active_monitor_only: bool,
        icon_shadow: bool,
        icon_size: i32 = 48,
        main_axis_padding: i32 = 16,
        cross_axis_padding: i32 = 8,
        item_spacing: i32 = 6,
        background_opacity: f32 = 0.88,
        compositor_blur: bool = true,
        border: ColorSpec = ColorSpec::Role(ColorRole::OutlineVariant),
        border_width: f32,
        radius: i32 = DOCK_RADIUS,
        radius_top_left: i32 = DOCK_RADIUS,
        radius_top_right: i32 = DOCK_RADIUS,
        radius_bottom_left: i32 = DOCK_RADIUS,
        radius_bottom_right: i32 = DOCK_RADIUS,
        concave_edge_corners: bool = true,
        margin_ends: i32,
        margin_edge: i32,
        shadow: bool = true,
        show_running: bool = true,
        auto_hide: bool,
        smart_auto_hide: bool,
        auto_hide_reveal_delay_ms: i32 = 250,
        layer: String = "top".into(),
        reserve_space: bool = true,
        active_scale: f32 = 1.0,
        inactive_scale: f32 = 0.85,
        magnification: bool = true,
        magnification_scale: f32 = 1.45,
        active_opacity: f32 = 1.0,
        inactive_opacity: f32 = 0.85,
        icon_saturation: f32 = 1.0,
        colorize_icons: bool,
        show_dots: bool,
        show_instance_count: bool = true,
        launcher_position: DockLauncherPosition,
        launcher_icon: String = "grid-dots".into(),
        launcher_custom_image: String,
        launcher_custom_image_colorize: bool,
        pinned: Vec<String>,
        #[serde(rename = "monitor", with = "named_map", skip_serializing_if = "Vec::is_empty")]
        monitor_overrides: Vec<DockMonitorOverride>,
    }
}

config_struct! {
    DesktopWidgetsGridState {
        visible: bool = true,
        cell_size: i32 = 16,
        major_interval: i32 = 4,
    }
}

config_struct! {
    DesktopWidgetState {
        #[serde(skip_serializing)]
        id: String,
        r#type: String = "clock".into(),
        #[serde(rename = "output")]
        output_name: String,
        cx: f32,
        cy: f32,
        placement_width: f32,
        placement_height: f32,
        box_width: f32,
        box_height: f32,
        #[serde(rename = "rotation")]
        rotation_rad: f32,
        #[serde(skip_serializing_if = "is_false")]
        flip_x: bool,
        #[serde(skip_serializing_if = "is_false")]
        flip_y: bool,
        enabled: bool = true,
        #[serde(deserialize_with = "deserialize_widget_settings")]
        settings: WidgetSettings,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WidgetPlacementConfig<const ENABLED_DEFAULT: bool> {
    pub enabled: bool,
    pub schema_version: i32,
    pub grid: DesktopWidgetsGridState,
    pub widgets: Vec<DesktopWidgetState>,
}

impl<const ENABLED_DEFAULT: bool> Default for WidgetPlacementConfig<ENABLED_DEFAULT> {
    fn default() -> Self {
        Self {
            enabled: ENABLED_DEFAULT,
            schema_version: 2,
            grid: DesktopWidgetsGridState::default(),
            widgets: Vec::new(),
        }
    }
}

impl<const ENABLED_DEFAULT: bool> Serialize for WidgetPlacementConfig<ENABLED_DEFAULT> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(5))?;
        map.serialize_entry("enabled", &self.enabled)?;
        map.serialize_entry("schema_version", &self.schema_version)?;
        map.serialize_entry("grid", &self.grid)?;
        let order: Vec<&str> = self
            .widgets
            .iter()
            .filter(|widget| !widget.id.is_empty())
            .map(|widget| widget.id.as_str())
            .collect();
        map.serialize_entry("widget_order", &order)?;
        let widgets: BTreeMap<&str, &DesktopWidgetState> = self
            .widgets
            .iter()
            .filter(|widget| !widget.id.is_empty())
            .map(|widget| (widget.id.as_str(), widget))
            .collect();
        map.serialize_entry("widget", &widgets)?;
        map.end()
    }
}

impl<'de, const ENABLED_DEFAULT: bool> Deserialize<'de> for WidgetPlacementConfig<ENABLED_DEFAULT> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut table = Table::deserialize(deserializer)?;
        let enabled = table
            .remove("enabled")
            .and_then(|value| value.as_bool())
            .unwrap_or(ENABLED_DEFAULT);
        let schema_version = table
            .remove("schema_version")
            .and_then(|value| value.as_integer())
            .and_then(|value| i32::try_from(value).ok())
            .unwrap_or(2);
        let grid = match table.remove("grid") {
            Some(value) => value.try_into().map_err(de::Error::custom)?,
            None => DesktopWidgetsGridState::default(),
        };
        let widgets = placements_wire::from_table(&mut table).map_err(de::Error::custom)?;
        Ok(Self {
            enabled,
            schema_version,
            grid,
            widgets,
        })
    }
}

pub type DesktopWidgetsConfig = WidgetPlacementConfig<true>;
pub type LockscreenWidgetsConfig = WidgetPlacementConfig<false>;

config_struct! {
    OsdKindsConfig {
        volume: bool = true,
        volume_output: bool = true,
        volume_input: bool = true,
        brightness: bool = true,
        wifi: bool = true,
        bluetooth: bool = true,
        power_profile: bool = true,
        caffeine: bool = true,
        nightlight: bool = true,
        dnd: bool = true,
        lock_keys: bool = true,
        keyboard_layout: bool = true,
        media: bool = true,
        media_volume: bool = true,
        privacy: bool = true,
        keyboard_backlight: bool = true,
        custom: bool = true,
    }
}

config_struct! {
    OsdConfig {
        enabled: bool = true,
        position: String = "top_center".into(),
        position_vertical: String = "top_center".into(),
        orientation: String = "horizontal".into(),
        hide_delay_ms: i32 = 1400,
        scale: f32 = 1.0,
        background_opacity: f32 = 0.97,
        border: bool = true,
        border_color: ColorSpec = ColorSpec::Role(ColorRole::OutlineVariant),
        border_width: f32 = BORDER_WIDTH,
        follow_focused_output: bool,
        offset_x: i32 = 20,
        offset_y: i32 = 8,
        monitors: Vec<String>,
        kinds: OsdKindsConfig,
    }
}

config_struct! {
    NotificationFilterConfig {
        #[serde(skip)]
        name: String,
        enabled: bool = true,
        r#match: String,
        match_content: String,
        show_toast: bool = true,
        save_history: bool = true,
        play_sound: bool = true,
        bypass_dnd: bool,
        allow_permanent: bool = true,
        override_duration: Option<i32>,
        allowed_urgencies: Vec<String>,
    }
}

config_struct! {
    NotificationConfig {
        enable_daemon: bool = true,
        show_app_name: bool = true,
        colorize_icons: bool,
        show_actions: bool = true,
        show_progress_bar: bool = true,
        group_by_app: bool = true,
        position: String = "top_right".into(),
        layer: String = "top".into(),
        scale: f32 = 1.0,
        width: i32 = Self::DEFAULT_WIDTH,
        background_opacity: f32 = 0.97,
        border: bool = true,
        border_color: ColorSpec = ColorSpec::Role(ColorRole::OutlineVariant),
        border_width: f32 = BORDER_WIDTH,
        follow_focused_output: bool,
        offset_x: i32 = 20,
        offset_y: i32 = 8,
        monitors: Vec<String>,
        newest_on_edge: bool,
        collapse_on_dismiss: bool = true,
        keep_dismissed_in_history: bool = true,
        history_retention_hours: i32,
        max_visible: i32 = NOTIFICATION_MAX_VISIBLE_DEFAULT as i32,
        #[serde(flatten, with = "notification_filters_wire")]
        filters: Vec<NotificationFilterConfig>,
    }
}

impl NotificationConfig {
    pub const DEFAULT_WIDTH: i32 = 360;
}

config_struct! {
    DmenuEntryConfig {
        #[serde(skip)]
        id: String,
        command: String,
        #[serde(deserialize_with = "deserialize_trimmed_optional", serialize_with = "serialize_optional_display")]
        exec: Option<String>,
        #[serde(deserialize_with = "deserialize_trimmed_optional", serialize_with = "serialize_optional_display")]
        prefix: Option<String>,
        #[serde(deserialize_with = "deserialize_trimmed_optional", serialize_with = "serialize_optional_display")]
        label: Option<String>,
        #[serde(deserialize_with = "deserialize_trimmed_optional", serialize_with = "serialize_optional_display")]
        glyph: Option<String>,
        global: bool,
        freeform: bool,
    }
}

config_struct! {
    LauncherProviderConfig {
        #[serde(skip)]
        name: String,
        prefix: String,
        global: Option<bool>,
    }
}

config_struct! {
    AnimationConfig {
        enabled: bool = true,
        speed: f32 = 1.0,
    }
}

config_struct! {
    ShadowStyle {
        direction: ShadowDirection,
        alpha: f32 = 0.55,
    }
}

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

config_struct! {
    PanelConfig {
        transparency_mode: PanelTransparencyMode,
        borders: bool = true,
        border_color: ColorSpec = ColorSpec::Role(ColorRole::OutlineVariant),
        border_width: f32 = BORDER_WIDTH,
        shadow: bool = true,
        list_item_background: bool,
        wallpaper_show_names: bool = true,
        floating_layer: String = "overlay".into(),
        launcher_placement: PanelPlacement = PanelPlacement::Floating,
        clipboard_placement: PanelPlacement = PanelPlacement::Floating,
        control_center_placement: PanelPlacement,
        wallpaper_placement: PanelPlacement,
        session_placement: PanelPlacement,
        polkit_placement: PanelPlacement = PanelPlacement::Floating,
        launcher_position: String = "center".into(),
        clipboard_position: String = "center".into(),
        control_center_position: String = "auto".into(),
        wallpaper_position: String = "auto".into(),
        session_position: String = "auto".into(),
        polkit_position: String = "center".into(),
        floating_offset: i32 = 8,
        open_near_click_control_center: bool,
        open_near_click_launcher: bool,
        open_near_click_clipboard: bool,
        open_near_click_wallpaper: bool,
        open_near_click_session: bool,
    }
}

config_struct! {
    DmenuConfig {
        #[serde(rename = "entry", with = "named_map", skip_serializing_if = "Vec::is_empty")]
        entries: Vec<DmenuEntryConfig>,
    }
}

config_struct! {
    PanelsConfig {
        ignored: Vec<String> = strings(["polkit", "setup-wizard", "test", "launcher"]),
    }
}

config_struct! {
    LauncherConfig {
        layout: LauncherLayout,
        width: i32 = Self::DEFAULT_WIDTH,
        search_position: LauncherSearchPosition,
        default_view: LauncherDefaultView,
        categories: bool = true,
        category_icons_only: bool,
        show_navigation_labels: bool = true,
        show_settings_button: bool = true,
        show_session_button: bool = true,
        show_icons: bool = true,
        colorize_icons: bool,
        show_app_origin_indicator: bool = true,
        compact: bool,
        app_grid: bool,
        show_app_actions: bool,
        track_usage: bool = true,
        sort_by_usage: bool = true,
        ignore_mouse: bool,
        pinned: Vec<String>,
        fetch_exchange_rates: bool = false,
        provider_prefix: String = "/".into(),
        auto_paste: ClipboardAutoPasteMode,
        dmenu: DmenuConfig,
        panels: PanelsConfig,
        #[serde(with = "named_map", skip_serializing_if = "Vec::is_empty")]
        providers: Vec<LauncherProviderConfig>,
    }
}

impl LauncherConfig {
    pub const DEFAULT_WIDTH: i32 = 760;
}

config_struct! { KeyboardLayoutConfig { custom_labels: WidgetSettingStringMap, } }
config_struct! {
    ScreenCornersConfig {
        enabled: bool,
        size: i32 = 32,
        frame_thickness: i32,
        surface_color: bool,
        follow_bar_edge: bool,
    }
}
config_struct! { MprisConfig { blacklist: Vec<String>, } }

config_struct! {
    ScreenshotConfig {
        save_to_file: bool = true,
        copy_to_clipboard: bool = true,
        freeze_screen: bool = true,
        confirm_region: bool,
        remember_last_region: bool,
        show_cursor: bool,
        annotate: bool,
        skip_annotate_on_copy_save: bool,
        close_on_copy: bool = true,
        close_on_save: bool = true,
        copy_on_close: bool,
        pipe_to_command: bool,
        pipe_command: String,
        directory: String,
        filename_pattern: String,
        append_mode_suffix: bool = true,
        format: ScreenshotFormat,
        quality: i32 = 90,
        region_modifier: ScreenshotRegionModifier,
        region_border_width: f32 = 2.0,
        region_dim_opacity: f32 = 0.65,
        show_region_hint: bool = true,
        show_region_dimensions: bool = true,
    }
}

config_struct! {
    PrivacyConfig {
        mic_filter_regex: String,
        cam_filter_regex: String,
        screen_filter_regex: String,
    }
}

config_struct! {
    WindowSwitcherConfig {
        style: WindowSwitcherStyle,
        mru: bool,
        show_caption: bool = true,
        show_count: bool = true,
        show_app_icon: bool = true,
        colorize_icons: bool,
        show_all_outputs: bool = true,
        current_workspace_only: bool,
    }
}

config_struct! {
    ShellConfig {
        corner_radius_scale: f32 = 1.0,
        button_borders: bool = true,
        input_borders: bool = true,
        popup_borders: bool = true,
        popup_shadows: bool = true,
        card_borders: bool = true,
        show_close_buttons: bool = true,
        #[serde(deserialize_with = "deserialize_trimmed", skip_serializing_if = "String::is_empty")]
        font_family: String,
        #[serde(skip_serializing_if = "String::is_empty")]
        lang: String,
        time_format: String = "{:%H:%M}".into(),
        date_format: String = "%A, %x".into(),
        #[serde(skip_serializing_if = "String::is_empty")]
        panel_anchor_bar: String,
        setup_wizard_enabled: bool = false,
        niri_overview_type_to_launch_enabled: bool,
        umbriel_overview_type_to_launch_enabled: bool,
        umbriel_audio_provider_enabled: bool,
        niri_overview_close_on_launch_enabled: bool,
        umbriel_overview_close_on_launch_enabled: bool,
        polkit_agent: bool = true,
        polkit_colorize_icons: bool,
        #[serde(rename = "password_style")]
        password_mask_style: PasswordMaskStyle,
        readline_shortcuts: bool,
        animation: AnimationConfig,
        avatar_path: String,
        circular_avatar: bool = true,
        settings_show_advanced: bool = true,
        settings_expand_all_groups: bool,
        settings_window_translucent: bool,
        show_location: bool = true,
        #[serde(deserialize_with = "deserialize_optional_color")]
        app_icon_color: Option<ColorSpec>,
        launch_apps_as_systemd_services: bool,
        launch_apps_custom_command: String,
        clipboard_enabled: bool = true,
        clipboard_keep_from_closed_apps: bool = true,
        clipboard_history_max_entries: i32 = CLIPBOARD_HISTORY_DEFAULT_ENTRIES as i32,
        clipboard_confirm_clear_history: bool = true,
        clipboard_text_archive: bool,
        clipboard_text_archive_path: String,
        screen_time_enabled: bool,
        screen_time_colorize_icons: bool,
        shared_gl_context: bool = true,
        render_backend: String = "auto".into(),
        disable_mipmaps: bool,
        clipboard_auto_paste: ClipboardAutoPasteMode,
        clipboard_image_action_command: String,
        shadow: ShadowStyle,
        panel: PanelConfig,
        launcher: LauncherConfig,
        window_switcher: WindowSwitcherConfig,
        keyboard_layout: KeyboardLayoutConfig,
        screen_corners: ScreenCornersConfig,
        mpris: MprisConfig,
        screenshot: ScreenshotConfig,
        privacy: PrivacyConfig,
        session: ShellSessionConfig,
        greeter_sync: ShellGreeterSyncConfig,
    }
}

config_struct! {
    WeatherConfig {
        enabled: bool = true,
        effects: bool = true,
        refresh_minutes: i32 = 30,
        unit: String = "metric".into(),
    }
}

config_struct! { StorageConfig { key_source: StorageKeySource, key_file: String, } }

config_struct! {
    CalendarAccount {
        #[serde(skip)]
        id: String,
        r#type: String,
        #[serde(rename = "name")]
        display_name: String,
        color: String,
        provider: String,
        server_url: String,
        username: String,
        calendars: Vec<String>,
        credential_source: CalendarCredentialSource,
        password_file: String,
        client_cert_file: String,
        client_key_file: String,
        path: String,
    }
}

config_struct! {
    CalendarReminders {
        enabled: bool = true,
        use_event_reminders: bool = true,
        default_lead_minutes: i32 = 10,
        all_day_digest_time: String = "09:00".into(),
    }
}

config_struct! {
    CalendarConfig {
        enabled: bool,
        dedupe_events: bool,
        dedupe_ignore_patterns: Vec<String>,
        refresh_minutes: i32 = 15,
        event_date_format: String = "%A %e %B".into(),
        event_time_format: String = "%H:%M".into(),
        reminders: CalendarReminders,
        #[serde(rename = "account", with = "named_map", skip_serializing_if = "Vec::is_empty")]
        accounts: Vec<CalendarAccount>,
    }
}

config_struct! {
    SystemMonitorConfig {
        enabled: bool = true,
        cpu_temp_sensor_path: String,
        cpu_poll_seconds: f32 = 2.0,
        gpu_poll_seconds: f32 = 5.0,
        memory_poll_seconds: f32 = 2.0,
        network_poll_seconds: f32 = 3.0,
        disk_poll_seconds: f32 = 10.0,
        cpu_usage_activity_threshold: f64 = 50.0,
        cpu_usage_critical_threshold: f64 = 90.0,
        cpu_temp_activity_threshold: f64 = 60.0,
        cpu_temp_critical_threshold: f64 = 85.0,
        cpu_freq_activity_threshold: f64 = 2.5,
        cpu_freq_critical_threshold: f64 = 4.5,
        gpu_temp_activity_threshold: f64 = 60.0,
        gpu_temp_critical_threshold: f64 = 85.0,
        gpu_usage_activity_threshold: f64 = 50.0,
        gpu_usage_critical_threshold: f64 = 95.0,
        gpu_vram_activity_threshold: f64 = 50.0,
        gpu_vram_critical_threshold: f64 = 90.0,
        ram_pct_activity_threshold: f64 = 60.0,
        ram_pct_critical_threshold: f64 = 90.0,
        swap_pct_activity_threshold: f64 = 20.0,
        swap_pct_critical_threshold: f64 = 80.0,
        disk_used_pct_activity_threshold: f64 = 80.0,
        disk_used_pct_critical_threshold: f64 = 95.0,
        disk_used_activity_threshold: f64 = 80.0,
        disk_used_critical_threshold: f64 = 95.0,
        disk_free_pct_activity_threshold: f64 = 80.0,
        disk_free_pct_critical_threshold: f64 = 95.0,
        disk_free_activity_threshold: f64 = 80.0,
        disk_free_critical_threshold: f64 = 95.0,
        net_rx_activity_threshold: f64 = 1.0,
        net_rx_critical_threshold: f64 = 50.0,
        net_tx_activity_threshold: f64 = 1.0,
        net_tx_critical_threshold: f64 = 50.0,
    }
}

impl SystemMonitorConfig {
    pub const DISABLED_POLL_SECONDS: f32 = 0.0;
    pub const MIN_POLL_SECONDS: f32 = 1.0;
    pub const MAX_POLL_SECONDS: f32 = 120.0;
}

config_struct! { SystemConfig { monitor: SystemMonitorConfig, } }

config_struct! {
    AudioConfig {
        colorize_icons: bool,
        enable_overdrive: bool,
        enable_sounds: bool = true,
        enable_volume_sounds: bool = true,
        enable_notification_sounds: bool = true,
        enable_power_sounds: bool = true,
        enable_screenshot_sounds: bool = true,
        sound_volume: f32 = 0.5,
        sound_theme: String = "freedesktop".into(),
        spectrum_frame_rate: i32 = 60,
    }
}

config_struct! {
    BrightnessMonitorOverride {
        r#match: String,
        backend: Option<BrightnessBackendPreference>,
        backlight_device: Option<String>,
        ddc_bus: Option<i32>,
        scheduled_day_brightness: Option<f32>,
        scheduled_night_brightness: Option<f32>,
    }
}

config_struct! {
    BrightnessConfig {
        enable_ddcutil: bool,
        #[serde(rename = "sync_all_monitors")]
        sync_brightness_of_all_monitors: bool,
        #[serde(rename = "ignore_mmids")]
        ddcutil_ignore_mmids: Vec<String>,
        #[serde(rename = "monitor", with = "named_map", skip_serializing_if = "Vec::is_empty")]
        monitor_overrides: Vec<BrightnessMonitorOverride>,
        minimum_brightness: f32,
        enable_scheduled_brightness: bool,
        scheduled_night_brightness: f32 = 0.5,
        scheduled_day_brightness: f32 = 1.0,
    }
}

config_struct! {
    BatteryDeviceWarningThreshold {
        #[serde(skip)]
        selector: String,
        warning_threshold: i32 = 10,
    }
}

config_struct! {
    BatteryConfig {
        warning_threshold: i32 = 10,
        #[serde(rename = "device", with = "named_map", skip_serializing_if = "Vec::is_empty")]
        device_thresholds: Vec<BatteryDeviceWarningThreshold>,
    }
}

config_struct! {
    BluetoothConfig {
        connect_when_enabled: bool,
        connection_notifications: bool,
    }
}

macro_rules! keybinds {
    ($($field:ident : $action:ident => $key:literal),+ $(,)?) => {
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct KeybindsConfig {
            $(pub $field: Vec<KeyChord>,)+
        }

        impl KeybindsConfig {
            pub fn configured(&self, action: KeybindAction) -> &[KeyChord] {
                match action {
                    $(KeybindAction::$action => &self.$field,)+
                }
            }
        }

        impl Serialize for KeybindsConfig {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                let mut map = serializer.serialize_map(Some(KeybindAction::VALUES.len()))?;
                $(if self.$field.is_empty() {
                    map.serialize_entry($key, &default_keybind_set(KeybindAction::$action))?;
                } else {
                    map.serialize_entry($key, &self.$field)?;
                })+
                map.end()
            }
        }

        impl<'de> Deserialize<'de> for KeybindsConfig {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let mut table = Table::deserialize(deserializer)?;
                Ok(Self { $($field: keybinds_from_value(table.remove($key)).map_err(de::Error::custom)?,)+ })
            }
        }
    };
}

keybinds! {
    validate: Validate => "validate", cancel: Cancel => "cancel", left: Left => "left", right: Right => "right",
    up: Up => "up", down: Down => "down", tab_next: TabNext => "tab_next", tab_previous: TabPrevious => "tab_previous",
    category_next: CategoryNext => "category_next", category_previous: CategoryPrevious => "category_previous",
    delete_entry: Delete => "delete", copy: Copy => "copy", save: Save => "save", select_all: SelectAll => "select_all",
}

config_struct! {
    NightLightConfig {
        enabled: bool,
        force: bool,
        #[serde(rename = "temperature_day")]
        day_temperature: i32 = 6500,
        #[serde(rename = "temperature_night")]
        night_temperature: i32 = 4000,
    }
}

impl NightLightConfig {
    pub const TEMPERATURE_MIN: i32 = 1000;
    pub const TEMPERATURE_MAX: i32 = 10_000;
    pub const TEMPERATURE_GAP: i32 = 100;
}

config_struct! {
    LocationConfig {
        auto_locate: bool,
        address: String,
        custom_schedule: bool,
        sunset: String,
        sunrise: String,
        latitude: Option<f64>,
        longitude: Option<f64>,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct HooksConfig {
    #[serde(flatten, with = "hooks_wire")]
    pub commands: BTreeMap<HookKind, Vec<String>>,
}

config_struct! {
    WallpaperFavorite {
        path: String,
        #[serde(skip)]
        configured_path: String,
        theme_mode: Option<ThemeMode>,
        palette_source: Option<PaletteSource>,
        builtin_palette: String,
        community_palette: String,
        custom_palette: String,
        wallpaper_scheme: String,
    }
}

config_struct! {
    TemplateColorConfig {
        #[serde(skip)]
        name: String,
        color: String,
        #[serde(skip_serializing_if = "String::is_empty")]
        color_dark: String,
        #[serde(skip_serializing_if = "String::is_empty")]
        color_light: String,
        blend: bool = true,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct TemplateInputPathModesConfig {
    pub dark: String,
    pub light: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct TemplateCompareColorConfig {
    pub name: String,
    pub color: String,
}

config_struct! {
    UserTemplateConfig {
        #[serde(skip)]
        id: String,
        enabled: bool = true,
        input_path: String,
        #[serde(deserialize_with = "deserialize_path_modes")]
        input_path_modes: Option<TemplateInputPathModesConfig>,
        #[serde(rename = "output_path", deserialize_with = "deserialize_strings")]
        output_paths: Vec<String>,
        output_path_dynamic: String,
        requires_path: String,
        compare_to: String,
        #[serde(deserialize_with = "deserialize_compare_colors", skip_serializing_if = "Vec::is_empty")]
        colors_to_compare: Vec<TemplateCompareColorConfig>,
        pre_hook: String,
        post_hook: String,
        post_action: String,
        index: i32,
        hook_async: bool = true,
    }
}

config_struct! {
    TemplatesConfig {
        enable_builtin_templates: bool = true,
        builtin_ids: Vec<String>,
        enable_community_templates: bool = false,
        community_ids: Vec<String>,
        #[serde(with = "custom_colors_wire", skip_serializing_if = "Vec::is_empty")]
        custom_colors: Vec<TemplateColorConfig>,
        #[serde(rename = "user", with = "named_map", skip_serializing_if = "Vec::is_empty")]
        user_templates: Vec<UserTemplateConfig>,
    }
}

config_struct! {
    ThemeConfig {
        source: PaletteSource,
        #[serde(rename = "builtin")]
        builtin_palette: String = "Kaze Shell".into(),
        community_palette: String = "Oxocarbon".into(),
        custom_palette: String,
        wallpaper_scheme: String = "m3-content".into(),
        mode: ThemeMode,
        shell_mode: ShellThemeMode,
        pure_black_dark: bool,
        terminal_colors: TerminalColors,
        sync_color_scheme: bool = true,
        templates: TemplatesConfig,
    }
}

config_struct! {
    CalendarTabConfig {
        show_events_card: bool = true,
        show_week_numbers: bool,
        show_events_location: bool,
        hide_past_events: bool,
        past_events_threshold_minutes: i32 = 30,
    }
}

config_struct! { MediaTabConfig { show_visualizer: bool = true, } }

config_struct! {
    ControlCenterConfig {
        shortcuts: Vec<ShortcutConfig> = default_control_center_shortcuts(),
        hidden_tabs: Vec<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        sidebar_order: Vec<String>,
        #[serde(rename = "sidebar")]
        sidebar_mode: ControlCenterSidebarMode,
        #[serde(rename = "sidebar_section")]
        sidebar_section_mode: ControlCenterSidebarMode,
        width: i32 = Self::DEFAULT_WIDTH,
        show_shortcut_labels: bool = true,
        show_session_button: bool = true,
        show_avatar_border: bool = true,
        #[serde(rename = "calendar")]
        calendar_tab: CalendarTabConfig,
        #[serde(rename = "media")]
        media_tab: MediaTabConfig,
    }
}

impl ControlCenterConfig {
    pub const DEFAULT_WIDTH: i32 = 700;
}

config_struct! {
    PluginSourceConfig {
        kind: PluginSourceKind,
        name: String,
        location: String,
        enabled: bool = true,
    }
}

config_struct! {
    PluginsConfig {
        #[serde(rename = "source")]
        sources: Vec<PluginSourceConfig> = default_plugin_sources(),
        enabled: Vec<String>,
        auto_update: PluginAutoUpdateMode,
        #[serde(skip)]
        plugin_settings: BTreeMap<String, WidgetSettings>,
    }
}

config_struct! {
    AccessibilityConfig {
        ui_scale: f32 = 1.0,
        font_scale: f32 = 1.0,
        high_contrast: bool,
    }
}

config_struct! { HotCornerConfig { action: String = "none".into(), command: String, } }

config_struct! {
    IslandConfig {
        enabled: bool = false,
        absorb_osd: Option<bool>,
        absorb_notify: Option<bool>,
    }
}

impl IslandConfig {
    pub fn effective_absorb_osd(&self) -> bool {
        self.absorb_osd.unwrap_or(self.enabled)
    }
}

config_struct! {
    HotCornersConfig {
        enabled: bool,
        delay_ms: i32,
        top_left: HotCornerConfig,
        top_right: HotCornerConfig,
        bottom_left: HotCornerConfig,
        bottom_right: HotCornerConfig,
    }
}

config_struct! {
    Config {
        #[serde(rename = "bar", with = "bars_wire")]
        bars: Vec<BarConfig> = vec![BarConfig::default()],
        #[serde(rename = "widget", deserialize_with = "deserialize_widgets")]
        widgets: BTreeMap<String, WidgetConfig> = crate::widget_config::builtin_widgets(),
        wallpaper: WallpaperConfig,
        backdrop: BackdropConfig,
        lockscreen: LockscreenConfig,
        lockscreen_widgets: LockscreenWidgetsConfig,
        dock: DockConfig,
        desktop_widgets: DesktopWidgetsConfig,
        hot_corners: HotCornersConfig,
        storage: StorageConfig,
        shell: ShellConfig,
        osd: OsdConfig,
        island: IslandConfig,
        notification: NotificationConfig,
        weather: WeatherConfig,
        calendar: CalendarConfig,
        system: SystemConfig,
        audio: AudioConfig,
        brightness: BrightnessConfig,
        battery: BatteryConfig,
        bluetooth: BluetoothConfig,
        keybinds: KeybindsConfig,
        nightlight: NightLightConfig,
        location: LocationConfig,
        idle: IdleConfig,
        hooks: HooksConfig,
        theme: ThemeConfig,
        control_center: ControlCenterConfig,
        #[serde(flatten, with = "plugins_wire")]
        plugins: PluginsConfig,
        accessibility: AccessibilityConfig,
    }
}

macro_rules! config_change_set {
    ($($field:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct ConfigChangeSet {
            $(pub $field: bool,)+
        }

        impl ConfigChangeSet {
            pub const fn any(&self) -> bool {
                $(self.$field)||+
            }
        }

        impl Default for ConfigChangeSet {
            fn default() -> Self {
                Self { $($field: true,)+ }
            }
        }
    };
}

config_change_set! {
    bars, widgets, desktop_widgets, lockscreen_widgets, wallpaper, backdrop, lockscreen, dock, shell, osd, island, notification,
    weather, calendar, system, audio, brightness, battery, bluetooth, keybinds, nightlight, location, idle, hooks, theme,
    control_center, plugins, hot_corners, storage, accessibility,
}

pub struct KeyMod;

impl KeyMod {
    pub const SHIFT: u32 = 1 << 0;
    pub const CTRL: u32 = 1 << 1;
    pub const ALT: u32 = 1 << 2;
    pub const SUPER: u32 = 1 << 3;
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct KeyChord {
    pub key: String,
    pub modifiers: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum KeyChordError {
    #[error("modifier \"super/windows\" is not allowed")]
    SuperModifierNotAllowed,
    #[error("invalid keybind chord")]
    InvalidSpec,
}

fn canonical_key_name(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "esc" | "escape" => "Escape".into(),
        "del" | "delete" => "Delete".into(),
        "enter" | "return" => "Return".into(),
        "kp_enter" => "KP_Enter".into(),
        "space" | "spacebar" => "space".into(),
        "left" => "Left".into(),
        "right" => "Right".into(),
        "up" => "Up".into(),
        "down" => "Down".into(),
        "tab" => "Tab".into(),
        "iso_left_tab" | "shift_tab" => "ISO_Left_Tab".into(),
        "backspace" => "BackSpace".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "page_up" | "prior" => "Page_Up".into(),
        "page_down" | "next" => "Page_Down".into(),
        "insert" => "Insert".into(),
        _ => raw.to_owned(),
    }
}

fn is_valid_key_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    if name.len() == 1 {
        return name.as_bytes()[0].is_ascii_graphic();
    }
    name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub fn parse_key_chord_spec(raw: &str) -> Result<KeyChord, KeyChordError> {
    let spec = raw.trim();
    if spec.is_empty() {
        return Err(KeyChordError::InvalidSpec);
    }
    let mut tokens = Vec::new();
    for part in spec.split('+') {
        let token = part.trim();
        if token.is_empty() {
            return Err(KeyChordError::InvalidSpec);
        }
        tokens.push(token);
    }
    let Some((&last, mods)) = tokens.split_last() else {
        return Err(KeyChordError::InvalidSpec);
    };
    let mut modifiers = 0_u32;
    for modifier in mods {
        match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "ctl" => modifiers |= KeyMod::CTRL,
            "shift" => modifiers |= KeyMod::SHIFT,
            "alt" | "option" => modifiers |= KeyMod::ALT,
            "super" | "meta" | "logo" | "win" | "mod4" => {
                return Err(KeyChordError::SuperModifierNotAllowed);
            }
            _ => return Err(KeyChordError::InvalidSpec),
        }
    }
    let key = canonical_key_name(last);
    if !is_valid_key_name(&key) {
        return Err(KeyChordError::InvalidSpec);
    }
    Ok(KeyChord { key, modifiers })
}

impl fmt::Display for KeyChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.key.is_empty() {
            return Ok(());
        }
        if (self.modifiers & KeyMod::CTRL) != 0 {
            f.write_str("Ctrl+")?;
        }
        if (self.modifiers & KeyMod::ALT) != 0 {
            f.write_str("Alt+")?;
        }
        if (self.modifiers & KeyMod::SHIFT) != 0 {
            f.write_str("Shift+")?;
        }
        f.write_str(&self.key)
    }
}

pub fn key_chord_to_string(chord: &KeyChord) -> String {
    chord.to_string()
}

pub fn key_chord_matches(chord: &KeyChord, key: &str, modifiers: u32) -> bool {
    chord.modifiers == modifiers && chord.key == canonical_key_name(key)
}

pub fn is_printable_key(key: &str) -> bool {
    if key.len() == 1 {
        return key.as_bytes()[0].is_ascii_graphic();
    }
    matches!(
        key,
        "space"
            | "exclam"
            | "quotedbl"
            | "numbersign"
            | "dollar"
            | "percent"
            | "ampersand"
            | "apostrophe"
            | "parenleft"
            | "parenright"
            | "asterisk"
            | "plus"
            | "comma"
            | "minus"
            | "period"
            | "slash"
            | "colon"
            | "semicolon"
            | "less"
            | "equal"
            | "greater"
            | "question"
            | "at"
            | "bracketleft"
            | "backslash"
            | "bracketright"
            | "asciicircum"
            | "underscore"
            | "grave"
            | "braceleft"
            | "bar"
            | "braceright"
            | "asciitilde"
    )
}

pub fn is_text_key_chord(chord: &KeyChord) -> bool {
    is_printable_key(&chord.key)
        && (chord.modifiers & (KeyMod::CTRL | KeyMod::ALT | KeyMod::SUPER)) == 0
}

impl Serialize for KeyChord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for KeyChord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        parse_key_chord_spec(&text).map_err(de::Error::custom)
    }
}

pub fn default_keybind_set(action: KeybindAction) -> Vec<KeyChord> {
    let chord = |key: &str, modifiers: u32| KeyChord {
        key: key.to_owned(),
        modifiers,
    };
    match action {
        KeybindAction::Validate => {
            vec![chord("Return", 0), chord("KP_Enter", 0), chord("space", 0)]
        }
        KeybindAction::Cancel => vec![chord("Escape", 0)],
        KeybindAction::Left => vec![chord("Left", 0)],
        KeybindAction::Right => vec![chord("Right", 0)],
        KeybindAction::Up => vec![chord("Up", 0)],
        KeybindAction::Down => vec![chord("Down", 0)],
        KeybindAction::TabNext => vec![chord("Tab", 0)],
        KeybindAction::TabPrevious => vec![chord("ISO_Left_Tab", KeyMod::SHIFT)],
        KeybindAction::CategoryNext => vec![chord("Tab", KeyMod::CTRL)],
        KeybindAction::CategoryPrevious => {
            vec![chord("ISO_Left_Tab", KeyMod::CTRL | KeyMod::SHIFT)]
        }
        KeybindAction::Delete => vec![chord("Delete", 0)],
        KeybindAction::Copy => vec![chord("c", KeyMod::CTRL)],
        KeybindAction::Save => vec![chord("s", KeyMod::CTRL)],
        KeybindAction::SelectAll => vec![chord("a", KeyMod::CTRL)],
    }
}

fn keybinds_from_value(value: Option<Value>) -> Result<Vec<KeyChord>, KeyChordError> {
    let mut chords = Vec::new();
    let parse_one = |spec: &str, out: &mut Vec<KeyChord>| -> Result<(), KeyChordError> {
        match parse_key_chord_spec(spec) {
            Ok(chord) => out.push(chord),
            Err(KeyChordError::SuperModifierNotAllowed) => {
                return Err(KeyChordError::SuperModifierNotAllowed);
            }
            Err(KeyChordError::InvalidSpec) => {}
        }
        Ok(())
    };
    match value {
        Some(Value::String(spec)) => parse_one(&spec, &mut chords)?,
        Some(Value::Array(items)) => {
            for item in items {
                if let Value::String(spec) = item {
                    parse_one(&spec, &mut chords)?;
                }
            }
        }
        _ => {}
    }
    Ok(chords)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OutputIdentity<'a> {
    pub connector_name: &'a str,
    pub description: &'a str,
    pub make: &'a str,
    pub model: &'a str,
    pub serial_number: &'a str,
}

fn contains_whole_token(haystack: &str, needle: &str) -> bool {
    if haystack.is_empty() || needle.is_empty() {
        return false;
    }
    let bytes = haystack.as_bytes();
    let mut offset = 0;
    while let Some(pos) = haystack[offset..].find(needle) {
        let start = offset + pos;
        let end = start + needle.len();
        let start_ok = start == 0 || bytes[start - 1].is_ascii_whitespace();
        let end_ok = end == bytes.len() || bytes[end].is_ascii_whitespace();
        if start_ok && end_ok {
            return true;
        }
        offset = start + 1;
    }
    false
}

pub fn output_matches_selector(selector: &str, output: &OutputIdentity<'_>) -> bool {
    if !output.connector_name.is_empty() && selector == output.connector_name {
        return true;
    }
    [
        output.description,
        output.make,
        output.model,
        output.serial_number,
    ]
    .into_iter()
    .any(|field| contains_whole_token(field, selector))
}

fn strings<const N: usize>(items: [&str; N]) -> Vec<String> {
    items.into_iter().map(str::to_owned).collect()
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_false(value: &bool) -> bool {
    !*value
}

pub fn default_control_center_shortcuts() -> Vec<ShortcutConfig> {
    [
        "wifi",
        "bluetooth",
        "caffeine",
        "nightlight",
        "notification",
        "power_profile",
    ]
    .into_iter()
    .map(|kind| ShortcutConfig {
        r#type: kind.to_owned(),
    })
    .collect()
}

pub fn default_plugin_sources() -> Vec<PluginSourceConfig> {
    vec![
        PluginSourceConfig {
            kind: PluginSourceKind::Git,
            name: "official".into(),
            location: OFFICIAL_SOURCE.into(),
            enabled: true,
        },
        PluginSourceConfig {
            kind: PluginSourceKind::Git,
            name: "community".into(),
            location: COMMUNITY_SOURCE.into(),
            enabled: true,
        },
    ]
}

pub fn is_default_plugin_source_name(name: &str) -> bool {
    default_plugin_sources()
        .iter()
        .any(|source| source.name == name)
}

pub fn source_in_auto_update_scope(
    source: &PluginSourceConfig,
    mode: PluginAutoUpdateMode,
) -> bool {
    if mode == PluginAutoUpdateMode::None || source.kind != PluginSourceKind::Git || !source.enabled
    {
        return false;
    }
    if mode == PluginAutoUpdateMode::All {
        return true;
    }
    source.name == "official" && source.location == OFFICIAL_SOURCE
}

pub fn is_valid_plugin_source_name(name: &str) -> bool {
    let Some(&first) = name.as_bytes().first() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    name.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        && name != "."
        && name != ".."
}

pub fn is_valid_plugin_id(id: &str) -> bool {
    let Some((author, plugin)) = id.split_once('/') else {
        return false;
    };
    !plugin.contains('/')
        && is_valid_plugin_source_name(author)
        && is_valid_plugin_source_name(plugin)
}

pub fn is_valid_plugin_entry_id(id: &str) -> bool {
    let Some((plugin, entry)) = id.split_once(':') else {
        return false;
    };
    !entry.contains(':') && is_valid_plugin_id(plugin) && is_valid_plugin_source_name(entry)
}

pub fn default_session_panel_actions() -> Vec<SessionPanelActionConfig> {
    let entry =
        |action: &str, key: &str, variant: SessionActionButtonVariant| SessionPanelActionConfig {
            action: action.to_owned(),
            variant,
            shortcut: Some(KeyChord {
                key: key.to_owned(),
                modifiers: 0,
            }),
            ..SessionPanelActionConfig::default()
        };
    vec![
        entry("lock", "1", SessionActionButtonVariant::Default),
        entry("logout", "2", SessionActionButtonVariant::Default),
        entry("lock_and_suspend", "3", SessionActionButtonVariant::Default),
        entry("reboot", "4", SessionActionButtonVariant::Default),
        entry("shutdown", "5", SessionActionButtonVariant::Destructive),
    ]
}

pub fn default_idle_behaviors() -> Vec<IdleBehaviorConfig> {
    vec![
        IdleBehaviorConfig {
            name: "lock".into(),
            enabled: false,
            timeout_seconds: 600.0,
            action: "lock".into(),
            ..IdleBehaviorConfig::default()
        },
        IdleBehaviorConfig {
            name: "screen-off".into(),
            enabled: false,
            timeout_seconds: 660.0,
            action: "screen_off".into(),
            ..IdleBehaviorConfig::default()
        },
        IdleBehaviorConfig {
            name: "lock-and-suspend".into(),
            enabled: false,
            timeout_seconds: 900.0,
            action: "lock_and_suspend".into(),
            ..IdleBehaviorConfig::default()
        },
    ]
}

pub fn panel_card_opacity_for_transparency_mode(
    mode: PanelTransparencyMode,
    panel_background_opacity: f32,
) -> f32 {
    let background = panel_background_opacity.clamp(0.0, 1.0);
    match mode {
        PanelTransparencyMode::Solid => 1.0,
        PanelTransparencyMode::Soft => (background + 0.08).clamp(0.82, 0.92),
        PanelTransparencyMode::Glass => (background + 0.10).clamp(0.62, 0.75),
    }
}

pub fn detached_panel_background_opacity_for_transparency_mode(mode: PanelTransparencyMode) -> f32 {
    match mode {
        PanelTransparencyMode::Solid => 1.0,
        PanelTransparencyMode::Soft => 0.80,
        PanelTransparencyMode::Glass => 0.55,
    }
}

pub fn normalize_idle_behavior_action(behavior: &mut IdleBehaviorConfig) {
    if behavior.action == "suspend" && behavior.lock_before_suspend {
        behavior.action = "lock_and_suspend".into();
    }
}

pub fn resolve_idle_behavior_actions(behavior: &IdleBehaviorConfig) -> ResolvedIdleBehavior {
    let mut normalized = behavior.clone();
    normalize_idle_behavior_action(&mut normalized);
    let action = |kind| IdleActionRequest {
        kind,
        ..IdleActionRequest::default()
    };
    match normalized.action.as_str() {
        "lock" => ResolvedIdleBehavior {
            idle_action: action(IdleActionKind::Lock),
            resume_action: IdleActionRequest::default(),
            resume_command: normalized.resume_command,
        },
        "screen_off" => ResolvedIdleBehavior {
            idle_action: action(IdleActionKind::ScreenOff),
            resume_action: action(IdleActionKind::ScreenOn),
            resume_command: normalized.resume_command,
        },
        "suspend" => ResolvedIdleBehavior {
            idle_action: action(IdleActionKind::Suspend),
            resume_action: IdleActionRequest::default(),
            resume_command: normalized.resume_command,
        },
        "lock_and_suspend" => ResolvedIdleBehavior {
            idle_action: action(IdleActionKind::LockAndSuspend),
            resume_action: IdleActionRequest::default(),
            resume_command: normalized.resume_command,
        },
        _ => ResolvedIdleBehavior {
            idle_action: if behavior.command.is_empty() {
                IdleActionRequest::default()
            } else {
                IdleActionRequest {
                    kind: IdleActionKind::Command,
                    command: behavior.command.clone(),
                    ..IdleActionRequest::default()
                }
            },
            resume_action: IdleActionRequest::default(),
            resume_command: behavior.resume_command.clone(),
        },
    }
}

pub fn is_capsule_group_token(lane_entry: &str) -> bool {
    lane_entry.starts_with(CAPSULE_GROUP_TOKEN_PREFIX)
}

pub fn capsule_group_token_id(lane_entry: &str) -> &str {
    lane_entry
        .strip_prefix(CAPSULE_GROUP_TOKEN_PREFIX)
        .unwrap_or("")
}

pub fn make_capsule_group_token(group_id: &str) -> String {
    format!("{CAPSULE_GROUP_TOKEN_PREFIX}{group_id}")
}

pub fn find_bar_capsule_group_style<'a>(
    bar: &'a BarConfig,
    id: &str,
) -> Option<&'a BarCapsuleGroupStyle> {
    if id.is_empty() {
        return None;
    }
    bar.widget_capsule_groups
        .iter()
        .find(|group| group.id == id)
}

fn collect_capsule_group_refs(lane: &[String], out: &mut BTreeSet<String>) {
    for entry in lane {
        let id = capsule_group_token_id(entry);
        if !id.is_empty() {
            out.insert(id.to_owned());
        }
    }
}

pub fn capsule_group_refs_for_bar_scope(bar: &BarConfig) -> BTreeSet<String> {
    let mut refs = BTreeSet::new();
    collect_capsule_group_refs(&bar.start_widgets, &mut refs);
    collect_capsule_group_refs(&bar.center_widgets, &mut refs);
    collect_capsule_group_refs(&bar.end_widgets, &mut refs);
    for ovr in &bar.monitor_overrides {
        if ovr.widget_capsule_groups.is_some() {
            continue;
        }
        collect_capsule_group_refs(
            ovr.start_widgets.as_deref().unwrap_or(&bar.start_widgets),
            &mut refs,
        );
        collect_capsule_group_refs(
            ovr.center_widgets.as_deref().unwrap_or(&bar.center_widgets),
            &mut refs,
        );
        collect_capsule_group_refs(
            ovr.end_widgets.as_deref().unwrap_or(&bar.end_widgets),
            &mut refs,
        );
    }
    refs
}

pub fn capsule_group_refs_for_monitor_scope(
    bar: &BarConfig,
    monitor_override: &BarMonitorOverride,
) -> BTreeSet<String> {
    let mut refs = BTreeSet::new();
    collect_capsule_group_refs(
        monitor_override
            .start_widgets
            .as_deref()
            .unwrap_or(&bar.start_widgets),
        &mut refs,
    );
    collect_capsule_group_refs(
        monitor_override
            .center_widgets
            .as_deref()
            .unwrap_or(&bar.center_widgets),
        &mut refs,
    );
    collect_capsule_group_refs(
        monitor_override
            .end_widgets
            .as_deref()
            .unwrap_or(&bar.end_widgets),
        &mut refs,
    );
    refs
}

pub fn reconcile_capsule_groups(
    current: &[BarCapsuleGroupStyle],
    base: &[BarCapsuleGroupStyle],
    referenced: &BTreeSet<String>,
) -> Vec<BarCapsuleGroupStyle> {
    let mut out = Vec::with_capacity(current.len() + base.len());
    let mut consumed = vec![false; current.len()];
    for base_group in base {
        let mut matched = false;
        for (index, group) in current.iter().enumerate() {
            if !consumed[index] && group.id == base_group.id {
                out.push(group.clone());
                consumed[index] = true;
                matched = true;
                break;
            }
        }
        if !matched && referenced.contains(&base_group.id) {
            out.push(base_group.clone());
        }
    }
    for (index, group) in current.iter().enumerate() {
        if !consumed[index] && referenced.contains(&group.id) {
            out.push(group.clone());
        }
    }
    out
}

pub fn resolve_widget_bar_capsule_spec(
    bar: &BarConfig,
    widget: Option<&WidgetConfig>,
) -> Result<WidgetBarCapsuleSpec, InvalidColorSpec> {
    let mut spec = WidgetBarCapsuleSpec::default();
    let has_capsule = widget.is_some_and(|w| w.has_setting("capsule"));
    let has_fill = widget.is_some_and(|w| w.has_setting("capsule_fill"));
    let has_border = widget.is_some_and(|w| w.has_setting("capsule_border"));

    spec.enabled = if has_capsule {
        widget.is_some_and(|w| w.get_bool("capsule", false))
    } else {
        bar.widget_capsule_default
    };

    spec.padding = bar.widget_capsule_padding;
    if let Some(widget) = widget.filter(|w| w.has_setting("capsule_padding")) {
        spec.padding =
            (widget.get_double("capsule_padding", f64::from(spec.padding)) as f32).clamp(0.0, 48.0);
    }
    if let Some(radius) = bar.widget_capsule_radius {
        spec.radius = Some((radius as f32).clamp(0.0, 80.0));
    }
    if let Some(widget) = widget {
        if matches!(
            widget.find_setting("capsule_radius"),
            Some(WidgetSettingValue::Float(_) | WidgetSettingValue::Integer(_))
        ) {
            let fallback = f64::from(spec.radius.unwrap_or(0.0));
            spec.radius =
                Some((widget.get_double("capsule_radius", fallback) as f32).clamp(0.0, 80.0));
        }
    }
    spec.border_width = bar.widget_capsule_border_width;
    if let Some(widget) = widget.filter(|w| w.has_setting("capsule_border_width")) {
        spec.border_width =
            (widget.get_double("capsule_border_width", f64::from(spec.border_width)) as f32)
                .clamp(0.0, 8.0);
    }
    spec.opacity = bar.widget_capsule_opacity;
    if let Some(widget) = widget.filter(|w| w.has_setting("capsule_opacity")) {
        spec.opacity =
            (widget.get_double("capsule_opacity", f64::from(spec.opacity)) as f32).clamp(0.0, 1.0);
    }
    spec.hover_highlight = bar.hover_highlight;

    if !spec.enabled {
        return Ok(spec);
    }

    spec.fill = if has_fill {
        match widget {
            Some(w) => w.get_color_spec("capsule_fill", bar.widget_capsule_fill)?,
            None => bar.widget_capsule_fill,
        }
    } else {
        bar.widget_capsule_fill
    };
    spec.border = if has_border {
        match widget {
            Some(w) => w.get_optional_color_spec("capsule_border")?,
            None => None,
        }
    } else {
        bar.widget_capsule_border.color()
    };
    spec.foreground = if let Some(widget) = widget.filter(|w| w.has_setting("capsule_foreground")) {
        widget.get_optional_color_spec("capsule_foreground")?
    } else {
        bar.widget_capsule_foreground
    };
    Ok(spec)
}

pub fn capsule_spec_from_group(
    bar: &BarConfig,
    group: &BarCapsuleGroupStyle,
) -> WidgetBarCapsuleSpec {
    let radius = group.radius.or_else(|| {
        bar.widget_capsule_radius
            .map(|r| (r as f32).clamp(0.0, 80.0))
    });
    WidgetBarCapsuleSpec {
        enabled: true,
        fill: group.fill,
        group: group.id.clone(),
        border: group.border.color(),
        border_width: group.border_width,
        foreground: group.foreground,
        padding: group.padding,
        radius,
        opacity: group.opacity,
        hover_highlight: bar.hover_highlight,
        accordion: group.accordion,
        accordion_direction: group.accordion_direction,
        accordion_duration_ms: group.accordion_duration_ms.map(|v| v as f32),
        accordion_delay_ms: group.accordion_delay_ms.map(|v| v as f32),
        widget_spacing: group.widget_spacing.map(|v| v as f32),
    }
}

pub fn resolve_widget_content_scale(
    bar_scale: f32,
    widget: Option<&WidgetConfig>,
) -> Result<f32, &'static str> {
    let Some(value) = widget.and_then(|w| w.find_setting("scale")) else {
        return Ok(bar_scale);
    };
    let scale = match value {
        WidgetSettingValue::Float(v) if v.is_finite() => *v,
        WidgetSettingValue::Integer(v) => *v as f64,
        _ => return Err("expected finite number"),
    };
    Ok(bar_scale * (scale as f32).clamp(0.2, 2.5))
}

pub fn resolve_widget_font_scale(
    bar_font_scale: f32,
    widget: Option<&WidgetConfig>,
) -> Result<f32, &'static str> {
    let Some(value) = widget.and_then(|w| w.find_setting("font_scale")) else {
        return Ok(bar_font_scale);
    };
    let scale = match value {
        WidgetSettingValue::Float(v) if v.is_finite() => *v,
        WidgetSettingValue::Integer(v) => *v as f64,
        _ => return Err("expected finite number"),
    };
    Ok(bar_font_scale * (scale as f32).clamp(0.2, 2.5))
}

pub fn resolve_common_widget_options(
    bar: &BarConfig,
    widget: Option<&WidgetConfig>,
    widget_type: &str,
    bar_scale: f32,
) -> Result<CommonWidgetOptions, String> {
    let mut options = CommonWidgetOptions {
        interactive: widget_type != "spacer",
        show_tooltip: bar.show_tooltip,
        content_scale: resolve_widget_content_scale(bar_scale, widget).map_err(str::to_owned)?,
        font_scale: resolve_widget_font_scale(bar.font_scale, widget).map_err(str::to_owned)?,
        capsule: resolve_widget_bar_capsule_spec(bar, widget).map_err(|e| e.to_string())?,
        ..CommonWidgetOptions::default()
    };
    let Some(widget) = widget else {
        return Ok(options);
    };
    options.enabled = widget.get_bool("enabled", true);
    options.anchor = widget.get_bool("anchor", false);
    options.interactive = widget.get_bool("interactive", options.interactive);
    options.show_tooltip = widget.get_bool("show_tooltip", options.show_tooltip);
    options.color = widget
        .get_optional_color_spec("color")
        .map_err(|e| e.to_string())?;
    options.icon_color = widget
        .get_optional_color_spec("icon_color")
        .map_err(|e| e.to_string())?;
    if let Some(WidgetSettingValue::Integer(weight)) = widget.find_setting("font_weight") {
        options.label_font_weight = Some(*weight);
    }
    options.label_font_family = widget.get_string("font_family", "").to_owned();
    options.custom_label = widget.get_string("custom_label", "").to_owned();
    options.show_glyph = widget.get_bool("show_glyph", true);
    options.scroll_repeat = widget.get_string("scroll_repeat", "auto").to_owned();
    options.enable_scroll = widget.get_bool("enable_scroll", true);
    Ok(options)
}

pub fn resolve_bar_monitor_override(base: &BarConfig, ovr: &BarMonitorOverride) -> BarConfig {
    let mut resolved = base.clone();
    resolved.monitor_overrides.clear();
    if let Some(v) = &ovr.position {
        resolved.position = v.clone();
    }
    if let Some(v) = ovr.enabled {
        resolved.enabled = v;
    }
    if let Some(v) = ovr.auto_hide {
        resolved.auto_hide = v;
    }
    if let Some(v) = ovr.auto_hide_delay_ms {
        resolved.auto_hide_delay_ms = v;
    }
    if let Some(v) = ovr.smart_auto_hide {
        resolved.smart_auto_hide = v;
    }
    if let Some(v) = ovr.auto_hide_reserve_space {
        resolved.auto_hide_reserve_space = v;
    }
    if let Some(v) = ovr.show_on_workspace_switch {
        resolved.show_on_workspace_switch = v;
    }
    if let Some(v) = ovr.reserve_space {
        resolved.reserve_space = v;
    }
    if let Some(v) = &ovr.layer {
        resolved.layer = v.clone();
    }
    if let Some(v) = ovr.thickness {
        resolved.thickness = v;
    }
    if let Some(v) = ovr.background_opacity {
        resolved.background_opacity = v;
    }
    if let Some(v) = ovr.compositor_blur {
        resolved.compositor_blur = v;
    }
    if let Some(v) = ovr.border {
        resolved.border = v;
    }
    if let Some(v) = ovr.border_width {
        resolved.border_width = v;
    }
    if let Some(v) = ovr.radius {
        resolved.radius = v;
        resolved.radius_top_left = v;
        resolved.radius_top_right = v;
        resolved.radius_bottom_left = v;
        resolved.radius_bottom_right = v;
    }
    if let Some(v) = ovr.radius_top_left {
        resolved.radius_top_left = v;
    }
    if let Some(v) = ovr.radius_top_right {
        resolved.radius_top_right = v;
    }
    if let Some(v) = ovr.radius_bottom_left {
        resolved.radius_bottom_left = v;
    }
    if let Some(v) = ovr.radius_bottom_right {
        resolved.radius_bottom_right = v;
    }
    if let Some(v) = ovr.concave_edge_corners {
        resolved.concave_edge_corners = v;
    }
    if let Some(v) = ovr.margin_ends {
        resolved.margin_ends = v;
    }
    if let Some(v) = ovr.margin_edge {
        resolved.margin_edge = v;
    }
    if let Some(v) = ovr.margin_opposite_edge {
        resolved.margin_opposite_edge = v;
    }
    if let Some(v) = ovr.padding {
        resolved.padding = v;
    }
    if let Some(v) = ovr.widget_spacing {
        resolved.widget_spacing = v;
    }
    if let Some(v) = ovr.shadow {
        resolved.shadow = v;
    }
    if let Some(v) = ovr.contact_shadow {
        resolved.contact_shadow = v;
    }
    if let Some(v) = ovr.panel_overlap {
        resolved.panel_overlap = v;
    }
    if let Some(v) = ovr.capsule_thickness {
        resolved.capsule_thickness = v;
    }
    if let Some(v) = &ovr.font_family {
        resolved.font_family = Some(v.clone());
    }
    if let Some(v) = &ovr.start_widgets {
        resolved.start_widgets = v.clone();
    }
    if let Some(v) = &ovr.center_widgets {
        resolved.center_widgets = v.clone();
    }
    if let Some(v) = &ovr.end_widgets {
        resolved.end_widgets = v.clone();
    }
    if let Some(v) = ovr.scale {
        resolved.scale = v;
    }
    if let Some(v) = ovr.font_scale {
        resolved.font_scale = v;
    }
    if let Some(v) = ovr.widget_capsule_default {
        resolved.widget_capsule_default = v;
    }
    if let Some(v) = ovr.widget_capsule_fill {
        resolved.widget_capsule_fill = v;
    }
    if ovr.widget_capsule_border.is_specified() {
        resolved.widget_capsule_border = ovr.widget_capsule_border;
    }
    if let Some(v) = ovr.widget_capsule_foreground {
        resolved.widget_capsule_foreground = Some(v);
    }
    if let Some(v) = ovr.widget_color {
        resolved.widget_color = Some(v);
    }
    if let Some(v) = ovr.widget_icon_color {
        resolved.widget_icon_color = Some(v);
    }
    if let Some(v) = &ovr.widget_capsule_groups {
        resolved.widget_capsule_groups = v.clone();
    }
    if let Some(v) = ovr.widget_capsule_padding {
        resolved.widget_capsule_padding = v as f32;
    }
    if let Some(v) = ovr.widget_capsule_radius {
        resolved.widget_capsule_radius = Some(v);
    }
    if let Some(v) = ovr.widget_capsule_opacity {
        resolved.widget_capsule_opacity = v as f32;
    }
    if let Some(v) = ovr.widget_capsule_border_width {
        resolved.widget_capsule_border_width = v;
    }
    if let Some(v) = ovr.hover_highlight {
        resolved.hover_highlight = v;
    }
    if let Some(v) = ovr.show_tooltip {
        resolved.show_tooltip = v;
    }
    if let Some(v) = &ovr.dead_zone.actions {
        resolved.dead_zone.actions = v.clone();
    }
    if let Some(v) = ovr.dead_zone.click_through {
        resolved.dead_zone.click_through = v;
    }
    resolved
}

pub fn resolve_dock_monitor_override(base: &DockConfig, ovr: &DockMonitorOverride) -> DockConfig {
    let mut resolved = base.clone();
    resolved.monitor_overrides.clear();
    if let Some(v) = ovr.enabled {
        resolved.enabled = v;
    }
    if let Some(v) = ovr.position {
        resolved.position = v;
    }
    if let Some(v) = ovr.active_monitor_only {
        resolved.active_monitor_only = v;
    }
    if let Some(v) = ovr.icon_size {
        resolved.icon_size = v;
    }
    if let Some(v) = ovr.icon_shadow {
        resolved.icon_shadow = v;
    }
    if let Some(v) = ovr.icon_saturation {
        resolved.icon_saturation = v;
    }
    if let Some(v) = ovr.colorize_icons {
        resolved.colorize_icons = v;
    }
    if let Some(v) = ovr.main_axis_padding {
        resolved.main_axis_padding = v;
    }
    if let Some(v) = ovr.cross_axis_padding {
        resolved.cross_axis_padding = v;
    }
    if let Some(v) = ovr.item_spacing {
        resolved.item_spacing = v;
    }
    if let Some(v) = ovr.background_opacity {
        resolved.background_opacity = v;
    }
    if let Some(v) = ovr.compositor_blur {
        resolved.compositor_blur = v;
    }
    if let Some(v) = ovr.border {
        resolved.border = v;
    }
    if let Some(v) = ovr.border_width {
        resolved.border_width = v;
    }
    if let Some(v) = ovr.radius {
        resolved.radius = v;
        resolved.radius_top_left = v;
        resolved.radius_top_right = v;
        resolved.radius_bottom_left = v;
        resolved.radius_bottom_right = v;
    }
    if let Some(v) = ovr.radius_top_left {
        resolved.radius_top_left = v;
    }
    if let Some(v) = ovr.radius_top_right {
        resolved.radius_top_right = v;
    }
    if let Some(v) = ovr.radius_bottom_left {
        resolved.radius_bottom_left = v;
    }
    if let Some(v) = ovr.radius_bottom_right {
        resolved.radius_bottom_right = v;
    }
    if let Some(v) = ovr.concave_edge_corners {
        resolved.concave_edge_corners = v;
    }
    if let Some(v) = ovr.margin_ends {
        resolved.margin_ends = v;
    }
    if let Some(v) = ovr.margin_edge {
        resolved.margin_edge = v;
    }
    if let Some(v) = ovr.shadow {
        resolved.shadow = v;
    }
    if let Some(v) = ovr.show_running {
        resolved.show_running = v;
    }
    if let Some(v) = ovr.auto_hide {
        resolved.auto_hide = v;
    }
    if let Some(v) = ovr.smart_auto_hide {
        resolved.smart_auto_hide = v;
    }
    if let Some(v) = ovr.auto_hide_reveal_delay_ms {
        resolved.auto_hide_reveal_delay_ms = v;
    }
    if let Some(v) = &ovr.layer {
        resolved.layer = v.clone();
    }
    if let Some(v) = ovr.reserve_space {
        resolved.reserve_space = v;
    }
    if let Some(v) = ovr.active_scale {
        resolved.active_scale = v;
    }
    if let Some(v) = ovr.inactive_scale {
        resolved.inactive_scale = v;
    }
    if let Some(v) = ovr.magnification {
        resolved.magnification = v;
    }
    if let Some(v) = ovr.magnification_scale {
        resolved.magnification_scale = v;
    }
    if let Some(v) = ovr.active_opacity {
        resolved.active_opacity = v;
    }
    if let Some(v) = ovr.inactive_opacity {
        resolved.inactive_opacity = v;
    }
    if let Some(v) = ovr.show_dots {
        resolved.show_dots = v;
    }
    if let Some(v) = ovr.show_instance_count {
        resolved.show_instance_count = v;
    }
    if let Some(v) = ovr.launcher_position {
        resolved.launcher_position = v;
    }
    if let Some(v) = &ovr.launcher_icon {
        resolved.launcher_icon = v.clone();
    }
    if let Some(v) = &ovr.launcher_custom_image {
        resolved.launcher_custom_image = v.clone();
    }
    if let Some(v) = ovr.launcher_custom_image_colorize {
        resolved.launcher_custom_image_colorize = v;
    }
    if let Some(v) = &ovr.pinned {
        resolved.pinned = v.clone();
    }
    resolved
}

fn deserialize_trimmed<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(String::deserialize(deserializer)?.trim().to_owned())
}

fn deserialize_trimmed_lowercase<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    Ok(String::deserialize(deserializer)?
        .trim()
        .to_ascii_lowercase())
}

fn deserialize_trimmed_optional<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let value = Option::<String>::deserialize(deserializer)?;
    Ok(value
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty()))
}

fn serialize_optional_display<T: fmt::Display, S: Serializer>(
    value: &Option<T>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(value) => serializer.collect_str(value),
        None => serializer.serialize_none(),
    }
}

fn deserialize_optional_chord<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<KeyChord>, D::Error> {
    let Some(text) = Option::<String>::deserialize(deserializer)? else {
        return Ok(None);
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    match parse_key_chord_spec(trimmed) {
        Ok(chord) => Ok(Some(chord)),
        Err(KeyChordError::SuperModifierNotAllowed) => {
            Err(de::Error::custom(KeyChordError::SuperModifierNotAllowed))
        }
        Err(KeyChordError::InvalidSpec) => Ok(None),
    }
}

fn deserialize_lockscreen_chord<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<KeyChord>, D::Error> {
    let chord = deserialize_optional_chord(deserializer)?;
    Ok(chord.filter(|chord| !is_text_key_chord(chord)))
}

fn deserialize_optional_color<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ColorSpec>, D::Error> {
    let Some(text) = Option::<String>::deserialize(deserializer)? else {
        return Ok(None);
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    trimmed.parse().map(Some).map_err(de::Error::custom)
}

fn deserialize_widget_settings<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<WidgetSettings, D::Error> {
    let table = Table::deserialize(deserializer)?;
    Ok(table
        .into_iter()
        .filter_map(|(key, value)| Some((key, read_widget_setting_value(&value)?)))
        .collect())
}

fn deserialize_path_modes<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<TemplateInputPathModesConfig>, D::Error> {
    let Some(table) = Option::<Table>::deserialize(deserializer)? else {
        return Ok(None);
    };
    match (
        table.get("dark").and_then(Value::as_str),
        table.get("light").and_then(Value::as_str),
    ) {
        (Some(dark), Some(light)) => Ok(Some(TemplateInputPathModesConfig {
            dark: dark.to_owned(),
            light: light.to_owned(),
        })),
        _ => Ok(None),
    }
}

fn deserialize_strings<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<String>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    match value {
        Value::String(text) => Ok(if text.is_empty() {
            Vec::new()
        } else {
            vec![text]
        }),
        Value::Array(items) => Ok(items
            .into_iter()
            .filter_map(|item| match item {
                Value::String(text) => Some(text),
                _ => None,
            })
            .collect()),
        _ => Ok(Vec::new()),
    }
}

fn deserialize_compare_colors<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<TemplateCompareColorConfig>, D::Error> {
    let items = Vec::<Table>::deserialize(deserializer)?;
    Ok(items
        .into_iter()
        .filter_map(|table| {
            let name = table.get("name")?.as_str()?.to_owned();
            let color = table.get("color")?.as_str()?.to_owned();
            if name.trim().is_empty() || color.trim().is_empty() {
                return None;
            }
            Some(TemplateCompareColorConfig { name, color })
        })
        .collect())
}

fn deserialize_widgets<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, WidgetConfig>, D::Error> {
    let table = Table::deserialize(deserializer)?;
    let mut base = Config::default();
    let mut widgets = builtin_widgets();
    base.widgets = widgets.clone();
    for (name, value) in table {
        if let Value::Table(entry) = value {
            let resolved = read_bar_widget_config(&name, &entry, &base);
            widgets.insert(name, resolved);
        }
    }
    Ok(widgets)
}

trait NamedEntry {
    fn set_map_name(&mut self, name: &str);
    fn map_key(&self) -> &str;
    fn skip_empty_key() -> bool {
        false
    }
}

impl NamedEntry for BarMonitorOverride {
    fn set_map_name(&mut self, name: &str) {
        self.table_name = name.to_owned();
        if self.r#match.is_empty() {
            self.r#match = name.to_owned();
        }
    }

    fn map_key(&self) -> &str {
        if !self.r#match.is_empty() {
            &self.r#match
        } else {
            &self.table_name
        }
    }
}

impl NamedEntry for DockMonitorOverride {
    fn set_map_name(&mut self, name: &str) {
        self.table_name = name.to_owned();
        if self.r#match.is_empty() {
            self.r#match = name.to_owned();
        }
    }

    fn map_key(&self) -> &str {
        if !self.r#match.is_empty() {
            &self.r#match
        } else {
            &self.table_name
        }
    }
}

impl NamedEntry for WallpaperMonitorOverride {
    fn set_map_name(&mut self, name: &str) {
        if self.r#match.is_empty() {
            self.r#match = name.to_owned();
        }
    }

    fn map_key(&self) -> &str {
        &self.r#match
    }
}

impl NamedEntry for BrightnessMonitorOverride {
    fn set_map_name(&mut self, name: &str) {
        if self.r#match.is_empty() {
            self.r#match = name.to_owned();
        }
    }

    fn map_key(&self) -> &str {
        &self.r#match
    }
}

impl NamedEntry for BatteryDeviceWarningThreshold {
    fn set_map_name(&mut self, name: &str) {
        self.selector = name.to_owned();
    }

    fn map_key(&self) -> &str {
        &self.selector
    }

    fn skip_empty_key() -> bool {
        true
    }
}

impl NamedEntry for DmenuEntryConfig {
    fn set_map_name(&mut self, name: &str) {
        self.id = name.to_owned();
    }

    fn map_key(&self) -> &str {
        &self.id
    }
}

impl NamedEntry for LauncherProviderConfig {
    fn set_map_name(&mut self, name: &str) {
        self.name = name.to_owned();
    }

    fn map_key(&self) -> &str {
        &self.name
    }
}

impl NamedEntry for CalendarAccount {
    fn set_map_name(&mut self, name: &str) {
        self.id = name.to_owned();
    }

    fn map_key(&self) -> &str {
        &self.id
    }
}

impl NamedEntry for UserTemplateConfig {
    fn set_map_name(&mut self, name: &str) {
        self.id = name.to_owned();
    }

    fn map_key(&self) -> &str {
        &self.id
    }
}

mod named_map {
    use super::*;

    pub(super) fn serialize<T, S>(items: &[T], serializer: S) -> Result<S::Ok, S::Error>
    where
        T: NamedEntry + Serialize,
        S: Serializer,
    {
        let mut map = serializer.serialize_map(None)?;
        for item in items {
            let key = item.map_key();
            if !key.is_empty() {
                map.serialize_entry(key, item)?;
            }
        }
        map.end()
    }

    pub(super) fn deserialize<'de, T, D>(deserializer: D) -> Result<Vec<T>, D::Error>
    where
        T: NamedEntry + Deserialize<'de>,
        D: Deserializer<'de>,
    {
        let table = Table::deserialize(deserializer)?;
        let mut items = Vec::with_capacity(table.len());
        for (name, value) in table {
            if T::skip_empty_key() && name.is_empty() {
                continue;
            }
            if !value.is_table() {
                continue;
            }
            let mut item: T = value.try_into().map_err(de::Error::custom)?;
            item.set_map_name(&name);
            items.push(item);
        }
        Ok(items)
    }
}

fn reorder_by_names<T>(mut by_name: BTreeMap<String, T>, order: &[String]) -> Vec<T> {
    let mut ordered = Vec::with_capacity(by_name.len());
    for name in order {
        if let Some(item) = by_name.remove(name) {
            ordered.push(item);
        }
    }
    ordered.extend(by_name.into_values());
    ordered
}

fn string_list_from_value(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

mod idle_wire {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        behaviors: &[IdleBehaviorConfig],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(2))?;
        let order: Vec<&str> = behaviors
            .iter()
            .filter(|b| !b.name.is_empty())
            .map(|b| b.name.as_str())
            .collect();
        map.serialize_entry("behavior_order", &order)?;
        let entries: BTreeMap<&str, &IdleBehaviorConfig> = behaviors
            .iter()
            .filter(|b| !b.name.is_empty())
            .map(|b| (b.name.as_str(), b))
            .collect();
        map.serialize_entry("behavior", &entries)?;
        map.end()
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<IdleBehaviorConfig>, D::Error> {
        let table = Table::deserialize(deserializer)?;
        let Some(Value::Table(raw_behaviors)) = table.get("behavior") else {
            return Ok(default_idle_behaviors());
        };
        let mut by_name = BTreeMap::new();
        for (name, value) in raw_behaviors {
            if !value.is_table() {
                continue;
            }
            let mut behavior: IdleBehaviorConfig =
                value.clone().try_into().map_err(de::Error::custom)?;
            behavior.name = name.clone();
            normalize_idle_behavior_action(&mut behavior);
            by_name.insert(name.clone(), behavior);
        }
        let order = string_list_from_value(table.get("behavior_order"));
        Ok(reorder_by_names(by_name, &order))
    }
}

mod placements_wire {
    use super::*;

    pub(super) fn from_table(
        table: &mut Table,
    ) -> Result<Vec<DesktopWidgetState>, toml::de::Error> {
        let order = string_list_from_value(table.get("widget_order"));
        let Some(Value::Table(raw_widgets)) = table.remove("widget") else {
            return Ok(Vec::new());
        };
        let mut by_id = BTreeMap::new();
        for (key, value) in raw_widgets {
            if !value.is_table() {
                continue;
            }
            let mut widget: DesktopWidgetState = value.try_into()?;
            if widget.id.is_empty() {
                widget.id = key.clone();
            }
            let map_key = if key.is_empty() {
                widget.id.clone()
            } else {
                key
            };
            by_id.insert(map_key, widget);
        }
        Ok(reorder_by_names(by_id, &order))
    }
}

fn normalize_notification_match_token(raw: &str) -> String {
    raw.trim().to_owned()
}

fn normalize_urgency_strings(values: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for raw in values {
        let token = raw.trim().to_ascii_lowercase();
        if matches!(token.as_str(), "low" | "normal" | "critical") && !out.contains(&token) {
            out.push(token);
        }
    }
    out
}

mod notification_filters_wire {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        filters: &[NotificationFilterConfig],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        let order: Vec<&str> = filters
            .iter()
            .filter(|f| !f.name.is_empty())
            .map(|f| f.name.as_str())
            .collect();
        if !order.is_empty() {
            map.serialize_entry("filter_order", &order)?;
        }
        let entries: BTreeMap<&str, &NotificationFilterConfig> = filters
            .iter()
            .filter(|f| !f.name.is_empty())
            .map(|f| (f.name.as_str(), f))
            .collect();
        if !entries.is_empty() {
            map.serialize_entry("filter", &entries)?;
        }
        map.end()
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<NotificationFilterConfig>, D::Error> {
        let table = Table::deserialize(deserializer)?;
        let mut by_name = BTreeMap::new();
        if let Some(Value::Table(raw_filters)) = table.get("filter") {
            for (name, value) in raw_filters {
                let Some(entry) = value.as_table() else {
                    continue;
                };
                let mut filter: NotificationFilterConfig =
                    value.clone().try_into().map_err(de::Error::custom)?;
                filter.name = name.clone();
                if filter.r#match.is_empty() {
                    if let Some(matches) = entry.get("matches").and_then(Value::as_array) {
                        if let Some(first) = matches
                            .iter()
                            .filter_map(Value::as_str)
                            .find(|token| !token.trim().is_empty())
                        {
                            filter.r#match = normalize_notification_match_token(first);
                        }
                    }
                }
                filter.r#match = normalize_notification_match_token(&filter.r#match);
                filter.allowed_urgencies = normalize_urgency_strings(filter.allowed_urgencies);
                by_name.insert(name.clone(), filter);
            }
        } else if let Some(Value::Array(blacklist)) = table.get("blacklist") {
            for (index, item) in blacklist.iter().enumerate() {
                if let Some(token) = item.as_str().filter(|t| !t.trim().is_empty()) {
                    let name = format!("blacklist_{index}");
                    by_name.insert(
                        name.clone(),
                        NotificationFilterConfig {
                            name,
                            r#match: normalize_notification_match_token(token),
                            show_toast: false,
                            save_history: false,
                            play_sound: false,
                            ..NotificationFilterConfig::default()
                        },
                    );
                }
            }
        }
        let global_urgencies =
            normalize_urgency_strings(string_list_from_value(table.get("allowed_urgencies")));
        if !global_urgencies.is_empty() {
            for filter in by_name.values_mut() {
                if filter.allowed_urgencies.is_empty() {
                    filter.allowed_urgencies = global_urgencies.clone();
                }
            }
        }
        let order = string_list_from_value(table.get("filter_order"));
        Ok(reorder_by_names(by_name, &order))
    }
}

mod hooks_wire {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        commands: &BTreeMap<HookKind, Vec<String>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(HookKind::VALUES.len()))?;
        for &kind in HookKind::VALUES {
            let empty = Vec::<String>::new();
            let list = commands.get(&kind).unwrap_or(&empty);
            map.serialize_entry(kind.as_str(), list)?;
        }
        map.end()
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<HookKind, Vec<String>>, D::Error> {
        let table = Table::deserialize(deserializer)?;
        let mut commands = BTreeMap::new();
        for &kind in HookKind::VALUES {
            let alias = match kind {
                HookKind::OnDndChange => Some("dnd_changed"),
                HookKind::OnLayoutChange => Some("layout_changed"),
                _ => None,
            };
            let Some(value) = table
                .get(kind.as_str())
                .or_else(|| alias.and_then(|name| table.get(name)))
            else {
                continue;
            };
            let list: Vec<String> = match value {
                Value::String(cmd) if !cmd.is_empty() => vec![cmd.clone()],
                Value::Array(items) => items
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|cmd| !cmd.is_empty())
                    .map(str::to_owned)
                    .collect(),
                _ => Vec::new(),
            };
            if !list.is_empty() {
                commands.insert(kind, list);
            }
        }
        Ok(commands)
    }
}

fn parse_custom_colors_table(table: &Table) -> Vec<TemplateColorConfig> {
    let mut out = Vec::new();
    for (name, value) in table {
        let mut entry = TemplateColorConfig {
            name: name.clone(),
            ..TemplateColorConfig::default()
        };
        match value {
            Value::String(color) => entry.color = color.clone(),
            Value::Table(map) => {
                if let Some(dark) = map.get("color_dark").and_then(Value::as_str) {
                    entry.color_dark = dark.to_owned();
                }
                if let Some(light) = map.get("color_light").and_then(Value::as_str) {
                    entry.color_light = light.to_owned();
                }
                if let Some(color) = map.get("color").and_then(Value::as_str) {
                    entry.color = color.to_owned();
                } else {
                    entry.color = if !entry.color_dark.is_empty() {
                        entry.color_dark.clone()
                    } else {
                        entry.color_light.clone()
                    };
                }
                if let Some(blend) = map.get("blend").and_then(Value::as_bool) {
                    entry.blend = blend;
                }
            }
            _ => continue,
        }
        if !entry.name.trim().is_empty() && !entry.color.trim().is_empty() {
            out.push(entry);
        }
    }
    out
}

mod custom_colors_wire {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        colors: &[TemplateColorConfig],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(colors.len()))?;
        for color in colors {
            if !color.name.trim().is_empty() {
                map.serialize_entry(&color.name, color)?;
            }
        }
        map.end()
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<TemplateColorConfig>, D::Error> {
        let table = Table::deserialize(deserializer)?;
        Ok(parse_custom_colors_table(&table))
    }
}

fn propagate_radius_corners(table: &mut Table) {
    let Some(radius) = table.get("radius").and_then(Value::as_integer) else {
        return;
    };
    for corner in [
        "radius_top_left",
        "radius_top_right",
        "radius_bottom_left",
        "radius_bottom_right",
    ] {
        table.entry(corner).or_insert(Value::Integer(radius));
    }
}

mod bars_wire {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        bars: &[BarConfig],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        let order: Vec<&str> = bars
            .iter()
            .filter(|bar| !bar.name.is_empty())
            .map(|bar| bar.name.as_str())
            .collect();
        map.serialize_entry("order", &order)?;
        for bar in bars {
            if !bar.name.is_empty() {
                map.serialize_entry(&bar.name, bar)?;
            }
        }
        map.end()
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<BarConfig>, D::Error> {
        let mut table = Table::deserialize(deserializer)?;
        let order = string_list_from_value(table.remove("order").as_ref());
        let mut by_name = BTreeMap::new();
        for (name, value) in table {
            let Value::Table(mut bar_table) = value else {
                continue;
            };
            propagate_radius_corners(&mut bar_table);
            let mut bar: BarConfig = Value::Table(bar_table)
                .try_into()
                .map_err(de::Error::custom)?;
            bar.name = name.clone();
            by_name.insert(name, bar);
        }
        if by_name.is_empty() {
            return Ok(vec![BarConfig::default()]);
        }
        Ok(reorder_by_names(by_name, &order))
    }
}

mod plugins_wire {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        plugins: &PluginsConfig,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("plugins", plugins)?;
        if !plugins.plugin_settings.is_empty() {
            map.serialize_entry("plugin_settings", &plugins.plugin_settings)?;
        }
        map.end()
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<PluginsConfig, D::Error> {
        let mut root = Table::deserialize(deserializer)?;
        let mut plugins = match root.remove("plugins") {
            Some(Value::Table(plugins_table)) => {
                let sources_configured = plugins_table.get("source").is_some_and(Value::is_array);
                let mut parsed: PluginsConfig = Value::Table(plugins_table)
                    .try_into()
                    .map_err(de::Error::custom)?;
                parsed.enabled.retain(|id| is_valid_plugin_id(id));
                let mut seen = BTreeSet::new();
                parsed.sources.retain(|source| {
                    is_valid_plugin_source_name(&source.name) && seen.insert(source.name.clone())
                });
                if !sources_configured && parsed.sources.is_empty() {
                    parsed.sources = default_plugin_sources();
                }
                parsed
            }
            _ => PluginsConfig::default(),
        };
        if let Some(Value::Table(all_settings)) = root.remove("plugin_settings") {
            for (plugin_id, value) in all_settings {
                let Value::Table(entries) = value else {
                    continue;
                };
                let settings: WidgetSettings = entries
                    .into_iter()
                    .filter_map(|(key, value)| Some((key, read_widget_setting_value(&value)?)))
                    .collect();
                plugins.plugin_settings.insert(plugin_id, settings);
            }
        }
        Ok(plugins)
    }
}

impl Config {
    pub fn from_table(mut table: Table) -> Result<Self, toml::de::Error> {
        crate::schema::normalize(&mut table);
        if let Some(Value::Table(dock)) = table.get_mut("dock") {
            propagate_radius_corners(dock);
        }
        let template_custom_colors = table
            .get("config")
            .and_then(Value::as_table)
            .and_then(|cfg| cfg.get("custom_colors"))
            .and_then(Value::as_table)
            .map(parse_custom_colors_table)
            .unwrap_or_default();

        let mut config: Self = Value::Table(table).try_into()?;

        for color in template_custom_colors {
            if !config
                .theme
                .templates
                .custom_colors
                .iter()
                .any(|existing| existing.name == color.name)
            {
                config.theme.templates.custom_colors.push(color);
            }
        }

        if config.nightlight.day_temperature - config.nightlight.night_temperature
            < NightLightConfig::TEMPERATURE_GAP
        {
            config.nightlight.night_temperature =
                config.nightlight.day_temperature - NightLightConfig::TEMPERATURE_GAP;
            if config.nightlight.night_temperature < NightLightConfig::TEMPERATURE_MIN {
                config.nightlight.night_temperature = NightLightConfig::TEMPERATURE_MIN;
                config.nightlight.day_temperature =
                    NightLightConfig::TEMPERATURE_MIN + NightLightConfig::TEMPERATURE_GAP;
            }
        }

        Ok(config)
    }

    pub fn to_table(&self) -> Result<Table, toml::ser::Error> {
        Table::try_from(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_round_trips_through_toml_string() -> Result<(), Box<dyn std::error::Error>> {
        let original = Config::default();
        let table = original.to_table()?;
        let rendered = toml::to_string(&table)?;
        let reparsed: Table = rendered.parse()?;
        let loaded = Config::from_table(reparsed)?;
        assert_eq!(loaded.bars.len(), original.bars.len());
        assert_eq!(loaded.bars[0].name, "default");
        assert_eq!(loaded.shell, original.shell);
        assert_eq!(loaded.dock, original.dock);
        assert_eq!(loaded.theme, original.theme);
        assert_eq!(loaded.idle, original.idle);
        assert_eq!(loaded.plugins, original.plugins);
        assert_eq!(loaded.desktop_widgets, original.desktop_widgets);
        assert_eq!(loaded.lockscreen_widgets, original.lockscreen_widgets);
        Ok(())
    }

    #[test]
    fn key_chords_parse_reject_super_and_match_normalized_keys() {
        let ctrl_c = parse_key_chord_spec(" Ctrl + c ").expect("valid chord");
        assert_eq!(ctrl_c.to_string(), "Ctrl+c");
        assert!(key_chord_matches(&ctrl_c, "c", KeyMod::CTRL));
        assert!(!key_chord_matches(&ctrl_c, "c", 0));
        assert!(!is_text_key_chord(&ctrl_c));

        let bare_digit = parse_key_chord_spec("1").expect("bare printable key");
        assert!(is_text_key_chord(&bare_digit));

        let esc = parse_key_chord_spec("esc").expect("escape alias");
        assert_eq!(esc.key, "Escape");
        assert!(!is_text_key_chord(&esc));

        assert_eq!(
            parse_key_chord_spec("Super+q"),
            Err(KeyChordError::SuperModifierNotAllowed)
        );
        assert_eq!(
            parse_key_chord_spec("Win+a"),
            Err(KeyChordError::SuperModifierNotAllowed)
        );
        assert_eq!(
            parse_key_chord_spec("Ctrl+"),
            Err(KeyChordError::InvalidSpec)
        );
        assert!(!default_keybind_set(KeybindAction::Validate).is_empty());
    }

    #[test]
    fn output_selector_and_monitor_overrides_resolve_expected_values() {
        let output = OutputIdentity {
            connector_name: "DP-1",
            description: "Dell Inc. U2723QE ABC123",
            make: "Dell Inc.",
            model: "U2723QE",
            serial_number: "ABC123",
        };
        assert!(output_matches_selector("DP-1", &output));
        assert!(output_matches_selector("U2723QE", &output));
        assert!(output_matches_selector("ABC123", &output));
        assert!(!output_matches_selector("U272", &output));
        assert!(!output_matches_selector("DP-10", &output));

        let base_bar = BarConfig::default();
        let bar_ovr = BarMonitorOverride {
            r#match: "DP-1".into(),
            radius: Some(6),
            radius_top_left: Some(2),
            widget_capsule_border: CapsuleBorder::None,
            ..BarMonitorOverride::default()
        };
        let resolved_bar = resolve_bar_monitor_override(&base_bar, &bar_ovr);
        assert_eq!(resolved_bar.radius, 6);
        assert_eq!(resolved_bar.radius_top_left, 2);
        assert_eq!(resolved_bar.radius_top_right, 6);
        assert_eq!(resolved_bar.widget_capsule_border, CapsuleBorder::None);

        let base_dock = DockConfig::default();
        let dock_ovr = DockMonitorOverride {
            r#match: "DP-1".into(),
            enabled: Some(true),
            radius: Some(10),
            radius_bottom_right: Some(4),
            ..DockMonitorOverride::default()
        };
        let resolved_dock = resolve_dock_monitor_override(&base_dock, &dock_ovr);
        assert!(resolved_dock.enabled);
        assert_eq!(resolved_dock.radius_top_left, 10);
        assert_eq!(resolved_dock.radius_bottom_right, 4);
    }

    #[test]
    fn from_table_lifts_template_custom_colors_clamps_nightlight_and_normalizes_hooks(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let table: Table = r##"
            [nightlight]
            temperature_day = 3000
            temperature_night = 3500
            [hooks]
            started = "notify-send hi"
            theme_mode_changed = ["echo 1", "", "echo 2"]
            [config.custom_colors]
            accent = "#112233"
            [theme.templates.custom_colors]
            accent = "#abcdef"
            secondary = { color_dark = "#223344", blend = false }
        "##
        .parse()?;
        let config = Config::from_table(table)?;
        assert_eq!(config.nightlight.day_temperature, 3000);
        assert_eq!(config.nightlight.night_temperature, 2900);
        assert_eq!(
            config
                .hooks
                .commands
                .get(&HookKind::Started)
                .map(Vec::as_slice),
            Some(["notify-send hi".to_owned()].as_slice()),
        );
        assert_eq!(
            config
                .hooks
                .commands
                .get(&HookKind::ThemeModeChanged)
                .map(Vec::as_slice),
            Some(["echo 1".to_owned(), "echo 2".to_owned()].as_slice()),
        );
        assert_eq!(config.theme.templates.custom_colors.len(), 2);
        assert_eq!(config.theme.templates.custom_colors[0].color, "#abcdef");
        assert_eq!(config.theme.templates.custom_colors[1].color, "#223344");
        assert!(!config.theme.templates.custom_colors[1].blend);
        Ok(())
    }
}
