use kaze_config::{
    schema::ranges::{ANIMATION_SPEED, BAR_THICKNESS},
    Config,
};
use kaze_render::core::styles::{ColorF, Radii, ShadowStyle};
use kaze_render::scene::graph::{TextAlign, TextWrap};
use kaze_render::PaintOp;
use kaze_theme::builtin_palettes::{builtin_palettes, find_builtin_palette};
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ColorSwatchPreview, ControlCanvas, ControlPalette, ControlState,
    Separator, Slider as SliderControl, SliderMetrics, Stepper as StepperControl, TextInput,
    TextInputStyle, Toggle as ToggleControl, ToggleSize, ValueRange,
};
use kaze_ui::kit_layout::{OverlayScrollbar, ScrollbarGeometry, Style};
use kaze_ui::{Axis, ColorRole, Palette, Point, Rect};
use serde_json::Value;

use super::{
    card_frame, control_theme_from_config, is_m3_expressive, label, m3_input_frame,
    m3_shadow_opacity, pill_radius, popup_frame, rect, shadow, surface_with_theme, Surface,
};

pub const SETTINGS_RAIL_WIDTH: f32 = 224.0;
pub const SETTINGS_BAR_TAB: usize = 2;
pub const SETTINGS_HOOKS_TAB: usize = 10;
pub const SETTINGS_PLUGINS_TAB: usize = 11;
pub const APPEARANCE_GROUP_COUNT: usize = 5;

const HEADER_HEIGHT: f32 = 60.0;
const RAIL_HEADER_HEIGHT: f32 = 26.0;
const RAIL_ITEM_HEIGHT: f32 = 38.0;
const RAIL_ITEM_STEP: f32 = 42.0;
const CARD_HEADER_HEIGHT: f32 = 44.0;

pub const SETTINGS_TABS: [(&str, &str); 12] = [
    ("Appearance", "palette"),
    ("Wallpaper & Templates", "photo"),
    ("Bar: default", "layout"),
    ("Dock & Desktop", "widgets"),
    ("Panels & Launcher", "rocket"),
    ("Notifications & OSD", "bell"),
    ("Display & Night Light", "sun"),
    ("Lock & Session", "lock"),
    ("Screenshot & Clipboard", "screenshot"),
    ("System & Input", "sliders"),
    ("Hooks", "link"),
    ("Plugins", "puzzle"),
];

const SIDEBAR_GROUPS: [(usize, &str); 3] = [(0, "INTERFACE"), (5, "EXPERIENCE"), (9, "SYSTEM")];

const APPEARANCE: [&str; APPEARANCE_GROUP_COUNT] =
    ["Theme", "Interface", "Motion", "Borders", "Accessibility"];

fn tab_group_titles(tab: usize) -> &'static [&'static str] {
    match tab {
        0 => &APPEARANCE,
        1 => &["Wallpaper", "App Templates"],
        2 => &["Layout & Geometry", "Behavior"],
        3 => &["Dock", "Desktop Canvas", "Hot Corners"],
        4 => &["Launcher", "Control Center", "Floating Panels"],
        5 => &["Notifications", "On-Screen Display"],
        6 => &["Night Light"],
        7 => &["Lock Screen", "Session Menu"],
        8 => &["Screenshot", "Clipboard History"],
        9 => &["System Services", "Input & Tracking"],
        10 => &["Event Hooks"],
        11 => &["Local Plugins"],
        _ => &["Settings"],
    }
}

type Choices = &'static [(&'static str, &'static str)];
const MODE: Choices = &[("dark", "Dark"), ("light", "Light"), ("auto", "Auto")];
const SHELL_MODE: Choices = &[
    ("follow", "Follow"),
    ("dark", "Dark"),
    ("light", "Light"),
    ("auto", "Auto"),
];
const HOT_CORNER_ACTIONS: Choices = &[
    ("none", "None"),
    ("launcher", "Launcher"),
    ("overview", "Overview"),
    ("control-center", "Control Center"),
    ("wallpaper", "Wallpaper"),
    ("clipboard", "Clipboard"),
    ("session", "Session"),
    ("settings", "Settings"),
    ("lock", "Lock"),
];
const SOURCE: Choices = &[
    ("builtin", "Built-In"),
    ("wallpaper", "Wallpaper"),
    ("custom", "Custom"),
];

