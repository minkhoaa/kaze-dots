use kaze_config::{
    schema::ranges::{
        ANIMATION_SPEED, BAR_AUTO_HIDE_DELAY_MS, BAR_FONT_SCALE, BAR_THICKNESS,
        CLIPBOARD_HISTORY_MAX_ENTRIES, CONTROL_CENTER_WIDTH, DOCK_AUTO_HIDE_REVEAL_DELAY_MS,
        DOCK_ICON_SIZE, DOCK_ITEM_SPACING, DOCK_MAGNIFICATION_SCALE, DOCK_RADIUS,
        HOT_CORNERS_DELAY_MS, LAUNCHER_WIDTH, NOTIFICATION_WIDTH, OSD_HIDE_DELAY_MS,
        PAST_EVENTS_THRESHOLD_MINUTES, SCREEN_CORNERS_SIZE, SCREEN_FRAME_THICKNESS,
        SESSION_GRID_COLUMNS, WALLPAPER_AUTOMATION_INTERVAL, WALLPAPER_TRANSITION_DURATION,
    },
    Config,
};
use kaze_render::core::styles::{ColorF, Radii, ShadowStyle};
use kaze_render::scene::graph::{TextAlign, TextWrap};
use kaze_render::PaintOp;
use kaze_theme::builtin_palettes::{builtin_palettes, find_builtin_palette};
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ColorSwatchPreview, ControlCanvas, ControlPalette, ControlState,
    ControlTheme, Separator, Slider as SliderControl, SliderMetrics, Stepper as StepperControl,
    TextInput, TextInputStyle, Toggle as ToggleControl, ToggleSize, ValueRange,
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
pub const SETTINGS_OPTIMIZER_TAB: usize = 12;
pub const SETTINGS_VM_TAB: usize = 13;
pub const APPEARANCE_GROUP_COUNT: usize = 5;

const SETTINGS_SYSTEM_TAB: usize = 9;
const HEADER_HEIGHT: f32 = 60.0;
const RAIL_HEADER_HEIGHT: f32 = 26.0;
const RAIL_ITEM_HEIGHT: f32 = 38.0;
const RAIL_ITEM_STEP: f32 = 42.0;
const CARD_HEADER_HEIGHT: f32 = 44.0;

pub const SETTINGS_TABS: [(&str, &str); 14] = [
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
    ("Optimizer", "bolt"),
    ("Virtual Machines", "cpu"),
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
        12 => &["Mirror Optimizer", "System & Network Optimizer"],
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
    ("community", "Community"),
    ("custom", "Custom"),
];
pub const WALLPAPER_SCHEMES: Choices = &[
    ("m3-content", "Material Content"),
    ("m3-tonal-spot", "Tonal Spot"),
    ("m3-fruit-salad", "Fruit Salad"),
    ("m3-rainbow", "Rainbow"),
    ("m3-monochrome", "Monochrome"),
    ("vibrant", "Vibrant"),
    ("faithful", "Faithful"),
    ("soft", "Soft"),
    ("dysfunctional", "Dysfunctional"),
    ("muted", "Muted"),
];
const BAR_POSITIONS: Choices = &[
    ("top", "Top"),
    ("bottom", "Bottom"),
    ("left", "Left"),
    ("right", "Right"),
];
const BAR_LAYERS: Choices = &[("top", "Top"), ("overlay", "Overlay"), ("auto", "Auto")];
const DOCK_LAYERS: Choices = &[("top", "Top"), ("overlay", "Overlay")];
const DOCK_LAUNCHER_POSITIONS: Choices = &[("none", "Hidden"), ("start", "Start"), ("end", "End")];
const LAUNCHER_LAYOUTS: Choices = &[("full", "Full"), ("simple", "Simple")];
const LAUNCHER_SEARCH_POSITIONS: Choices = &[("top", "Top"), ("bottom", "Bottom")];
const LAUNCHER_DEFAULT_VIEWS: Choices = &[
    ("recent", "Recent"),
    ("pinned", "Pinned"),
    ("all", "All"),
    ("categories", "Categories"),
];
const SIDEBAR_MODES: Choices = &[("compact", "Compact"), ("full", "Full"), ("none", "Hidden")];
const PANEL_PLACEMENTS: Choices = &[("floating", "Floating"), ("attached", "Attached")];
const TRANSPARENCY_MODES: Choices = &[("solid", "Solid"), ("soft", "Soft"), ("glass", "Glass")];
const SWITCHER_STYLES: Choices = &[
    ("carousel", "Carousel"),
    ("compact", "Compact"),
    ("icons", "Icons"),
    ("grid", "Grid"),
];
const AUTO_PASTE_MODES: Choices = &[
    ("off", "Off"),
    ("auto", "Auto"),
    ("ctrl_v", "Ctrl+V"),
    ("ctrl_shift_v", "Ctrl+Shift+V"),
    ("shift_insert", "Shift+Insert"),
];
const WALLPAPER_FILL_MODES: Choices = &[
    ("crop", "Crop"),
    ("fit", "Fit"),
    ("stretch", "Stretch"),
    ("center", "Center"),
    ("repeat", "Repeat"),
    ("span", "Span"),
];
const WALLPAPER_ORDERS: Choices = &[("random", "Random"), ("alphabetical", "Alphabetical")];
const TERMINAL_COLORS: Choices = &[("palette", "Palette"), ("standard", "Standard")];
const CORNER_POSITIONS: Choices = &[
    ("top_right", "Top Right"),
    ("top_left", "Top Left"),
    ("top_center", "Top Center"),
    ("bottom_right", "Bottom Right"),
    ("bottom_left", "Bottom Left"),
    ("bottom_center", "Bottom Center"),
    ("center", "Center"),
];
const OSD_VERTICAL_POSITIONS: Choices = &[
    ("top_center", "Top Center"),
    ("center_left", "Center Left"),
    ("center_right", "Center Right"),
    ("bottom_center", "Bottom Center"),
    ("top_left", "Top Left"),
    ("top_right", "Top Right"),
    ("bottom_left", "Bottom Left"),
    ("bottom_right", "Bottom Right"),
    ("center", "Center"),
];
const OSD_ORIENTATIONS: Choices = &[("horizontal", "Horizontal"), ("vertical", "Vertical")];

