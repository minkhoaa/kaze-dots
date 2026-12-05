use kaze_config::Config;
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

use super::{frame, label, rect, shadow, surface, Surface, ORACLE_FONT};

pub const SETTINGS_TABS: [(&str, &str); 23] = [
    ("Appearance", "adjustments-horizontal"),
    ("Wallpaper", "paint"),
    ("Templates", "color-swatch"),
    ("Desktop", "layout-board"),
    ("Lock Screen", "lock"),
    ("Dock", "layout-bottombar-inactive"),
    ("Panels", "layout-bottombar"),
    ("Launcher", "rocket"),
    ("Control Center", "adjustments"),
    ("Notifications", "bell"),
    ("OSD", "message-circle"),
    ("Screenshot", "screenshot"),
    ("Shell", "app-window"),
    ("Keybinds", "keyboard"),
    ("Privacy & Security", "shield-lock"),
    ("System", "activity-heartbeat"),
    ("Services", "stack-2"),
    ("Location", "map-pin"),
    ("Calendar", "calendar"),
    ("Power", "bolt"),
    ("Hooks", "link"),
    ("Plugins", "puzzle"),
    ("Bar: default", "crop-3-2"),
];

const APPEARANCE: [&str; 6] = [
    "Theme",
    "Interface",
    "Accessibility",
    "Motion",
    "Borders",
    "Effects",
];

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
const PLUGIN_AUTO_UPDATE: Choices = &[("none", "Off"), ("notify", "Notify"), ("auto", "Auto")];
const SOURCE: Choices = &[
    ("builtin", "Built-In"),
    ("wallpaper", "Wallpaper"),
    ("community", "Community"),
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
        "theme.community_palette",
        "Community Palette",
        "Choose a palette from the community catalog",
        Text("Oxocarbon"),
        source = Some("community")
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
        "shell.lang",
        "Language",
        "Override the system language used in the shell",
        Select(&[("", "Auto"), ("en", "English")]),
        advanced = true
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
        2,
        "accessibility.ui_scale",
        "UI Scale",
        "Scale the size of shell panels and controls",
        Slider(0.5, 3.0, 0.05)
    ),
    row!(
        0,
        2,
        "accessibility.font_scale",
        "Font Scale",
        "Adjust the size of text independently",
        Slider(0.5, 3.0, 0.05)
    ),
    row!(
        0,
        2,
        "accessibility.high_contrast",
        "High Contrast",
        "Increase contrast to make text easier to read",
        Toggle
    ),
    row!(
        0,
        3,
        "shell.animation.enabled",
        "Animations",
        "Animate shell surfaces and controls",
        Toggle
    ),
    row!(
        0,
        3,
        "shell.animation.speed",
        "Animation Speed",
        "Change how quickly animations play",
        Slider(0.25, 3.0, 0.05)
    ),
    row!(
        0,
        4,
        "shell.button_borders",
        "Button Borders",
        "Draw borders around buttons",
        Toggle
    ),
    row!(
        0,
        4,
        "shell.input_borders",
        "Input Borders",
        "Draw borders around text inputs",
        Toggle
    ),
    row!(
        0,
        4,
        "shell.card_borders",
        "Card Borders",
        "Draw borders around cards",
        Toggle
    ),
    row!(
        0,
        4,
        "shell.popup_borders",
        "Popup Borders",
        "Draw borders around popups",
        Toggle
    ),
    row!(
        0,
        5,
        "shell.popup_shadows",
        "Popup Shadows",
        "Draw shadows behind popups",
        Toggle
    ),
    row!(
        0,
        5,
        "shell.settings_window_translucent",
        "Translucent Settings Window",
        "Let the backdrop show through the window",
        Toggle,
        advanced = true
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
        2,
        0,
        "theme.templates.enable_builtin_templates",
        "Built-In Templates",
        "Apply bundled color templates to supported applications",
        Toggle
    ),
    row!(
        2,
        0,
        "theme.templates.enable_community_templates",
        "Community Templates",
        "Enable community color templates",
        Toggle
    ),
    row!(
        3,
        0,
        "desktop_widgets.enabled",
        "Desktop Widgets",
        "Show widgets directly on the desktop canvas",
        Toggle
    ),
    row!(
        3,
        0,
        "shell.screen_corners.enabled",
        "Screen Corners",
        "Draw rounded concave corners around the display edges",
        Toggle
    ),
    row!(
        3,
        0,
        "shell.screen_corners.size",
        "Screen Corner Radius",
        "Corner radius in pixels",
        Stepper(4, 128)
    ),
    row!(
        3,
        0,
        "hot_corners.enabled",
        "Hot Corners",
        "Trigger actions by moving to a screen corner",
        Toggle
    ),
    row!(
        3,
        0,
        "hot_corners.delay_ms",
        "Activation Delay",
        "Wait before triggering a corner action (ms)",
        Stepper(0, 5000)
    ),
    row!(
        3,
        0,
        "hot_corners.top_left.action",
        "Top-Left Corner",
        "Action when pointer enters top-left corner",
        Select(HOT_CORNER_ACTIONS)
    ),
    row!(
        3,
        0,
        "hot_corners.top_right.action",
        "Top-Right Corner",
        "Action when pointer enters top-right corner",
        Select(HOT_CORNER_ACTIONS)
    ),
    row!(
        3,
        0,
        "hot_corners.bottom_left.action",
        "Bottom-Left Corner",
        "Action when pointer enters bottom-left corner",
        Select(HOT_CORNER_ACTIONS)
    ),
    row!(
        3,
        0,
        "hot_corners.bottom_right.action",
        "Bottom-Right Corner",
        "Action when pointer enters bottom-right corner",
        Select(HOT_CORNER_ACTIONS)
    ),
    row!(
        4,
        0,
        "lockscreen.enabled",
        "Lock Screen",
        "Protect your desktop when the session is locked",
        Toggle
    ),
    row!(
        4,
        0,
        "lockscreen.lock_before_suspend",
        "Lock Before Suspend",
        "Lock the screen automatically before system sleep",
        Toggle
    ),
    row!(
        5,
        0,
        "dock.enabled",
        "Dock",
        "Show the application dock",
        Toggle
    ),
    row!(
        5,
        0,
        "dock.show_running",
        "Show Running Apps",
        "Show running applications even when they are not pinned",
        Toggle
    ),
    row!(
        5,
        0,
        "dock.auto_hide",
        "Auto-Hide Dock",
        "Hide the dock automatically when not hovered",
        Toggle
    ),
    row!(
        6,
        0,
        "shell.panel.borders",
        "Panel Borders",
        "Draw an outline around shell panels",
        Toggle
    ),
    row!(
        6,
        0,
        "shell.panel.shadow",
        "Panel Shadows",
        "Draw shadows behind shell panels",
        Toggle
    ),
    row!(
        6,
        0,
        "shell.panel.floating_offset",
        "Floating Offset",
        "Gap between floating panels and screen edge in pixels",
        Stepper(0, 64)
    ),
    row!(
        7,
        0,
        "shell.launcher.width",
        "Launcher Width",
        "Set the width of the launcher in pixels",
        Stepper(320, 1600)
    ),
    row!(
        7,
        0,
        "shell.launcher.compact",
        "Compact Mode",
        "Use tighter vertical spacing for launcher results",
        Toggle
    ),
    row!(
        7,
        0,
        "shell.launcher.categories",
        "Show Categories",
        "Display category filter tabs in the launcher",
        Toggle
    ),
    row!(
        7,
        0,
        "shell.launcher.show_icons",
        "Show Icons",
        "Draw an icon beside each result",
        Toggle
    ),
    row!(
        8,
        0,
        "control_center.width",
        "Panel Width",
        "Set the width of the control center in pixels",
        Stepper(600, 1600)
    ),
    row!(
        8,
        0,
        "control_center.show_shortcut_labels",
        "Shortcut Labels",
        "Show labels below shortcuts",
        Toggle
    ),
    row!(
        8,
        0,
        "control_center.show_avatar_border",
        "Avatar Border",
        "Draw a border around the profile avatar",
        Toggle
    ),
    row!(
        9,
        0,
        "notification.enable_daemon",
        "Notification Daemon",
        "Accept and display desktop notifications",
        Toggle
    ),
    row!(
        9,
        0,
        "notification.show_app_name",
        "Show Application Name",
        "Display the sender in notifications",
        Toggle
    ),
    row!(
        9,
        0,
        "notification.width",
        "Notification Width",
        "Set the width of notification popups in pixels",
        Stepper(240, 1000)
    ),
    row!(
        9,
        0,
        "notification.background_opacity",
        "Background Opacity",
        "Opacity of notification popups",
        Slider(0.0, 1.0, 0.05)
    ),
    row!(
        10,
        0,
        "osd.enabled",
        "On-Screen Display",
        "Show feedback for volume and brightness changes",
        Toggle
    ),
    row!(
        10,
        0,
        "osd.background_opacity",
        "OSD Opacity",
        "Opacity of the OSD overlay",
        Slider(0.0, 1.0, 0.05)
    ),
    row!(
        11,
        0,
        "shell.screenshot.directory",
        "Screenshot Directory",
        "Choose where screenshots are stored",
        Text("Pictures")
    ),
    row!(
        11,
        0,
        "shell.screenshot.show_cursor",
        "Show Cursor",
        "Include the pointer in screenshots",
        Toggle
    ),
    row!(
        12,
        0,
        "shell.setup_wizard_enabled",
        "Setup Wizard",
        "Show the welcome setup wizard on startup",
        Toggle
    ),
    row!(
        12,
        0,
        "shell.clipboard_enabled",
        "Clipboard History",
        "Record copied text items in shell history",
        Toggle
    ),
    row!(
        12,
        0,
        "shell.clipboard_history_max_entries",
        "Clipboard Max Entries",
        "Maximum items kept in clipboard history",
        Stepper(10, 1000)
    ),
    row!(
        12,
        0,
        "shell.session.grid",
        "Session Grid",
        "Use a fixed number of columns for session actions",
        Toggle
    ),
    row!(
        12,
        0,
        "shell.session.grid_columns",
        "Session Columns",
        "Number of action cards per row",
        Stepper(1, 12)
    ),
    row!(
        12,
        0,
        "shell.session.show_shortcuts",
        "Session Shortcuts",
        "Show shortcut keycaps on action cards",
        Toggle
    ),
    row!(
        13,
        0,
        "shell.readline_shortcuts",
        "Readline Shortcuts",
        "Use readline-style editing keys in text inputs",
        Toggle
    ),
    row!(
        14,
        0,
        "shell.offline_mode",
        "Offline Mode",
        "Stop shell services from making external network requests",
        Toggle
    ),
    row!(
        14,
        0,
        "shell.telemetry_enabled",
        "Telemetry",
        "Allow anonymous usage telemetry",
        Toggle
    ),
    row!(
        14,
        0,
        "shell.external_ip_enabled",
        "External IP Lookup",
        "Allow external IP resolution for network widgets",
        Toggle
    ),
    row!(
        14,
        0,
        "shell.screen_time_enabled",
        "Screen Time Tracking",
        "Record active window usage locally",
        Toggle
    ),
    row!(
        15,
        0,
        "shell.time_format",
        "Time Format",
        "Format string used for the clock",
        Text("{:%H:%M}")
    ),
    row!(
        16,
        0,
        "shell.polkit_agent",
        "Authentication Agent",
        "Handle system authentication requests in the shell",
        Toggle
    ),
    row!(
        17,
        0,
        "shell.show_location",
        "Show Location",
        "Display the configured location where applicable",
        Toggle
    ),
    row!(
        18,
        0,
        "calendar.enabled",
        "Calendar",
        "Enable the calendar service",
        Toggle
    ),
    row!(
        19,
        0,
        "nightlight.enabled",
        "Night Light",
        "Shift display colors to a warmer tone at night",
        Toggle
    ),
    row!(
        19,
        0,
        "nightlight.temperature_day",
        "Day Temperature",
        "Color temperature during daytime (Kelvin)",
        Stepper(2500, 10000)
    ),
    row!(
        19,
        0,
        "nightlight.temperature_night",
        "Night Temperature",
        "Color temperature during nighttime (Kelvin)",
        Stepper(1500, 6500)
    ),
    row!(
        20,
        0,
        "",
        "Hooks",
        "Manage commands that run in response to shell events",
        Action("Manage Hooks", "link", "action:hooks")
    ),
    row!(
        21,
        0,
        "plugins.auto_update",
        "Auto-Update Plugins",
        "Check or update installed plugins automatically",
        Segmented(PLUGIN_AUTO_UPDATE)
    ),
    row!(
        21,
        0,
        "",
        "Plugin Store",
        "Browse available shell plugins",
        Action("Open Store", "puzzle", "action:plugin-store")
    ),
    row!(
        22,
        0,
        "bar.default.enabled",
        "Enable Bar",
        "Show the default bar",
        Toggle
    ),
    row!(
        22,
        0,
        "bar.default.thickness",
        "Bar Thickness",
        "Height or width of the bar in pixels",
        Stepper(24, 96)
    ),
    row!(
        22,
        0,
        "bar.default.margin_edge",
        "Edge Margin",
        "Gap between the bar and screen edge in pixels",
        Stepper(0, 48)
    ),
    row!(
        22,
        0,
        "bar.default.background_opacity",
        "Bar Background Opacity",
        "Opacity of the bar container surface",
        Slider(0.0, 1.0, 0.05)
    ),
    row!(
        22,
        0,
        "bar.default.auto_hide",
        "Auto-Hide Bar",
        "Hide the bar when not in use",
        Toggle
    ),
    row!(
        22,
        0,
        "bar.default.smart_auto_hide",
        "Smart Auto-Hide",
        "Hide the bar only when windows approach the edge",
        Toggle
    ),
    row!(
        22,
        0,
        "bar.default.reserve_space",
        "Reserve Exclusive Zone",
        "Prevent tiled windows from overlapping the bar",
        Toggle
    ),
    row!(
        22,
        0,
        "bar.default.font_scale",
        "Font Scale",
        "Scale text on the default bar",
        Slider(0.5, 3.0, 0.05)
    ),
];