#[derive(Clone, Copy)]
enum Kind {
    Segmented(Choices),
    Palette,
    Select(Choices),
    Action(&'static str, &'static str, &'static str),
    Toggle,
    Slider(f64, f64, f64),
    Stepper(i64, i64),
    Text(&'static str),
}

struct Descriptor {
    tab: usize,
    group: usize,
    path: &'static str,
    title: &'static str,
    description: &'static str,
    kind: Kind,
    advanced: bool,
    source: Option<&'static str>,
}

macro_rules! row {
    ($tab:literal, $group:literal, $path:literal, $title:literal, $description:literal, $kind:expr $(, $field:ident = $value:expr)*) => {
        Descriptor { $($field: $value,)* ..Descriptor::new($tab, $group, $path, $title, $description, $kind) }
    };
}

impl Descriptor {
    const fn new(
        tab: usize,
        group: usize,
        path: &'static str,
        title: &'static str,
        description: &'static str,
        kind: Kind,
    ) -> Self {
        Self {
            tab,
            group,
            path,
            title,
            description,
            kind,
            advanced: false,
            source: None,
        }
    }
}

use Kind::*;
const DESCRIPTORS: &[Descriptor] = &[
    row!(
        0,
        0,
        "theme.mode",
        "Theme Mode",
        "Choose Dark, Light, or Auto based on time of day; also applies to apps through templates",
        Segmented(MODE)
    ),
    row!(
        0,
        0,
        "theme.shell_mode",
        "Shell Theme Mode",
        "Pin Kaze Shell's own light or dark mode; Follow keeps it in sync with Theme Mode",
        Segmented(SHELL_MODE)
    ),
    row!(
        0,
        0,
        "theme.source",
        "Palette Source",
        "Where to derive the color palette from",
        Segmented(SOURCE)
    ),
    row!(
        0,
        0,
        "theme.builtin",
        "Built-In Palette",
        "Choose a palette from the bundled catalog",
        Palette,
        source = Some("builtin")
    ),
    row!(
        0,
        0,
        "",
        "Palette Inspector",
        "View template color names, swatches, and hex values for the active palette",
        Action("Inspect Colors", "color-swatch", "action:palette-inspector")
    ),
    row!(
        0,
        0,
        "theme.pure_black_dark",
        "Pure Black",
        "Anchor dark surfaces to true black, preventing banding on OLED panels (dark mode only)",
        Toggle
    ),
    row!(
        0,
        0,
        "theme.sync_color_scheme",
        "Sync App Color Scheme",
        "Set the system dark/light preference read by browsers and other apps to follow Theme Mode",
        Toggle
    ),
    row!(
        0,
        0,
        "theme.wallpaper_scheme",
        "Wallpaper Generation Scheme",
        "Choose how colors are derived from the wallpaper",
        Select(&[
            ("m3-content", "Material Content"),
            ("m3-tonal-spot", "Tonal Spot"),
            ("m3-fruit-salad", "Fruit Salad"),
            ("m3-rainbow", "Rainbow"),
            ("m3-monochrome", "Monochrome"),
            ("vibrant", "Vibrant"),
            ("faithful", "Faithful"),
            ("soft", "Soft"),
            ("dysfunctional", "Dysfunctional"),
            ("muted", "Muted")
        ]),
        source = Some("wallpaper")
    ),
    row!(
        0,
        0,
        "theme.custom_palette",
        "Custom Palette",
        "Choose a custom palette",
        Text("Palette name"),
        source = Some("custom")
    ),
    row!(
        0,
        1,
        "shell.font_family",
        "Font Family",
        "Typeface used by the shell",
        Text("System default")
    ),
    row!(
        0,
        1,
        "shell.corner_radius_scale",
        "Corner Roundness",
        "Scale the roundness of shell surfaces and controls",
        Slider(0.0, 2.0, 0.05)
    ),
    row!(
        0,
        1,
        "shell.show_close_buttons",
        "Show Close Buttons",
        "Show a close button on shell windows and dialogs",
        Toggle
    ),
    row!(
        0,
        1,
        "shell.settings_window_translucent",
        "Translucent Settings Window",
        "Let the backdrop show through the window",
        Toggle,
        advanced = true
    ),
    row!(
        0,
        1,
        "shell.lang",
        "Language",
        "Override the system language used in the shell",
        Select(&[("", "Auto"), ("en", "English")]),
        advanced = true
    ),
    row!(
        0,
        2,
        "shell.animation.enabled",
        "Animations",
        "Animate shell surfaces and controls",
        Toggle
    ),
    row!(
        0,
        2,
        "shell.animation.speed",
        "Animation Speed",
        "Change how quickly animations play",
        Slider(
            ANIMATION_SPEED.min.expect("speed min"),
            ANIMATION_SPEED.max.expect("speed max"),
            ANIMATION_SPEED.step.expect("speed step")
        )
    ),
    row!(
        0,
        3,
        "shell.button_borders",
        "Button Borders",
        "Draw borders around buttons",
        Toggle
    ),
    row!(
        0,
        3,
        "shell.input_borders",
        "Input Borders",
        "Draw borders around text inputs",
        Toggle
    ),
    row!(
        0,
        3,
        "shell.card_borders",
        "Card Borders",
        "Draw borders around cards",
        Toggle
    ),
    row!(
        0,
        3,
        "shell.popup_borders",
        "Popup Borders",
        "Draw borders around popups",
        Toggle
    ),
    row!(
        0,
        3,
        "shell.popup_shadows",
        "Popup Shadows",
        "Draw shadows behind popups",
        Toggle
    ),
    row!(
        0,
        4,
        "accessibility.ui_scale",
        "UI Scale",
        "Scale the size of shell panels and controls",
        Slider(0.5, 3.0, 0.05)
    ),
    row!(
        0,
        4,
        "accessibility.font_scale",
        "Font Scale",
        "Adjust the size of text independently",
        Slider(0.5, 3.0, 0.05)
    ),
    row!(
        0,
        4,
        "accessibility.high_contrast",
        "High Contrast",
        "Increase contrast to make text easier to read",
        Toggle
    ),
    row!(
        1,
        0,
        "wallpaper.enabled",
        "Wallpaper",
        "Manage the desktop background",
        Toggle
    ),
    row!(
        1,
        0,
        "wallpaper.directory",
        "Wallpaper Directory",
        "Folder used by the wallpaper picker",
        Text("Pictures")
    ),
    row!(
        1,
        1,
        "theme.templates.enable_builtin_templates",
        "Built-In Templates",
        "Apply bundled color templates to supported applications",
        Toggle
    ),
    row!(
        2,
        0,
        "bar.default.enabled",
        "Enable Bar",
        "Show the default bar",
        Toggle
    ),
    row!(
        2,
        0,
        "bar.default.thickness",
        "Bar Thickness",
        "Height or width of the bar in pixels",
        Stepper(
            BAR_THICKNESS.min.expect("bar min") as i64,
            BAR_THICKNESS.max.expect("bar max") as i64
        )
    ),
    row!(
        2,
        0,
        "bar.default.margin_edge",
        "Edge Margin",
        "Gap between the bar and screen edge in pixels",
        Stepper(0, 48)
    ),
    row!(
        2,
        0,
        "bar.default.background_opacity",
        "Bar Background Opacity",
        "Opacity of the bar container surface",
        Slider(0.0, 1.0, 0.05)
    ),
    row!(
        2,
        0,
        "bar.default.font_scale",
        "Font Scale",
        "Scale text on the default bar",
        Slider(0.5, 3.0, 0.05)
    ),
    row!(
        2,
        1,
        "bar.default.auto_hide",
        "Auto-Hide Bar",
        "Hide the bar when not in use",
        Toggle
    ),
    row!(
        2,
        1,
        "bar.default.smart_auto_hide",
        "Smart Auto-Hide",
        "Hide the bar only when windows approach the edge",
        Toggle
    ),
    row!(
        2,
        1,
        "bar.default.reserve_space",
        "Reserve Exclusive Zone",
        "Prevent tiled windows from overlapping the bar",
        Toggle
    ),
    row!(
        3,
        0,
        "dock.enabled",
        "Dock",
        "Show the application dock",
        Toggle
    ),
    row!(
        3,
        0,
        "dock.show_running",
        "Show Running Apps",
        "Show running applications even when they are not pinned",
        Toggle
    ),
    row!(
        3,
        0,
        "dock.auto_hide",
        "Auto-Hide Dock",
        "Hide the dock automatically when not hovered",
        Toggle
    ),
    row!(
        3,
        1,
        "desktop_widgets.enabled",
        "Desktop Widgets",
        "Show widgets directly on the desktop canvas",
        Toggle
    ),
    row!(
        3,
        1,
        "shell.screen_corners.enabled",
        "Screen Corners",
        "Draw rounded concave corners around the display edges",
        Toggle
    ),
    row!(
        3,
        1,
        "shell.screen_corners.size",
        "Screen Corner Radius",
        "Corner radius in pixels",
        Stepper(4, 128)
    ),
    row!(
        3,
        1,
        "shell.screen_corners.frame_thickness",
        "Screen Frame Thickness",
        "Outer desktop frame width in pixels (0 disables frame strips)",
        Stepper(0, 64)
    ),
    row!(
        3,
        1,
        "shell.screen_corners.surface_color",
        "Use Surface Color",
        "Fill screen frame and corners with active M3 surface color",
        Toggle
    ),
    row!(
        3,
        1,
        "shell.screen_corners.follow_bar_edge",
        "Align Corners To Bar",
        "Join inner concave corners flush to a docked bar edge",
        Toggle
    ),
    row!(
        3,
        2,
        "hot_corners.enabled",
        "Hot Corners",
        "Trigger actions by moving to a screen corner",
        Toggle
    ),
    row!(
        3,
        2,
        "hot_corners.delay_ms",
        "Activation Delay",
        "Wait before triggering a corner action (ms)",
        Stepper(0, 5000)
    ),
    row!(
        3,
        2,
        "hot_corners.top_left.action",
        "Top-Left Corner",
        "Action when pointer enters top-left corner",
        Select(HOT_CORNER_ACTIONS)
    ),
    row!(
        3,
        2,
        "hot_corners.top_right.action",
        "Top-Right Corner",
        "Action when pointer enters top-right corner",
        Select(HOT_CORNER_ACTIONS)
    ),
    row!(
        3,
        2,
        "hot_corners.bottom_left.action",
        "Bottom-Left Corner",
        "Action when pointer enters bottom-left corner",
        Select(HOT_CORNER_ACTIONS)
    ),
    row!(
        3,
        2,
        "hot_corners.bottom_right.action",
        "Bottom-Right Corner",
        "Action when pointer enters bottom-right corner",
        Select(HOT_CORNER_ACTIONS)
    ),
    row!(
        4,
        0,
        "shell.launcher.width",
        "Launcher Width",
        "Set the width of the launcher in pixels",
        Stepper(320, 1600)
    ),
    row!(
        4,
        0,
        "shell.launcher.compact",
        "Compact Mode",
        "Use tighter vertical spacing for launcher results",
        Toggle
    ),
    row!(
        4,
        0,
        "shell.launcher.categories",
        "Show Categories",
        "Display category filter tabs in the launcher",
        Toggle
    ),
    row!(
        4,
        0,
        "shell.launcher.show_icons",
        "Show Icons",
        "Draw an icon beside each result",
        Toggle
    ),
    row!(
        4,
        1,
        "control_center.width",
        "Panel Width",
        "Set the width of the control center in pixels",
        Stepper(600, 1600)
    ),
    row!(
        4,
        1,
        "control_center.show_shortcut_labels",
        "Shortcut Labels",
        "Show labels below shortcuts",
        Toggle
    ),
    row!(
        4,
        1,
        "control_center.show_avatar_border",
        "Avatar Border",
        "Draw a border around the profile avatar",
        Toggle
    ),
    row!(
        4,
        2,
        "shell.panel.borders",
        "Panel Borders",
        "Draw an outline around shell panels",
        Toggle
    ),
    row!(
        4,
        2,
        "shell.panel.shadow",
        "Panel Shadows",
        "Draw shadows behind shell panels",
        Toggle
    ),
    row!(
        4,
        2,
        "shell.panel.floating_offset",
        "Floating Offset",
        "Gap between floating panels and screen edge in pixels",
        Stepper(0, 64)
    ),
    row!(
        5,
        0,
        "notification.enable_daemon",
        "Notification Daemon",
        "Accept and display desktop notifications",
        Toggle
    ),
    row!(
        5,
        0,
        "notification.show_app_name",
        "Show Application Name",
        "Display the sender in notifications",
        Toggle
    ),
    row!(
        5,
        0,
        "notification.width",
        "Notification Width",
        "Set the width of notification popups in pixels",
        Stepper(240, 1000)
    ),
    row!(
        5,
        0,
        "notification.background_opacity",
        "Background Opacity",
        "Opacity of notification popups",
        Slider(0.0, 1.0, 0.05)
    ),
    row!(
        5,
        1,
        "osd.enabled",
        "On-Screen Display",
        "Show feedback for volume and brightness changes",
        Toggle
    ),
    row!(
        5,
        1,
        "osd.background_opacity",
        "OSD Opacity",
        "Opacity of the OSD overlay",
        Slider(0.0, 1.0, 0.05)
    ),
    row!(
        6,
        0,
        "nightlight.enabled",
        "Night Light",
        "Shift display colors to a warmer tone at night",
        Toggle
    ),
    row!(
        6,
        0,
        "nightlight.temperature_day",
        "Day Temperature",
        "Color temperature during daytime (Kelvin)",
        Stepper(2500, 10000)
    ),
    row!(
        6,
        0,
        "nightlight.temperature_night",
        "Night Temperature",
        "Color temperature during nighttime (Kelvin)",
        Stepper(1500, 6500)
    ),
    row!(
        7,
        0,
        "lockscreen.enabled",
        "Lock Screen",
        "Protect your desktop when the session is locked",
        Toggle
    ),
    row!(
        7,
        0,
        "lockscreen.lock_before_suspend",
        "Lock Before Suspend",
        "Lock the screen automatically before system sleep",
        Toggle
    ),
    row!(
        7,
        1,
        "shell.session.grid",
        "Session Grid",
        "Use a fixed number of columns for session actions",
        Toggle
    ),
    row!(
        7,
        1,
        "shell.session.grid_columns",
        "Session Columns",
        "Number of action cards per row",
        Stepper(1, 12)
    ),
    row!(
        7,
        1,
        "shell.session.show_shortcuts",
        "Session Shortcuts",
        "Show shortcut keycaps on action cards",
        Toggle
    ),
    row!(
        8,
        0,
        "shell.screenshot.directory",
        "Screenshot Directory",
        "Choose where screenshots are stored",
        Text("Pictures")
    ),
    row!(
        8,
        0,
        "shell.screenshot.show_cursor",
        "Show Cursor",
        "Include the pointer in screenshots",
        Toggle
    ),
    row!(
        8,
        1,
        "shell.clipboard_enabled",
        "Clipboard History",
        "Record copied text items in shell history",
        Toggle
    ),
    row!(
        8,
        1,
        "shell.clipboard_history_max_entries",
        "Clipboard Max Entries",
        "Maximum unpinned items kept in clipboard history",
        Stepper(10, 10000)
    ),
    row!(
        8,
        1,
        "shell.clipboard_text_archive",
        "Clipboard Text Archive",
        "Append copied plain text to clipboard-archive.jsonl (0600)",
        Toggle
    ),
    row!(
        9,
        0,
        "shell.time_format",
        "Time Format",
        "Format string used for the clock",
        Text("{:%H:%M}")
    ),
    row!(
        9,
        0,
        "shell.polkit_agent",
        "Authentication Agent",
        "Handle system authentication requests in the shell",
        Toggle
    ),
    row!(
        9,
        0,
        "calendar.enabled",
        "Calendar",
        "Enable the calendar service",
        Toggle
    ),
    row!(
        9,
        1,
        "shell.readline_shortcuts",
        "Readline Shortcuts",
        "Use readline-style editing keys in text inputs",
        Toggle
    ),
    row!(
        9,
        1,
        "shell.screen_time_enabled",
        "Screen Time Tracking",
        "Record active window usage locally",
        Toggle
    ),
    row!(
        10,
        0,
        "",
        "Hooks",
        "Manage commands that run in response to shell events",
        Action("Manage Hooks", "link", "action:hooks")
    ),
    row!(
        11,
        0,
        "",
        "Plugins",
        "Inspect and toggle installed local plugins",
        Action("Manage Plugins", "puzzle", "action:plugins")
    ),
    row!(
        5,
        0,
        "",
        "Encrypted Notification History",
        "Notification storage status",
        Action("Retry", "refresh", "action:notifications-retry")
    ),
    row!(
        5,
        0,
        "",
        "Reset Notification Storage",
        "Back up encrypted files and clear history",
        Action("Reset", "refresh", "action:notifications-reset")
    ),
    row!(
        8,
        1,
        "",
        "Encrypted Clipboard History",
        "Clipboard storage status",
        Action("Retry", "refresh", "action:clipboard-retry")
    ),
    row!(
        8,
        1,
        "",
        "Reset Clipboard Storage",
        "Back up encrypted files and clear history",
        Action("Reset", "refresh", "action:clipboard-reset")
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingSettingsReset {
    Page(usize),
    All,
}

#[derive(Clone, Debug, Default)]
pub struct SettingsParity<'a> {
    pub pending_reset: Option<PendingSettingsReset>,
    pub tab: usize,
    pub active_subtab: usize,
    pub expanded_groups: Option<&'a [usize]>,
    pub advanced: Option<bool>,
    pub overridden_only: bool,
    pub overridden_paths: &'a [&'a str],
    pub query: &'a str,
    pub search_focused: bool,
    pub hovered_hit: Option<&'a str>,
    pub focused_hit: Option<&'a str>,
    pub sidebar_scroll: f32,
    pub content_scroll: f32,
}

pub fn setting_controls(
    config: &Config,
) -> impl Iterator<Item = (usize, kaze_config::cli::SettingControl)> {
    let source = config.theme.source.as_str();
    DESCRIPTORS.iter().map(move |desc| {
        (
            desc.tab,
            kaze_config::cli::SettingControl {
                advanced: desc.advanced,
                passes_visibility: desc.source.is_none_or(|required| required == source),
            },
        )
    })
}

pub fn setting_path(index: usize) -> Option<&'static str> {
    DESCRIPTORS
        .get(index)
        .map(|descriptor| descriptor.path)
        .filter(|path| !path.is_empty())
}

pub fn settings_tab_paths(tab: usize, config: &Config) -> Vec<String> {
    let bar_name = primary_bar_name(config);
    DESCRIPTORS
        .iter()
        .filter(|d| d.tab == tab && !d.path.is_empty())
        .map(|d| resolve_descriptor_path(d.path, bar_name))
        .collect()
}

pub fn setting_resolved_path(index: usize, config: &Config) -> Option<String> {
    let raw = setting_path(index)?;
    Some(resolve_descriptor_path(raw, primary_bar_name(config)))
}

fn primary_bar_name(config: &Config) -> &str {
    config
        .bars
        .first()
        .map(|b| b.name.as_str())
        .filter(|n| !n.is_empty())
        .unwrap_or("default")
}

fn resolve_descriptor_path(path: &str, bar_name: &str) -> String {
    if let Some(rest) = path.strip_prefix("bar.default.") {
        format!("bar.{bar_name}.{rest}")
    } else {
        path.to_owned()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSubview<'a> {
    #[default]
    None,
    PaletteInspector,
    Hooks,
    Plugins,
    WidgetInspector(&'a str),
}

#[derive(Clone, Debug)]
pub struct SettingsParityExtras<'a> {
    pub clipboard_storage: &'a str,
    pub notification_storage: &'a str,
    pub confirm_storage: Option<&'a str>,
    pub search_caret: Option<usize>,
    pub focused_text_caret: Option<usize>,
    pub focused_input: Option<&'a TextInput>,
    pub now_ms: u64,
    pub menu_open: bool,
    pub menu_progress: Option<f32>,
    pub subview: SettingsSubview<'a>,
    pub scrollbar_hovered: bool,
    pub sidebar_scrollbar_hovered: bool,
    pub sidebar_indicator_y: Option<f32>,
    pub content_offset_x: f32,
    pub content_offset_y: f32,
    pub content_fade: f32,
}

impl Default for SettingsParityExtras<'_> {
    fn default() -> Self {
        Self {
            clipboard_storage: "Unavailable",
            notification_storage: "Unavailable",
            confirm_storage: None,
            search_caret: None,
            focused_text_caret: None,
            focused_input: None,
            now_ms: 0,
            menu_open: false,
            menu_progress: None,
            subview: SettingsSubview::None,
            scrollbar_hovered: false,
            sidebar_scrollbar_hovered: false,
            sidebar_indicator_y: None,
            content_offset_x: 0.0,
            content_offset_y: 0.0,
            content_fade: 0.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SettingsScrollbarDrag {
    pub bar: OverlayScrollbar,
    pub active_id: Option<String>,
    pub geometry: Option<ScrollbarGeometry>,
    pub max_offset: f32,
}

impl SettingsScrollbarDrag {
    pub fn set_hovered(&mut self, hovered: bool, reduced_motion: bool) {
        self.bar.set_hovered(hovered, reduced_motion);
        if !reduced_motion {
            self.bar.tick(Style::ANIM_NORMAL as f32);
        }
    }

    pub fn press(
        &mut self,
        hit_id: &str,
        pointer_y: f32,
        viewport: Rect,
        content_extent: f32,
        current_offset: f32,
        reduced_motion: bool,
    ) -> Option<f32> {
        let geom = self.bar.track_and_thumb_rects(
            viewport,
            content_extent,
            current_offset,
            Axis::Vertical,
            false,
            1.0,
        )?;
        let max_offset = (content_extent - viewport.height).max(0.0);
        if max_offset <= 0.0 {
            return None;
        }
        if hit_id == "settings-scrollbar"
            || hit_id == "scrollbar"
            || hit_id == "sidebar-scrollbar"
            || geom.thumb_hit.contains(Point {
                x: geom.thumb_hit.x + geom.thumb_hit.width * 0.5,
                y: pointer_y,
            })
        {
            self.active_id = Some(hit_id.to_owned());
            self.geometry = Some(geom);
            self.max_offset = max_offset;
            self.bar
                .press_thumb_at(pointer_y, current_offset, geom, reduced_motion);
            if !reduced_motion {
                self.bar.tick(Style::ANIM_NORMAL as f32);
            }
            Some(current_offset)
        } else {
            let jumped = OverlayScrollbar::offset_for_track_press(
                pointer_y,
                geom,
                max_offset,
                Axis::Vertical,
            )?;
            self.active_id = Some(hit_id.to_owned());
            self.geometry = Some(geom);
            self.max_offset = max_offset;
            self.bar
                .press_thumb_at(pointer_y, jumped, geom, reduced_motion);
            if !reduced_motion {
                self.bar.tick(Style::ANIM_NORMAL as f32);
            }
            Some(jumped)
        }
    }

    pub fn drag(&self, pointer_y: f32) -> Option<f32> {
        let geom = self.geometry?;
        self.bar.drag_thumb_to(pointer_y, self.max_offset, geom)
    }

    pub fn release(&mut self, reduced_motion: bool) -> bool {
        let was = self.active_id.take().is_some();
        self.geometry = None;
        self.max_offset = 0.0;
        self.bar.release_thumb(reduced_motion);
        if !reduced_motion {
            self.bar.tick(Style::ANIM_NORMAL as f32);
        }
        was
    }
}

pub fn setting_action_title(index: usize) -> Option<&'static str> {
    DESCRIPTORS
        .get(index)
        .and_then(|descriptor| match descriptor.kind {
            Action(..) => Some(descriptor.title),
            _ => None,
        })
}

pub fn setting_action_id(index: usize) -> Option<&'static str> {
    DESCRIPTORS
        .get(index)
        .and_then(|descriptor| match descriptor.kind {
            Action(_, _, action_id) => Some(action_id),
            _ => None,
        })
}

pub fn setting_slider_value_for_x(path: &str, x: f32, bounds: Rect, rtl: bool) -> Option<f64> {
    let fraction = f64::from(SliderMetrics::track_fraction_for_x(x, bounds, rtl)?);
    let (min, max, step) = setting_slider_bounds(path)?;
    Some(((fraction * (max - min) / step).round() * step + min).clamp(min, max))
}

pub fn widget_inspector_fields(config: &Config, widget_name: &str) -> Vec<(String, Value)> {
    let mut fields = Vec::new();
    if let Some(widget) = config.widgets.get(widget_name) {
        for (key, val) in &widget.settings {
            if let Ok(json_val) = serde_json::to_value(val) {
                fields.push((key.clone(), json_val));
            }
        }
    }
    if fields.is_empty() {
        match widget_name {
            "clock" => {
                fields.push(("format".to_owned(), Value::String("{:%H:%M}".to_owned())));
                fields.push(("tooltip".to_owned(), Value::Bool(true)));
            }
            _ => {
                fields.push(("compact".to_owned(), Value::Bool(false)));
                fields.push(("capsule".to_owned(), Value::Bool(false)));
            }
        }
    }
    fields
}

pub fn setting_is_text(path: &str) -> bool {
    let normalized = normalize_bar_descriptor_path(path);
    DESCRIPTORS
        .iter()
        .any(|descriptor| descriptor.path == normalized && matches!(descriptor.kind, Text(_)))
}

pub fn setting_slider_bounds(path: &str) -> Option<(f64, f64, f64)> {
    let normalized = normalize_bar_descriptor_path(path);
    DESCRIPTORS.iter().find_map(|descriptor| {
        if descriptor.path == normalized {
            match descriptor.kind {
                Slider(min, max, step) => Some((min, max, step)),
                _ => None,
            }
        } else {
            None
        }
    })
}

pub fn setting_choice_keys(path: &str) -> Vec<String> {
    let normalized = normalize_bar_descriptor_path(path);
    for descriptor in DESCRIPTORS {
        if descriptor.path == normalized {
            return match descriptor.kind {
                Segmented(options) | Select(options) => {
                    options.iter().map(|(key, _)| (*key).to_owned()).collect()
                }
                Palette => builtin_palettes()
                    .iter()
                    .map(|palette| palette.name.to_owned())
                    .collect(),
                _ => Vec::new(),
            };
        }
    }
    Vec::new()
}

pub fn setting_stepper_bounds(path: &str) -> Option<(i64, i64)> {
    let normalized = normalize_bar_descriptor_path(path);
    DESCRIPTORS.iter().find_map(|descriptor| {
        if descriptor.path == normalized {
            match descriptor.kind {
                Stepper(min, max) => Some((min, max)),
                _ => None,
            }
        } else {
            None
        }
    })
}

fn normalize_bar_descriptor_path(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("bar.") {
        if let Some((_, suffix)) = rest.split_once('.') {
            return format!("bar.default.{suffix}");
        }
    }
    if let Some(suffix) = path.strip_prefix("bars.0.") {
        return format!("bar.default.{suffix}");
    }
    path.to_owned()
}

fn get_value<'a>(config: &'a Value, path: &str) -> &'a Value {
    path.split('.')
        .try_fold(config, |root, key| {
            root.get(key)
                .or_else(|| key.parse::<usize>().ok().and_then(|idx| root.get(idx)))
        })
        .unwrap_or(&Value::Null)
}