const fn opt_f64(value: Option<f64>, fallback: f64) -> f64 {
    match value {
        Some(v) => v,
        None => fallback,
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Segmented(Choices),
    Palette,
    Select(Choices),
    Action(&'static str, &'static str, &'static str),
    Toggle,
    Slider(f64, f64, f64),
    Stepper(i64, i64, i64),
    Text(&'static str),
    StringList(&'static str),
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
        Select(WALLPAPER_SCHEMES),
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
        Slider(0.5, 2.5, 0.05)
    ),
    row!(
        0,
        4,
        "accessibility.font_scale",
        "Font Scale",
        "Adjust the size of text independently",
        Slider(0.5, 2.5, 0.05)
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
            BAR_THICKNESS.max.expect("bar max") as i64,
            opt_f64(BAR_THICKNESS.step, 1.0) as i64
        )
    ),
    row!(
        2,
        0,
        "bar.default.margin_edge",
        "Edge Margin",
        "Gap between the bar and screen edge in pixels",
        Stepper(0, 48, 1)
    ),
    row!(
        2,
        0,
        "bar.default.background_opacity",
        "Bar Background Opacity",
        "Opacity of the bar container surface",
        Slider(0.0, 1.0, 0.01)
    ),
    row!(
        2,
        0,
        "bar.default.font_scale",
        "Font Scale",
        "Scale text on the default bar",
        Slider(
            BAR_FONT_SCALE.min.expect("bar font min"),
            BAR_FONT_SCALE.max.expect("bar font max"),
            opt_f64(BAR_FONT_SCALE.step, 0.01)
        )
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
        Stepper(
            SCREEN_CORNERS_SIZE.min.expect("corner min") as i64,
            SCREEN_CORNERS_SIZE.max.expect("corner max") as i64,
            opt_f64(SCREEN_CORNERS_SIZE.step, 1.0) as i64
        )
    ),
    row!(
        3,
        1,
        "shell.screen_corners.frame_thickness",
        "Screen Frame Thickness",
        "Outer desktop frame width in pixels (0 disables frame strips)",
        Stepper(
            SCREEN_FRAME_THICKNESS.min.expect("frame min") as i64,
            SCREEN_FRAME_THICKNESS.max.expect("frame max") as i64,
            opt_f64(SCREEN_FRAME_THICKNESS.step, 1.0) as i64
        )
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
        Stepper(
            HOT_CORNERS_DELAY_MS.min.expect("hc min") as i64,
            HOT_CORNERS_DELAY_MS.max.expect("hc max") as i64,
            opt_f64(HOT_CORNERS_DELAY_MS.step, 50.0) as i64
        )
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
        Stepper(
            LAUNCHER_WIDTH.min.expect("launcher min") as i64,
            LAUNCHER_WIDTH.max.expect("launcher max") as i64,
            opt_f64(LAUNCHER_WIDTH.step, 10.0) as i64
        )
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
        Stepper(
            CONTROL_CENTER_WIDTH.min.expect("cc min") as i64,
            CONTROL_CENTER_WIDTH.max.expect("cc max") as i64,
            opt_f64(CONTROL_CENTER_WIDTH.step, 10.0) as i64
        )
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
        Stepper(0, 100, 1)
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
        Stepper(
            NOTIFICATION_WIDTH.min.expect("notif min") as i64,
            NOTIFICATION_WIDTH.max.expect("notif max") as i64,
            opt_f64(NOTIFICATION_WIDTH.step, 10.0) as i64
        )
    ),
    row!(
        5,
        0,
        "notification.background_opacity",
        "Background Opacity",
        "Opacity of notification popups",
        Slider(0.0, 1.0, 0.01)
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
        Slider(0.0, 1.0, 0.01)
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
        Stepper(2500, 10000, 100)
    ),
    row!(
        6,
        0,
        "nightlight.temperature_night",
        "Night Temperature",
        "Color temperature during nighttime (Kelvin)",
        Stepper(1500, 6500, 100)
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
        Stepper(
            SESSION_GRID_COLUMNS.min.expect("session min") as i64,
            SESSION_GRID_COLUMNS.max.expect("session max") as i64,
            opt_f64(SESSION_GRID_COLUMNS.step, 1.0) as i64
        )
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
        Stepper(
            CLIPBOARD_HISTORY_MAX_ENTRIES.min.expect("clip min") as i64,
            CLIPBOARD_HISTORY_MAX_ENTRIES.max.expect("clip max") as i64,
            opt_f64(CLIPBOARD_HISTORY_MAX_ENTRIES.step, 10.0) as i64
        )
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
    row!(
        0,
        0,
        "theme.community_palette",
        "Community Palette",
        "Select a community palette from the installed catalog",
        Text("Community palette"),
        source = Some("community")
    ),
    row!(
        0,
        0,
        "theme.terminal_colors",
        "Terminal Colors",
        "Use generated palette or standard ANSI colors for terminal templates",
        Segmented(TERMINAL_COLORS)
    ),
    row!(
        1,
        0,
        "wallpaper.fill_mode",
        "Wallpaper Fill Mode",
        "How wallpapers scale to fit display geometry",
        Select(WALLPAPER_FILL_MODES)
    ),
    row!(
        1,
        0,
        "wallpaper.directory_light",
        "Light Mode Directory",
        "Optional wallpaper directory used in light mode",
        Text("Light wallpapers")
    ),
    row!(
        1,
        0,
        "wallpaper.directory_dark",
        "Dark Mode Directory",
        "Optional wallpaper directory used in dark mode",
        Text("Dark wallpapers")
    ),
    row!(
        1,
        0,
        "wallpaper.per_monitor_directories",
        "Per-Monitor Directories",
        "Allow each monitor to scan its own wallpaper directory",
        Toggle
    ),
    row!(
        1,
        0,
        "wallpaper.transition_duration",
        "Transition Duration (ms)",
        "Wallpaper transition animation duration in milliseconds",
        Slider(
            WALLPAPER_TRANSITION_DURATION.min.expect("wp dur min"),
            WALLPAPER_TRANSITION_DURATION.max.expect("wp dur max"),
            opt_f64(WALLPAPER_TRANSITION_DURATION.step, 100.0)
        )
    ),
    row!(
        1,
        0,
        "wallpaper.edge_smoothness",
        "Transition Smoothness",
        "Softness of wallpaper transition edges",
        Slider(0.0, 1.0, 0.01)
    ),
    row!(
        1,
        0,
        "wallpaper.transition_on_startup",
        "Transition On Startup",
        "Animate the initial wallpaper fade when the shell starts",
        Toggle
    ),
    row!(
        1,
        0,
        "wallpaper.sync_transitions",
        "Sync Output Transitions",
        "Synchronize wallpaper transitions across displays",
        Toggle
    ),
    row!(
        1,
        0,
        "wallpaper.automation.enabled",
        "Wallpaper Slideshow",
        "Automatically rotate wallpapers on a timer",
        Toggle
    ),
    row!(
        1,
        0,
        "wallpaper.automation.interval_seconds",
        "Slideshow Interval (s)",
        "Seconds between automatic wallpaper rotations",
        Stepper(
            {
                let v = WALLPAPER_AUTOMATION_INTERVAL.min.expect("wp auto min") as i64;
                if v < 5 {
                    5
                } else {
                    v
                }
            },
            WALLPAPER_AUTOMATION_INTERVAL.max.expect("wp auto max") as i64,
            60
        )
    ),
    row!(
        1,
        0,
        "wallpaper.automation.order",
        "Slideshow Order",
        "Choose random or alphabetical wallpaper rotation",
        Segmented(WALLPAPER_ORDERS)
    ),
    row!(
        1,
        0,
        "wallpaper.automation.recursive",
        "Scan Subfolders",
        "Include nested directories during slideshow scans",
        Toggle
    ),
    row!(
        1,
        0,
        "wallpaper.automation.pause_on_fullscreen",
        "Pause On Fullscreen",
        "Pause automatic wallpaper changes while a window is fullscreen",
        Toggle
    ),
    row!(
        1,
        1,
        "theme.templates.builtin_ids",
        "Built-In Template IDs",
        "Comma-separated built-in template IDs (empty applies all)",
        StringList("foot, hyprland, gtk4")
    ),
    row!(
        1,
        1,
        "theme.templates.enable_community_templates",
        "Community Templates",
        "Apply installed community color templates",
        Toggle
    ),
    row!(
        1,
        1,
        "theme.templates.community_ids",
        "Community Template IDs",
        "Comma-separated community template IDs",
        StringList("template-id")
    ),
    row!(
        2,
        0,
        "bar.default.position",
        "Bar Edge",
        "Screen edge where the selected bar attaches",
        Segmented(BAR_POSITIONS)
    ),
    row!(
        2,
        0,
        "bar.default.layer",
        "Bar Layer",
        "Wayland layer-shell layer for the selected bar",
        Segmented(BAR_LAYERS)
    ),
    row!(
        2,
        0,
        "bar.default.radius",
        "Bar Corner Radius",
        "Corner radius of the bar container in pixels",
        Stepper(0, 80, 1)
    ),
    row!(
        2,
        0,
        "bar.default.concave_edge_corners",
        "Concave Edge Corners",
        "Draw inward concave joins along docked bar edges",
        Toggle
    ),
    row!(
        2,
        0,
        "bar.default.margin_opposite_edge",
        "Opposite Edge Margin",
        "Reserved clearance on the inner edge of the bar in pixels",
        Stepper(0, 64, 1)
    ),
    row!(
        2,
        0,
        "bar.default.padding",
        "Bar Padding",
        "Inner main-axis padding of the bar in pixels",
        Stepper(0, 48, 1)
    ),
    row!(
        2,
        0,
        "bar.default.widget_spacing",
        "Widget Spacing",
        "Gap between adjacent widgets on the bar in pixels",
        Stepper(0, 32, 1)
    ),
    row!(
        2,
        0,
        "bar.default.border_width",
        "Bar Border Width",
        "Stroke thickness of the bar border",
        Slider(0.0, 8.0, 0.5)
    ),
    row!(
        2,
        0,
        "bar.default.shadow",
        "Bar Shadow",
        "Render elevation shadow behind the bar",
        Toggle
    ),
    row!(
        2,
        0,
        "bar.default.contact_shadow",
        "Contact Shadow",
        "Render subtle seam shadow along docked bar edges",
        Toggle
    ),
    row!(
        2,
        0,
        "bar.default.compositor_blur",
        "Compositor Blur",
        "Enable compositor background blur behind translucent bars",
        Toggle
    ),
    row!(
        2,
        0,
        "bar.default.capsule",
        "Widget Capsules",
        "Wrap individual widgets in capsule backgrounds",
        Toggle
    ),
    row!(
        2,
        0,
        "bar.default.capsule_thickness",
        "Capsule Thickness",
        "Cross-axis ratio of widget capsules",
        Slider(0.1, 1.0, 0.05)
    ),
    row!(
        2,
        0,
        "bar.default.panel_overlap",
        "Attached Panel Overlap",
        "Pixel overlap between attached panels and bar seam",
        Stepper(-2, 3, 1)
    ),
    row!(
        2,
        1,
        "bar.default.auto_hide_delay_ms",
        "Auto-Hide Delay (ms)",
        "Delay before hiding the bar after pointer leaves",
        Stepper(
            BAR_AUTO_HIDE_DELAY_MS.min.expect("ah min") as i64,
            10000,
            50
        )
    ),
    row!(
        2,
        1,
        "bar.default.auto_hide_reserve_space",
        "Collapse Exclusive Zone",
        "Release exclusive space while auto-hidden bar is collapsed",
        Toggle
    ),
    row!(
        2,
        1,
        "bar.default.show_on_workspace_switch",
        "Peek On Workspace Switch",
        "Briefly reveal auto-hidden bar when switching workspaces",
        Toggle
    ),
    row!(
        2,
        1,
        "bar.default.start",
        "Start Lane Widgets",
        "Comma-separated widgets in the start lane",
        StringList("launcher, wallpaper, workspaces")
    ),
    row!(
        2,
        1,
        "bar.default.center",
        "Center Lane Widgets",
        "Comma-separated widgets in the center lane",
        StringList("clock")
    ),
    row!(
        2,
        1,
        "bar.default.end",
        "End Lane Widgets",
        "Comma-separated widgets in the end lane",
        StringList("media, tray, notifications, volume, battery, control-center")
    ),
    row!(
        3,
        0,
        "dock.position",
        "Dock Position",
        "Screen edge where the dock attaches",
        Segmented(BAR_POSITIONS)
    ),
    row!(
        3,
        0,
        "dock.active_monitor_only",
        "Active Monitor Only",
        "Show only windows and dock on the active output",
        Toggle
    ),
    row!(
        3,
        0,
        "dock.smart_auto_hide",
        "Smart Auto-Hide Dock",
        "Keep dock visible on empty workspaces",
        Toggle
    ),
    row!(
        3,
        0,
        "dock.auto_hide_reveal_delay_ms",
        "Dock Reveal Delay (ms)",
        "Pointer dwell before auto-hidden dock reveals",
        Stepper(
            DOCK_AUTO_HIDE_REVEAL_DELAY_MS.min.expect("dock rev min") as i64,
            DOCK_AUTO_HIDE_REVEAL_DELAY_MS.max.expect("dock rev max") as i64,
            opt_f64(DOCK_AUTO_HIDE_REVEAL_DELAY_MS.step, 50.0) as i64
        )
    ),
    row!(
        3,
        0,
        "dock.layer",
        "Dock Layer",
        "Wayland layer-shell layer for the dock",
        Segmented(DOCK_LAYERS)
    ),
    row!(
        3,
        0,
        "dock.reserve_space",
        "Dock Exclusive Zone",
        "Reserve screen space for the dock",
        Toggle
    ),
    row!(
        3,
        0,
        "dock.icon_size",
        "Dock Icon Size",
        "Icon size on the dock in pixels",
        Stepper(
            DOCK_ICON_SIZE.min.expect("dock icon min") as i64,
            DOCK_ICON_SIZE.max.expect("dock icon max") as i64,
            2
        )
    ),
    row!(
        3,
        0,
        "dock.item_spacing",
        "Dock Item Spacing",
        "Gap between dock icons in pixels",
        Stepper(
            DOCK_ITEM_SPACING.min.expect("dock sp min") as i64,
            DOCK_ITEM_SPACING.max.expect("dock sp max") as i64,
            1
        )
    ),
    row!(
        3,
        0,
        "dock.radius",
        "Dock Corner Radius",
        "Corner radius of the dock pill in pixels",
        Stepper(
            DOCK_RADIUS.min.expect("dock r min") as i64,
            DOCK_RADIUS.max.expect("dock r max") as i64,
            1
        )
    ),
    row!(
        3,
        0,
        "dock.background_opacity",
        "Dock Opacity",
        "Background opacity of the dock surface",
        Slider(0.0, 1.0, 0.01)
    ),
    row!(
        3,
        0,
        "dock.magnification",
        "Dock Magnification",
        "Magnify dock icons under the pointer",
        Toggle
    ),
    row!(
        3,
        0,
        "dock.magnification_scale",
        "Magnification Scale",
        "Peak scale factor for magnified dock icons",
        Slider(
            DOCK_MAGNIFICATION_SCALE.min.expect("dock mag min"),
            DOCK_MAGNIFICATION_SCALE.max.expect("dock mag max"),
            opt_f64(DOCK_MAGNIFICATION_SCALE.step, 0.05)
        )
    ),
    row!(
        3,
        0,
        "dock.show_dots",
        "Running Indicators",
        "Show dots next to running dock applications",
        Toggle
    ),
    row!(
        3,
        0,
        "dock.show_instance_count",
        "Instance Count Badges",
        "Show badge when an application has multiple open windows",
        Toggle
    ),
    row!(
        3,
        0,
        "dock.launcher_position",
        "Dock Launcher Button",
        "Place an app launcher button on the dock",
        Segmented(DOCK_LAUNCHER_POSITIONS)
    ),
    row!(
        3,
        0,
        "dock.launcher_icon",
        "Dock Launcher Glyph",
        "Glyph name for the dock launcher button",
        Text("grid-dots")
    ),
    row!(
        3,
        0,
        "dock.launcher_custom_image",
        "Dock Launcher Image",
        "Optional custom image file for the dock launcher button",
        Text("~/.config/kaze-shell/logo.svg")
    ),
    row!(
        3,
        0,
        "dock.launcher_custom_image_colorize",
        "Colorize Launcher Image",
        "Tint custom dock launcher image with theme foreground",
        Toggle
    ),
    row!(
        3,
        0,
        "dock.pinned",
        "Pinned Dock Apps",
        "Comma-separated desktop IDs pinned to the dock",
        StringList("foot, firefox")
    ),
    row!(
        4,
        0,
        "shell.launcher.layout",
        "Launcher Layout",
        "Switch between full tabbed browser and simple single-column launcher",
        Segmented(LAUNCHER_LAYOUTS)
    ),
    row!(
        4,
        0,
        "shell.launcher.search_position",
        "Search Bar Position",
        "Place launcher search input at top or bottom",
        Segmented(LAUNCHER_SEARCH_POSITIONS)
    ),
    row!(
        4,
        0,
        "shell.launcher.default_view",
        "Default Launcher View",
        "Initial section shown when opening launcher",
        Select(LAUNCHER_DEFAULT_VIEWS)
    ),
    row!(
        4,
        0,
        "shell.launcher.app_grid",
        "Application Grid",
        "Show launcher applications in a grid layout",
        Toggle
    ),
    row!(
        4,
        0,
        "shell.launcher.show_app_actions",
        "Show Desktop Actions",
        "Include secondary desktop entry actions in search results",
        Toggle
    ),
    row!(
        4,
        0,
        "shell.launcher.colorize_icons",
        "Colorize Launcher Icons",
        "Tint monochrome icons in the launcher with theme palette",
        Toggle
    ),
    row!(
        4,
        0,
        "shell.launcher.track_usage",
        "Track Launcher Usage",
        "Record launch frequency to rank frequent results higher",
        Toggle
    ),
    row!(
        4,
        0,
        "shell.launcher.sort_by_usage",
        "Sort By Usage",
        "Prioritize frequently launched applications",
        Toggle
    ),
    row!(
        4,
        0,
        "shell.launcher.ignore_mouse",
        "Ignore Pointer Hover",
        "Prevent pointer motion from changing launcher keyboard selection",
        Toggle
    ),
    row!(
        4,
        0,
        "shell.launcher.provider_prefix",
        "Provider Prefix",
        "Common trigger prefix for built-in launcher providers",
        Text("/")
    ),
    row!(
        4,
        0,
        "shell.launcher.auto_paste",
        "Launcher Auto-Paste",
        "Automatically paste copied calculator or emoji results",
        Select(AUTO_PASTE_MODES)
    ),
    row!(
        4,
        0,
        "shell.launcher.show_navigation_labels",
        "Navigation Labels",
        "Show text labels on launcher navigation tabs",
        Toggle
    ),
    row!(
        4,
        0,
        "shell.launcher.show_settings_button",
        "Settings Shortcut",
        "Show Settings button in launcher chrome",
        Toggle
    ),
    row!(
        4,
        0,
        "shell.launcher.show_session_button",
        "Session Shortcut",
        "Show Session button in launcher chrome",
        Toggle
    ),
    row!(
        4,
        1,
        "control_center.sidebar",
        "Sidebar Mode",
        "Sidebar layout on Control Center home tab",
        Segmented(SIDEBAR_MODES)
    ),
    row!(
        4,
        1,
        "control_center.sidebar_section",
        "Section Sidebar Mode",
        "Sidebar layout on Control Center detail tabs",
        Segmented(SIDEBAR_MODES)
    ),
    row!(
        4,
        1,
        "control_center.show_session_button",
        "Show Power Button",
        "Display session menu button in Control Center header",
        Toggle
    ),
    row!(
        4,
        1,
        "control_center.calendar.show_events_card",
        "Show Calendar Events",
        "Display agenda card inside Calendar tab",
        Toggle
    ),
    row!(
        4,
        1,
        "control_center.calendar.show_week_numbers",
        "Show Week Numbers",
        "Display ISO week numbers in Calendar grid",
        Toggle
    ),
    row!(
        4,
        1,
        "control_center.calendar.show_events_location",
        "Show Event Locations",
        "Include location text on agenda event rows",
        Toggle
    ),
    row!(
        4,
        1,
        "control_center.calendar.hide_past_events",
        "Hide Past Events",
        "Collapse finished events from today's agenda",
        Toggle
    ),
    row!(
        4,
        1,
        "control_center.calendar.past_events_threshold_minutes",
        "Past Event Grace (min)",
        "Minutes after an event ends before hiding it",
        Stepper(
            PAST_EVENTS_THRESHOLD_MINUTES.min.expect("cal past min") as i64,
            PAST_EVENTS_THRESHOLD_MINUTES.max.expect("cal past max") as i64,
            opt_f64(PAST_EVENTS_THRESHOLD_MINUTES.step, 5.0) as i64
        )
    ),
    row!(
        4,
        1,
        "control_center.media.show_visualizer",
        "Media Visualizer",
        "Show audio spectrum bars in Control Center Media tab",
        Toggle
    ),
    row!(
        4,
        2,
        "shell.panel.transparency_mode",
        "Panel Transparency",
        "Surface translucency preset for panels and cards",
        Segmented(TRANSPARENCY_MODES)
    ),
    row!(
        4,
        2,
        "shell.panel.launcher_placement",
        "Launcher Placement",
        "Attach launcher to bar or float it",
        Segmented(PANEL_PLACEMENTS)
    ),
    row!(
        4,
        2,
        "shell.panel.control_center_placement",
        "Control Center Placement",
        "Attach Control Center to bar or float it",
        Segmented(PANEL_PLACEMENTS)
    ),
    row!(
        4,
        2,
        "shell.panel.clipboard_placement",
        "Clipboard Placement",
        "Attach Clipboard panel to bar or float it",
        Segmented(PANEL_PLACEMENTS)
    ),
    row!(
        4,
        2,
        "shell.panel.wallpaper_placement",
        "Wallpaper Placement",
        "Attach Wallpaper panel to bar or float it",
        Segmented(PANEL_PLACEMENTS)
    ),
    row!(
        4,
        2,
        "shell.panel.open_near_click_control_center",
        "Open CC Near Click",
        "Anchor floating Control Center near clicked bar widget",
        Toggle
    ),
    row!(
        4,
        2,
        "shell.panel.open_near_click_launcher",
        "Open Launcher Near Click",
        "Anchor floating Launcher near clicked bar widget",
        Toggle
    ),
    row!(
        4,
        2,
        "shell.panel.open_near_click_clipboard",
        "Open Clipboard Near Click",
        "Anchor floating Clipboard near clicked bar widget",
        Toggle
    ),
    row!(
        4,
        2,
        "shell.window_switcher.style",
        "Switcher Style",
        "Visual presentation of the window switcher",
        Select(SWITCHER_STYLES)
    ),
    row!(
        4,
        2,
        "shell.window_switcher.mru",
        "Switcher MRU Order",
        "Sort switcher windows by most recently focused",
        Toggle
    ),
    row!(
        4,
        2,
        "shell.window_switcher.show_caption",
        "Switcher Captions",
        "Display window title captions in switcher",
        Toggle
    ),
    row!(
        4,
        2,
        "shell.window_switcher.show_count",
        "Switcher Window Count",
        "Display total window count badge in switcher",
        Toggle
    ),
    row!(
        4,
        2,
        "shell.window_switcher.show_all_outputs",
        "Switcher All Outputs",
        "Include windows from every display by default",
        Toggle
    ),
    row!(
        4,
        2,
        "shell.window_switcher.current_workspace_only",
        "Current Workspace Only",
        "Restrict default window switcher to active workspaces",
        Toggle
    ),
    row!(
        5,
        0,
        "notification.position",
        "Toast Position",
        "Screen corner for notification toasts",
        Select(CORNER_POSITIONS)
    ),
    row!(
        5,
        0,
        "notification.layer",
        "Toast Layer",
        "Wayland layer for notification popups",
        Segmented(DOCK_LAYERS)
    ),
    row!(
        5,
        0,
        "notification.follow_focused_output",
        "Follow Focused Monitor",
        "Show toasts on the currently focused output",
        Toggle
    ),
    row!(
        5,
        0,
        "notification.monitors",
        "Toast Monitors",
        "Comma-separated output selectors for notifications",
        StringList("DP-1, HDMI-A-1")
    ),
    row!(
        5,
        0,
        "notification.show_actions",
        "Notification Actions",
        "Show action buttons on notification toasts",
        Toggle
    ),
    row!(
        5,
        0,
        "notification.show_progress_bar",
        "Timeout Progress Bar",
        "Display remaining-time bar on notification toasts",
        Toggle
    ),
    row!(
        5,
        0,
        "notification.group_by_app",
        "Group By Application",
        "Collapse multiple notifications from the same application",
        Toggle
    ),
    row!(
        5,
        0,
        "notification.keep_dismissed_in_history",
        "Keep Dismissed History",
        "Retain dismissed toasts in notification history",
        Toggle
    ),
    row!(
        5,
        0,
        "notification.history_retention_hours",
        "History Retention (hrs)",
        "Hours to keep notifications before expiry (0 = unlimited)",
        Stepper(0, 8760, 24)
    ),
    row!(
        5,
        0,
        "notification.max_visible",
        "Max Visible Toasts",
        "Maximum notification toasts stacked on screen at once (0 = unlimited)",
        Stepper(0, 20, 1)
    ),
    row!(
        5,
        1,
        "osd.position",
        "OSD Position",
        "Screen anchor for horizontal on-screen display popups",
        Select(CORNER_POSITIONS)
    ),
    row!(
        5,
        1,
        "osd.position_vertical",
        "Vertical OSD Position",
        "Screen anchor when OSD orientation is vertical",
        Select(OSD_VERTICAL_POSITIONS)
    ),
    row!(
        5,
        1,
        "osd.orientation",
        "OSD Orientation",
        "Horizontal or vertical OSD meter layout",
        Segmented(OSD_ORIENTATIONS)
    ),
    row!(
        5,
        1,
        "osd.hide_delay_ms",
        "OSD Hide Delay (ms)",
        "How long OSD popups remain visible",
        Stepper(
            OSD_HIDE_DELAY_MS.min.expect("osd min") as i64,
            OSD_HIDE_DELAY_MS.max.expect("osd max") as i64,
            opt_f64(OSD_HIDE_DELAY_MS.step, 50.0) as i64
        )
    ),
    row!(
        5,
        1,
        "osd.follow_focused_output",
        "OSD Follow Focused Monitor",
        "Show OSD popups on the currently focused output",
        Toggle
    ),
    row!(
        5,
        1,
        "osd.monitors",
        "OSD Monitors",
        "Comma-separated output selectors for OSD popups",
        StringList("DP-1, HDMI-A-1")
    ),
    row!(
        5,
        1,
        "osd.kinds.volume",
        "Volume OSD",
        "Show OSD when audio volume changes",
        Toggle
    ),
    row!(
        5,
        1,
        "osd.kinds.brightness",
        "Brightness OSD",
        "Show OSD when display brightness changes",
        Toggle
    ),
    row!(
        5,
        1,
        "osd.kinds.lock_keys",
        "Lock Keys OSD",
        "Show OSD when Caps, Num, or Scroll Lock toggles",
        Toggle
    ),
    row!(
        5,
        1,
        "osd.kinds.keyboard_layout",
        "Keyboard Layout OSD",
        "Show OSD when keyboard layout switches",
        Toggle
    ),
    row!(
        5,
        1,
        "osd.kinds.power_profile",
        "Power Profile OSD",
        "Show OSD when power profile changes",
        Toggle
    ),
    row!(
        5,
        1,
        "osd.kinds.media",
        "Media OSD",
        "Show OSD on media playback changes",
        Toggle
    ),
    row!(
        5,
        1,
        "osd.kinds.privacy",
        "Privacy OSD",
        "Show OSD when microphone, camera, or screen capture toggles",
        Toggle
    ),
    row!(
        7,
        0,
        "lockscreen.auto_dnd",
        "Auto Do Not Disturb",
        "Automatically enable Do Not Disturb while locked",
        Toggle
    ),
    row!(
        7,
        0,
        "lockscreen.grace_period_seconds",
        "Grace Period (s)",
        "Seconds after lock where motion unlocks without password",
        Stepper(0, 60, 1)
    ),
    row!(
        7,
        0,
        "lockscreen.fingerprint",
        "Fingerprint Unlock",
        "Allow fprintd fingerprint authentication on lock screen",
        Toggle
    ),
    row!(
        7,
        0,
        "lockscreen.blurred_desktop",
        "Blurred Background",
        "Blur lock screen background imagery",
        Toggle
    ),
    row!(
        7,
        0,
        "lockscreen.wallpaper",
        "Lock Screen Wallpaper",
        "Optional dedicated wallpaper path for the lock screen",
        Text("~/.config/kaze-shell/lock.jpg")
    ),
    row!(
        7,
        0,
        "lockscreen.monitors",
        "Interactive Lock Monitors",
        "Comma-separated output selectors allowed to show lock UI",
        StringList("DP-1")
    ),
    row!(
        7,
        1,
        "shell.session.power.suspend",
        "Suspend Command Override",
        "Custom shell command for Suspend (empty uses logind)",
        Text("systemctl suspend")
    ),
    row!(
        7,
        1,
        "shell.session.power.reboot",
        "Reboot Command Override",
        "Custom shell command for Reboot (empty uses logind)",
        Text("systemctl reboot")
    ),
    row!(
        7,
        1,
        "shell.session.power.shutdown",
        "Shutdown Command Override",
        "Custom shell command for Shutdown (empty uses logind)",
        Text("systemctl poweroff")
    ),
    row!(
        8,
        1,
        "shell.clipboard_keep_from_closed_apps",
        "Keep From Closed Apps",
        "Retain clipboard contents after the source application exits",
        Toggle
    ),
    row!(
        8,
        1,
        "shell.clipboard_confirm_clear_history",
        "Confirm Clear History",
        "Require confirmation before clearing clipboard history",
        Toggle
    ),
    row!(
        8,
        1,
        "shell.clipboard_auto_paste",
        "Clipboard Auto-Paste",
        "Shortcut mode sent after selecting a clipboard entry",
        Select(AUTO_PASTE_MODES)
    ),
    row!(
        8,
        1,
        "shell.clipboard_image_action_command",
        "Image Action Command",
        "External tool command for clipboard images ({path} or {stdin})",
        Text("swappy -f {path}")
    ),
    row!(
        8,
        1,
        "shell.clipboard_text_archive_path",
        "Clipboard Archive Path",
        "Optional custom path for plaintext JSONL text archive",
        Text("~/.local/state/kaze-shell/clipboard-archive.jsonl")
    ),
    row!(
        9,
        1,
        "keybinds.validate",
        "Confirm Keybind",
        "Comma-separated key chords used to activate focused shell items",
        StringList("Return, KP_Enter, space")
    ),
    row!(
        9,
        1,
        "keybinds.cancel",
        "Cancel Keybind",
        "Comma-separated key chords used to close panels and dialogs",
        StringList("Escape")
    ),
    row!(
        9,
        1,
        "keybinds.delete",
        "Delete Keybind",
        "Comma-separated key chords used to delete selected list entries",
        StringList("Delete")
    ),
    row!(
        9,
        1,
        "keybinds.copy",
        "Copy Keybind",
        "Comma-separated key chords used to copy selected entries",
        StringList("Ctrl+c")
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
    pub active_bar: Option<&'a str>,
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
    settings_tab_paths_for_bar(tab, config, None)
}

pub fn settings_tab_paths_for_bar(
    tab: usize,
    config: &Config,
    active_bar: Option<&str>,
) -> Vec<String> {
    let bar_name = selected_bar_name(config, active_bar);
    DESCRIPTORS
        .iter()
        .filter(|d| d.tab == tab && !d.path.is_empty())
        .map(|d| resolve_descriptor_path(d.path, bar_name))
        .collect()
}

pub fn setting_resolved_path(index: usize, config: &Config) -> Option<String> {
    setting_resolved_path_for_bar(index, config, None)
}

pub fn setting_resolved_path_for_bar(
    index: usize,
    config: &Config,
    active_bar: Option<&str>,
) -> Option<String> {
    let raw = setting_path(index)?;
    Some(resolve_descriptor_path(
        raw,
        selected_bar_name(config, active_bar),
    ))
}

fn selected_bar_name<'a>(config: &'a Config, active_bar: Option<&str>) -> &'a str {
    if let Some(name) = active_bar.filter(|n| !n.is_empty()) {
        if let Some(bar) = config.bars.iter().find(|b| b.name == name) {
            return bar.name.as_str();
        }
    }
    primary_bar_name(config)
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

#[derive(Clone, Debug, Default)]
pub struct MirrorRankedRowView {
    pub rank: usize,
    pub host: String,
    pub score: f64,
    pub b_eff_mbps: f64,
    pub b4_mbps: Option<f64>,
    pub ttfb_ms: f64,
    pub is_current: bool,
    pub burst_throttled: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MirrorGroupView {
    pub basename: String,
    pub repos_summary: String,
    pub primary_host: String,
    pub server_count: usize,
    pub gain_pct: Option<f64>,
    pub changed: bool,
    pub urgent: bool,
    pub multi_streams: u32,
    pub reason: String,
    pub live_state: String,
    pub live_detail: String,
    pub ranked: Vec<MirrorRankedRowView>,
}

#[derive(Clone, Debug, Default)]
pub struct MirrorLeaderView {
    pub host: String,
    pub mbps: f64,
    pub ttfb_ms: f64,
}

#[derive(Clone, Debug, Default)]
pub struct MirrorOptimizerView {
    pub loaded: bool,
    pub loading: bool,
    pub active_running: bool,
    pub running: bool,
    pub cancellable: bool,
    pub running_label: String,
    pub progress_pct: u8,
    pub phase: String,
    pub elapsed_secs: f32,
    pub parallel_downloads: u32,
    pub recommended_pd: Option<u32>,
    pub recommended_pd_heuristic: bool,
    pub backup_count: usize,
    pub has_rollback: bool,
    pub rollback_tx_id: String,
    pub staged_writes: usize,
    pub staged_scan_id: Option<String>,
    pub last_scan_summary: String,
    pub bench_summary: String,
    pub active_timers: Vec<String>,
    pub groups: Vec<MirrorGroupView>,
    pub leaders: Vec<MirrorLeaderView>,
    pub status_message: Option<String>,
    pub error_message: Option<String>,
    pub confirm_rollback: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TuneOptimizerView {
    pub loaded: bool,
    pub loading: bool,
    pub running: bool,
    pub running_label: String,
    pub applied: bool,
    pub applied_at: String,
    pub effective_status: String,
    pub has_managed_files: bool,
    pub override_warning: Option<String>,
    pub wifi_note: Option<String>,
    pub hardware_summary: String,
    pub network_summary: String,
    pub storage_summary: String,
    pub detected_bw_mbps: u32,
    pub bw_override_mbps: Option<u32>,
    pub rtt_override_ms: Option<u32>,
    pub effective_rtt_ms: u32,
    pub wifi_powersave: String,
    pub planned_files: Vec<String>,
    pub remove_files: Vec<String>,
    pub status_message: Option<String>,
    pub error_message: Option<String>,
    pub confirm_rollback: bool,
}

#[derive(Clone, Debug, Default)]
pub struct OptimizerView {
    pub mirror: MirrorOptimizerView,
    pub tune: TuneOptimizerView,
}

#[derive(Clone, Debug)]
pub struct SettingsParityExtras<'a> {
    pub clipboard_storage: &'a str,
    pub notification_storage: &'a str,
    pub confirm_storage: Option<&'a str>,
    pub installed_plugins: &'a [&'a str],
    pub validation_error: Option<&'a str>,
    pub search_caret: Option<usize>,
    pub focused_text_caret: Option<usize>,
    pub focused_input: Option<&'a TextInput>,
    pub now_ms: u64,
    pub menu_open: bool,
    pub menu_progress: Option<f32>,
    pub subview: SettingsSubview<'a>,
    pub optimizer: Option<&'a OptimizerView>,
    pub scrollbar_hovered: bool,
    pub sidebar_scrollbar_hovered: bool,
    pub sidebar_indicator_y: Option<f32>,
    pub content_offset_x: f32,
    pub content_offset_y: f32,
    pub content_fade: f32,
    pub can_rename_bar: bool,
}

impl Default for SettingsParityExtras<'_> {
    fn default() -> Self {
        Self {
            clipboard_storage: "Unavailable",
            notification_storage: "Unavailable",
            confirm_storage: None,
            installed_plugins: &[],
            validation_error: None,
            search_caret: None,
            focused_text_caret: None,
            focused_input: None,
            now_ms: 0,
            menu_open: false,
            menu_progress: None,
            subview: SettingsSubview::None,
            optimizer: None,
            scrollbar_hovered: false,
            sidebar_scrollbar_hovered: false,
            sidebar_indicator_y: None,
            content_offset_x: 0.0,
            content_offset_y: 0.0,
            content_fade: 0.0,
            can_rename_bar: false,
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

pub fn widget_setting_int_bounds(key: &str) -> (i64, i64) {
    if key.contains("threshold") {
        (0, 100)
    } else if key == "icon_size" {
        (10, 48)
    } else if key == "max_length" {
        (40, 600)
    } else if key == "min_length" {
        (0, 300)
    } else {
        (-10_000, 10_000)
    }
}

fn canonical_widget_kind<'a>(config: &'a Config, widget_name: &'a str) -> &'a str {
    let raw = config
        .widgets
        .get(widget_name)
        .map(|w| w.r#type.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(widget_name);
    match raw {
        "ws" | "workspaces" => "workspaces",
        "bat" | "battery" => "battery",
        "vol" | "audio" | "volume" => "volume",
        "active-window" | "active_window" => "active_window",
        "lock-keys" | "lock_keys" => "lock_keys",
        "notif" | "notifications" => "notifications",
        other => other,
    }
}

pub fn widget_inspector_fields(config: &Config, widget_name: &str) -> Vec<(String, Value)> {
    let kind = canonical_widget_kind(config, widget_name);
    let mut fields: Vec<(String, Value)> = match kind {
        "clock" => vec![
            ("format".to_owned(), Value::String("{:%H:%M}".to_owned())),
            ("timezone".to_owned(), Value::String(String::new())),
            ("show_tooltip".to_owned(), Value::Bool(true)),
        ],
        "workspaces" => vec![
            ("hide_when_empty".to_owned(), Value::Bool(false)),
            ("show_icons".to_owned(), Value::Bool(true)),
            ("focused_output_only".to_owned(), Value::Bool(false)),
            ("style".to_owned(), Value::String("regular".to_owned())),
        ],
        "active_window" => vec![
            ("max_length".to_owned(), Value::from(240_i64)),
            ("min_length".to_owned(), Value::from(0_i64)),
            (
                "display".to_owned(),
                Value::String("icon_and_text".to_owned()),
            ),
            ("title_scroll".to_owned(), Value::String("none".to_owned())),
            ("show_empty_label".to_owned(), Value::Bool(false)),
        ],
        "battery" => vec![
            ("show_label".to_owned(), Value::Bool(true)),
            (
                "label_content".to_owned(),
                Value::String("percent".to_owned()),
            ),
            ("warning_threshold".to_owned(), Value::from(20_i64)),
            ("hide_when_full".to_owned(), Value::Bool(false)),
        ],
        "bluetooth" => vec![
            ("show_label".to_owned(), Value::Bool(false)),
            ("hide_when_adapter_off".to_owned(), Value::Bool(false)),
            (
                "hide_when_no_connected_device".to_owned(),
                Value::Bool(false),
            ),
        ],
        "volume" => vec![
            ("show_label".to_owned(), Value::Bool(true)),
            ("hide_label_when_muted".to_owned(), Value::Bool(false)),
            ("device".to_owned(), Value::String("output".to_owned())),
        ],
        "brightness" => vec![
            ("show_label".to_owned(), Value::Bool(true)),
            ("show_glyph".to_owned(), Value::Bool(true)),
        ],
        "media" => vec![
            ("max_length".to_owned(), Value::from(200_i64)),
            ("hide_album_art".to_owned(), Value::Bool(false)),
            ("show_progress".to_owned(), Value::Bool(false)),
            ("hide_when_idle".to_owned(), Value::Bool(false)),
            ("title_scroll".to_owned(), Value::String("none".to_owned())),
        ],
        "lock_keys" => vec![
            ("show_caps_lock".to_owned(), Value::Bool(true)),
            ("show_num_lock".to_owned(), Value::Bool(true)),
            ("show_scroll_lock".to_owned(), Value::Bool(true)),
            ("hide_when_off".to_owned(), Value::Bool(true)),
            ("display".to_owned(), Value::String("short".to_owned())),
        ],
        "privacy" => vec![
            ("hide_inactive".to_owned(), Value::Bool(true)),
            ("show_tooltip".to_owned(), Value::Bool(true)),
        ],
        "tray" => vec![
            ("drawer_item_size".to_owned(), Value::from(24.0_f64)),
            ("hide_passive".to_owned(), Value::Bool(false)),
            ("drawer".to_owned(), Value::Bool(false)),
        ],
        "notifications" => vec![
            ("hide_when_no_unread".to_owned(), Value::Bool(false)),
            ("show_tooltip".to_owned(), Value::Bool(true)),
        ],
        _ => vec![
            ("show_glyph".to_owned(), Value::Bool(true)),
            ("show_tooltip".to_owned(), Value::Bool(true)),
        ],
    };
    if let Some(widget) = config.widgets.get(widget_name) {
        for (key, val) in &widget.settings {
            if let Ok(json_val) = serde_json::to_value(val) {
                if let Some(existing) = fields.iter_mut().find(|(k, _)| k == key) {
                    existing.1 = json_val;
                } else {
                    fields.push((key.clone(), json_val));
                }
            }
        }
    }
    fields
}

pub fn setting_is_text(path: &str) -> bool {
    let normalized = normalize_bar_descriptor_path(path);
    DESCRIPTORS.iter().any(|descriptor| {
        descriptor.path == normalized && matches!(descriptor.kind, Text(_) | StringList(_))
    })
}

pub fn setting_is_string_list(path: &str) -> bool {
    let normalized = normalize_bar_descriptor_path(path);
    DESCRIPTORS
        .iter()
        .any(|descriptor| descriptor.path == normalized && matches!(descriptor.kind, StringList(_)))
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
                Stepper(min, max, _) => Some((min, max)),
                _ => None,
            }
        } else {
            None
        }
    })
}

pub fn setting_stepper_step(path: &str) -> i64 {
    let normalized = normalize_bar_descriptor_path(path);
    DESCRIPTORS
        .iter()
        .find_map(|descriptor| {
            if descriptor.path == normalized {
                match descriptor.kind {
                    Stepper(_, _, step) => Some(step.max(1)),
                    _ => None,
                }
            } else {
                None
            }
        })
        .unwrap_or(1)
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
    pub fn reveal_sidebar_tab(tab: usize, height: u32, scroll: f32) -> f32 {
        let viewport = settings_sidebar_viewport(height).height;
        let max_scroll = (settings_sidebar_extent() - viewport).max(0.0);
        let scroll = scroll.clamp(0.0, max_scroll);
        if max_scroll == 0.0 || tab >= SETTINGS_TABS.len() || height < 480 {
            return scroll;
        }
        let top = settings_tab_rail_y(tab) + 4.0;
        scroll.clamp((top + RAIL_ITEM_HEIGHT - viewport).max(0.0), top)
    }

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

#[derive(Clone, Copy)]
struct SegmentFlow {
    columns: usize,
    rows: usize,
}

const SEGMENT_STEP: f32 = 42.0;

fn segment_flow(options: Choices, available: f32, config: &Config) -> Option<SegmentFlow> {
    let theme = control_theme_from_config(config);
    let mut fits = row_width(Segmented(options)) <= available;
    let mut cell = 1.0_f32;
    kaze_render::with_exact_text(|engine| {
        for &(_, title) in options {
            let mut t = label(
                title,
                theme.font_px(13.0),
                ColorF::transparent(),
                500,
                TextAlign::Center,
            );
            t.family = &config.shell.font_family;
            let width = engine.measure_text(&t.spec(1.0, None)).width;
            let normal = segment_width(title);
            fits &= width + 8.0 <= normal;
            cell = cell.max(normal).max(width + 16.0);
        }
    });
    if fits || options.is_empty() {
        return None;
    }
    let capacity = ((available + 1.0) / (cell + 1.0)).floor().max(1.0) as usize;
    let rows = options.len().div_ceil(capacity);
    Some(SegmentFlow {
        columns: options.len().div_ceil(rows),
        rows,
    })
}

struct SegmentLine {
    options: Choices,
    first: usize,
    selected: usize,
    uniform: bool,
}

fn segmented(
    canvas: &mut ControlCanvas<'_>,
    config: &Config,
    id: &str,
    bounds: Rect,
    line: SegmentLine,
    state: &SettingsParity<'_>,
) {
    let SegmentLine {
        options,
        first,
        selected,
        uniform,
    } = line;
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
    if first == 0 {
        canvas.hit(id, bounds, ControlState::default());
    }
    let rule = Separator::new(Axis::Vertical);
    let rule_w = if m3 { 0.0 } else { rule.thickness };
    let usable = bounds.width - rule_w * options.len().saturating_sub(1) as f32;
    let scale = usable
        / options
            .iter()
            .map(|(_, title)| segment_width(title))
            .sum::<f32>();
    let mut x = bounds.x;
    for (index, &(_, title)) in options.iter().enumerate() {
        let id = format!("{id}:{}", first + index);
        let last = index + 1 == options.len();
        let width = if last {
            bounds.x + bounds.width - x
        } else if uniform {
            (usable / options.len() as f32).round()
        } else {
            (scale * segment_width(title)).round()
        };
        let area = rect(x, bounds.y, width, bounds.height);
        let left = if index == 0 || (m3 && selected == first + index) {
            r
        } else {
            0.0
        };
        let right = if last || (m3 && selected == first + index) {
            r
        } else {
            0.0
        };
        let variant = if selected == first + index {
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
        Select(_) | Text(_) | StringList(_) => 216.0,
        Action(text, _, _) => 56.0 + text.len() as f32 * 8.0,
        Toggle => 40.0,
        Slider(..) => 176.0,
        Stepper(..) => 120.0,
    }
}

#[derive(Clone, Copy)]
struct RowLayout {
    stacked: bool,
    flow: Option<SegmentFlow>,
    wrap_title: bool,
    wrap_hint: bool,
    title_h: f32,
    hint_h: f32,
}

impl RowLayout {
    fn control_slot(&self) -> f32 {
        46.0 + self
            .flow
            .map_or(0.0, |f| (f.rows - 1) as f32 * SEGMENT_STEP)
    }
    fn height(&self) -> f32 {
        18.0 + self.title_h
            + self.hint_h
            + if self.stacked {
                self.control_slot()
            } else {
                0.0
            }
    }
}

fn row_layout(row: &Descriptor, width: f32, config: &Config, overridden: bool) -> RowLayout {
    let theme = control_theme_from_config(config);
    let (title, hint) = kaze_render::with_exact_text(|engine| {
        let mut measure = |text, size, weight| {
            let mut t = label(
                text,
                theme.font_px(size),
                ColorF::transparent(),
                weight,
                TextAlign::Start,
            );
            t.family = &config.shell.font_family;
            engine.measure_text(&t.spec(1.0, None))
        };
        (
            measure(row.title, 14.0, 600),
            measure(row.description, 12.0, 400),
        )
    });
    let mark = if overridden { 12.0 } else { 0.0 };
    let reset = if overridden { 34.0 } else { 0.0 };
    let available = width - 32.0 - row_width(row.kind) - reset - 14.0;
    let flow = match row.kind {
        Segmented(options) => segment_flow(options, width - 32.0 - reset, config),
        _ => None,
    };
    let stacked = flow.is_some() || available < 80.0 || title.width > available - mark;
    let text_w = if stacked { width - 32.0 } else { available };
    let wrap_title = title.width > text_w - mark;
    let title_h = if wrap_title {
        kaze_render::with_exact_text(|engine| {
            let mut t = label(
                row.title,
                theme.font_px(14.0),
                ColorF::transparent(),
                600,
                TextAlign::Start,
            )
            .multiline(TextWrap::Word, 0, false);
            t.family = &config.shell.font_family;
            engine
                .measure_text(&t.spec(1.0, Some(text_w - mark)))
                .height
        })
    } else {
        title.height
    };
    let regular = theme.font_scale <= 1.25;
    let wrap_hint = hint.width > text_w
        || (regular
            && !stacked
            && row.description.len() as f32 * 6.8 > width - 56.0 - row_width(row.kind));
    RowLayout {
        stacked,
        flow,
        wrap_title,
        wrap_hint,
        title_h: title_h.ceil().max(22.0),
        hint_h: (hint.height * if wrap_hint { 2.0 } else { 1.0 })
            .ceil()
            .max(if regular && wrap_hint { 36.0 } else { 20.0 }),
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
    row: RowLayout,
) {
    use ColorRole::*;
    let id = format!("setting:{i}");
    let control_state = state.control_state(&id);
    let resolved_path = resolve_descriptor_path(desc.path, bar_name);
    let value = get_value(config, &resolved_path);
    let owned_text = match value {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    };
    let text = owned_text.as_str();
    let is_overridden =
        !resolved_path.is_empty() && state.overridden_paths.iter().any(|p| *p == resolved_path);
    let reset_w = if is_overridden { 34.0 } else { 0.0 };
    let width =
        if row.flow.is_some() || (row.stacked && matches!(desc.kind, Text(_) | StringList(_))) {
            area.width - reset_w
        } else {
            row_width(desc.kind)
        };
    let right = area.x + area.width - width - reset_w;
    let control_y = if row.stacked {
        area.y + area.height - row.control_slot()
    } else {
        area.y + ((area.height - 38.0) / 2.0).floor()
    };
    let control = rect(right, control_y, width, 38.0);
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
    let left = if row.stacked {
        area.width
    } else {
        (right - area.x - 14.0).max(80.0)
    };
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
    let mut title = label(
        desc.title,
        14.0,
        canvas.color(OnSurface),
        600,
        TextAlign::Start,
    );
    if row.wrap_title {
        title = title.multiline(TextWrap::Word, 0, false);
    }
    title.draw(canvas, rect(title_x, area.y + 8.0, title_w, row.title_h));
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
    let bounds = rect(area.x, area.y + 10.0 + row.title_h, left, row.hint_h);
    if row.wrap_hint {
        hint.multiline(TextWrap::Word, 2, true).draw(canvas, bounds);
    } else {
        let mut hint = hint;
        hint.ellipsis = true;
        hint.draw(canvas, bounds);
    }
    match desc.kind {
        Segmented(options) => {
            let selected = options
                .iter()
                .position(|(key, _)| *key == text)
                .unwrap_or(0);
            let columns = row.flow.map_or(options.len(), |f| f.columns).max(1);
            for (n, part) in options.chunks(columns).enumerate() {
                let line = SegmentLine {
                    options: part,
                    first: n * columns,
                    selected,
                    uniform: row.flow.is_some(),
                };
                let bounds = Rect {
                    y: control.y + n as f32 * SEGMENT_STEP,
                    ..control
                };
                segmented(canvas, config_raw, &id, bounds, line, state);
            }
        }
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
        Stepper(min, max, step) => {
            let old = canvas.hits.len();
            StepperControl::new(min, max, step.max(1), value.as_i64().unwrap_or(min)).draw(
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
        Text(placeholder) | StringList(placeholder) => input(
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
    let bar_radius = geom.radius * canvas.theme.corner_radius_scale.clamp(0.0, 1.0);
    canvas.rect(
        geom.track,
        bar_radius,
        canvas
            .color(ColorRole::OutlineVariant)
            .multiply_alpha(Style::DISABLED_OUTLINE_ALPHA),
    );
    canvas.rect(
        geom.thumb,
        bar_radius,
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
    let mut title = label("Settings", 16.0, on, 700, TextAlign::Start);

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

    let large = canvas.theme.font_scale > 1.0;
    let compact = width < 820.0;
    let right_edge = menu_x - 10.0;
    let over_toggle_x = right_edge - 40.0;
    let over_lbl = if compact { "Mod." } else { "Modified" };
    let over = label(over_lbl, 13.0, muted, 500, TextAlign::End);
    let over_lbl_w = if large {
        over.measure(canvas, None).width.ceil()
    } else if compact {
        38.0
    } else {
        58.0
    };
    let over_lbl_x = over_toggle_x - over_lbl_w - 6.0;
    let adv_toggle_x = over_lbl_x - 52.0;
    let adv_lbl = if compact { "Adv." } else { "Advanced" };
    let adv = label(adv_lbl, 13.0, muted, 500, TextAlign::End);
    let adv_lbl_w = if large {
        adv.measure(canvas, None).width.ceil()
    } else if compact {
        36.0
    } else {
        66.0
    };
    let adv_lbl_x = adv_toggle_x - adv_lbl_w - 6.0;

    adv.draw(canvas, rect(adv_lbl_x, 11.0, adv_lbl_w, 38.0));
    over.draw(canvas, rect(over_lbl_x, 11.0, over_lbl_w, 38.0));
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

    let mut search_x = SETTINGS_RAIL_WIDTH + 16.0;
    if large && adv_lbl_x - search_x < 122.0 {
        search_x = (56.0 + title.measure(canvas, None).width.ceil())
            .min(adv_lbl_x - 122.0)
            .max(112.0);
        title.ellipsis = true;
    }
    title.draw(canvas, rect(44.0, 14.0, (search_x - 56.0).min(160.0), 32.0));
    let search_w = (adv_lbl_x - search_x - 12.0).clamp(1.0, 360.0);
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
    groups: Vec<Vec<(usize, &'a Descriptor, RowLayout)>>,
    heads: Vec<&'static str>,
    subtabs: bool,
    viewport: Rect,
    expand_all_groups: bool,
}

pub fn settings_content_viewport(
    config: &Config,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
    width: u32,
    height: u32,
) -> Rect {
    let w = width.max(640);
    let h = height.max(480);
    prepare_settings_layout(config, state, extras, w, h).viewport
}

pub fn settings_sidebar_viewport(height: u32) -> Rect {
    let h = height.max(480) as f32;
    rect(
        0.0,
        HEADER_HEIGHT + 1.0,
        SETTINGS_RAIL_WIDTH,
        (h - HEADER_HEIGHT - 17.0).max(144.0),
    )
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
    let mut raw_groups = vec![Vec::new(); head_titles.len()];
    let bar_name = selected_bar_name(config, state.active_bar);
    let source = get_value(&value, "theme.source").as_str();
    let card_w = (w - SETTINGS_RAIL_WIDTH - 60.0).max(340.0);
    for (index, desc) in DESCRIPTORS.iter().enumerate() {
        let resolved_path = resolve_descriptor_path(desc.path, bar_name);
        let is_overridden =
            !resolved_path.is_empty() && state.overridden_paths.iter().any(|p| *p == resolved_path);
        if (!advanced && desc.advanced)
            || (state.overridden_only && !is_overridden)
            || (desc.source.is_some() && desc.source != source)
        {
            continue;
        }
        if query.is_empty() {
            if tab == desc.tab && desc.group < raw_groups.len() {
                raw_groups[desc.group].push((
                    index,
                    desc,
                    row_layout(desc, card_w, config, is_overridden),
                ));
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
            raw_groups[0].push((index, desc, row_layout(desc, card_w, config, is_overridden)));
        }
    }

    let has_subview = !matches!(extras.subview, SettingsSubview::None);
    let subtabs = tab == 0 && query.is_empty() && !has_subview;
    let bar_strip = tab == SETTINGS_BAR_TAB && query.is_empty() && !has_subview;
    let has_error = extras.validation_error.is_some_and(|e| !e.is_empty());
    let vp_y =
        if subtabs || bar_strip { 166.0 } else { 122.0 } + if has_error { 44.0 } else { 0.0 };
    let viewport = rect(
        SETTINGS_RAIL_WIDTH + 24.0,
        vp_y,
        card_w,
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
                    .map(|(_, _, row)| row.height())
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
            if layout.tab == SETTINGS_VM_TAB && layout.query.is_empty() {
                return 0.0;
            }
            if layout.tab == SETTINGS_OPTIMIZER_TAB && layout.query.is_empty() {
                return optimizer_content_extent(extras.optimizer, layout.viewport.width);
            }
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
            24.0 + count as f32 * 66.0 + 24.0
        }
        SettingsSubview::Plugins => {
            let mut ids: Vec<&str> = extras.installed_plugins.to_vec();
            for enabled in &config.plugins.enabled {
                if !ids.contains(&enabled.as_str()) {
                    ids.push(enabled.as_str());
                }
            }
            let count = ids.len().max(1);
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
    render_settings_parity_with_vm(
        config,
        state,
        extras,
        palette,
        surface_w,
        surface_h,
        |_, _| {},
    )
}

pub fn settings_body_rect(width: u32, height: u32) -> Rect {
    rect(
        SETTINGS_RAIL_WIDTH + 1.0,
        HEADER_HEIGHT + 1.0,
        width.max(640) as f32 - SETTINGS_RAIL_WIDTH - 2.0,
        height.max(480) as f32 - HEADER_HEIGHT - 2.0,
    )
}

pub fn render_settings_parity_with_vm(
    config: &Config,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
    palette: &Palette,
    surface_w: u32,
    surface_h: u32,
    draw_vm: impl FnOnce(&mut ControlCanvas<'_>, Rect),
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
        let content_clip = settings_body_rect(width, height);
        let draw_body = |canvas: &mut ControlCanvas<'_>| match extras.subview {
            SettingsSubview::None if layout.tab == SETTINGS_VM_TAB && layout.query.is_empty() => {
                draw_vm(canvas, content_clip);
            }
            SettingsSubview::None => {
                let search_title = if !layout.query.is_empty()
                    && state.active_bar.is_some_and(|b| b != "default")
                {
                    format!("Search Results (Bar: {})", layout.bar_name)
                } else {
                    "Search Results".to_owned()
                };
                let (title, icon) = if layout.query.is_empty() {
                    let raw = SETTINGS_TABS[layout.tab];
                    if layout.tab == SETTINGS_BAR_TAB {
                        (bar.as_str(), raw.1)
                    } else {
                        raw
                    }
                } else {
                    (search_title.as_str(), "search")
                };
                let has_tab_overrides = layout.query.is_empty()
                    && DESCRIPTORS.iter().any(|desc| {
                        desc.tab == layout.tab && !desc.path.is_empty() && {
                            let resolved = resolve_descriptor_path(desc.path, layout.bar_name);
                            state.overridden_paths.iter().any(|p| *p == resolved)
                        }
                    });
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
                let mut page_title = label(
                    title,
                    19.0,
                    canvas.color(ColorRole::OnSurface),
                    700,
                    TextAlign::Start,
                );
                page_title.ellipsis =
                    layout.tab == SETTINGS_SYSTEM_TAB && canvas.theme.font_scale > 1.25;
                page_title.draw(canvas, rect(layout.viewport.x + 42.0, 74.0, title_w, 34.0));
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
                    let gap = 6.0;
                    let raw_ws: Vec<f32> = APPEARANCE
                        .iter()
                        .map(|t| 28.0 + t.len() as f32 * 7.2)
                        .collect();
                    let total_raw = raw_ws.iter().sum::<f32>()
                        + gap * (APPEARANCE.len().saturating_sub(1)) as f32;
                    let fit_scale = if total_raw > layout.viewport.width && total_raw > 1.0 {
                        (layout.viewport.width - gap * (APPEARANCE.len().saturating_sub(1)) as f32)
                            .max(120.0)
                            / raw_ws.iter().sum::<f32>().max(1.0)
                    } else {
                        1.0
                    };
                    let mut x = layout.viewport.x;
                    for (i, group_title) in APPEARANCE.iter().enumerate() {
                        let pill_w = (raw_ws[i] * fit_scale).max(48.0);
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
                        let mut sub_lbl =
                            label(group_title, 12.5, paint.content, 500, TextAlign::Center);
                        sub_lbl.ellipsis = true;
                        sub_lbl.draw(
                            canvas,
                            rect(
                                area.x + 4.0,
                                area.y,
                                (area.width - 8.0).max(20.0),
                                area.height,
                            ),
                        );
                        canvas.hit(&id, area, ctrl);
                        x += pill_w + gap;
                    }
                }
                if layout.tab == SETTINGS_BAR_TAB && layout.query.is_empty() {
                    let renaming =
                        state.focused_hit == Some("bar:rename") && extras.focused_input.is_some();
                    let show_rename = extras.can_rename_bar || renaming;
                    let actions_w = if renaming {
                        244.0
                    } else if show_rename {
                        190.0
                    } else {
                        96.0
                    };
                    let bars_max_x = (layout.viewport.x + layout.viewport.width - actions_w - 8.0)
                        .max(layout.viewport.x + 68.0);
                    let bar_names: Vec<&str> = config
                        .bars
                        .iter()
                        .map(|bar_item| {
                            if bar_item.name.is_empty() {
                                "default"
                            } else {
                                bar_item.name.as_str()
                            }
                        })
                        .collect();
                    let pill_widths: Vec<f32> = bar_names
                        .iter()
                        .map(|name| (28.0 + name.len() as f32 * 7.4).clamp(58.0, 140.0))
                        .collect();
                    let active_idx = bar_names
                        .iter()
                        .position(|&name| name == layout.bar_name)
                        .unwrap_or(0);
                    let max_w = (bars_max_x - layout.viewport.x).max(68.0);
                    let mut start_idx = 0usize;
                    let mut prefix_w = 0.0f32;
                    for (idx, &pw) in pill_widths.iter().enumerate() {
                        if idx > active_idx {
                            break;
                        }
                        if idx > start_idx {
                            prefix_w += 6.0;
                        }
                        prefix_w += pw;
                        while start_idx < idx && prefix_w > max_w {
                            prefix_w -= pill_widths[start_idx] + 6.0;
                            start_idx += 1;
                        }
                    }
                    let mut x = layout.viewport.x;
                    for idx in start_idx..bar_names.len() {
                        let name = bar_names[idx];
                        let pill_w = pill_widths[idx];
                        if x > layout.viewport.x && x + pill_w > bars_max_x {
                            break;
                        }
                        let bid = format!("bar:select:{name}");
                        let ctrl = state.control_state(&bid);
                        let variant = if name == layout.bar_name {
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
                        let mut bl = label(name, 12.5, paint.content, 600, TextAlign::Center);
                        bl.ellipsis = true;
                        bl.draw(
                            canvas,
                            rect(
                                area.x + 6.0,
                                area.y,
                                (area.width - 12.0).max(24.0),
                                area.height,
                            ),
                        );
                        canvas.hit(&bid, area, ctrl);
                        x += pill_w + 6.0;
                    }
                    let create_area = rect(x, 120.0, 92.0, 34.0);
                    button(
                        canvas,
                        create_area,
                        Button {
                            leading: Some("plus"),
                            glyph_size: Some(13.0),
                            radii: m3.then_some(Radii::uniform(17.0)),
                            border: m3.then_some(false),
                            state: state.control_state("bar:create"),
                            ..Button::new("bar:create", "New Bar", ButtonVariant::Tonal)
                        },
                    );
                    if renaming {
                        let rename_w = (layout.viewport.x + layout.viewport.width - (x + 98.0))
                            .clamp(120.0, 180.0);
                        let rename_area = rect(x + 98.0, 120.0, rename_w, 34.0);
                        let cur_text = extras
                            .focused_input
                            .map(|ti| ti.value())
                            .unwrap_or(layout.bar_name);
                        input(
                            canvas,
                            "bar:rename",
                            rename_area,
                            cur_text,
                            "Bar name",
                            state.control_state("bar:rename"),
                            false,
                            extras.focused_text_caret,
                            extras.focused_input,
                            extras.now_ms,
                        );
                    } else if show_rename {
                        let rename_area = rect(x + 98.0, 120.0, 92.0, 34.0);
                        button(
                            canvas,
                            rename_area,
                            Button {
                                radii: m3.then_some(Radii::uniform(17.0)),
                                border: m3.then_some(false),
                                state: state.control_state("bar:rename"),
                                ..Button::new("bar:rename", "Rename", ButtonVariant::Tonal)
                            },
                        );
                    }
                }
                if let Some(err_msg) = extras.validation_error.filter(|e| !e.is_empty()) {
                    let banner_y = layout.viewport.y - 42.0;
                    let banner = rect(layout.viewport.x, banner_y, layout.viewport.width, 36.0);
                    canvas.frame(
                        banner,
                        Radii::uniform(if m3 { 14.0 } else { scaled_r(config, 8.0) }),
                        canvas.color(ColorRole::ErrorContainer),
                        None,
                    );
                    let mut err_lbl = label(
                        err_msg,
                        12.5,
                        canvas.color(ColorRole::OnErrorContainer),
                        600,
                        TextAlign::Start,
                    );
                    err_lbl.ellipsis = true;
                    err_lbl.draw(
                        canvas,
                        rect(
                            banner.x + 12.0,
                            banner.y,
                            (banner.width - 52.0).max(60.0),
                            36.0,
                        ),
                    );
                    button(
                        canvas,
                        rect(banner.x + banner.width - 34.0, banner.y + 4.0, 28.0, 28.0),
                        Button {
                            leading: Some("x"),
                            glyph_size: Some(13.0),
                            radii: m3.then_some(Radii::uniform(14.0)),
                            border: m3.then_some(false),
                            state: state.control_state("settings-error:dismiss"),
                            ..Button::new("settings-error:dismiss", "", ButtonVariant::Ghost)
                        },
                    );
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
                    if layout.tab == SETTINGS_OPTIMIZER_TAB && layout.query.is_empty() {
                        draw_optimizer_tab(
                            canvas,
                            config,
                            state,
                            extras.optimizer,
                            layout.viewport,
                            offset,
                            card_r,
                            divider_col,
                        );
                        return;
                    }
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
                            let mut group_title = label(
                                heading,
                                15.0,
                                canvas.color(ColorRole::OnSurface),
                                700,
                                TextAlign::Start,
                            );
                            group_title.ellipsis =
                                layout.tab == SETTINGS_SYSTEM_TAB && canvas.theme.font_scale > 1.25;
                            group_title.draw(canvas, header_title);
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
                                for (row_idx, &(i, desc, row)) in
                                    layout.groups[group].iter().enumerate()
                                {
                                    let h = row.height();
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
                                            row,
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
                draw_hooks_subview(canvas, state, extras, config, layout.viewport, offset, w);
            }
            SettingsSubview::Plugins => {
                draw_plugins_subview(canvas, state, extras, config, layout.viewport, offset, w);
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
            if !suppress_focus_ring(hit.id.as_str(), &layout) {
                let area = hit.rect;
                let ring_r = focus_ring_radius(hit.id.as_str(), area, config, canvas.theme);
                canvas.border(area, ring_r, canvas.color(ColorRole::Primary), 2.0);
            }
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

fn suppress_focus_ring(id: &str, layout: &SettingsLayout<'_>) -> bool {
    if id == "search" {
        return true;
    }
    if layout.query.is_empty() {
        if id
            .strip_prefix("tab:")
            .and_then(|s| s.parse::<usize>().ok())
            == Some(layout.tab)
        {
            return true;
        }
        if layout.subtabs
            && id
                .strip_prefix("subtab:")
                .and_then(|s| s.parse::<usize>().ok())
                == Some(layout.active_subtab)
        {
            return true;
        }
        if layout.tab == SETTINGS_BAR_TAB && id.strip_prefix("bar:select:") == Some(layout.bar_name)
        {
            return true;
        }
    }
    false
}

fn focus_ring_radius(id: &str, area: Rect, config: &Config, theme: ControlTheme) -> f32 {
    if is_m3_expressive(theme) {
        if id.starts_with("tab:") {
            RAIL_ITEM_HEIGHT * 0.5
        } else if id.starts_with("menu:") {
            12.0
        } else if id.starts_with("group:") {
            scaled_r(config, 14.0).min(24.0)
        } else if id.starts_with("palette-token:") {
            16.0
        } else {
            pill_radius(theme, area.height, 6.0)
        }
    } else if id.starts_with("tab:")
        || id.starts_with("subtab:")
        || id.starts_with("bar:select:")
        || id.starts_with("opt:")
        || (id.starts_with("hook:") && id.ends_with(":kind"))
    {
        scaled_r(config, 8.0)
    } else if id.starts_with("group:") || id.starts_with("palette-token:") {
        scaled_r(config, 10.0)
    } else {
        scaled_r(config, 6.0)
    }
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

#[allow(clippy::too_many_arguments)]
fn draw_hooks_subview(
    canvas: &mut ControlCanvas<'_>,
    state: &SettingsParity<'_>,
    extras: &SettingsParityExtras<'_>,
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
                    let kind_id = format!("hook:{idx}:kind");
                    let kind_w = 186.0f32.min((row.width * 0.34).max(120.0));
                    button(
                        canvas,
                        rect(row.x + 10.0, row.y + 13.0, kind_w, 34.0),
                        Button {
                            radii: Some(Radii::uniform(if m3 {
                                17.0
                            } else {
                                scaled_r(config, 8.0)
                            })),
                            border: m3.then_some(false),
                            state: state.control_state(&kind_id),
                            ..Button::new(&kind_id, kind.as_str(), ButtonVariant::Tonal)
                        },
                    );
                    let cmd_id = format!("hook:{idx}:cmd");
                    let cmd_ctrl = state.control_state(&cmd_id);
                    let cmd_x = row.x + 18.0 + kind_w;
                    let cmd_w = (row.width - kind_w - 72.0).max(96.0);
                    let cmd_text = if cmd_ctrl.focused {
                        extras
                            .focused_input
                            .map(|ti| ti.value())
                            .unwrap_or(cmd.as_str())
                    } else {
                        cmd.as_str()
                    };
                    input(
                        canvas,
                        &cmd_id,
                        rect(cmd_x, row.y + 11.0, cmd_w, 38.0),
                        cmd_text,
                        "Command...",
                        cmd_ctrl,
                        false,
                        if cmd_ctrl.focused {
                            extras.focused_text_caret
                        } else {
                            None
                        },
                        extras.focused_input,
                        extras.now_ms,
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
    extras: &SettingsParityExtras<'_>,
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
    let mut plugins: Vec<&str> = extras.installed_plugins.to_vec();
    for enabled in &config.plugins.enabled {
        if !plugins.contains(&enabled.as_str()) {
            plugins.push(enabled.as_str());
        }
    }
    plugins.sort_unstable();
    plugins.dedup();
    canvas.clipped(viewport, 0.0, |canvas| {
        let mut y = viewport.y + 8.0 - offset;
        if plugins.is_empty() {
            let empty = rect(viewport.x, y, viewport.width, 64.0);
            card_frame(canvas, empty, card_r, card_role);
            label(
                "No local plugins installed. Place plugins in ~/.config/kaze-shell/plugins.",
                13.0,
                canvas.color(ColorRole::OnSurfaceVariant),
                400,
                TextAlign::Center,
            )
            .draw(canvas, empty);
            return;
        }
        for plugin_id in plugins {
            let is_enabled = config.plugins.enabled.iter().any(|p| p == plugin_id);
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
                    is_enabled,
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
                            let (min_v, max_v) = widget_setting_int_bounds(&key);
                            let old = canvas.hits.len();
                            StepperControl::new(min_v, max_v, 1, current.clamp(min_v, max_v)).draw(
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
                        let text_val = format!("{} (read-only)", other);
                        let mut ro_lbl = label(
                            &text_val,
                            12.0,
                            canvas.color(ColorRole::OnSurfaceVariant),
                            400,
                            TextAlign::End,
                        );
                        ro_lbl.ellipsis = true;
                        ro_lbl.draw(
                            canvas,
                            rect(row.x + row.width - 232.0, row.y + 14.0, 220.0, 24.0),
                        );
                    }
                }
            }
            y += 58.0;
        }
    });
}

fn opt_btn_w(label_text: &str, has_icon: bool) -> f32 {
    let text_w = label_text.chars().count() as f32 * 8.4;
    let pad = if has_icon { 54.0 } else { 32.0 };
    (text_w + pad)
        .ceil()
        .max(if has_icon { 92.0 } else { 62.0 })
}

fn opt_pill_w(text: &str, max_w: f32) -> f32 {
    (text.chars().count() as f32 * 6.8 + 20.0).clamp(64.0, max_w.max(64.0))
}

fn opt_flow_rows(widths: &[f32], inner_w: f32, gap: f32) -> usize {
    if widths.is_empty() {
        return 0;
    }
    let mut rows = 1usize;
    let mut x = 0.0f32;
    for &w in widths {
        let clamped = w.min(inner_w);
        if x > 0.0 && x + clamped > inner_w {
            rows += 1;
            x = clamped + gap;
        } else {
            x += clamped + gap;
        }
    }
    rows
}

fn optimizer_mirror_pills(m: &MirrorOptimizerView) -> Vec<String> {
    let pd_pill = match m.recommended_pd {
        Some(rec) if rec != m.parallel_downloads && m.parallel_downloads > 0 => {
            if m.recommended_pd_heuristic {
                format!("ParallelDownloads: {} (est {})", m.parallel_downloads, rec)
            } else {
                format!("ParallelDownloads: {} -> {}", m.parallel_downloads, rec)
            }
        }
        _ => format!("ParallelDownloads: {}", m.parallel_downloads.max(1)),
    };
    let mut pills = vec![
        pd_pill,
        format!("Groups: {}", m.groups.len()),
        format!("Backups: {}", m.backup_count),
    ];
    if !m.last_scan_summary.is_empty() {
        pills.push(m.last_scan_summary.clone());
    }
    pills
}

fn optimizer_mirror_actions(
    m: &MirrorOptimizerView,
) -> Vec<(&'static str, String, Option<&'static str>, ButtonVariant)> {
    let fast_variant = if m.staged_writes == 0 {
        ButtonVariant::Primary
    } else {
        ButtonVariant::Tonal
    };
    let mut actions: Vec<(&'static str, String, Option<&'static str>, ButtonVariant)> = vec![
        (
            "opt:mirror:fast",
            "Fast Scan".to_owned(),
            Some("download"),
            fast_variant,
        ),
        (
            "opt:mirror:deep",
            "Deep Scan".to_owned(),
            Some("gauge"),
            ButtonVariant::Tonal,
        ),
        (
            "opt:mirror:bench",
            "Bench + PD".to_owned(),
            Some("rocket"),
            ButtonVariant::Tonal,
        ),
    ];
    if m.staged_writes > 0 {
        actions.push((
            "opt:mirror:apply",
            format!("Apply ({})", m.staged_writes),
            Some("check"),
            ButtonVariant::Primary,
        ));
    }
    if m.has_rollback {
        actions.push((
            "opt:mirror:rollback",
            if m.confirm_rollback {
                "Confirm Rollback".to_owned()
            } else {
                "Rollback".to_owned()
            },
            Some("refresh"),
            if m.confirm_rollback {
                ButtonVariant::Danger
            } else {
                ButtonVariant::Tonal
            },
        ));
    }
    actions
}

fn optimizer_mirror_leader_texts(m: &MirrorOptimizerView) -> Vec<String> {
    m.leaders
        .iter()
        .take(3)
        .map(|l| format!("{}  {:.0} Mbps  {:.0}ms", l.host, l.mbps, l.ttfb_ms))
        .collect()
}

fn optimizer_mirror_card_height(m: &MirrorOptimizerView, width: f32) -> f32 {
    let inner_w = (width - 32.0).max(200.0);
    let mut h = 48.0;

    let pills = optimizer_mirror_pills(m);
    let pill_ws: Vec<f32> = pills.iter().map(|p| opt_pill_w(p, inner_w)).collect();
    let pill_rows = opt_flow_rows(&pill_ws, inner_w, 6.0).max(1);
    h += pill_rows as f32 * 30.0 + 4.0;

    if !m.bench_summary.is_empty() && !m.running {
        h += 32.0;
    }
    if !m.active_timers.is_empty() {
        h += 34.0;
    }
    if m.error_message.is_some() || m.status_message.is_some() {
        h += 38.0;
    }

    if m.running {
        h += 42.0;
        let leader_texts = optimizer_mirror_leader_texts(m);
        let leader_ws: Vec<f32> = leader_texts
            .iter()
            .map(|l| opt_pill_w(l, (inner_w - 24.0).max(120.0)))
            .collect();
        let leader_rows = opt_flow_rows(&leader_ws, (inner_w - 24.0).max(120.0), 6.0);
        h += 60.0
            + if leader_rows > 0 {
                leader_rows as f32 * 30.0 + 4.0
            } else {
                0.0
            };
    } else if m.active_running {
        h += 40.0;
    } else {
        let actions = optimizer_mirror_actions(m);
        let btn_ws: Vec<f32> = actions
            .iter()
            .map(|(_, lbl, icon, _)| opt_btn_w(lbl, icon.is_some()))
            .collect();
        let act_rows = opt_flow_rows(&btn_ws, inner_w, 8.0).max(1);
        h += act_rows as f32 * 40.0 + 8.0;
    }

    if m.groups.is_empty() {
        h += 38.0;
    } else {
        for g in &m.groups {
            h += 40.0 + (g.ranked.len().min(5) as f32) * 26.0 + 8.0;
        }
    }
    h + 10.0
}

fn optimizer_tune_card_height(t: &TuneOptimizerView, width: f32) -> f32 {
    let inner_w = (width - 32.0).max(200.0);
    let stacked = inner_w < 460.0;
    let cal_row_h = if stacked { 66.0 } else { 44.0 };
    let mut h = 48.0 + 3.0 * 28.0 + 12.0 + 3.0 * cal_row_h;
    if !t.planned_files.is_empty() || !t.remove_files.is_empty() {
        h += 30.0;
    }
    if t.wifi_note.as_deref().is_some_and(|s| !s.is_empty()) {
        h += 28.0;
    }
    if t.override_warning.as_deref().is_some_and(|s| !s.is_empty()) {
        h += 34.0;
    }
    if t.error_message.is_some() || t.status_message.is_some() {
        h += 38.0;
    }
    let apply_lbl = if t.running {
        format!("{}...", t.running_label)
    } else if t.applied {
        "Re-apply Tuning".to_owned()
    } else {
        "Apply Tuning".to_owned()
    };
    let mut act_ws = vec![opt_btn_w(&apply_lbl, true)];
    if t.applied || t.has_managed_files {
        let rb_lbl = if t.confirm_rollback {
            "Confirm Rollback"
        } else {
            "Rollback"
        };
        act_ws.push(opt_btn_w(rb_lbl, true));
    }
    let act_rows = opt_flow_rows(&act_ws, inner_w, 8.0).max(1);
    h += act_rows as f32 * 40.0 + 4.0;
    h + 10.0
}

fn optimizer_content_extent(opt: Option<&OptimizerView>, width: f32) -> f32 {
    let fallback = OptimizerView::default();
    let view = opt.unwrap_or(&fallback);
    let mh = optimizer_mirror_card_height(&view.mirror, width);
    let th = optimizer_tune_card_height(&view.tune, width);
    (16.0 + mh + 14.0 + th + 16.0).max(64.0)
}

fn draw_opt_pill(
    canvas: &mut ControlCanvas<'_>,
    area: Rect,
    text: &str,
    bg_role: ColorRole,
    fg_role: ColorRole,
    radius: f32,
) {
    canvas.frame(area, Radii::uniform(radius), canvas.color(bg_role), None);
    let mut lbl = label(text, 11.5, canvas.color(fg_role), 600, TextAlign::Center);
    lbl.ellipsis = true;
    lbl.draw(
        canvas,
        rect(
            area.x + 8.0,
            area.y,
            (area.width - 16.0).max(16.0),
            area.height,
        ),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_tune_stepper_row(
    canvas: &mut ControlCanvas<'_>,
    state: &SettingsParity<'_>,
    m3: bool,
    step_r: f32,
    cx: f32,
    cy: f32,
    inner_w: f32,
    stacked: bool,
    title: &str,
    value_text: &str,
    is_auto: bool,
    dec_id: &str,
    inc_id: &str,
    auto_id: &str,
) {
    let auto_w = 66.0;
    let step_w = 34.0;
    let ctrl_w = if stacked {
        inner_w
    } else {
        304.0f32.min((inner_w - 136.0).max(220.0))
    };
    let (ctrl_x, ctrl_y) = if stacked {
        label(
            title,
            13.0,
            canvas.color(ColorRole::OnSurface),
            600,
            TextAlign::Start,
        )
        .draw(canvas, rect(cx, cy, inner_w, 22.0));
        (cx, cy + 26.0)
    } else {
        let lbl_w = (inner_w - ctrl_w - 12.0).max(80.0);
        let mut tl = label(
            title,
            13.5,
            canvas.color(ColorRole::OnSurface),
            600,
            TextAlign::Start,
        );
        tl.ellipsis = true;
        tl.draw(canvas, rect(cx, cy, lbl_w, 34.0));
        (cx + inner_w - ctrl_w, cy + 2.0)
    };

    button(
        canvas,
        rect(ctrl_x, ctrl_y, step_w, 30.0),
        Button {
            leading: Some("minus"),
            glyph_size: Some(13.0),
            radii: Some(Radii::uniform(step_r)),
            border: m3.then_some(false),
            state: state.control_state(dec_id),
            ..Button::new(dec_id, "", ButtonVariant::Tonal)
        },
    );
    let val_x = ctrl_x + step_w + 6.0;
    let val_w = (ctrl_w - step_w * 2.0 - auto_w - 20.0).max(56.0);
    let mut vl = label(
        value_text,
        12.0,
        canvas.color(ColorRole::OnSurface),
        600,
        TextAlign::Center,
    );
    vl.ellipsis = true;
    vl.draw(canvas, rect(val_x, ctrl_y, val_w, 30.0));

    button(
        canvas,
        rect(
            ctrl_x + ctrl_w - auto_w - step_w - 8.0,
            ctrl_y,
            step_w,
            30.0,
        ),
        Button {
            leading: Some("plus"),
            glyph_size: Some(13.0),
            radii: Some(Radii::uniform(step_r)),
            border: m3.then_some(false),
            state: state.control_state(inc_id),
            ..Button::new(inc_id, "", ButtonVariant::Tonal)
        },
    );
    button(
        canvas,
        rect(ctrl_x + ctrl_w - auto_w, ctrl_y, auto_w, 30.0),
        Button {
            radii: Some(Radii::uniform(step_r)),
            border: m3.then_some(false),
            state: state.control_state(auto_id),
            ..Button::new(
                auto_id,
                "Auto",
                if is_auto {
                    ButtonVariant::TabActive
                } else {
                    ButtonVariant::Tonal
                },
            )
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_optimizer_tab(
    canvas: &mut ControlCanvas<'_>,
    config: &Config,
    state: &SettingsParity<'_>,
    opt: Option<&OptimizerView>,
    viewport: Rect,
    offset: f32,
    card_r: f32,
    divider_col: ColorF,
) {
    let fallback = OptimizerView::default();
    let view = opt.unwrap_or(&fallback);
    let m = &view.mirror;
    let t = &view.tune;
    let m3 = is_m3_expressive(canvas.theme);
    let pill_r = if m3 { 14.0 } else { scaled_r(config, 8.0) };
    let btn_r = if m3 { 17.0 } else { scaled_r(config, 8.0) };
    let step_r = if m3 { 15.0 } else { scaled_r(config, 8.0) };
    let badge_r = if m3 { 12.0 } else { scaled_r(config, 6.0) };
    let small_badge_r = if m3 { 11.0 } else { scaled_r(config, 6.0) };
    let prog_r = if m3 { 5.0 } else { scaled_r(config, 5.0) };
    let inner_w = (viewport.width - 32.0).max(200.0);

    let mut y = viewport.y + 8.0 - offset;

    let mirror_h = optimizer_mirror_card_height(m, viewport.width);
    let m_card = rect(viewport.x, y, viewport.width, mirror_h);
    if m_card.y + m_card.height > viewport.y && m_card.y < viewport.y + viewport.height {
        card_frame(canvas, m_card, card_r, ColorRole::SurfaceContainerLow);
        let mut cy = m_card.y + 8.0;
        let cx = m_card.x + 16.0;

        let badge_text = if m.running {
            format!("{} {}%", m.running_label, m.progress_pct)
        } else if m.active_running {
            "External scan".to_owned()
        } else if m.loading && !m.loaded {
            "Loading...".to_owned()
        } else if m.staged_writes > 0 {
            format!("{} staged", m.staged_writes)
        } else {
            "Ready".to_owned()
        };
        let badge_w = opt_pill_w(&badge_text, 168.0);
        let tui_w = 62.0;
        let ref_w = 34.0;
        let right_tools_w = badge_w + tui_w + ref_w + 14.0;
        let title_w = (inner_w - right_tools_w - 8.0).max(40.0);
        let mut m_title = label(
            "Mirror Optimizer",
            15.0,
            canvas.color(ColorRole::OnSurface),
            700,
            TextAlign::Start,
        );
        m_title.ellipsis = true;
        m_title.draw(canvas, rect(cx, cy, title_w, 32.0));

        let badge_x = cx + inner_w - right_tools_w;
        let (bg_role, fg_role) = if m.running {
            (ColorRole::PrimaryContainer, ColorRole::OnPrimaryContainer)
        } else if m.staged_writes > 0 || m.active_running {
            (ColorRole::TertiaryContainer, ColorRole::OnTertiaryContainer)
        } else {
            (ColorRole::SurfaceContainerHigh, ColorRole::OnSurfaceVariant)
        };
        draw_opt_pill(
            canvas,
            rect(badge_x, cy + 4.0, badge_w, 24.0),
            &badge_text,
            bg_role,
            fg_role,
            badge_r,
        );
        let tui = Button {
            radii: Some(Radii::uniform(btn_r)),
            border: m3.then_some(false),
            state: state.control_state("opt:mirror:tui"),
            ..Button::new("opt:mirror:tui", "TUI", ButtonVariant::Tonal)
        };
        let text_width = Button {
            padding_x: Some(0.0),
            ..tui
        }
        .measure(canvas)
        .width;
        let padding = ((tui_w - text_width) * 0.5).clamp(
            0.0,
            canvas.theme.px(kaze_ui::kit_controls::tokens::SPACE_MD),
        );
        button(
            canvas,
            rect(badge_x + badge_w + 7.0, cy, tui_w, 32.0),
            Button {
                padding_x: Some(padding),
                ..tui
            },
        );
        button(
            canvas,
            rect(badge_x + badge_w + tui_w + 14.0, cy, ref_w, 32.0),
            Button {
                leading: Some("refresh"),
                glyph_size: Some(14.0),
                radii: Some(Radii::uniform(btn_r)),
                border: m3.then_some(false),
                state: ControlState {
                    disabled: m.running,
                    ..state.control_state("opt:mirror:refresh")
                },
                ..Button::new("opt:mirror:refresh", "", ButtonVariant::Tonal)
            },
        );
        cy += 40.0;

        let pills = optimizer_mirror_pills(m);
        let mut px = cx;
        let mut py = cy;
        for text in &pills {
            let pw = opt_pill_w(text, inner_w);
            if px > cx && px + pw > cx + inner_w {
                px = cx;
                py += 30.0;
            }
            draw_opt_pill(
                canvas,
                rect(px, py + 2.0, pw, 24.0),
                text,
                ColorRole::SurfaceContainerHigh,
                ColorRole::OnSurfaceVariant,
                badge_r,
            );
            px += pw + 6.0;
        }
        cy = py + 34.0;

        if !m.bench_summary.is_empty() && !m.running {
            let banner = rect(cx, cy, inner_w, 26.0);
            canvas.frame(
                banner,
                Radii::uniform(pill_r),
                canvas.color(ColorRole::PrimaryContainer),
                None,
            );
            let mut bl = label(
                &m.bench_summary,
                11.5,
                canvas.color(ColorRole::OnPrimaryContainer),
                600,
                TextAlign::Start,
            );
            bl.ellipsis = true;
            bl.draw(
                canvas,
                rect(banner.x + 10.0, banner.y, inner_w - 20.0, 26.0),
            );
            cy += 32.0;
        }

        if !m.active_timers.is_empty() {
            let warn_txt = format!(
                "Active timers may overwrite mirrorlists: {}",
                m.active_timers.join(", ")
            );
            let banner = rect(cx, cy, inner_w, 28.0);
            canvas.frame(
                banner,
                Radii::uniform(pill_r),
                canvas.color(ColorRole::TertiaryContainer),
                None,
            );
            let mut wl = label(
                &warn_txt,
                11.5,
                canvas.color(ColorRole::OnTertiaryContainer),
                600,
                TextAlign::Start,
            );
            wl.ellipsis = true;
            wl.draw(
                canvas,
                rect(banner.x + 10.0, banner.y, inner_w - 20.0, 28.0),
            );
            cy += 34.0;
        }

        if let Some(err) = m.error_message.as_deref().filter(|s| !s.is_empty()) {
            let banner = rect(cx, cy, inner_w, 32.0);
            canvas.frame(
                banner,
                Radii::uniform(pill_r),
                canvas.color(ColorRole::ErrorContainer),
                None,
            );
            let mut el = label(
                err,
                12.0,
                canvas.color(ColorRole::OnErrorContainer),
                600,
                TextAlign::Start,
            );
            el.ellipsis = true;
            el.draw(
                canvas,
                rect(banner.x + 10.0, banner.y, inner_w - 20.0, 32.0),
            );
            cy += 38.0;
        } else if let Some(msg) = m.status_message.as_deref().filter(|s| !s.is_empty()) {
            let banner = rect(cx, cy, inner_w, 32.0);
            canvas.frame(
                banner,
                Radii::uniform(pill_r),
                canvas.color(ColorRole::SecondaryContainer),
                None,
            );
            let mut sl = label(
                msg,
                12.0,
                canvas.color(ColorRole::OnSecondaryContainer),
                600,
                TextAlign::Start,
            );
            sl.ellipsis = true;
            sl.draw(
                canvas,
                rect(banner.x + 10.0, banner.y, inner_w - 20.0, 32.0),
            );
            cy += 38.0;
        }

        if m.running {
            let run_x = if m.cancellable {
                let cancel_w = opt_btn_w("Cancel", true);
                button(
                    canvas,
                    rect(cx, cy, cancel_w, 34.0),
                    Button {
                        leading: Some("x"),
                        glyph_size: Some(13.0),
                        radii: Some(Radii::uniform(btn_r)),
                        border: m3.then_some(false),
                        state: state.control_state("opt:mirror:cancel"),
                        ..Button::new("opt:mirror:cancel", "Cancel", ButtonVariant::Danger)
                    },
                );
                cx + cancel_w + 10.0
            } else {
                let pill_w = opt_pill_w("Commit active", 140.0);
                draw_opt_pill(
                    canvas,
                    rect(cx, cy + 5.0, pill_w, 24.0),
                    "Commit active",
                    ColorRole::TertiaryContainer,
                    ColorRole::OnTertiaryContainer,
                    badge_r,
                );
                cx + pill_w + 10.0
            };
            let run_txt = if m.phase.is_empty() {
                format!("{}...", m.running_label)
            } else {
                m.phase.clone()
            };
            let mut rl = label(
                &run_txt,
                12.5,
                canvas.color(ColorRole::OnSurfaceVariant),
                500,
                TextAlign::Start,
            );
            rl.ellipsis = true;
            rl.draw(
                canvas,
                rect(run_x, cy, (cx + inner_w - run_x).max(60.0), 34.0),
            );
            cy += 42.0;

            let leader_texts = optimizer_mirror_leader_texts(m);
            let box_inner_w = (inner_w - 24.0).max(120.0);
            let leader_ws: Vec<f32> = leader_texts
                .iter()
                .map(|l| opt_pill_w(l, box_inner_w))
                .collect();
            let leader_rows = opt_flow_rows(&leader_ws, box_inner_w, 6.0);
            let prog_h = 52.0
                + if leader_rows > 0 {
                    leader_rows as f32 * 30.0 + 4.0
                } else {
                    0.0
                };
            let prog_box = rect(cx, cy, inner_w, prog_h);
            canvas.frame(
                prog_box,
                Radii::uniform(pill_r),
                canvas.color(ColorRole::SurfaceContainerHigh),
                None,
            );

            let pct_f = (m.progress_pct.min(100) as f32) / 100.0;
            let meta = format!("{}%  |  {:.1}s", m.progress_pct.min(100), m.elapsed_secs);
            label(
                "Live benchmark progress",
                11.5,
                canvas.color(ColorRole::OnSurfaceVariant),
                500,
                TextAlign::Start,
            )
            .draw(
                canvas,
                rect(cx + 12.0, cy + 8.0, (box_inner_w - 110.0).max(60.0), 18.0),
            );
            label(
                &meta,
                11.5,
                canvas.color(ColorRole::Primary),
                700,
                TextAlign::End,
            )
            .draw(canvas, rect(cx + inner_w - 122.0, cy + 8.0, 110.0, 18.0));
            let track = rect(cx + 12.0, cy + 32.0, box_inner_w, 10.0);
            canvas.frame(
                track,
                Radii::uniform(prog_r),
                canvas.color(ColorRole::SurfaceContainerHighest),
                None,
            );
            let fill_w = (box_inner_w * pct_f).max(if m.progress_pct > 0 { 10.0 } else { 0.0 });
            if fill_w > 0.0 {
                canvas.frame(
                    rect(track.x, track.y, fill_w.min(box_inner_w), track.height),
                    Radii::uniform(prog_r),
                    canvas.color(ColorRole::Primary),
                    None,
                );
            }

            if !leader_texts.is_empty() {
                let mut lx = cx + 12.0;
                let mut ly = cy + 50.0;
                for lt in &leader_texts {
                    let lw = opt_pill_w(lt, box_inner_w);
                    if lx > cx + 12.0 && lx + lw > cx + 12.0 + box_inner_w {
                        lx = cx + 12.0;
                        ly += 30.0;
                    }
                    draw_opt_pill(
                        canvas,
                        rect(lx, ly, lw, 24.0),
                        lt,
                        ColorRole::PrimaryContainer,
                        ColorRole::OnPrimaryContainer,
                        badge_r,
                    );
                    lx += lw + 6.0;
                }
            }
            cy += prog_h + 8.0;
        } else if m.active_running {
            let banner = rect(cx, cy, inner_w, 32.0);
            canvas.frame(
                banner,
                Radii::uniform(pill_r),
                canvas.color(ColorRole::TertiaryContainer),
                None,
            );
            let mut ext_lbl = label(
                "Another kaze-mirror scan is running externally. Refresh when finished.",
                12.0,
                canvas.color(ColorRole::OnTertiaryContainer),
                600,
                TextAlign::Start,
            );
            ext_lbl.ellipsis = true;
            ext_lbl.draw(
                canvas,
                rect(banner.x + 10.0, banner.y, inner_w - 20.0, 32.0),
            );
            cy += 40.0;
        } else {
            let mut bx = cx;
            let mut by = cy;
            for (hit_id, lbl_txt, icon, variant) in optimizer_mirror_actions(m) {
                let bw = opt_btn_w(&lbl_txt, icon.is_some()).min(inner_w);
                if bx > cx && bx + bw > cx + inner_w {
                    bx = cx;
                    by += 40.0;
                }
                button(
                    canvas,
                    rect(bx, by, bw, 34.0),
                    Button {
                        leading: icon,
                        glyph_size: Some(13.0),
                        radii: Some(Radii::uniform(btn_r)),
                        border: m3.then_some(false),
                        state: state.control_state(hit_id),
                        ..Button::new(hit_id, &lbl_txt, variant)
                    },
                );
                bx += bw + 8.0;
            }
            cy = by + 48.0;
        }

        if m.groups.is_empty() {
            let empty_msg = if m.loading && !m.loaded {
                "Inspecting /etc/pacman.conf mirrorlists..."
            } else {
                "No managed Arch/CachyOS mirrorlists found in /etc/pacman.conf."
            };
            label(
                empty_msg,
                12.5,
                canvas.color(ColorRole::OnSurfaceVariant),
                400,
                TextAlign::Start,
            )
            .draw(canvas, rect(cx, cy + 4.0, inner_w, 28.0));
        } else {
            for grp in &m.groups {
                canvas.rect(rect(cx, cy, inner_w, 1.0), 0.0, divider_col);
                cy += 8.0;
                let status_pill = if m.running {
                    if !grp.live_detail.is_empty() {
                        (
                            grp.live_detail.clone(),
                            if grp.live_state == "done" {
                                ColorRole::SecondaryContainer
                            } else {
                                ColorRole::PrimaryContainer
                            },
                            if grp.live_state == "done" {
                                ColorRole::OnSecondaryContainer
                            } else {
                                ColorRole::OnPrimaryContainer
                            },
                        )
                    } else {
                        (
                            "Pending".to_owned(),
                            ColorRole::SurfaceContainerHigh,
                            ColorRole::OnSurfaceVariant,
                        )
                    }
                } else if grp.urgent {
                    (
                        "URGENT".to_owned(),
                        ColorRole::ErrorContainer,
                        ColorRole::OnErrorContainer,
                    )
                } else if grp.changed {
                    let gtxt = grp
                        .gain_pct
                        .map(|g| format!("+{g:.1}%"))
                        .unwrap_or_else(|| "Update".to_owned());
                    (
                        gtxt,
                        ColorRole::PrimaryContainer,
                        ColorRole::OnPrimaryContainer,
                    )
                } else if !grp.ranked.is_empty() {
                    (
                        "Optimal".to_owned(),
                        ColorRole::SecondaryContainer,
                        ColorRole::OnSecondaryContainer,
                    )
                } else if !grp.reason.is_empty() {
                    (
                        "0 healthy".to_owned(),
                        ColorRole::ErrorContainer,
                        ColorRole::OnErrorContainer,
                    )
                } else {
                    (
                        format!("{} active", grp.server_count),
                        ColorRole::SurfaceContainerHigh,
                        ColorRole::OnSurfaceVariant,
                    )
                };
                let sp_w = opt_pill_w(&status_pill.0, 178.0);
                let head_txt = if grp.repos_summary.is_empty() {
                    format!("{}  |  #1 {}", grp.basename, grp.primary_host)
                } else {
                    format!(
                        "{} ({})  |  #1 {}",
                        grp.basename, grp.repos_summary, grp.primary_host
                    )
                };
                let mut hl = label(
                    &head_txt,
                    13.0,
                    canvas.color(ColorRole::OnSurface),
                    600,
                    TextAlign::Start,
                );
                hl.ellipsis = true;
                hl.draw(canvas, rect(cx, cy, (inner_w - sp_w - 8.0).max(80.0), 28.0));
                draw_opt_pill(
                    canvas,
                    rect(cx + inner_w - sp_w, cy + 2.0, sp_w, 22.0),
                    &status_pill.0,
                    status_pill.1,
                    status_pill.2,
                    small_badge_r,
                );
                cy += 32.0;

                for row in grp.ranked.iter().take(5) {
                    let rank_txt = format!("#{}", row.rank);
                    label(
                        &rank_txt,
                        12.0,
                        if row.rank == 1 {
                            canvas.color(ColorRole::Primary)
                        } else {
                            canvas.color(ColorRole::OnSurfaceVariant)
                        },
                        700,
                        TextAlign::Start,
                    )
                    .draw(canvas, rect(cx + 8.0, cy, 26.0, 24.0));

                    let metrics_w = 216.0f32.min(inner_w * 0.52);
                    let host_w = (inner_w - 40.0 - metrics_w).max(80.0);
                    let host_txt = if row.is_current {
                        format!("{}  [current]", row.host)
                    } else if row.burst_throttled {
                        format!("{}  [burst]", row.host)
                    } else {
                        row.host.clone()
                    };
                    let mut hrl = label(
                        &host_txt,
                        12.0,
                        canvas.color(ColorRole::OnSurface),
                        if row.rank == 1 { 600 } else { 400 },
                        TextAlign::Start,
                    );
                    hrl.ellipsis = true;
                    hrl.draw(canvas, rect(cx + 34.0, cy, host_w, 24.0));

                    let streams = grp.multi_streams.max(2);
                    let met_txt = match row.b4_mbps {
                        Some(b4) if b4 > 0.1 => {
                            format!(
                                "{:.1} Mbps  ({}x {:.0})  {:.0}ms",
                                row.b_eff_mbps, streams, b4, row.ttfb_ms
                            )
                        }
                        _ => format!("{:.1} Mbps  |  {:.0}ms", row.b_eff_mbps, row.ttfb_ms),
                    };
                    let mut ml = label(
                        &met_txt,
                        11.5,
                        canvas.color(ColorRole::OnSurfaceVariant),
                        500,
                        TextAlign::End,
                    );
                    ml.ellipsis = true;
                    ml.draw(canvas, rect(cx + inner_w - metrics_w, cy, metrics_w, 24.0));
                    cy += 26.0;
                }
                cy += 8.0;
            }
        }
    }

    y += mirror_h + 14.0;

    let tune_h = optimizer_tune_card_height(t, viewport.width);
    let t_card = rect(viewport.x, y, viewport.width, tune_h);
    if t_card.y + t_card.height > viewport.y && t_card.y < viewport.y + viewport.height {
        card_frame(canvas, t_card, card_r, ColorRole::SurfaceContainerLow);
        let mut cy = t_card.y + 8.0;
        let cx = t_card.x + 16.0;

        let t_badge = if t.running {
            format!("{}...", t.running_label)
        } else if t.loading && !t.loaded {
            "Loading...".to_owned()
        } else if t.effective_status == "overridden" {
            "Overridden".to_owned()
        } else if t.effective_status == "partial" {
            "Partial".to_owned()
        } else if t.applied {
            "Applied".to_owned()
        } else {
            "Not Applied".to_owned()
        };
        let tb_w = opt_pill_w(&t_badge, 148.0);
        let ref_w = 34.0;
        let right_w = tb_w + ref_w + 8.0;
        let title_w = (inner_w - right_w - 8.0).max(40.0);
        let mut t_title = label(
            "System & Network Optimizer",
            15.0,
            canvas.color(ColorRole::OnSurface),
            700,
            TextAlign::Start,
        );
        t_title.ellipsis = true;
        t_title.draw(canvas, rect(cx, cy, title_w, 32.0));
        let (tbg, tfg) = if t.effective_status == "overridden" || t.effective_status == "partial" {
            (ColorRole::TertiaryContainer, ColorRole::OnTertiaryContainer)
        } else if t.applied {
            (ColorRole::PrimaryContainer, ColorRole::OnPrimaryContainer)
        } else {
            (ColorRole::SurfaceContainerHigh, ColorRole::OnSurfaceVariant)
        };
        draw_opt_pill(
            canvas,
            rect(cx + inner_w - right_w, cy + 4.0, tb_w, 24.0),
            &t_badge,
            tbg,
            tfg,
            badge_r,
        );
        button(
            canvas,
            rect(cx + inner_w - ref_w, cy, ref_w, 32.0),
            Button {
                leading: Some("refresh"),
                glyph_size: Some(14.0),
                radii: Some(Radii::uniform(btn_r)),
                border: m3.then_some(false),
                state: state.control_state("opt:tune:refresh"),
                ..Button::new("opt:tune:refresh", "", ButtonVariant::Tonal)
            },
        );
        cy += 40.0;

        let summaries = [
            (
                "Hardware",
                if t.hardware_summary.is_empty() {
                    "Detecting CPU, RAM, and zram..."
                } else {
                    t.hardware_summary.as_str()
                },
            ),
            (
                "Network",
                if t.network_summary.is_empty() {
                    "Detecting link speed, BDP, and TCP buffers..."
                } else {
                    t.network_summary.as_str()
                },
            ),
            (
                "Storage",
                if t.storage_summary.is_empty() {
                    "Detecting block devices and I/O schedulers..."
                } else {
                    t.storage_summary.as_str()
                },
            ),
        ];
        for (k, v) in summaries {
            label(
                k,
                12.5,
                canvas.color(ColorRole::OnSurfaceVariant),
                600,
                TextAlign::Start,
            )
            .draw(canvas, rect(cx, cy, 82.0, 24.0));
            let mut vl = label(
                v,
                12.5,
                canvas.color(ColorRole::OnSurface),
                400,
                TextAlign::Start,
            );
            vl.ellipsis = true;
            vl.draw(
                canvas,
                rect(cx + 88.0, cy, (inner_w - 88.0).max(80.0), 24.0),
            );
            cy += 28.0;
        }

        canvas.rect(rect(cx, cy + 3.0, inner_w, 1.0), 0.0, divider_col);
        cy += 12.0;

        let stacked = inner_w < 460.0;
        let cal_row_h = if stacked { 66.0 } else { 44.0 };

        let bw_txt = match t.bw_override_mbps {
            Some(v) => format!("{v} Mbps"),
            None if t.detected_bw_mbps > 0 => format!("Auto ({} Mbps)", t.detected_bw_mbps),
            None => "Auto".to_owned(),
        };
        draw_tune_stepper_row(
            canvas,
            state,
            m3,
            step_r,
            cx,
            cy,
            inner_w,
            stacked,
            "Bandwidth Target",
            &bw_txt,
            t.bw_override_mbps.is_none(),
            "opt:tune:bw-dec",
            "opt:tune:bw-inc",
            "opt:tune:bw-auto",
        );
        cy += cal_row_h;

        let rtt_txt = match t.rtt_override_ms {
            Some(v) => format!("{v} ms"),
            None if t.effective_rtt_ms > 0 => format!("Auto ({} ms)", t.effective_rtt_ms),
            None => "Auto".to_owned(),
        };
        draw_tune_stepper_row(
            canvas,
            state,
            m3,
            step_r,
            cx,
            cy,
            inner_w,
            stacked,
            "Target RTT",
            &rtt_txt,
            t.rtt_override_ms.is_none(),
            "opt:tune:rtt-dec",
            "opt:tune:rtt-inc",
            "opt:tune:rtt-auto",
        );
        cy += cal_row_h;

        let wifi_ctrl_w = if stacked {
            inner_w
        } else {
            304.0f32.min((inner_w - 136.0).max(220.0))
        };
        let (wx0, wy0) = if stacked {
            label(
                "Wi-Fi Power Save",
                13.0,
                canvas.color(ColorRole::OnSurface),
                600,
                TextAlign::Start,
            )
            .draw(canvas, rect(cx, cy, inner_w, 22.0));
            (cx, cy + 26.0)
        } else {
            let lbl_w = (inner_w - wifi_ctrl_w - 12.0).max(80.0);
            let mut wl = label(
                "Wi-Fi Power Save",
                13.5,
                canvas.color(ColorRole::OnSurface),
                600,
                TextAlign::Start,
            );
            wl.ellipsis = true;
            wl.draw(canvas, rect(cx, cy, lbl_w, 34.0));
            (cx + inner_w - wifi_ctrl_w, cy + 2.0)
        };
        let seg_w = ((wifi_ctrl_w - 12.0) / 3.0).max(58.0);
        let wifi_cur = if t.wifi_powersave.is_empty() {
            "auto"
        } else {
            t.wifi_powersave.as_str()
        };
        for (idx, (key, title)) in [("auto", "Auto"), ("off", "Off"), ("keep", "Keep")]
            .iter()
            .enumerate()
        {
            let hit_id = format!("opt:tune:wifi:{key}");
            button(
                canvas,
                rect(wx0 + idx as f32 * (seg_w + 6.0), wy0, seg_w, 30.0),
                Button {
                    radii: Some(Radii::uniform(step_r)),
                    border: m3.then_some(false),
                    state: state.control_state(&hit_id),
                    ..Button::new(
                        &hit_id,
                        title,
                        if wifi_cur == *key {
                            ButtonVariant::TabActive
                        } else {
                            ButtonVariant::Tonal
                        },
                    )
                },
            );
        }
        cy += cal_row_h;

        if !t.planned_files.is_empty() || !t.remove_files.is_empty() {
            let mut parts: Vec<String> = t.planned_files.iter().map(|f| format!("+ {f}")).collect();
            for rf in &t.remove_files {
                parts.push(format!("- {rf}"));
            }
            let files_txt = format!("Managed drop-ins: {}", parts.join("  "));
            let mut fl = label(
                &files_txt,
                11.5,
                canvas.color(ColorRole::OnSurfaceVariant),
                500,
                TextAlign::Start,
            );
            fl.ellipsis = true;
            fl.draw(canvas, rect(cx, cy, inner_w, 24.0));
            cy += 30.0;
        }

        if let Some(note) = t.wifi_note.as_deref().filter(|s| !s.is_empty()) {
            let mut nl = label(
                note,
                11.5,
                canvas.color(ColorRole::OnSurfaceVariant),
                500,
                TextAlign::Start,
            );
            nl.ellipsis = true;
            nl.draw(canvas, rect(cx, cy, inner_w, 22.0));
            cy += 28.0;
        }

        if let Some(warn) = t.override_warning.as_deref().filter(|s| !s.is_empty()) {
            let banner = rect(cx, cy, inner_w, 28.0);
            canvas.frame(
                banner,
                Radii::uniform(pill_r),
                canvas.color(ColorRole::TertiaryContainer),
                None,
            );
            let mut wl = label(
                warn,
                11.5,
                canvas.color(ColorRole::OnTertiaryContainer),
                600,
                TextAlign::Start,
            );
            wl.ellipsis = true;
            wl.draw(
                canvas,
                rect(banner.x + 10.0, banner.y, inner_w - 20.0, 28.0),
            );
            cy += 34.0;
        }

        if let Some(err) = t.error_message.as_deref().filter(|s| !s.is_empty()) {
            let banner = rect(cx, cy, inner_w, 32.0);
            canvas.frame(
                banner,
                Radii::uniform(pill_r),
                canvas.color(ColorRole::ErrorContainer),
                None,
            );
            let mut el = label(
                err,
                12.0,
                canvas.color(ColorRole::OnErrorContainer),
                600,
                TextAlign::Start,
            );
            el.ellipsis = true;
            el.draw(
                canvas,
                rect(banner.x + 10.0, banner.y, inner_w - 20.0, 32.0),
            );
            cy += 38.0;
        } else if let Some(msg) = t.status_message.as_deref().filter(|s| !s.is_empty()) {
            let banner = rect(cx, cy, inner_w, 32.0);
            canvas.frame(
                banner,
                Radii::uniform(pill_r),
                canvas.color(ColorRole::SecondaryContainer),
                None,
            );
            let mut sl = label(
                msg,
                12.0,
                canvas.color(ColorRole::OnSecondaryContainer),
                600,
                TextAlign::Start,
            );
            sl.ellipsis = true;
            sl.draw(
                canvas,
                rect(banner.x + 10.0, banner.y, inner_w - 20.0, 32.0),
            );
            cy += 38.0;
        }

        let apply_lbl = if t.running {
            format!("{}...", t.running_label)
        } else if t.applied {
            "Re-apply Tuning".to_owned()
        } else {
            "Apply Tuning".to_owned()
        };
        let apply_w = opt_btn_w(&apply_lbl, true).min(inner_w);
        let mut tx = cx;
        let mut ty = cy;
        button(
            canvas,
            rect(tx, ty, apply_w, 34.0),
            Button {
                leading: Some("check"),
                glyph_size: Some(13.0),
                radii: Some(Radii::uniform(btn_r)),
                border: m3.then_some(false),
                state: state.control_state("opt:tune:apply"),
                ..Button::new("opt:tune:apply", &apply_lbl, ButtonVariant::Primary)
            },
        );
        tx += apply_w + 8.0;
        if t.applied || t.has_managed_files {
            let rb_lbl = if t.confirm_rollback {
                "Confirm Rollback"
            } else {
                "Rollback"
            };
            let rb_w = opt_btn_w(rb_lbl, true).min(inner_w);
            if tx + rb_w > cx + inner_w {
                tx = cx;
                ty += 40.0;
            }
            button(
                canvas,
                rect(tx, ty, rb_w, 34.0),
                Button {
                    leading: Some("refresh"),
                    glyph_size: Some(13.0),
                    radii: Some(Radii::uniform(btn_r)),
                    border: m3.then_some(false),
                    state: state.control_state("opt:tune:rollback"),
                    ..Button::new(
                        "opt:tune:rollback",
                        rb_lbl,
                        if t.confirm_rollback {
                            ButtonVariant::Danger
                        } else {
                            ButtonVariant::Tonal
                        },
                    )
                },
            );
        }
    }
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

#[test]
fn setting_titles_reflow_without_shrinking_controls_or_losing_reset() {
    for (path, scale, overridden) in [
        ("hot_corners.bottom_right.action", 1.0, false),
        ("hot_corners.bottom_right.action", 2.5, true),
        ("dock.launcher_custom_image", 1.25, false),
        ("dock.pinned", 2.0, true),
    ] {
        let mut config = Config::default();
        config.accessibility.font_scale = scale;
        let i = DESCRIPTORS
            .iter()
            .position(|d| d.path == path)
            .expect("setting");
        let row = &DESCRIPTORS[i];
        let paths = [path];
        let state = SettingsParity {
            tab: row.tab,
            query: path,
            advanced: Some(true),
            overridden_paths: if overridden { &paths } else { &[] },
            ..SettingsParity::default()
        };
        let (scene, hits) =
            render_settings_parity_sized(&config, &state, &Palette::dark_default(), 640, 480);
        let hit = |id: &str| hits.iter().find(|h| h.id == id).expect("control").rect;
        let control = hit(&format!("setting:{i}"));
        let title = scene
            .paint_scene
            .expect("paint")
            .ops
            .iter()
            .find_map(|op| match op {
                PaintOp::Text { rect, payload, .. } if payload.text == row.title => Some(*rect),
                _ => None,
            })
            .expect("full title");
        assert!(
            title.y + title.height <= control.y,
            "{path}: {title:?} vs {control:?}"
        );
        assert!(control.width >= row_width(row.kind));
        assert_eq!(control.height, 38.);
        if overridden {
            let reset = hit(&format!("reset:{i}"));
            assert!(control.x + control.width <= reset.x);
            assert_eq!(reset.width, 32.);
        }
    }
}

#[test]
fn segmented_settings_keep_complete_options_and_focus_order_across_wrapped_rows() {
    let idx = DESCRIPTORS
        .iter()
        .position(|d| d.path == "theme.source")
        .expect("source");
    let mut config = Config::default();
    for (width, scale) in [(640, 1.0), (640, 2.5), (1080, 1.0)] {
        config.accessibility.font_scale = scale;
        config.theme.source = kaze_config::config_types::PaletteSource::Custom;
        let state = SettingsParity {
            query: "theme.source",
            overridden_paths: &["theme.source"],
            ..SettingsParity::default()
        };
        let targets = settings_focus_targets(
            &config,
            &state,
            &SettingsParityExtras::default(),
            width,
            480,
        );
        let prefix = format!("setting:{idx}:");
        let options: Vec<_> = targets
            .iter()
            .filter(|(hit, _)| hit.id.starts_with(&prefix))
            .collect();
        assert_eq!(options.len(), SOURCE.len());
        let reset = targets
            .iter()
            .find(|(hit, _)| hit.id == format!("reset:{idx}"))
            .expect("reset")
            .0
            .rect;
        for (i, (hit, view)) in options.iter().copied().enumerate() {
            let view = view.expect("content");
            assert_eq!(hit.id, format!("{prefix}{i}"));
            assert!(hit.rect.x >= view.x + 16.0);
            assert!(hit.rect.x + hit.rect.width <= reset.x);
            assert!(hit.rect.width >= segment_width(SOURCE[i].1) - 2.0);
            assert_eq!(hit.rect.height, 38.0);
            if i > 0 {
                let previous = options[i - 1].0.rect;
                assert!(
                    hit.rect.y >= previous.y + previous.height
                        || (hit.rect.y == previous.y && hit.rect.x >= previous.x + previous.width)
                );
            }
        }
        let wraps = options[0].0.rect.y != options[3].0.rect.y;
        assert_eq!(wraps, width == 640);
    }
}

#[test]
fn large_type_keeps_setting_rows_and_header_controls_separate() {
    let mut config = Config::default();
    config.accessibility.font_scale = 2.0;
    let state = SettingsParity {
        tab: 9,
        ..SettingsParity::default()
    };
    let (scene, hits) =
        render_settings_parity_sized(&config, &state, &Palette::dark_default(), 640, 480);
    let render = scene.paint_scene.expect("settings");
    let hit = |id: &str| hits.iter().find(|h| h.id == id).expect("control").rect;
    let time = DESCRIPTORS
        .iter()
        .position(|d| d.title == "Time Format")
        .expect("time");
    let control = hit(&format!("setting:{time}"));
    let text = |name: &str| {
        render
            .ops
            .iter()
            .find_map(|op| match op {
                PaintOp::Text { rect, payload, .. } if payload.text == name => {
                    Some((*rect, payload.font_size))
                }
                _ => None,
            })
            .expect("label")
    };
    let (title, size) = text("Time Format");
    assert_eq!(size, 28.0);
    assert!(
        title.y + title.height <= control.y,
        "{title:?} overlaps {control:?}"
    );
    for (name, toggle) in [("Adv.", "advanced-toggle"), ("Mod.", "overridden-toggle")] {
        let (label, size) = text(name);
        assert_eq!(size, 26.0);
        assert!(hit("search").x + hit("search").width < label.x);
        assert!(label.x + label.width < hit(toggle).x);
    }
}

#[test]
fn large_type_keeps_focus_and_scroll_geometry_aligned() {
    let mut config = Config::default();
    let state = SettingsParity {
        tab: 9,
        ..SettingsParity::default()
    };
    let extras = SettingsParityExtras::default();
    let extent = |cfg: &Config| settings_content_extent(cfg, &state, &extras, 640, 480);
    let normal = extent(&config);
    config.accessibility.font_scale = 2.0;
    assert!(extent(&config) > normal);
    let targets = settings_focus_targets(&config, &state, &extras, 640, 480);
    let (target, view) = targets
        .iter()
        .rev()
        .find(|(hit, _)| hit.id.starts_with("setting:"))
        .expect("setting");
    let view = view.expect("content");
    let offset = (extent(&config) - view.height).max(0.0);
    let scrolled = SettingsParity {
        content_scroll: offset,
        ..state.clone()
    };
    let (_, hits) =
        render_settings_parity_sized(&config, &scrolled, &Palette::dark_default(), 640, 480);
    let hit = hits
        .iter()
        .find(|hit| hit.id == target.id)
        .expect("bottom setting");
    assert_eq!(hit.rect.y, target.rect.y - offset);
    assert_eq!(hit.rect.height, target.rect.height);
}