#[derive(Clone, Debug, Default)]
pub struct SettingsParity<'a> {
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

pub fn setting_path(index: usize) -> Option<&'static str> {
    DESCRIPTORS
        .get(index)
        .map(|descriptor| descriptor.path)
        .filter(|path| !path.is_empty())
}

pub fn settings_tab_paths(tab: usize, config: &Config) -> Vec<String> {
    let bar_name = config
        .bars
        .first()
        .map(|b| b.name.as_str())
        .filter(|n| !n.is_empty())
        .unwrap_or("default");
    DESCRIPTORS
        .iter()
        .filter(|d| d.tab == tab && !d.path.is_empty())
        .map(|d| {
            if let Some(rest) = d.path.strip_prefix("bar.default.") {
                format!("bar.{bar_name}.{rest}")
            } else {
                d.path.to_owned()
            }
        })
        .collect()
}

pub fn setting_resolved_path(index: usize, config: &Config) -> Option<String> {
    let raw = setting_path(index)?;
    if let Some(rest) = raw.strip_prefix("bar.default.") {
        let bar_name = config
            .bars
            .first()
            .map(|b| b.name.as_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("default");
        Some(format!("bar.{bar_name}.{rest}"))
    } else {
        Some(raw.to_owned())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSubview<'a> {
    #[default]
    None,
    PaletteInspector,
    Hooks,
    PluginStore,
    WidgetInspector(&'a str),
}

#[derive(Clone, Debug, Default)]
pub struct SettingsParityExtras<'a> {
    pub search_caret: Option<usize>,
    pub focused_text_caret: Option<usize>,
    pub now_ms: u64,
    pub menu_open: bool,
    pub subview: SettingsSubview<'a>,
    pub scrollbar_hovered: bool,
    pub sidebar_scrollbar_hovered: bool,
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
    now_ms: u64,
) {
    let mut input = TextInput::new(value);
    input.placeholder = placeholder.to_owned();
    if let Some(pos) = caret {
        let clamped = pos.min(value.len());
        input.set_selection(clamped, clamped);
    }
    input.draw(
        canvas,
        id,
        area,
        TextInputStyle {
            font_family: ORACLE_FONT,
            clear_button: clear,
            ..TextInputStyle::default()
        },
        state,
        now_ms,
    );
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
    for op in &mut canvas.ops[start..] {
        if let PaintOp::Text { payload, .. } = op {
            payload.font_family = ORACLE_FONT.to_owned();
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
    canvas.rect(bounds, 6.0, canvas.color(ColorRole::SurfaceContainer));
    canvas.hit(id, bounds, ControlState::default());
    let rule = Separator::new(Axis::Vertical);
    let scale = (bounds.width - rule.thickness * options.len().saturating_sub(1) as f32)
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
        let left = if index == 0 { 6.0 } else { 0.0 };
        let right = if last { 6.0 } else { 0.0 };
        let variant = if selected == index {
            ButtonVariant::TabActive
        } else {
            ButtonVariant::Tab
        };
        let state = state.control_state(&id);
        let colors = variant.colors(canvas.palette, canvas.theme, state, None);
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
        label(title, 14.0, colors.content, 400, TextAlign::Center).draw(canvas, area);
        if !last {
            rule.draw(
                canvas,
                rect(x + width, bounds.y, rule.thickness, bounds.height),
            );
        }
        canvas.hit(&id, area, state);
        x += width + rule.thickness;
    }
}

fn select(
    canvas: &mut ControlCanvas<'_>,
    id: &str,
    bounds: Rect,
    name: &str,
    swatches: Option<PalettePreview>,
    state: ControlState,
) {
    let paint = ButtonVariant::Tonal.colors(canvas.palette, canvas.theme, state, Some(true));
    canvas.frame(
        bounds,
        Radii::uniform(6.0),
        paint.fill,
        Some((paint.border, paint.border_width)),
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
    let mut text = label(name, 14.0, paint.content, 400, TextAlign::Start);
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
        Palette => 240.0,
        Select(_) | Text(_) => 220.0,
        Action(text, _, _) => 56.0 + text.len() as f32 * 8.0,
        Toggle => 40.0,
        Slider(..) => 180.0,
        Stepper(..) => 120.0,
    }
}

fn row_height(row: &Descriptor, width: f32) -> f32 {
    if row.description.len() as f32 * 7.0 > width - 38.0 - row_width(row.kind) {
        68.0
    } else {
        51.0
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    canvas: &mut ControlCanvas<'_>,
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
    let resolved_path: String = if let Some(rest) = desc.path.strip_prefix("bar.default.") {
        format!("bar.{bar_name}.{rest}")
    } else {
        desc.path.to_owned()
    };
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
            rect(area.x + area.width - 28.0, control.y + 5.0, 28.0, 28.0),
            Button {
                leading: Some("refresh"),
                glyph_size: Some(13.0),
                state: state.control_state(&reset_id),
                ..Button::new(&reset_id, "", ButtonVariant::Ghost)
            },
        );
    }
    let left = right - area.x - 12.0;
    label(
        desc.title,
        14.0,
        canvas.color(OnSurface),
        700,
        TextAlign::Start,
    )
    .draw(canvas, rect(area.x, area.y + 3.0, left, 22.0));
    let hint = label(
        desc.description,
        12.0,
        canvas.color(OnSurfaceVariant),
        400,
        TextAlign::Start,
    );
    if area.height > 51.0 {
        hint.multiline(TextWrap::Word, 2, true)
            .draw(canvas, rect(area.x, area.y + 28.0, left, 36.0));
    } else {
        hint.draw(canvas, rect(area.x, area.y + 25.0, left, 20.0));
    }
    match desc.kind {
        Segmented(options) => segmented(canvas, &id, control, options, text, state),
        Palette => {
            let preview = palette_preview(canvas, config, text);
            select(canvas, &id, control, text, Some(preview), control_state);
        }
        Select(options) => {
            let title = options
                .iter()
                .find(|(key, _)| *key == text)
                .map_or(text, |(_, label)| label);
            select(canvas, &id, control, title, None, control_state);
        }
        Action(text, glyph, action_id) => button(
            canvas,
            control,
            Button {
                leading: Some(glyph),
                glyph_size: Some(14.0),
                state: state.control_state(action_id),
                ..Button::new(action_id, text, ButtonVariant::Tonal)
            },
        ),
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

fn sidebar(
    canvas: &mut ControlCanvas<'_>,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
    tab: usize,
    bar: &str,
    height: f32,
    reduced_motion: bool,
) {
    let bounds = rect(16.0, 110.0, 200.0, (height - 126.0).max(200.0));
    let extent = 826.0;
    let offset = state
        .sidebar_scroll
        .clamp(0.0, (extent - bounds.height).max(0.0));
    canvas.clipped(bounds, 0.0, |canvas| {
        for (index, (title, icon)) in SETTINGS_TABS.iter().enumerate() {
            let area = rect(22.0, 116.0 + index as f32 * 34.0 - offset, 177.0, 32.0);
            let id = format!("tab:{index}");
            let selected = index == tab && state.query.trim().is_empty();
            let variant = if selected {
                ButtonVariant::TabActive
            } else {
                ButtonVariant::Tab
            };
            let ctrl = state.control_state(&id);
            let colors = variant.colors(canvas.palette, canvas.theme, ctrl, None);
            canvas.rect(area, 6.0, colors.fill);
            canvas.glyph(
                rect(area.x + 10.0, area.y, 18.0, area.height),
                icon,
                18.0,
                colors.content,
            );
            label(
                if index == 22 { bar } else { title },
                13.0,
                colors.content,
                if index == 22 { 400 } else { 700 },
                TextAlign::Start,
            )
            .draw(
                canvas,
                rect(area.x + 34.0, area.y, area.width - 42.0, area.height),
            );
            canvas.hit(&id, area, ctrl);
        }
    });
    scrollbar(
        canvas,
        "sidebar-scroll",
        "sidebar-scrollbar",
        rect(200.0, bounds.y, 16.0, bounds.height),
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
    let on = canvas.color(ColorRole::OnSurface);
    let muted = canvas.color(ColorRole::OnSurfaceVariant);
    canvas.hit(
        "header-drag",
        rect(0.0, 0.0, (width - 96.0).max(160.0), 54.0),
        ControlState::default(),
    );
    label("Settings", 16.0, on, 700, TextAlign::Start).draw(canvas, rect(16.0, 16.0, 160.0, 32.0));
    button(
        canvas,
        rect(width - 88.0, 16.0, 32.0, 32.0),
        Button {
            leading: Some("dots-vertical"),
            glyph_size: Some(14.0),
            state: ControlState {
                pressed: extras.menu_open,
                ..state.control_state("menu")
            },
            ..Button::new("menu", "", ButtonVariant::Ghost)
        },
    );
    if config.shell.show_close_buttons {
        button(
            canvas,
            rect(width - 48.0, 16.0, 32.0, 32.0),
            Button {
                leading: Some("x"),
                glyph_size: Some(14.0),
                state: state.control_state("close"),
                ..Button::new("close", "", ButtonVariant::Tonal)
            },
        );
    }
    let search_w = (width - 308.0).clamp(160.0, 320.0);
    input(
        canvas,
        "search",
        rect(16.0, 60.0, search_w, 38.0),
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
        extras.now_ms,
    );
    label("Advanced", 14.0, muted, 400, TextAlign::Start)
        .draw(canvas, rect(width - 276.0, 60.0, 75.0, 38.0));
    label("Overridden", 14.0, muted, 400, TextAlign::Start)
        .draw(canvas, rect(width - 148.0, 60.0, 91.0, 38.0));
    for (id, x, checked) in [
        ("advanced-toggle", width - 200.0, advanced),
        ("overridden-toggle", width - 56.0, state.overridden_only),
    ] {
        toggle(
            canvas,
            id,
            rect(x, 67.0, 40.0, 24.0),
            checked,
            state.control_state(id),
        );
    }
}

fn banner(canvas: &mut ControlCanvas<'_>, area: Rect) {
    let error = canvas.color(ColorRole::Error);
    let tint = error.lerp_srgb(canvas.color(ColorRole::OnSurface), 0.55);
    canvas.frame(
        area,
        Radii::uniform(6.0),
        canvas.color(ColorRole::Surface).lerp_srgb(error, 0.3),
        Some((error, 1.0)),
    );
    let line = |top, height| rect(area.x + 8.0, area.y + top, area.width - 16.0, height);
    label("Offline Mode", 14.0, tint, 700, TextAlign::Start).draw(canvas, line(4.0, 26.0));
    label(
        "Community palette downloads will not work. Disable Offline Mode in the Security section.",
        12.0,
        tint,
        400,
        TextAlign::Start,
    )
    .draw(canvas, line(28.0, 20.0));
}

pub fn settings_window_size(monitor_w: u32, monitor_h: u32) -> (u32, u32) {
    let height = monitor_h.saturating_sub(70).clamp(480, 918);
    let max_w = monitor_w.saturating_sub(40).max(640);
    let width = ((height as f32 * 1.18).round() as u32)
        .min(max_w)
        .clamp(640, 1080);
    (width, height)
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
    let tab = state.tab.min(SETTINGS_TABS.len() - 1);
    let active_subtab = state
        .active_subtab
        .min(if tab == 0 { APPEARANCE.len() - 1 } else { 0 });
    let advanced = state
        .advanced
        .unwrap_or(config.shell.settings_show_advanced);
    let query = state.query.trim().to_lowercase();
    let value = serde_json::to_value(config).unwrap_or(Value::Null);
    let mut groups = vec![
        Vec::new();
        if tab == 0 && query.is_empty() {
            APPEARANCE.len()
        } else {
            1
        }
    ];
    let bar_name = config
        .bars
        .first()
        .map(|b| b.name.as_str())
        .filter(|n| !n.is_empty())
        .unwrap_or("default");
    let source = get_value(&value, "theme.source").as_str();
    for (index, desc) in DESCRIPTORS.iter().enumerate() {
        let resolved_path: String = if let Some(rest) = desc.path.strip_prefix("bar.default.") {
            format!("bar.{bar_name}.{rest}")
        } else {
            desc.path.to_owned()
        };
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
            if tab == desc.tab {
                groups[desc.group].push((index, desc));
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
            groups[0].push((index, desc));
        }
    }
    let has_subview = !matches!(extras.subview, SettingsSubview::None);
    let offline = config.shell.offline_mode && tab == 0 && query.is_empty() && !has_subview;
    let subtabs = tab == 0 && query.is_empty() && !has_subview;
    let viewport = rect(
        257.0,
        if subtabs { 218.0 } else { 161.0 },
        (w - 300.0).max(340.0),
        if subtabs {
            (h - 234.0).max(200.0)
        } else {
            (h - 177.0).max(200.0)
        },
    );
    let heads: Vec<_> = if subtabs {
        APPEARANCE.to_vec()
    } else if query.is_empty() {
        vec![SETTINGS_TABS[tab].0]
    } else {
        vec!["Search Results"]
    };
    let expanded = |group| {
        !subtabs
            || state.expanded_groups.map_or(
                group == active_subtab || config.shell.settings_expand_all_groups,
                |groups| groups.contains(&group),
            )
    };
    let block_height = |group: usize| {
        if expanded(group) && !groups[group].is_empty() {
            57.0 + groups[group]
                .iter()
                .map(|(_, desc)| row_height(desc, viewport.width))
                .sum::<f32>()
        } else {
            57.0
        }
    };
    let banner_space = if offline { 63.0 } else { 0.0 };
    let extent = match extras.subview {
        SettingsSubview::None => {
            24.0 + banner_space + (0..heads.len()).map(|i| block_height(i) + 8.0).sum::<f32>() - 8.0
        }
        SettingsSubview::PaletteInspector => 24.0 + 20.0 * 52.0,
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
        SettingsSubview::PluginStore => {
            let count = config
                .plugins
                .enabled
                .len()
                .max(config.plugins.sources.len())
                .max(1);
            24.0 + count as f32 * 64.0 + 64.0
        }
        SettingsSubview::WidgetInspector(widget_name) => {
            let fields = widget_inspector_fields(config, widget_name);
            24.0 + (fields.len() + 2) as f32 * 58.0
        }
    };
    let offset = state
        .content_scroll
        .clamp(0.0, (extent - viewport.height).max(0.0));
    surface((width, height), palette, Vec::new(), |canvas| {
        canvas.theme.button_borders = config.shell.button_borders;
        canvas.theme.input_borders = config.shell.input_borders;
        canvas.theme.card_borders = config.shell.card_borders;
        let base = canvas.color(ColorRole::Surface).multiply_alpha(
            if config.shell.settings_window_translucent {
                0.8
            } else {
                1.0
            },
        );
        canvas.rect(rect(0.0, 0.0, w, h), 12.0, base);
        header(canvas, state, extras, config, advanced, w);
        let bar = config.bars.first().map_or_else(
            || "Bar: default".to_owned(),
            |bar| format!("Bar: {}", bar.name),
        );
        sidebar(canvas, state, extras, tab, &bar, h, reduced_motion);
        Separator::new(Axis::Vertical)
            .draw(canvas, rect(228.0, 110.0, 1.0, (h - 126.0).max(200.0)));
        let primary = canvas.color(ColorRole::Primary);
        match extras.subview {
            SettingsSubview::None => {
                let (title, icon) = if query.is_empty() {
                    SETTINGS_TABS[tab]
                } else {
                    ("Search Results", "search")
                };
                let has_tab_overrides = if query.is_empty() {
                    DESCRIPTORS.iter().any(|desc| {
                        desc.tab == tab && !desc.path.is_empty() && {
                            let resolved: String =
                                if let Some(rest) = desc.path.strip_prefix("bar.default.") {
                                    format!("bar.{bar_name}.{rest}")
                                } else {
                                    desc.path.to_owned()
                                };
                            state
                                .overridden_paths
                                .iter()
                                .any(|p| *p == resolved || *p == desc.path)
                        }
                    })
                } else {
                    groups[0].iter().any(|(_, desc)| {
                        !desc.path.is_empty() && {
                            let resolved: String =
                                if let Some(rest) = desc.path.strip_prefix("bar.default.") {
                                    format!("bar.{bar_name}.{rest}")
                                } else {
                                    desc.path.to_owned()
                                };
                            state
                                .overridden_paths
                                .iter()
                                .any(|p| *p == resolved || *p == desc.path)
                        }
                    })
                };
                canvas.glyph(rect(257.0, 117.0, 20.0, 36.0), icon, 20.0, primary);
                let title_w = if has_tab_overrides {
                    (w - 445.0).max(200.0)
                } else {
                    (w - 430.0).max(200.0)
                };
                label(title, 20.0, primary, 700, TextAlign::Start)
                    .draw(canvas, rect(285.0, 117.0, title_w, 36.0));
                if has_tab_overrides {
                    button(
                        canvas,
                        rect(w - 150.0, 117.0, 120.0, 34.0),
                        Button {
                            leading: Some("refresh"),
                            glyph_size: Some(14.0),
                            state: state.control_state("reset-page"),
                            ..Button::new("reset-page", "Reset Page", ButtonVariant::Tonal)
                        },
                    );
                }
                if subtabs {
                    let mut x = viewport.x;
                    for (i, (title, width)) in APPEARANCE
                        .iter()
                        .zip([59.0, 87.0, 115.0, 66.0, 73.0, 73.0])
                        .enumerate()
                    {
                        let id = format!("subtab:{i}");
                        let ctrl = state.control_state(&id);
                        let variant = if i == active_subtab {
                            ButtonVariant::TabActive
                        } else {
                            ButtonVariant::Tonal
                        };
                        let paint = variant.colors(canvas.palette, canvas.theme, ctrl, None);
                        let area = rect(x, 164.0, width, 38.0);
                        canvas.frame(
                            area,
                            Radii::uniform(6.0),
                            paint.fill,
                            Some((paint.border, paint.border_width)),
                        );
                        label(title, 12.0, paint.content, 400, TextAlign::Center)
                            .draw(canvas, area);
                        canvas.hit(&id, area, ctrl);
                        x += width + 4.0;
                    }
                }
                canvas.clipped(viewport, 0.0, |canvas| {
                    let mut y = viewport.y + 16.0 - offset;
                    if offline {
                        banner(canvas, rect(viewport.x, y, viewport.width, 55.0));
                        y += banner_space;
                    }
                    for (group, heading) in heads.iter().enumerate() {
                        let height = block_height(group);
                        let area = rect(viewport.x, y, viewport.width, height);
                        if area.y + area.height > viewport.y
                            && area.y < viewport.y + viewport.height
                        {
                            if canvas.theme.card_borders {
                                frame(canvas, area, 12.0, ColorRole::SurfaceContainerLow);
                            } else {
                                canvas.rect(
                                    area,
                                    12.0,
                                    canvas.color(ColorRole::SurfaceContainerLow),
                                );
                            }
                            let id = format!("group:{group}");
                            let title = rect(area.x + 14.0, y + 10.0, area.width - 28.0, 37.0);
                            label(
                                heading,
                                16.0,
                                canvas.color(ColorRole::OnSurface),
                                700,
                                TextAlign::Start,
                            )
                            .draw(canvas, title);
                            if subtabs {
                                let glyph = if expanded(group) {
                                    "chevron-up"
                                } else {
                                    "chevron-down"
                                };
                                canvas.glyph(
                                    rect(area.x + area.width - 28.0, title.y, 14.0, title.height),
                                    glyph,
                                    14.0,
                                    canvas.color(ColorRole::OnSurfaceVariant),
                                );
                                canvas.hit(
                                    &id,
                                    rect(
                                        area.x,
                                        y,
                                        area.width,
                                        if expanded(group) { 47.0 } else { 57.0 },
                                    ),
                                    state.control_state(&id),
                                );
                            }
                            if expanded(group) {
                                let mut row_y = y + 47.0;
                                if groups[group].is_empty() {
                                    label(
                                        "No matching settings",
                                        13.0,
                                        canvas.color(ColorRole::OnSurfaceVariant),
                                        400,
                                        TextAlign::End,
                                    )
                                    .draw(
                                        canvas,
                                        rect(title.x, title.y, title.width - 20.0, title.height),
                                    );
                                }
                                for &(i, desc) in &groups[group] {
                                    let h = row_height(desc, area.width);
                                    if row_y + h > viewport.y
                                        && row_y < viewport.y + viewport.height
                                    {
                                        draw_row(
                                            canvas,
                                            state,
                                            extras,
                                            &value,
                                            bar_name,
                                            i,
                                            desc,
                                            rect(area.x + 14.0, row_y, area.width - 28.0, h),
                                        );
                                    }
                                    row_y += h;
                                }
                            }
                        }
                        y += height + 8.0;
                    }
                });
            }
            SettingsSubview::PaletteInspector => {
                draw_palette_inspector_subview(canvas, state, viewport, offset, w);
            }
            SettingsSubview::Hooks => {
                draw_hooks_subview(canvas, state, config, viewport, offset, w);
            }
            SettingsSubview::PluginStore => {
                draw_plugin_store_subview(canvas, state, config, viewport, offset, w);
            }
            SettingsSubview::WidgetInspector(widget_name) => {
                draw_widget_inspector_subview(
                    canvas,
                    state,
                    extras,
                    config,
                    widget_name,
                    viewport,
                    offset,
                    w,
                );
            }
        }
        scrollbar(
            canvas,
            "content-scroll",
            "settings-scrollbar",
            rect(w - 28.0, viewport.y, 16.0, viewport.height - 8.0),
            extent - 8.0,
            offset,
            extras.scrollbar_hovered
                || matches!(
                    state.hovered_hit,
                    Some("settings-scrollbar" | "content-scroll" | "scrollbar")
                ),
            reduced_motion,
        );
        if extras.menu_open {
            draw_header_menu_popup(canvas, state, config, palette, w);
        }
    })
}

fn draw_header_menu_popup(
    canvas: &mut ControlCanvas<'_>,
    state: &SettingsParity<'_>,
    config: &Config,
    palette: &Palette,
    width: f32,
) {
    let menu = rect(width - 248.0, 52.0, 232.0, 168.0);
    for op in shadow(palette, menu, 10.0, ShadowStyle::default(), 0.9) {
        canvas.ops.push(op);
    }
    frame(canvas, menu, 10.0, ColorRole::SurfaceContainerHigh);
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
        ("menu:support-report", "Support Report", "file"),
        ("menu:reset-defaults", "Reset Defaults", "refresh"),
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
                state: state.control_state(id),
                ..Button::new(id, title, ButtonVariant::Ghost)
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
    let primary = canvas.color(ColorRole::Primary);
    button(
        canvas,
        rect(257.0, 117.0, 86.0, 34.0),
        Button {
            leading: Some("chevron-left"),
            glyph_size: Some(16.0),
            state: state.control_state(back_id),
            ..Button::new(back_id, "Back", ButtonVariant::Tonal)
        },
    );
    canvas.glyph(rect(353.0, 117.0, 20.0, 34.0), icon, 20.0, primary);
    label(title, 20.0, primary, 700, TextAlign::Start)
        .draw(canvas, rect(381.0, 117.0, (width - 410.0).max(160.0), 34.0));
}

fn format_color_hex(c: ColorF) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", b(c.r), b(c.g), b(c.b))
}

fn draw_palette_inspector_subview(
    canvas: &mut ControlCanvas<'_>,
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
    canvas.clipped(viewport, 0.0, |canvas| {
        let mut y = viewport.y + 12.0 - offset;
        for (name, role) in tokens {
            let row = rect(viewport.x, y, viewport.width, 46.0);
            if row.y + row.height > viewport.y && row.y < viewport.y + viewport.height {
                let c = canvas.color(role);
                frame(canvas, row, 10.0, ColorRole::SurfaceContainerLow);
                canvas.frame(
                    rect(row.x + 12.0, row.y + 9.0, 28.0, 28.0),
                    Radii::uniform(6.0),
                    c,
                    Some((canvas.color(ColorRole::OutlineVariant), 1.0)),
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
    button(
        canvas,
        rect(width - 150.0, 117.0, 120.0, 34.0),
        Button {
            leading: Some("plus"),
            glyph_size: Some(14.0),
            state: state.control_state("hook:add"),
            ..Button::new("hook:add", "Add Hook", ButtonVariant::Primary)
        },
    );
    canvas.clipped(viewport, 0.0, |canvas| {
        let mut y = viewport.y + 12.0 - offset;
        let mut idx = 0usize;
        for (kind, cmds) in &config.hooks.commands {
            for cmd in cmds {
                let row = rect(viewport.x, y, viewport.width, 50.0);
                if row.y + row.height > viewport.y && row.y < viewport.y + viewport.height {
                    frame(canvas, row, 10.0, ColorRole::SurfaceContainerLow);
                    label(
                        kind.as_str(),
                        13.0,
                        canvas.color(ColorRole::OnSurface),
                        700,
                        TextAlign::Start,
                    )
                    .draw(canvas, rect(row.x + 12.0, row.y + 4.0, 180.0, 22.0));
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
                            row.y + 24.0,
                            (row.width - 110.0).max(80.0),
                            20.0,
                        ),
                    );
                    let rm_id = format!("hook:{idx}:remove");
                    button(
                        canvas,
                        rect(row.x + row.width - 42.0, row.y + 9.0, 32.0, 32.0),
                        Button {
                            leading: Some("trash"),
                            glyph_size: Some(14.0),
                            state: state.control_state(&rm_id),
                            ..Button::new(&rm_id, "", ButtonVariant::Ghost)
                        },
                    );
                }
                y += 56.0;
                idx += 1;
            }
        }
        if idx == 0 {
            let empty = rect(viewport.x, y, viewport.width, 64.0);
            frame(canvas, empty, 10.0, ColorRole::SurfaceContainerLow);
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

fn draw_plugin_store_subview(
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
        "Plugin Store",
        "puzzle",
        width,
    );
    button(
        canvas,
        rect(width - 150.0, 117.0, 120.0, 34.0),
        Button {
            leading: Some("refresh"),
            glyph_size: Some(14.0),
            state: state.control_state("plugin-store:refresh"),
            ..Button::new("plugin-store:refresh", "Refresh", ButtonVariant::Tonal)
        },
    );
    canvas.clipped(viewport, 0.0, |canvas| {
        let mut y = viewport.y + 12.0 - offset;
        for source in &config.plugins.sources {
            let row = rect(viewport.x, y, viewport.width, 56.0);
            if row.y + row.height > viewport.y && row.y < viewport.y + viewport.height {
                frame(canvas, row, 10.0, ColorRole::SurfaceContainerLow);
                label(
                    &source.name,
                    14.0,
                    canvas.color(ColorRole::OnSurface),
                    700,
                    TextAlign::Start,
                )
                .draw(canvas, rect(row.x + 12.0, row.y + 6.0, 260.0, 22.0));
                let mut url_lbl = label(
                    &source.location,
                    12.0,
                    canvas.color(ColorRole::OnSurfaceVariant),
                    400,
                    TextAlign::Start,
                );
                url_lbl.ellipsis = true;
                url_lbl.draw(
                    canvas,
                    rect(
                        row.x + 12.0,
                        row.y + 28.0,
                        (row.width - 140.0).max(80.0),
                        20.0,
                    ),
                );
                let id = format!("plugin-source:{}", source.name);
                button(
                    canvas,
                    rect(row.x + row.width - 104.0, row.y + 12.0, 92.0, 32.0),
                    Button {
                        state: state.control_state(&id),
                        ..Button::new(&id, "Browse", ButtonVariant::Tonal)
                    },
                );
            }
            y += 64.0;
        }
        for plugin_id in &config.plugins.enabled {
            let row = rect(viewport.x, y, viewport.width, 56.0);
            if row.y + row.height > viewport.y && row.y < viewport.y + viewport.height {
                frame(canvas, row, 10.0, ColorRole::SurfaceContainerLow);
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
    button(
        canvas,
        rect(width - 150.0, 117.0, 120.0, 34.0),
        Button {
            leading: Some("refresh"),
            glyph_size: Some(14.0),
            state: state.control_state("widget-inspector:reset"),
            ..Button::new("widget-inspector:reset", "Reset", ButtonVariant::Tonal)
        },
    );
    let enabled = config
        .widgets
        .get(widget_name)
        .is_none_or(|widget| widget.get_bool("enabled", true));
    let fields = widget_inspector_fields(config, widget_name);
    canvas.clipped(viewport, 0.0, |canvas| {
        let mut y = viewport.y + 12.0 - offset;
        let enable_row = rect(viewport.x, y, viewport.width, 52.0);
        if enable_row.y + enable_row.height > viewport.y
            && enable_row.y < viewport.y + viewport.height
        {
            frame(canvas, enable_row, 10.0, ColorRole::SurfaceContainerLow);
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
                frame(canvas, row, 10.0, ColorRole::SurfaceContainerLow);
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
                            let rule = 1.0;
                            canvas.rect(bounds, 6.0, canvas.color(ColorRole::SurfaceContainer));
                            canvas.clipped(bounds, 6.0, |canvas| {
                                button(
                                    canvas,
                                    rect(bounds.x, bounds.y, side, bounds.height),
                                    Button {
                                        leading: Some("minus"),
                                        glyph_size: Some(14.0),
                                        padding_x: Some(0.0),
                                        radii: Some(Radii::default()),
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
                                        state: state.control_state(&inc_id),
                                        ..Button::new(&inc_id, "", ButtonVariant::Tab)
                                    },
                                );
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