fn radius_scale(config: &Config) -> f32 {
    if config.shell.corner_radius_scale.is_finite() {
        config.shell.corner_radius_scale.clamp(0.0, 2.0)
    } else {
        1.0
    }
}

fn scaled_r(config: &Config, base: f32) -> f32 {
    base * radius_scale(config)
}

#[allow(clippy::too_many_arguments)]
fn input(
    canvas: &mut ControlCanvas<'_>,
    id: &str,
    area: Rect,
    value: &str,
    placeholder: &str,
    state: ControlState,
    clear: bool,
    caret: Option<usize>,
    live: Option<&TextInput>,
    now_ms: u64,
) {
    let mut input = TextInput::new(value);
    input.placeholder = placeholder.to_owned();
    if let Some(pos) = caret {
        let clamped = pos.min(value.len());
        input.set_selection(clamped, clamped);
    }
    if let Some(live) = live.filter(|_| state.focused) {
        input = live.clone();
        input.placeholder = placeholder.to_owned();
    }
    let family = canvas.font_family.clone();
    if is_m3_expressive(canvas.theme) {
        m3_input_frame(canvas, area, state.focused, false);
        input.draw(
            canvas,
            id,
            area,
            TextInputStyle {
                font_family: &family,
                clear_button: clear,
                frame_visible: false,
                ..TextInputStyle::default()
            },
            state,
            now_ms,
        );
    } else {
        input.draw(
            canvas,
            id,
            area,
            TextInputStyle {
                font_family: &family,
                clear_button: clear,
                ..TextInputStyle::default()
            },
            state,
            now_ms,
        );
    }
}

fn toggle(
    canvas: &mut ControlCanvas<'_>,
    id: &str,
    area: Rect,
    checked: bool,
    state: ControlState,
) {
    ToggleControl::new(ToggleSize::Md, checked).draw(
        canvas,
        id,
        Point {
            x: area.x,
            y: area.y,
        },
        state,
    );
}

fn button(canvas: &mut ControlCanvas<'_>, area: Rect, button: Button<'_>) {
    let start = canvas.ops.len();
    button.draw(canvas, area);
    let family = canvas.font_family.clone();
    for op in &mut canvas.ops[start..] {
        if let PaintOp::Text { payload, .. } = op {
            if payload.font_family.is_empty() && !family.is_empty() {
                payload.font_family.clone_from(&family);
            }
        }
    }
}

impl SettingsParity<'_> {
    fn control_state(&self, id: &str) -> ControlState {
        ControlState {
            hovered: self.hovered_hit == Some(id),
            focused: self.focused_hit == Some(id),
            ..ControlState::default()
        }
    }
}

struct PalettePreview {
    surface: ColorF,
    accents: [ColorF; 4],
}

fn palette_preview(canvas: &ControlCanvas<'_>, config: &Value, name: &str) -> PalettePreview {
    let surface = canvas.color(ColorRole::Surface);
    let mode = match get_value(config, "theme.shell_mode").as_str() {
        Some("dark") => "dark",
        Some("light") => "light",
        Some("auto") => "auto",
        _ => get_value(config, "theme.mode").as_str().unwrap_or("auto"),
    };
    let light = match mode {
        "light" => true,
        "dark" => false,
        _ => 0.2126 * surface.r + 0.7152 * surface.g + 0.0722 * surface.b > 0.5,
    };
    let builtin = find_builtin_palette(name).or_else(|| {
        builtin_palettes()
            .iter()
            .find(|palette| palette.name.eq_ignore_ascii_case(name))
    });
    if let Some(palette) = builtin {
        let p = if light {
            &palette.light.palette
        } else {
            &palette.dark.palette
        };
        PalettePreview {
            surface: ControlPalette::convert(p.surface),
            accents: [p.primary, p.secondary, p.tertiary, p.error].map(ControlPalette::convert),
        }
    } else {
        PalettePreview {
            surface,
            accents: [
                ColorRole::Primary,
                ColorRole::Secondary,
                ColorRole::Tertiary,
                ColorRole::Error,
            ]
            .map(|role| canvas.color(role)),
        }
    }
}

fn segment_width(text: &str) -> f32 {
    24.0 + text.chars().count() as f32 * 8.0
}

fn segmented(
    canvas: &mut ControlCanvas<'_>,
    config: &Config,
    id: &str,
    bounds: Rect,
    options: Choices,
    value: &str,
    state: &SettingsParity<'_>,
) {
    let selected = options
        .iter()
        .position(|(option, _)| *option == value)
        .unwrap_or(0);
    let m3 = is_m3_expressive(canvas.theme);
    let r = if m3 {
        (bounds.height * 0.5).max(0.0)
    } else {
        scaled_r(config, 6.0)
    };
    canvas.rect(
        bounds,
        r,
        canvas.color(if m3 {
            ColorRole::SurfaceContainerHigh
        } else {
            ColorRole::SurfaceContainer
        }),
    );
    canvas.hit(id, bounds, ControlState::default());
    let rule = Separator::new(Axis::Vertical);
    let rule_w = if m3 { 0.0 } else { rule.thickness };
    let scale = (bounds.width - rule_w * options.len().saturating_sub(1) as f32)
        / options
            .iter()
            .map(|(_, title)| segment_width(title))
            .sum::<f32>();
    let mut x = bounds.x;
    for (index, &(_, title)) in options.iter().enumerate() {
        let id = format!("{id}:{index}");
        let last = index + 1 == options.len();
        let width = if last {
            bounds.x + bounds.width - x
        } else {
            (scale * segment_width(title)).round()
        };
        let area = rect(x, bounds.y, width, bounds.height);
        let left = if index == 0 || (m3 && selected == index) {
            r
        } else {
            0.0
        };
        let right = if last || (m3 && selected == index) {
            r
        } else {
            0.0
        };
        let variant = if selected == index {
            ButtonVariant::TabActive
        } else {
            ButtonVariant::Tab
        };
        let ctrl_state = state.control_state(&id);
        let colors = variant.colors(canvas.palette, canvas.theme, ctrl_state, None);
        canvas.frame(
            area,
            Radii {
                tl: left,
                tr: right,
                br: right,
                bl: left,
            },
            colors.fill,
            None,
        );
        label(title, 13.0, colors.content, 500, TextAlign::Center).draw(canvas, area);
        if !last && !m3 {
            rule.draw(
                canvas,
                rect(x + width, bounds.y, rule.thickness, bounds.height),
            );
        }
        canvas.hit(&id, area, ctrl_state);
        x += width + rule_w;
    }
}

fn select(
    canvas: &mut ControlCanvas<'_>,
    config: &Config,
    id: &str,
    bounds: Rect,
    name: &str,
    swatches: Option<PalettePreview>,
    state: ControlState,
) {
    let m3 = is_m3_expressive(canvas.theme);
    let paint = ButtonVariant::Tonal.colors(canvas.palette, canvas.theme, state, Some(true));
    let radius = pill_radius(canvas.theme, bounds.height, 6.0);
    let fill = if m3 && !state.hovered && !state.pressed && !state.focused {
        canvas.color(ColorRole::SurfaceContainerHigh)
    } else {
        paint.fill
    };
    canvas.frame(
        bounds,
        Radii::uniform(if m3 { radius } else { scaled_r(config, 6.0) }),
        fill,
        (paint.border_width > 0.0).then_some((paint.border, paint.border_width)),
    );
    canvas.hit(id, bounds, state);
    let mut left = bounds.x + 12.0;
    if let Some(swatches) = swatches {
        let mut preview = ColorSwatchPreview::new(&swatches.accents, 14.0);
        preview.surface = Some(swatches.surface);
        let size = preview.measure();
        preview.draw(canvas, rect(left, bounds.y, size.width, bounds.height));
        left += size.width + 8.0;
    }
    let mut text = label(name, 13.0, paint.content, 500, TextAlign::Start);
    text.ellipsis = true;
    text.draw(
        canvas,
        rect(
            left,
            bounds.y,
            bounds.x + bounds.width - left - 32.0,
            bounds.height,
        ),
    );
    canvas.glyph(
        rect(
            bounds.x + bounds.width - 26.0,
            bounds.y,
            14.0,
            bounds.height,
        ),
        "chevron-down",
        14.0,
        paint.content,
    );
}

fn row_width(kind: Kind) -> f32 {
    match kind {
        Segmented(options) => options.iter().map(|(_, title)| segment_width(title)).sum(),
        Palette => 228.0,
        Select(_) | Text(_) => 216.0,
        Action(text, _, _) => 56.0 + text.len() as f32 * 8.0,
        Toggle => 40.0,
        Slider(..) => 176.0,
        Stepper(..) => 120.0,
    }
}

fn row_height(row: &Descriptor, width: f32) -> f32 {
    if row.description.len() as f32 * 6.8 > width - 56.0 - row_width(row.kind) {
        76.0
    } else {
        60.0
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    canvas: &mut ControlCanvas<'_>,
    config_raw: &Config,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
    config: &Value,
    bar_name: &str,
    i: usize,
    desc: &Descriptor,
    area: Rect,
) {
    use ColorRole::*;
    let id = format!("setting:{i}");
    let control_state = state.control_state(&id);
    let resolved_path = resolve_descriptor_path(desc.path, bar_name);
    let value = get_value(config, &resolved_path);
    let text = value.as_str().unwrap_or_default();
    let is_overridden = !resolved_path.is_empty()
        && state
            .overridden_paths
            .iter()
            .any(|p| *p == resolved_path || *p == desc.path);
    let reset_w = if is_overridden { 34.0 } else { 0.0 };
    let width = row_width(desc.kind);
    let right = area.x + area.width - width - reset_w;
    let control = rect(
        right,
        area.y + ((area.height - 38.0) / 2.0).floor(),
        width,
        38.0,
    );
    if is_overridden {
        let reset_id = format!("reset:{i}");
        button(
            canvas,
            rect(area.x + area.width - 32.0, control.y + 3.0, 32.0, 32.0),
            Button {
                leading: Some("refresh"),
                glyph_size: Some(14.0),
                state: state.control_state(&reset_id),
                ..Button::new(&reset_id, "", ButtonVariant::Ghost)
            },
        );
    }
    let left = (right - area.x - 14.0).max(80.0);
    let mut title_x = area.x;
    let mut title_w = left;
    if is_overridden {
        canvas.rect(
            rect(area.x, area.y + 15.0, 6.0, 6.0),
            3.0,
            canvas.color(Primary),
        );
        title_x += 12.0;
        title_w = (left - 12.0).max(40.0);
    }
    label(
        desc.title,
        14.0,
        canvas.color(OnSurface),
        600,
        TextAlign::Start,
    )
    .draw(canvas, rect(title_x, area.y + 8.0, title_w, 22.0));
    let hint = label(
        match desc.kind {
            Action(_, _, "action:clipboard-retry") => extras.clipboard_storage,
            Action(_, _, "action:notifications-retry") => extras.notification_storage,
            Action(_, _, id) if extras.confirm_storage == Some(id) => {
                "Confirm to erase current history after backup"
            }
            _ => desc.description,
        },
        12.0,
        canvas.color(OnSurfaceVariant),
        400,
        TextAlign::Start,
    );
    if area.height > 60.0 {
        hint.multiline(TextWrap::Word, 2, true)
            .draw(canvas, rect(area.x, area.y + 32.0, left, 36.0));
    } else {
        hint.draw(canvas, rect(area.x, area.y + 32.0, left, 20.0));
    }
    match desc.kind {
        Segmented(options) => segmented(canvas, config_raw, &id, control, options, text, state),
        Palette => {
            let preview = palette_preview(canvas, config, text);
            select(
                canvas,
                config_raw,
                &id,
                control,
                text,
                Some(preview),
                control_state,
            );
        }
        Select(options) => {
            let title = options
                .iter()
                .find(|(key, _)| *key == text)
                .map_or(text, |(_, label)| label);
            select(canvas, config_raw, &id, control, title, None, control_state);
        }
        Action(text, glyph, action_id) => {
            let text = if extras.confirm_storage == Some(action_id) {
                "Confirm"
            } else {
                text
            };
            let m3 = is_m3_expressive(canvas.theme);
            let action_state = state.control_state(action_id);
            if m3 {
                let (fill, ink) = if action_state.hovered || action_state.focused {
                    (
                        canvas.color(ColorRole::SecondaryContainer),
                        canvas.color(ColorRole::OnSecondaryContainer),
                    )
                } else {
                    (
                        canvas.color(ColorRole::SurfaceContainerHigh),
                        canvas.color(ColorRole::OnSurface),
                    )
                };
                canvas.rect(control, 19.0, fill);
                canvas.hit(action_id, control, action_state);
                canvas.clipped(control, 19.0, |canvas| {
                    let mut lbl = label(text, 13.0, ink, 600, TextAlign::Start);
                    lbl.ellipsis = true;
                    let measured = lbl.measure(canvas, None).width.ceil();
                    let icon_w = 15.0;
                    let gap = 7.0;
                    let max_tw = (control.width - icon_w - gap - 20.0).max(12.0);
                    let draw_tw = measured.min(max_tw);
                    let total = icon_w + gap + draw_tw;
                    let sx = control.x + ((control.width - total) * 0.5).floor();
                    canvas.glyph(
                        rect(sx, control.y, icon_w, control.height),
                        glyph,
                        14.0,
                        ink,
                    );
                    lbl.draw(
                        canvas,
                        rect(sx + icon_w + gap, control.y, draw_tw, control.height),
                    );
                });
            } else {
                button(
                    canvas,
                    control,
                    Button {
                        leading: Some(glyph),
                        glyph_size: Some(14.0),
                        state: action_state,
                        ..Button::new(action_id, text, ButtonVariant::Tonal)
                    },
                );
            }
        }
        Toggle => toggle(
            canvas,
            &id,
            rect(right, control.y + 7.0, 40.0, 24.0),
            value.as_bool().unwrap_or(false),
            control_state,
        ),
        Slider(min, max, step) => SliderControl::new(
            ValueRange::new(min, max, step),
            value.as_f64().unwrap_or(min),
        )
        .draw(canvas, &id, control, control_state),
        Stepper(min, max) => {
            let old = canvas.hits.len();
            StepperControl::new(min, max, 1, value.as_i64().unwrap_or(min)).draw(
                canvas,
                &id,
                control,
                state.control_state(&format!("{id}-dec")),
                control_state,
                state.control_state(&format!("{id}-inc")),
            );
            for hit in &mut canvas.hits[old..] {
                let suffix = if hit.id.ends_with("down") {
                    "-dec"
                } else if hit.id.ends_with("up") {
                    "-inc"
                } else {
                    ""
                };
                hit.id = format!("{id}{suffix}");
            }
        }
        Text(placeholder) => input(
            canvas,
            &id,
            control,
            text,
            placeholder,
            control_state,
            false,
            if control_state.focused {
                extras.focused_text_caret
            } else {
                None
            },
            extras.focused_input,
            extras.now_ms,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn scrollbar(
    canvas: &mut ControlCanvas<'_>,
    track_id: &str,
    thumb_id: &str,
    viewport: Rect,
    extent: f32,
    offset: f32,
    hovered: bool,
    reduced_motion: bool,
) {
    let mut bar = OverlayScrollbar::default();
    bar.set_hovered(hovered, reduced_motion);
    if !reduced_motion {
        bar.tick(Style::ANIM_NORMAL as f32);
    }
    let Some(geom) =
        bar.track_and_thumb_rects(viewport, extent, offset, Axis::Vertical, canvas.rtl, 1.0)
    else {
        return;
    };
    canvas.rect(
        geom.track,
        geom.radius,
        canvas
            .color(ColorRole::OutlineVariant)
            .multiply_alpha(Style::DISABLED_OUTLINE_ALPHA),
    );
    canvas.rect(
        geom.thumb,
        geom.radius,
        canvas
            .color(ColorRole::OnSurfaceVariant)
            .multiply_alpha(if hovered { 0.85 } else { 0.55 }),
    );
    canvas.hit(track_id, geom.track_hit, ControlState::default());
    canvas.hit(thumb_id, geom.thumb_hit, ControlState::default());
}

enum SidebarSlot {
    Heading(&'static str),
    Tab(usize),
}

fn sidebar_slots() -> Vec<SidebarSlot> {
    let mut slots = Vec::with_capacity(SIDEBAR_GROUPS.len() + SETTINGS_TABS.len());
    for index in 0..SETTINGS_TABS.len() {
        if let Some((_, heading)) = SIDEBAR_GROUPS.iter().find(|(start, _)| *start == index) {
            slots.push(SidebarSlot::Heading(heading));
        }
        slots.push(SidebarSlot::Tab(index));
    }
    slots
}

pub fn settings_sidebar_extent() -> f32 {
    20.0 + SIDEBAR_GROUPS.len() as f32 * RAIL_HEADER_HEIGHT
        + SETTINGS_TABS.len() as f32 * RAIL_ITEM_STEP
}

pub fn settings_tab_rail_y(tab: usize) -> f32 {
    let mut y = 0.0;
    for slot in sidebar_slots() {
        match slot {
            SidebarSlot::Heading(_) => y += RAIL_HEADER_HEIGHT,
            SidebarSlot::Tab(index) => {
                if index == tab {
                    return y;
                }
                y += RAIL_ITEM_STEP;
            }
        }
    }
    0.0
}

fn sidebar(
    canvas: &mut ControlCanvas<'_>,
    config: &Config,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
    tab: usize,
    bar_label: &str,
    height: f32,
) {
    let reduced_motion = !config.shell.animation.enabled;
    let m3 = is_m3_expressive(canvas.theme);
    let win_r = if m3 {
        scaled_r(config, 16.0).min(28.0)
    } else {
        scaled_r(config, 12.0)
    };
    let item_r = if m3 {
        RAIL_ITEM_HEIGHT * 0.5
    } else {
        scaled_r(config, 8.0)
    };
    let rail_y = HEADER_HEIGHT + 1.0;
    let rail_h = (height - rail_y).max(160.0);
    canvas.frame(
        rect(0.0, rail_y, SETTINGS_RAIL_WIDTH, rail_h),
        Radii {
            tl: 0.0,
            tr: 0.0,
            br: 0.0,
            bl: win_r,
        },
        canvas.color(ColorRole::SurfaceContainerLow),
        None,
    );
    let viewport = rect(8.0, rail_y + 8.0, SETTINGS_RAIL_WIDTH - 16.0, rail_h - 16.0);
    let extent = settings_sidebar_extent();
    let offset = state
        .sidebar_scroll
        .clamp(0.0, (extent - viewport.height).max(0.0));
    let item_w = if extent > viewport.height {
        viewport.width - 14.0
    } else {
        viewport.width
    };
    let glide_y = extras
        .sidebar_indicator_y
        .filter(|_| state.query.trim().is_empty());
    canvas.clipped(viewport, 0.0, |canvas| {
        if let Some(ind_y) = glide_y {
            let ind_area = rect(
                viewport.x + 2.0,
                viewport.y + 4.0 + ind_y - offset,
                item_w - 4.0,
                RAIL_ITEM_HEIGHT,
            );
            let active_colors = ButtonVariant::TabActive.colors(
                canvas.palette,
                canvas.theme,
                ControlState::default(),
                None,
            );
            canvas.rect(ind_area, item_r, active_colors.fill);
        }
        let mut y = viewport.y + 4.0 - offset;
        for slot in sidebar_slots() {
            match slot {
                SidebarSlot::Heading(heading) => {
                    if y + RAIL_HEADER_HEIGHT > viewport.y && y < viewport.y + viewport.height {
                        label(
                            heading,
                            10.5,
                            canvas.color(ColorRole::OnSurfaceVariant),
                            700,
                            TextAlign::Start,
                        )
                        .draw(
                            canvas,
                            rect(viewport.x + 10.0, y, item_w - 12.0, RAIL_HEADER_HEIGHT),
                        );
                    }
                    y += RAIL_HEADER_HEIGHT;
                }
                SidebarSlot::Tab(index) => {
                    let (title, icon) = SETTINGS_TABS[index];
                    let area = rect(viewport.x + 2.0, y, item_w - 4.0, RAIL_ITEM_HEIGHT);
                    let id = format!("tab:{index}");
                    let selected = index == tab && state.query.trim().is_empty();
                    let variant = if selected {
                        ButtonVariant::TabActive
                    } else {
                        ButtonVariant::Tab
                    };
                    let ctrl = state.control_state(&id);
                    let colors = variant.colors(canvas.palette, canvas.theme, ctrl, None);
                    if (selected && glide_y.is_none())
                        || (!selected && (ctrl.hovered || ctrl.focused))
                    {
                        canvas.rect(area, item_r, colors.fill);
                    }
                    canvas.glyph(
                        rect(area.x + 10.0, area.y, 17.0, area.height),
                        icon,
                        17.0,
                        colors.content,
                    );
                    let mut text_lbl = label(
                        if index == SETTINGS_BAR_TAB {
                            bar_label
                        } else {
                            title
                        },
                        13.0,
                        colors.content,
                        if selected { 700 } else { 500 },
                        TextAlign::Start,
                    );
                    text_lbl.ellipsis = true;
                    text_lbl.draw(
                        canvas,
                        rect(area.x + 33.0, area.y, area.width - 43.0, area.height),
                    );
                    canvas.hit(&id, area, ctrl);
                    y += RAIL_ITEM_STEP;
                }
            }
        }
    });
    scrollbar(
        canvas,
        "sidebar-scroll",
        "sidebar-scrollbar",
        rect(
            SETTINGS_RAIL_WIDTH - 16.0,
            viewport.y,
            16.0,
            viewport.height,
        ),
        extent,
        offset,
        extras.sidebar_scrollbar_hovered
            || matches!(
                state.hovered_hit,
                Some("sidebar-scrollbar" | "sidebar-scroll" | "settings-sidebar-scrollbar")
            ),
        reduced_motion,
    );
}

fn header(
    canvas: &mut ControlCanvas<'_>,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
    config: &Config,
    advanced: bool,
    width: f32,
) {
    let m3 = is_m3_expressive(canvas.theme);
    let win_r = if m3 {
        scaled_r(config, 16.0).min(28.0)
    } else {
        scaled_r(config, 12.0)
    };
    let on = canvas.color(ColorRole::OnSurface);
    let muted = canvas.color(ColorRole::OnSurfaceVariant);
    let primary = canvas.color(ColorRole::Primary);
    canvas.frame(
        rect(0.0, 0.0, width, HEADER_HEIGHT),
        Radii {
            tl: win_r,
            tr: win_r,
            br: 0.0,
            bl: 0.0,
        },
        canvas.color(ColorRole::SurfaceContainerLow),
        None,
    );
    canvas.hit(
        "header-drag",
        rect(0.0, 0.0, width, HEADER_HEIGHT),
        ControlState::default(),
    );
    canvas.glyph(rect(18.0, 14.0, 20.0, 32.0), "settings", 18.0, primary);
    label("Settings", 16.0, on, 700, TextAlign::Start).draw(canvas, rect(44.0, 14.0, 160.0, 32.0));

    let show_close = config.shell.show_close_buttons;
    let menu_x = if show_close {
        width - 82.0
    } else {
        width - 44.0
    };
    button(
        canvas,
        rect(menu_x, 14.0, 32.0, 32.0),
        Button {
            leading: Some("dots-vertical"),
            glyph_size: Some(14.0),
            radii: m3.then_some(Radii::uniform(16.0)),
            border: m3.then_some(false),
            state: ControlState {
                pressed: extras.menu_open,
                ..state.control_state("menu")
            },
            ..Button::new("menu", "", ButtonVariant::Ghost)
        },
    );
    if show_close {
        button(
            canvas,
            rect(width - 44.0, 14.0, 32.0, 32.0),
            Button {
                leading: Some("x"),
                glyph_size: Some(14.0),
                radii: m3.then_some(Radii::uniform(16.0)),
                border: m3.then_some(false),
                state: state.control_state("close"),
                ..Button::new("close", "", ButtonVariant::Tonal)
            },
        );
    }

    let compact = width < 820.0;
    let right_edge = menu_x - 10.0;
    let over_toggle_x = right_edge - 40.0;
    let over_lbl = if compact { "Mod." } else { "Modified" };
    let over_lbl_w = if compact { 38.0 } else { 58.0 };
    let over_lbl_x = over_toggle_x - over_lbl_w - 6.0;
    let adv_toggle_x = over_lbl_x - 52.0;
    let adv_lbl = if compact { "Adv." } else { "Advanced" };
    let adv_lbl_w = if compact { 36.0 } else { 66.0 };
    let adv_lbl_x = adv_toggle_x - adv_lbl_w - 6.0;

    label(adv_lbl, 13.0, muted, 500, TextAlign::End)
        .draw(canvas, rect(adv_lbl_x, 11.0, adv_lbl_w, 38.0));
    label(over_lbl, 13.0, muted, 500, TextAlign::End)
        .draw(canvas, rect(over_lbl_x, 11.0, over_lbl_w, 38.0));
    for (id, x, checked) in [
        ("advanced-toggle", adv_toggle_x, advanced),
        ("overridden-toggle", over_toggle_x, state.overridden_only),
    ] {
        toggle(
            canvas,
            id,
            rect(x, 18.0, 40.0, 24.0),
            checked,
            state.control_state(id),
        );
    }

    let search_x = SETTINGS_RAIL_WIDTH + 16.0;
    let search_w = (adv_lbl_x - search_x - 12.0).clamp(110.0, 360.0);
    input(
        canvas,
        "search",
        rect(search_x, 11.0, search_w, 38.0),
        state.query,
        "Search settings...",
        ControlState {
            focused: state.search_focused,
            ..state.control_state("search")
        },
        true,
        if state.search_focused {
            extras.search_caret
        } else {
            None
        },
        extras.focused_input,
        extras.now_ms,
    );
    if m3 {
        canvas.rect(
            rect(0.0, HEADER_HEIGHT, width, 1.0),
            0.0,
            canvas.color(ColorRole::OutlineVariant).multiply_alpha(0.22),
        );
    } else {
        Separator::new(Axis::Horizontal).draw(canvas, rect(0.0, HEADER_HEIGHT, width, 1.0));
    }
}

pub fn settings_window_size(monitor_w: u32, monitor_h: u32) -> (u32, u32) {
    let height = monitor_h.saturating_sub(70).clamp(480, 918);
    let max_w = monitor_w.saturating_sub(40).max(640);
    let width = ((height as f32 * 1.18).round() as u32)
        .min(max_w)
        .clamp(640, 1080);
    (width, height)
}

struct SettingsLayout<'a> {
    tab: usize,
    active_subtab: usize,
    advanced: bool,
    query: String,
    value: Value,
    bar_name: &'a str,
    groups: Vec<Vec<(usize, &'a Descriptor)>>,
    heads: Vec<&'static str>,
    subtabs: bool,
    viewport: Rect,
    expand_all_groups: bool,
}

fn prepare_settings_layout<'a>(
    config: &'a Config,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
    width: u32,
    height: u32,
) -> SettingsLayout<'a> {
    let w = width as f32;
    let h = height as f32;
    let tab = state.tab.min(SETTINGS_TABS.len() - 1);
    let active_subtab = state
        .active_subtab
        .min(if tab == 0 { APPEARANCE.len() - 1 } else { 0 });
    let advanced = state
        .advanced
        .unwrap_or(config.shell.settings_show_advanced);
    let query = state.query.trim().to_lowercase();
    let value = serde_json::to_value(config).unwrap_or(Value::Null);
    let head_titles = if query.is_empty() {
        tab_group_titles(tab).to_vec()
    } else {
        vec!["Search Results"]
    };
    let mut raw_groups: Vec<Vec<(usize, &Descriptor)>> = vec![Vec::new(); head_titles.len()];
    let bar_name = primary_bar_name(config);
    let source = get_value(&value, "theme.source").as_str();
    for (index, desc) in DESCRIPTORS.iter().enumerate() {
        let resolved_path = resolve_descriptor_path(desc.path, bar_name);
        let is_overridden = state
            .overridden_paths
            .iter()
            .any(|p| *p == resolved_path || *p == desc.path);
        if (!advanced && desc.advanced)
            || (state.overridden_only && !is_overridden)
            || (desc.source.is_some() && desc.source != source)
        {
            continue;
        }
        if query.is_empty() {
            if tab == desc.tab && desc.group < raw_groups.len() {
                raw_groups[desc.group].push((index, desc));
            }
        } else if [
            desc.title,
            desc.description,
            desc.path,
            SETTINGS_TABS[desc.tab].0,
        ]
        .iter()
        .any(|text| text.to_lowercase().contains(&query))
        {
            raw_groups[0].push((index, desc));
        }
    }

    let has_subview = !matches!(extras.subview, SettingsSubview::None);
    let subtabs = tab == 0 && query.is_empty() && !has_subview;
    let vp_y = if subtabs { 166.0 } else { 122.0 };
    let viewport = rect(
        SETTINGS_RAIL_WIDTH + 24.0,
        vp_y,
        (w - SETTINGS_RAIL_WIDTH - 60.0).max(340.0),
        (h - vp_y - 12.0).max(160.0),
    );

    let (groups, heads) = if tab > 0 && query.is_empty() && !has_subview {
        let mut filtered_groups = Vec::new();
        let mut filtered_heads = Vec::new();
        for (title, rows) in head_titles.into_iter().zip(raw_groups) {
            if !rows.is_empty() {
                filtered_heads.push(title);
                filtered_groups.push(rows);
            }
        }
        if filtered_groups.is_empty() {
            (vec![Vec::new()], vec![SETTINGS_TABS[tab].0])
        } else {
            (filtered_groups, filtered_heads)
        }
    } else {
        (raw_groups, head_titles)
    };

    SettingsLayout {
        tab,
        active_subtab,
        advanced,
        query,
        value,
        bar_name,
        groups,
        heads,
        subtabs,
        viewport,
        expand_all_groups: config.shell.settings_expand_all_groups,
    }
}

fn group_is_expanded(
    layout: &SettingsLayout<'_>,
    state: &SettingsParity<'_>,
    group: usize,
) -> bool {
    !layout.subtabs
        || state.expanded_groups.map_or(
            group == layout.active_subtab || layout.expand_all_groups,
            |groups| groups.contains(&group),
        )
}

fn group_card_height(layout: &SettingsLayout<'_>, state: &SettingsParity<'_>, group: usize) -> f32 {
    if group_is_expanded(layout, state, group) {
        if layout.groups[group].is_empty() {
            CARD_HEADER_HEIGHT + 44.0
        } else {
            CARD_HEADER_HEIGHT
                + 8.0
                + layout.groups[group]
                    .iter()
                    .map(|(_, desc)| row_height(desc, layout.viewport.width))
                    .sum::<f32>()
        }
    } else {
        50.0
    }
}

fn compute_content_extent(
    config: &Config,
    layout: &SettingsLayout<'_>,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
) -> f32 {
    match extras.subview {
        SettingsSubview::None => {
            let cards: f32 = (0..layout.heads.len())
                .map(|i| group_card_height(layout, state, i) + 10.0)
                .sum();
            (20.0 + cards - 10.0).max(64.0)
        }
        SettingsSubview::PaletteInspector => 24.0 + 21.0 * 52.0,
        SettingsSubview::Hooks => {
            let count = config
                .hooks
                .commands
                .values()
                .map(Vec::len)
                .sum::<usize>()
                .max(1);
            24.0 + count as f32 * 56.0 + 64.0
        }
        SettingsSubview::Plugins => {
            let count = config.plugins.enabled.len().max(1);
            24.0 + count as f32 * 64.0 + 16.0
        }
        SettingsSubview::WidgetInspector(widget_name) => {
            let fields = widget_inspector_fields(config, widget_name);
            24.0 + (fields.len() + 2) as f32 * 58.0
        }
    }
}

pub fn settings_focus_targets(
    config: &Config,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
    width: u32,
    height: u32,
) -> Vec<(kaze_ui::HitRegion, Option<Rect>)> {
    let layout = prepare_settings_layout(config, state, extras, width.max(640), height.max(480));
    let extent = compute_content_extent(config, &layout, state, extras);
    let rail_y = HEADER_HEIGHT + 9.0;
    let rail = rect(
        8.0,
        rail_y,
        SETTINGS_RAIL_WIDTH - 16.0,
        height.max(480) as f32 - rail_y - 8.0,
    );
    let full_height = height
        .max((extent + layout.viewport.y + 12.0).ceil() as u32)
        .max((settings_sidebar_extent() + rail_y + 8.0).ceil() as u32);
    let expanded = SettingsParity {
        sidebar_scroll: 0.0,
        content_scroll: 0.0,
        ..state.clone()
    };
    let (_, hits) = render_settings_parity_with_extras(
        config,
        &expanded,
        extras,
        &Palette::dark_default(),
        width,
        full_height,
    );
    let segments: std::collections::HashSet<_> = hits
        .iter()
        .filter_map(|hit| {
            let (parent, _) = hit.id.rsplit_once(':')?;
            parent.starts_with("setting:").then(|| parent.to_owned())
        })
        .collect();
    let mut seen = std::collections::HashSet::new();
    hits.into_iter()
        .filter_map(|hit| {
            let id = hit.id.as_str();
            if matches!(
                id,
                "header-drag" | "menu-close" | "content-scroll" | "sidebar-scroll"
            ) || id.ends_with("scrollbar")
                || segments.contains(id)
                || extras.menu_open != id.starts_with("menu:")
                || !seen.insert(hit.id.clone())
            {
                return None;
            }
            let viewport = if id.starts_with("tab:") {
                Some(rail)
            } else if hit.rect.y >= layout.viewport.y && !extras.menu_open {
                Some(layout.viewport)
            } else {
                None
            };
            Some((hit, viewport))
        })
        .collect()
}

pub fn settings_content_extent(
    config: &Config,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
    surface_w: u32,
    surface_h: u32,
) -> f32 {
    let width = surface_w.max(640);
    let height = surface_h.max(480);
    let layout = prepare_settings_layout(config, state, extras, width, height);
    compute_content_extent(config, &layout, state, extras)
}

pub fn render_settings_parity(
    config: &Config,
    state: &SettingsParity<'_>,
    palette: &Palette,
) -> Surface {
    render_settings_parity_sized(config, state, palette, 1080, 918)
}

pub fn render_settings_parity_sized(
    config: &Config,
    state: &SettingsParity<'_>,
    palette: &Palette,
    surface_w: u32,
    surface_h: u32,
) -> Surface {
    render_settings_parity_with_extras(
        config,
        state,
        &SettingsParityExtras::default(),
        palette,
        surface_w,
        surface_h,
    )
}

pub fn render_settings_parity_with_extras(
    config: &Config,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
    palette: &Palette,
    surface_w: u32,
    surface_h: u32,
) -> Surface {
    let width = surface_w.max(640);
    let height = surface_h.max(480);
    let w = width as f32;
    let h = height as f32;
    let reduced_motion = !config.shell.animation.enabled;
    let layout = prepare_settings_layout(config, state, extras, width, height);
    let extent = compute_content_extent(config, &layout, state, extras);
    let offset = state
        .content_scroll
        .clamp(0.0, (extent - layout.viewport.height).max(0.0));
    let theme = control_theme_from_config(config);
    let m3 = is_m3_expressive(theme);
    surface_with_theme((width, height), palette, theme, Vec::new(), |canvas| {
        canvas.font_family.clone_from(&config.shell.font_family);
        let base = canvas.color(ColorRole::Surface).multiply_alpha(
            if config.shell.settings_window_translucent {
                0.88
            } else {
                1.0
            },
        );
        let win_r = if m3 {
            scaled_r(config, 16.0).min(28.0)
        } else {
            scaled_r(config, 12.0)
        };
        let win_radii = Radii::uniform(win_r);
        canvas.frame(
            rect(0.0, 0.0, w, h),
            win_radii,
            base,
            canvas
                .theme
                .popup_borders
                .then(|| (canvas.color(ColorRole::OutlineVariant), 1.0)),
        );
        header(canvas, state, extras, config, layout.advanced, w);
        let bar = format!("Bar: {}", layout.bar_name);
        sidebar(canvas, config, state, extras, layout.tab, &bar, h);
        if m3 {
            canvas.rect(
                rect(
                    SETTINGS_RAIL_WIDTH,
                    HEADER_HEIGHT + 1.0,
                    1.0,
                    (h - HEADER_HEIGHT - 1.0).max(160.0),
                ),
                0.0,
                canvas.color(ColorRole::OutlineVariant).multiply_alpha(0.22),
            );
        } else {
            Separator::new(Axis::Vertical).draw(
                canvas,
                rect(
                    SETTINGS_RAIL_WIDTH,
                    HEADER_HEIGHT + 1.0,
                    1.0,
                    (h - HEADER_HEIGHT - 1.0).max(160.0),
                ),
            );
        }
        let primary = canvas.color(ColorRole::Primary);
        let content_opacity = (1.0 - extras.content_fade.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let content_clip = rect(
            SETTINGS_RAIL_WIDTH + 1.0,
            HEADER_HEIGHT + 1.0,
            (w - SETTINGS_RAIL_WIDTH - 2.0).max(1.0),
            (h - HEADER_HEIGHT - 2.0).max(1.0),
        );
        let draw_body = |canvas: &mut ControlCanvas<'_>| match extras.subview {
            SettingsSubview::None => {
                let (title, icon) = if layout.query.is_empty() {
                    let raw = SETTINGS_TABS[layout.tab];
                    if layout.tab == SETTINGS_BAR_TAB {
                        (bar.as_str(), raw.1)
                    } else {
                        raw
                    }
                } else {
                    ("Search Results", "search")
                };
                let has_tab_overrides = if layout.query.is_empty() {
                    DESCRIPTORS.iter().any(|desc| {
                        desc.tab == layout.tab && !desc.path.is_empty() && {
                            let resolved = resolve_descriptor_path(desc.path, layout.bar_name);
                            state
                                .overridden_paths
                                .iter()
                                .any(|p| *p == resolved || *p == desc.path)
                        }
                    })
                } else {
                    layout.groups[0].iter().any(|(_, desc)| {
                        !desc.path.is_empty() && {
                            let resolved = resolve_descriptor_path(desc.path, layout.bar_name);
                            state
                                .overridden_paths
                                .iter()
                                .any(|p| *p == resolved || *p == desc.path)
                        }
                    })
                };
                let badge = rect(layout.viewport.x, 75.0, 32.0, 32.0);
                canvas.rect(
                    badge,
                    if m3 { 16.0 } else { scaled_r(config, 8.0) },
                    canvas.color(ColorRole::PrimaryContainer),
                );
                canvas.glyph(
                    badge,
                    icon,
                    18.0,
                    if m3 {
                        canvas.color(ColorRole::OnPrimaryContainer)
                    } else {
                        primary
                    },
                );
                let confirming =
                    state.pending_reset == Some(PendingSettingsReset::Page(layout.tab));
                let reset_width = if confirming { 188.0 } else { 120.0 };
                let title_w = if has_tab_overrides {
                    (w - layout.viewport.x - reset_width - 60.0).max(120.0)
                } else {
                    (w - layout.viewport.x - 52.0).max(180.0)
                };
                label(
                    title,
                    19.0,
                    canvas.color(ColorRole::OnSurface),
                    700,
                    TextAlign::Start,
                )
                .draw(canvas, rect(layout.viewport.x + 42.0, 74.0, title_w, 34.0));
                if has_tab_overrides {
                    button(
                        canvas,
                        rect(w - reset_width - 28.0, 74.0, reset_width, 34.0),
                        Button {
                            leading: (!confirming).then_some("refresh"),
                            glyph_size: Some(14.0),
                            radii: m3.then_some(Radii::uniform(17.0)),
                            border: m3.then_some(false),
                            state: state.control_state("reset-page"),
                            ..Button::new(
                                "reset-page",
                                if confirming {
                                    "Confirm Reset Page"
                                } else {
                                    "Reset Page"
                                },
                                if confirming {
                                    ButtonVariant::Danger
                                } else {
                                    ButtonVariant::Tonal
                                },
                            )
                        },
                    );
                }
                if layout.subtabs {
                    let mut x = layout.viewport.x;
                    for (i, group_title) in APPEARANCE.iter().enumerate() {
                        let pill_w = 28.0 + group_title.len() as f32 * 7.2;
                        let id = format!("subtab:{i}");
                        let ctrl = state.control_state(&id);
                        let variant = if i == layout.active_subtab {
                            ButtonVariant::TabActive
                        } else {
                            ButtonVariant::Tonal
                        };
                        let paint = variant.colors(canvas.palette, canvas.theme, ctrl, None);
                        let area = rect(x, 120.0, pill_w, 34.0);
                        let sub_r = if m3 { 17.0 } else { scaled_r(config, 8.0) };
                        canvas.frame(
                            area,
                            Radii::uniform(sub_r),
                            paint.fill,
                            (paint.border_width > 0.0)
                                .then_some((paint.border, paint.border_width)),
                        );
                        label(group_title, 12.5, paint.content, 500, TextAlign::Center)
                            .draw(canvas, area);
                        canvas.hit(&id, area, ctrl);
                        x += pill_w + 6.0;
                    }
                }
                let card_r = if m3 {
                    scaled_r(config, 14.0).min(24.0)
                } else {
                    scaled_r(config, 10.0)
                };
                let divider_col = canvas
                    .color(ColorRole::OutlineVariant)
                    .multiply_alpha(if m3 { 0.25 } else { 0.45 });
                canvas.clipped(layout.viewport, 0.0, |canvas| {
                    let mut y = layout.viewport.y + 8.0 - offset;
                    for (group, heading) in layout.heads.iter().enumerate() {
                        let height = group_card_height(&layout, state, group);
                        let area = rect(layout.viewport.x, y, layout.viewport.width, height);
                        if area.y + area.height > layout.viewport.y
                            && area.y < layout.viewport.y + layout.viewport.height
                        {
                            card_frame(canvas, area, card_r, ColorRole::SurfaceContainerLow);
                            let id = format!("group:{group}");
                            let header_h = if group_is_expanded(&layout, state, group) {
                                CARD_HEADER_HEIGHT
                            } else {
                                height
                            };
                            let header_title = rect(area.x + 16.0, y, area.width - 52.0, header_h);
                            label(
                                heading,
                                15.0,
                                canvas.color(ColorRole::OnSurface),
                                700,
                                TextAlign::Start,
                            )
                            .draw(canvas, header_title);
                            if layout.subtabs {
                                let glyph = if group_is_expanded(&layout, state, group) {
                                    "chevron-up"
                                } else {
                                    "chevron-down"
                                };
                                canvas.glyph(
                                    rect(area.x + area.width - 30.0, y, 14.0, header_h),
                                    glyph,
                                    14.0,
                                    canvas.color(ColorRole::OnSurfaceVariant),
                                );
                                canvas.hit(
                                    &id,
                                    rect(area.x, y, area.width, header_h),
                                    state.control_state(&id),
                                );
                            }
                            if group_is_expanded(&layout, state, group) {
                                let mut row_y = y + CARD_HEADER_HEIGHT;
                                if layout.groups[group].is_empty() {
                                    label(
                                        "No matching settings",
                                        13.0,
                                        canvas.color(ColorRole::OnSurfaceVariant),
                                        400,
                                        TextAlign::Start,
                                    )
                                    .draw(
                                        canvas,
                                        rect(area.x + 16.0, row_y + 4.0, area.width - 32.0, 28.0),
                                    );
                                }
                                for (row_idx, &(i, desc)) in layout.groups[group].iter().enumerate()
                                {
                                    let h = row_height(desc, area.width);
                                    if row_y + h > layout.viewport.y
                                        && row_y < layout.viewport.y + layout.viewport.height
                                    {
                                        if row_idx > 0 {
                                            canvas.rect(
                                                rect(area.x + 16.0, row_y, area.width - 32.0, 1.0),
                                                0.0,
                                                divider_col,
                                            );
                                        }
                                        draw_row(
                                            canvas,
                                            config,
                                            state,
                                            extras,
                                            &layout.value,
                                            layout.bar_name,
                                            i,
                                            desc,
                                            rect(area.x + 16.0, row_y, area.width - 32.0, h),
                                        );
                                    }
                                    row_y += h;
                                }
                            }
                        }
                        y += height + 10.0;
                    }
                });
            }
            SettingsSubview::PaletteInspector => {
                draw_palette_inspector_subview(canvas, config, state, layout.viewport, offset, w);
            }
            SettingsSubview::Hooks => {
                draw_hooks_subview(canvas, state, config, layout.viewport, offset, w);
            }
            SettingsSubview::Plugins => {
                draw_plugins_subview(canvas, state, config, layout.viewport, offset, w);
            }
            SettingsSubview::WidgetInspector(widget_name) => {
                draw_widget_inspector_subview(
                    canvas,
                    state,
                    extras,
                    config,
                    widget_name,
                    layout.viewport,
                    offset,
                    w,
                );
            }
        };
        if content_opacity < 0.999
            || extras.content_offset_x.abs() > 0.01
            || extras.content_offset_y.abs() > 0.01
        {
            canvas.clipped(content_clip, 0.0, |canvas| {
                canvas.opacity(content_opacity, |canvas| {
                    canvas.translated(extras.content_offset_x, extras.content_offset_y, draw_body);
                });
            });
        } else {
            draw_body(canvas);
        }
        scrollbar(
            canvas,
            "content-scroll",
            "settings-scrollbar",
            rect(
                w - 28.0,
                layout.viewport.y,
                16.0,
                layout.viewport.height - 8.0,
            ),
            extent,
            offset,
            extras.scrollbar_hovered
                || matches!(
                    state.hovered_hit,
                    Some("settings-scrollbar" | "content-scroll" | "scrollbar")
                ),
            reduced_motion,
        );
        if let Some(hit) = canvas
            .hits
            .iter()
            .find(|hit| Some(hit.id.as_str()) == state.focused_hit)
        {
            let area = hit.rect;
            canvas.border(area, 6.0, canvas.color(ColorRole::Primary), 2.0);
        }
        let menu_p = extras
            .menu_progress
            .unwrap_or(if extras.menu_open { 1.0 } else { 0.0 })
            .clamp(0.0, 1.0);
        if extras.menu_open || menu_p > 0.015 {
            if menu_p < 0.999 {
                let alpha = kaze_render::animation::Easing::EmphasizedDecel
                    .sample((menu_p * 1.3).clamp(0.0, 1.0));
                canvas.opacity(alpha, |canvas| {
                    canvas.translated(0.0, -12.0 * (1.0 - menu_p), |canvas| {
                        draw_header_menu_popup(canvas, state, config, w, extras.menu_open);
                    });
                });
            } else {
                draw_header_menu_popup(canvas, state, config, w, extras.menu_open);
            }
        }
    })
}

fn draw_header_menu_popup(
    canvas: &mut ControlCanvas<'_>,
    state: &SettingsParity<'_>,
    config: &Config,
    width: f32,
    interactive: bool,
) {
    let m3 = is_m3_expressive(canvas.theme);
    let menu = rect(width - 236.0, 56.0, 220.0, 128.0);
    let menu_r = if m3 { 18.0 } else { scaled_r(config, 10.0) };
    if m3 {
        let shadow_ops = shadow(
            canvas.palette.0,
            menu,
            menu_r,
            ShadowStyle::default(),
            m3_shadow_opacity(canvas.palette.0),
        );
        canvas.ops.extend(shadow_ops);
    }
    popup_frame(canvas, menu, menu_r, ColorRole::SurfaceContainerHigh);
    let expand_label = if config.shell.settings_expand_all_groups {
        "Collapse All"
    } else {
        "Expand All"
    };
    let expand_icon = if config.shell.settings_expand_all_groups {
        "chevron-up"
    } else {
        "chevron-down"
    };
    for (idx, (id, title, icon)) in [
        ("menu:export-config", "Export Config", "download"),
        (
            "menu:reset-defaults",
            if state.pending_reset == Some(PendingSettingsReset::All) {
                "Confirm Reset All"
            } else {
                "Reset Defaults"
            },
            "refresh",
        ),
        ("menu:expand-collapse-all", expand_label, expand_icon),
    ]
    .into_iter()
    .enumerate()
    {
        let row = rect(
            menu.x + 8.0,
            menu.y + 8.0 + idx as f32 * 38.0,
            menu.width - 16.0,
            34.0,
        );
        button(
            canvas,
            row,
            Button {
                leading: Some(icon),
                glyph_size: Some(15.0),
                align: TextAlign::Start,
                radii: m3.then_some(Radii::uniform(12.0)),
                border: m3.then_some(false),
                state: ControlState {
                    disabled: !interactive,
                    ..state.control_state(id)
                },
                ..Button::new(
                    id,
                    title,
                    if id == "menu:reset-defaults"
                        && state.pending_reset == Some(PendingSettingsReset::All)
                    {
                        ButtonVariant::Danger
                    } else {
                        ButtonVariant::Ghost
                    },
                )
            },
        );
    }
}

fn draw_subview_header(
    canvas: &mut ControlCanvas<'_>,
    state: &SettingsParity<'_>,
    back_id: &str,
    title: &str,
    icon: &str,
    width: f32,
) {
    let m3 = is_m3_expressive(canvas.theme);
    let primary = canvas.color(ColorRole::Primary);
    let left = SETTINGS_RAIL_WIDTH + 24.0;
    button(
        canvas,
        rect(left, 74.0, 86.0, 34.0),
        Button {
            leading: Some("chevron-left"),
            glyph_size: Some(16.0),
            radii: m3.then_some(Radii::uniform(17.0)),
            border: m3.then_some(false),
            state: state.control_state(back_id),
            ..Button::new(back_id, "Back", ButtonVariant::Tonal)
        },
    );
    canvas.glyph(rect(left + 96.0, 74.0, 20.0, 34.0), icon, 20.0, primary);
    label(
        title,
        19.0,
        canvas.color(ColorRole::OnSurface),
        700,
        TextAlign::Start,
    )
    .draw(
        canvas,
        rect(left + 124.0, 74.0, (width - left - 270.0).max(160.0), 34.0),
    );
}

fn format_color_hex(c: ColorF) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", b(c.r), b(c.g), b(c.b))
}

fn draw_palette_inspector_subview(
    canvas: &mut ControlCanvas<'_>,
    config: &Config,
    state: &SettingsParity<'_>,
    viewport: Rect,
    offset: f32,
    width: f32,
) {
    draw_subview_header(
        canvas,
        state,
        "subview:back",
        "Palette Inspector",
        "color-swatch",
        width,
    );
    let tokens = [
        ("m3Primary", ColorRole::Primary),
        ("m3OnPrimary", ColorRole::OnPrimary),
        ("m3PrimaryContainer", ColorRole::PrimaryContainer),
        ("m3OnPrimaryContainer", ColorRole::OnPrimaryContainer),
        ("m3Secondary", ColorRole::Secondary),
        ("m3OnSecondary", ColorRole::OnSecondary),
        ("m3SecondaryContainer", ColorRole::SecondaryContainer),
        ("m3OnSecondaryContainer", ColorRole::OnSecondaryContainer),
        ("m3Tertiary", ColorRole::Tertiary),
        ("m3OnTertiary", ColorRole::OnTertiary),
        ("m3Error", ColorRole::Error),
        ("m3OnError", ColorRole::OnError),
        ("m3Surface", ColorRole::Surface),
        ("m3OnSurface", ColorRole::OnSurface),
        ("m3SurfaceContainer", ColorRole::SurfaceContainer),
        ("m3SurfaceContainerLow", ColorRole::SurfaceContainerLow),
        ("m3SurfaceContainerHigh", ColorRole::SurfaceContainerHigh),
        ("m3OnSurfaceVariant", ColorRole::OnSurfaceVariant),
        ("m3OutlineVariant", ColorRole::OutlineVariant),
        ("m3Hover", ColorRole::Hover),
        ("m3Shadow", ColorRole::Shadow),
    ];
    let m3 = is_m3_expressive(canvas.theme);
    let card_r = if m3 { 16.0 } else { scaled_r(config, 10.0) };
    let swatch_r = if m3 { 14.0 } else { scaled_r(config, 6.0) };
    canvas.clipped(viewport, 0.0, |canvas| {
        let mut y = viewport.y + 8.0 - offset;
        for (name, role) in tokens {
            let row = rect(viewport.x, y, viewport.width, 46.0);
            if row.y + row.height > viewport.y && row.y < viewport.y + viewport.height {
                let c = canvas.color(role);
                card_frame(canvas, row, card_r, ColorRole::SurfaceContainerLow);
                canvas.frame(
                    rect(row.x + 12.0, row.y + 9.0, 28.0, 28.0),
                    Radii::uniform(swatch_r),
                    c,
                    canvas
                        .theme
                        .card_borders
                        .then(|| (canvas.color(ColorRole::OutlineVariant), 1.0)),
                );
                label(
                    name,
                    14.0,
                    canvas.color(ColorRole::OnSurface),
                    600,
                    TextAlign::Start,
                )
                .draw(
                    canvas,
                    rect(row.x + 52.0, row.y, (row.width - 170.0).max(80.0), 46.0),
                );
                let hex = format_color_hex(c);
                label(
                    &hex,
                    13.0,
                    canvas.color(ColorRole::OnSurfaceVariant),
                    500,
                    TextAlign::End,
                )
                .draw(canvas, rect(row.x + row.width - 110.0, row.y, 96.0, 46.0));
                let hit_id = format!("palette-token:{name}");
                canvas.hit(&hit_id, row, state.control_state(&hit_id));
            }
            y += 52.0;
        }
    });
}

fn draw_hooks_subview(
    canvas: &mut ControlCanvas<'_>,
    state: &SettingsParity<'_>,
    config: &Config,
    viewport: Rect,
    offset: f32,
    width: f32,
) {
    draw_subview_header(canvas, state, "subview:back", "Hooks", "link", width);
    let m3 = is_m3_expressive(canvas.theme);
    button(
        canvas,
        rect(width - 148.0, 74.0, 120.0, 34.0),
        Button {
            leading: Some("plus"),
            glyph_size: Some(14.0),
            radii: m3.then_some(Radii::uniform(17.0)),
            border: m3.then_some(false),
            state: state.control_state("hook:add"),
            ..Button::new("hook:add", "Add Hook", ButtonVariant::Primary)
        },
    );
    let card_r = if m3 { 16.0 } else { scaled_r(config, 10.0) };
    let card_role = ColorRole::SurfaceContainerLow;
    canvas.clipped(viewport, 0.0, |canvas| {
        let mut y = viewport.y + 8.0 - offset;
        let mut idx = 0usize;
        for (kind, cmds) in &config.hooks.commands {
            for cmd in cmds {
                let row = rect(viewport.x, y, viewport.width, 60.0);
                if row.y + row.height > viewport.y && row.y < viewport.y + viewport.height {
                    card_frame(canvas, row, card_r, card_role);
                    label(
                        kind.as_str(),
                        13.0,
                        canvas.color(ColorRole::OnSurface),
                        700,
                        TextAlign::Start,
                    )
                    .draw(canvas, rect(row.x + 12.0, row.y + 8.0, 180.0, 20.0));
                    let mut cmd_lbl = label(
                        cmd,
                        12.0,
                        canvas.color(ColorRole::OnSurfaceVariant),
                        400,
                        TextAlign::Start,
                    );
                    cmd_lbl.ellipsis = true;
                    cmd_lbl.draw(
                        canvas,
                        rect(
                            row.x + 12.0,
                            row.y + 30.0,
                            (row.width - 110.0).max(80.0),
                            22.0,
                        ),
                    );
                    let rm_id = format!("hook:{idx}:remove");
                    button(
                        canvas,
                        rect(row.x + row.width - 42.0, row.y + 14.0, 32.0, 32.0),
                        Button {
                            leading: Some("trash"),
                            glyph_size: Some(14.0),
                            radii: m3.then_some(Radii::uniform(16.0)),
                            border: m3.then_some(false),
                            state: state.control_state(&rm_id),
                            ..Button::new(&rm_id, "", ButtonVariant::Ghost)
                        },
                    );
                }
                y += 66.0;
                idx += 1;
            }
        }
        if idx == 0 {
            let empty = rect(viewport.x, y, viewport.width, 64.0);
            card_frame(canvas, empty, card_r, card_role);
            label(
                "No hooks configured. Add a hook command for shell events.",
                13.0,
                canvas.color(ColorRole::OnSurfaceVariant),
                400,
                TextAlign::Center,
            )
            .draw(canvas, empty);
        }
    });
}

fn draw_plugins_subview(
    canvas: &mut ControlCanvas<'_>,
    state: &SettingsParity<'_>,
    config: &Config,
    viewport: Rect,
    offset: f32,
    width: f32,
) {
    draw_subview_header(
        canvas,
        state,
        "subview:back",
        "Local Plugins",
        "puzzle",
        width,
    );
    let m3 = is_m3_expressive(canvas.theme);
    let card_r = if m3 { 16.0 } else { scaled_r(config, 10.0) };
    let card_role = ColorRole::SurfaceContainerLow;
    canvas.clipped(viewport, 0.0, |canvas| {
        let mut y = viewport.y + 8.0 - offset;
        if config.plugins.enabled.is_empty() {
            let empty = rect(viewport.x, y, viewport.width, 64.0);
            card_frame(canvas, empty, card_r, card_role);
            label(
                "No local plugins enabled. Use kaze-shell plugin enable <id> to enable one.",
                13.0,
                canvas.color(ColorRole::OnSurfaceVariant),
                400,
                TextAlign::Center,
            )
            .draw(canvas, empty);
            return;
        }
        for plugin_id in &config.plugins.enabled {
            let row = rect(viewport.x, y, viewport.width, 56.0);
            if row.y + row.height > viewport.y && row.y < viewport.y + viewport.height {
                card_frame(canvas, row, card_r, card_role);
                label(
                    plugin_id,
                    14.0,
                    canvas.color(ColorRole::OnSurface),
                    700,
                    TextAlign::Start,
                )
                .draw(canvas, rect(row.x + 12.0, row.y + 14.0, 260.0, 24.0));
                let toggle_id = format!("plugin:{plugin_id}:toggle");
                toggle(
                    canvas,
                    &toggle_id,
                    rect(row.x + row.width - 52.0, row.y + 16.0, 40.0, 24.0),
                    true,
                    state.control_state(&toggle_id),
                );
            }
            y += 64.0;
        }
    });
}

fn format_widget_float(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_owned();
    }
    let rounded = format!("{value:.2}");
    let trimmed = rounded.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_widget_inspector_subview(
    canvas: &mut ControlCanvas<'_>,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
    config: &Config,
    widget_name: &str,
    viewport: Rect,
    offset: f32,
    width: f32,
) {
    let title = format!("Widget: {widget_name}");
    draw_subview_header(
        canvas,
        state,
        "widget-inspector:back",
        &title,
        "widgets",
        width,
    );
    let m3 = is_m3_expressive(canvas.theme);
    button(
        canvas,
        rect(width - 148.0, 74.0, 120.0, 34.0),
        Button {
            leading: Some("refresh"),
            glyph_size: Some(14.0),
            radii: m3.then_some(Radii::uniform(17.0)),
            border: m3.then_some(false),
            state: state.control_state("widget-inspector:reset"),
            ..Button::new("widget-inspector:reset", "Reset", ButtonVariant::Tonal)
        },
    );
    let enabled = config
        .widgets
        .get(widget_name)
        .is_none_or(|widget| widget.get_bool("enabled", true));
    let fields = widget_inspector_fields(config, widget_name);
    let card_r = if m3 { 16.0 } else { scaled_r(config, 10.0) };
    let card_role = ColorRole::SurfaceContainerLow;
    let ctrl_r = if m3 {
        pill_radius(canvas.theme, 38.0, 6.0)
    } else {
        scaled_r(config, 6.0)
    };
    canvas.clipped(viewport, 0.0, |canvas| {
        let mut y = viewport.y + 8.0 - offset;
        let enable_row = rect(viewport.x, y, viewport.width, 52.0);
        if enable_row.y + enable_row.height > viewport.y
            && enable_row.y < viewport.y + viewport.height
        {
            card_frame(canvas, enable_row, card_r, card_role);
            label(
                "Enabled",
                14.0,
                canvas.color(ColorRole::OnSurface),
                700,
                TextAlign::Start,
            )
            .draw(
                canvas,
                rect(enable_row.x + 12.0, enable_row.y + 14.0, 200.0, 24.0),
            );
            toggle(
                canvas,
                "widget-inspector:enabled",
                rect(
                    enable_row.x + enable_row.width - 52.0,
                    enable_row.y + 14.0,
                    40.0,
                    24.0,
                ),
                enabled,
                state.control_state("widget-inspector:enabled"),
            );
        }
        y += 58.0;
        for (key, val) in fields {
            if key == "enabled" {
                continue;
            }
            let row = rect(viewport.x, y, viewport.width, 52.0);
            if row.y + row.height > viewport.y && row.y < viewport.y + viewport.height {
                card_frame(canvas, row, card_r, card_role);
                label(
                    &key,
                    14.0,
                    canvas.color(ColorRole::OnSurface),
                    600,
                    TextAlign::Start,
                )
                .draw(canvas, rect(row.x + 12.0, row.y + 14.0, 200.0, 24.0));
                let hit_id = format!("widget-setting:{key}");
                let ctrl = state.control_state(&hit_id);
                match val {
                    Value::Bool(flag) => {
                        toggle(
                            canvas,
                            &hit_id,
                            rect(row.x + row.width - 52.0, row.y + 14.0, 40.0, 24.0),
                            flag,
                            ctrl,
                        );
                    }
                    Value::Number(num) => {
                        let bounds = rect(row.x + row.width - 132.0, row.y + 7.0, 120.0, 38.0);
                        let dec_id = format!("{hit_id}-dec");
                        let inc_id = format!("{hit_id}-inc");
                        if let Some(current) = num.as_i64() {
                            let old = canvas.hits.len();
                            StepperControl::new(-10_000, 10_000, 1, current).draw(
                                canvas,
                                &hit_id,
                                bounds,
                                state.control_state(&dec_id),
                                ctrl,
                                state.control_state(&inc_id),
                            );
                            for hit in &mut canvas.hits[old..] {
                                let suffix = if hit.id.ends_with("down") {
                                    "-dec"
                                } else if hit.id.ends_with("up") {
                                    "-inc"
                                } else {
                                    ""
                                };
                                hit.id = format!("{hit_id}{suffix}");
                            }
                        } else if let Some(float_val) = num.as_f64() {
                            let formatted = format_widget_float(float_val);
                            let side = 34.0;
                            let rule = if m3 { 0.0 } else { 1.0 };
                            canvas.rect(
                                bounds,
                                ctrl_r,
                                canvas.color(if m3 {
                                    ColorRole::SurfaceContainerHigh
                                } else {
                                    ColorRole::SurfaceContainer
                                }),
                            );
                            canvas.clipped(bounds, ctrl_r, |canvas| {
                                button(
                                    canvas,
                                    rect(bounds.x, bounds.y, side, bounds.height),
                                    Button {
                                        leading: Some("minus"),
                                        glyph_size: Some(14.0),
                                        padding_x: Some(0.0),
                                        radii: Some(Radii::default()),
                                        border: m3.then_some(false),
                                        state: state.control_state(&dec_id),
                                        ..Button::new(&dec_id, "", ButtonVariant::Tab)
                                    },
                                );
                                button(
                                    canvas,
                                    rect(
                                        bounds.x + bounds.width - side,
                                        bounds.y,
                                        side,
                                        bounds.height,
                                    ),
                                    Button {
                                        leading: Some("plus"),
                                        glyph_size: Some(14.0),
                                        padding_x: Some(0.0),
                                        radii: Some(Radii::default()),
                                        border: m3.then_some(false),
                                        state: state.control_state(&inc_id),
                                        ..Button::new(&inc_id, "", ButtonVariant::Tab)
                                    },
                                );
                                if !m3 {
                                    Separator::new(Axis::Vertical).draw(
                                        canvas,
                                        rect(bounds.x + side, bounds.y, rule, bounds.height),
                                    );
                                    Separator::new(Axis::Vertical).draw(
                                        canvas,
                                        rect(
                                            bounds.x + bounds.width - side - rule,
                                            bounds.y,
                                            rule,
                                            bounds.height,
                                        ),
                                    );
                                }
                                let middle = rect(
                                    bounds.x + side + rule,
                                    bounds.y,
                                    (bounds.width - 2.0 * (side + rule)).max(1.0),
                                    bounds.height,
                                );
                                let mut val_lbl = label(
                                    &formatted,
                                    14.0,
                                    canvas.color(ColorRole::OnSurface),
                                    400,
                                    TextAlign::Center,
                                );
                                val_lbl.ellipsis = true;
                                val_lbl.draw(canvas, middle);
                                canvas.hit(&hit_id, middle, ctrl);
                            });
                        }
                    }
                    Value::String(text_val) => {
                        input(
                            canvas,
                            &hit_id,
                            rect(row.x + row.width - 232.0, row.y + 7.0, 220.0, 38.0),
                            &text_val,
                            "",
                            ctrl,
                            false,
                            if ctrl.focused {
                                extras.focused_text_caret
                            } else {
                                None
                            },
                            extras.focused_input,
                            extras.now_ms,
                        );
                    }
                    other => {
                        let text_val = other.to_string();
                        label(
                            &text_val,
                            12.0,
                            canvas.color(ColorRole::OnSurfaceVariant),
                            400,
                            TextAlign::End,
                        )
                        .draw(
                            canvas,
                            rect(row.x + row.width - 232.0, row.y + 14.0, 220.0, 24.0),
                        );
                        canvas.hit(&hit_id, row, ctrl);
                    }
                }
            }
            y += 58.0;
        }
    });
}

#[test]
fn wave2b_settings_type_scale_and_family_reach_text_payloads() {
    let mut cfg = Config::default();
    cfg.shell.font_family = "Test Sans".into();
    let render = |cfg: &Config| {
        let (scene, _) = render_settings_parity_with_extras(
            cfg,
            &SettingsParity::default(),
            &SettingsParityExtras::default(),
            &Palette::dark_default(),
            960,
            700,
        );
        scene
            .paint_scene
            .expect("settings paint")
            .ops
            .iter()
            .find_map(|op| match op {
                PaintOp::Text { payload, .. } if payload.font_family == "Test Sans" => {
                    Some(payload.font_size)
                }
                _ => None,
            })
            .expect("configured font")
    };
    cfg.accessibility.font_scale = 1.;
    let normal = render(&cfg);
    cfg.accessibility.font_scale = 1.5;
    assert_eq!(render(&cfg), normal * 1.5);
}

#[test]
fn wave2b_settings_tab_order_contains_controls_without_scroll_tracks() {
    let cfg = Config::default();
    let mut extras = SettingsParityExtras::default();
    let targets = |extras: &SettingsParityExtras<'_>| {
        settings_focus_targets(&cfg, &SettingsParity::default(), extras, 760, 480)
    };
    let visible = targets(&extras);
    assert!(visible.iter().any(|(hit, _)| hit.id == "search"));
    assert!(visible.iter().any(|(hit, _)| hit.id == "advanced-toggle"));
    assert!(visible
        .iter()
        .all(|(hit, _)| !hit.id.contains("scrollbar") && !hit.id.starts_with("menu:")));
    extras.menu_open = true;
    let menu = targets(&extras);
    assert!(!menu.is_empty() && menu.iter().all(|(hit, _)| hit.id.starts_with("menu:")));
}
