use kaze_config::Config;
use kaze_render::core::styles::{ColorF, Radii};
use kaze_render::scene::graph::{TextAlign, TextWrap};
use kaze_render::PaintOp;
use kaze_theme::builtin_palettes::{builtin_palettes, find_builtin_palette};
use kaze_ui::kit_controls::{
    Button, ButtonVariant, ColorSwatchPreview, ControlCanvas, ControlPalette, ControlState,
    Separator, Slider as SliderControl, Stepper as StepperControl, TextInput, TextInputStyle,
    Toggle as ToggleControl, ToggleSize, ValueRange,
};
use kaze_ui::kit_layout::Style;
use kaze_ui::{Axis, ColorRole, Palette, Point, Rect};
use serde_json::Value;

use super::{frame, label, rect, surface, Surface, ORACLE_FONT};

pub const SETTINGS_TABS: [(&str, &str); 12] = [
    ("Appearance", "palette"),
    ("Wallpaper", "wallpaper"),
    ("Bars", "layout-navbar"),
    ("Island", "sparkles"),
    ("Dock", "layout-bottombar"),
    ("Canvas", "layout-board"),
    ("Notifications", "bell"),
    ("Launcher", "search"),
    ("Display", "device-desktop"),
    ("Idle", "lock"),
    ("Services", "stack-2"),
    ("System", "cpu"),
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
const LAYOUT_PRESETS: Choices = &[
    ("island", "Island"),
    ("zentui", "ZenTUI"),
    ("swiss", "Swiss"),
    ("ghost", "Ghost"),
];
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
    ("custom", "Custom"),
];

#[derive(Clone, Copy)]
enum Kind {
    Segmented(Choices),
    Palette,
    Select(Choices),
    Action(&'static str, &'static str),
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
        "kaze.layout_preset",
        "Layout Preset",
        "Switch shell geometry between Island, ZenTUI, Swiss, and Ghost",
        Segmented(LAYOUT_PRESETS)
    ),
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
        Action("Inspect Colors", "color-swatch")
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
        "theme.templates.enable_builtin_templates",
        "Built-In Templates",
        "Apply bundled color templates to supported applications",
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
        Text("Rubik")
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
        4,
        "shell.panel.borders",
        "Panel Borders",
        "Draw an outline around shell panels",
        Toggle
    ),
    row!(
        0,
        4,
        "shell.panel.floating_offset",
        "Floating Offset",
        "Gap between floating panels and screen edge in pixels",
        Stepper(0, 64)
    ),
    row!(
        0,
        5,
        "shell.settings_window_translucent",
        "Translucent Settings Window",
        "Let the backdrop show through the window",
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
        2,
        0,
        "bars.0.enabled",
        "Enable Bar",
        "Show the default bar",
        Toggle
    ),
    row!(
        2,
        0,
        "bars.0.thickness",
        "Bar Thickness",
        "Height or width of the bar in pixels",
        Stepper(24, 96)
    ),
    row!(
        2,
        0,
        "bars.0.margin_edge",
        "Edge Margin",
        "Gap between the bar and screen edge in pixels",
        Stepper(0, 48)
    ),
    row!(
        2,
        0,
        "bars.0.background_opacity",
        "Bar Background Opacity",
        "Opacity of the bar container surface",
        Slider(0.0, 1.0, 0.05)
    ),
    row!(
        2,
        0,
        "bars.0.auto_hide",
        "Auto-Hide Bar",
        "Hide the bar when not in use",
        Toggle
    ),
    row!(
        2,
        0,
        "bars.0.smart_auto_hide",
        "Smart Auto-Hide",
        "Hide the bar only when windows approach the edge",
        Toggle
    ),
    row!(
        2,
        0,
        "bars.0.reserve_space",
        "Reserve Exclusive Zone",
        "Prevent tiled windows from overlapping the bar",
        Toggle
    ),
    row!(
        2,
        0,
        "bars.0.font_scale",
        "Font Scale",
        "Scale text on the default bar",
        Slider(0.5, 3.0, 0.05)
    ),
    row!(
        3,
        0,
        "osd.enabled",
        "On-Screen Display",
        "Show feedback for volume and brightness changes",
        Toggle
    ),
    row!(
        3,
        0,
        "osd.background_opacity",
        "OSD Opacity",
        "Opacity of the OSD overlay",
        Slider(0.0, 1.0, 0.05)
    ),
    row!(
        3,
        0,
        "control_center.width",
        "Control Center Width",
        "Set the width of the control center in pixels",
        Stepper(456, 1600)
    ),
    row!(
        3,
        0,
        "control_center.show_shortcut_labels",
        "Shortcut Labels",
        "Show labels below shortcuts",
        Toggle
    ),
    row!(
        3,
        0,
        "control_center.show_avatar_border",
        "Avatar Border",
        "Draw a border around the profile avatar",
        Toggle
    ),
    row!(
        4,
        0,
        "dock.enabled",
        "Dock",
        "Show the application dock",
        Toggle
    ),
    row!(
        4,
        0,
        "dock.show_running",
        "Show Running Apps",
        "Show running applications even when they are not pinned",
        Toggle
    ),
    row!(
        4,
        0,
        "dock.auto_hide",
        "Auto-Hide Dock",
        "Hide the dock automatically when not hovered",
        Toggle
    ),
    row!(
        5,
        0,
        "desktop_widgets.enabled",
        "Desktop Widgets",
        "Show widgets directly on the desktop canvas",
        Toggle
    ),
    row!(
        5,
        0,
        "shell.screen_corners.enabled",
        "Screen Corners",
        "Draw rounded concave corners around the display edges",
        Toggle
    ),
    row!(
        5,
        0,
        "shell.screen_corners.size",
        "Screen Corner Radius",
        "Corner radius in pixels",
        Stepper(4, 128)
    ),
    row!(
        5,
        0,
        "hot_corners.enabled",
        "Hot Corners",
        "Trigger actions by moving to a screen corner",
        Toggle
    ),
    row!(
        5,
        0,
        "hot_corners.delay_ms",
        "Activation Delay",
        "Wait before triggering a corner action (ms)",
        Stepper(0, 5000)
    ),
    row!(
        5,
        0,
        "hot_corners.top_left.action",
        "Top-Left Corner",
        "Action when pointer enters top-left corner",
        Select(HOT_CORNER_ACTIONS)
    ),
    row!(
        5,
        0,
        "hot_corners.top_right.action",
        "Top-Right Corner",
        "Action when pointer enters top-right corner",
        Select(HOT_CORNER_ACTIONS)
    ),
    row!(
        5,
        0,
        "hot_corners.bottom_left.action",
        "Bottom-Left Corner",
        "Action when pointer enters bottom-left corner",
        Select(HOT_CORNER_ACTIONS)
    ),
    row!(
        5,
        0,
        "hot_corners.bottom_right.action",
        "Bottom-Right Corner",
        "Action when pointer enters bottom-right corner",
        Select(HOT_CORNER_ACTIONS)
    ),
    row!(
        6,
        0,
        "notification.enable_daemon",
        "Notification Daemon",
        "Accept and display desktop notifications",
        Toggle
    ),
    row!(
        6,
        0,
        "notification.show_app_name",
        "Show Application Name",
        "Display the sender in notifications",
        Toggle
    ),
    row!(
        6,
        0,
        "notification.width",
        "Notification Width",
        "Set the width of notification popups in pixels",
        Stepper(240, 1000)
    ),
    row!(
        6,
        0,
        "notification.background_opacity",
        "Background Opacity",
        "Opacity of notification popups",
        Slider(0.0, 1.0, 0.05)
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
        7,
        0,
        "shell.clipboard_enabled",
        "Clipboard History",
        "Record copied text items in shell history",
        Toggle
    ),
    row!(
        7,
        0,
        "shell.clipboard_history_max_entries",
        "Clipboard Max Entries",
        "Maximum items kept in clipboard history",
        Stepper(10, 1000)
    ),
    row!(
        8,
        0,
        "nightlight.enabled",
        "Night Light",
        "Shift display colors to a warmer tone at night",
        Toggle
    ),
    row!(
        8,
        0,
        "nightlight.temperature_day",
        "Day Temperature",
        "Color temperature during daytime (Kelvin)",
        Stepper(2500, 10000)
    ),
    row!(
        8,
        0,
        "nightlight.temperature_night",
        "Night Temperature",
        "Color temperature during nighttime (Kelvin)",
        Stepper(1500, 6500)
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
        9,
        0,
        "lockscreen.enabled",
        "Lock Screen",
        "Protect your desktop when the session is locked",
        Toggle
    ),
    row!(
        9,
        0,
        "lockscreen.lock_before_suspend",
        "Lock Before Suspend",
        "Lock the screen automatically before system sleep",
        Toggle
    ),
    row!(
        9,
        0,
        "shell.session.grid",
        "Session Grid",
        "Use a fixed number of columns for session actions",
        Toggle
    ),
    row!(
        9,
        0,
        "shell.session.grid_columns",
        "Session Columns",
        "Number of action cards per row",
        Stepper(1, 12)
    ),
    row!(
        9,
        0,
        "shell.session.show_shortcuts",
        "Session Shortcuts",
        "Show shortcut keycaps on action cards",
        Toggle
    ),
    row!(
        10,
        0,
        "shell.polkit_agent",
        "Authentication Agent",
        "Handle system authentication requests in the shell",
        Toggle
    ),
    row!(
        10,
        0,
        "calendar.enabled",
        "Calendar",
        "Enable the calendar service",
        Toggle
    ),
    row!(
        10,
        0,
        "plugins.auto_update",
        "Auto-Update Plugins",
        "Check or update installed plugins automatically",
        Segmented(PLUGIN_AUTO_UPDATE)
    ),
    row!(
        10,
        0,
        "",
        "Plugin Store",
        "Browse available shell plugins",
        Action("Open Store", "puzzle")
    ),
    row!(
        10,
        0,
        "",
        "Hooks",
        "Manage commands that run in response to shell events",
        Action("Manage Hooks", "link")
    ),
    row!(
        11,
        0,
        "shell.time_format",
        "Time Format",
        "Format string used for the clock",
        Text("{:%H:%M}")
    ),
    row!(
        11,
        0,
        "shell.readline_shortcuts",
        "Readline Shortcuts",
        "Use readline-style editing keys in text inputs",
        Toggle
    ),
    row!(
        11,
        0,
        "shell.offline_mode",
        "Offline Mode",
        "Stop shell services from making external network requests",
        Toggle
    ),
    row!(
        11,
        0,
        "shell.telemetry_enabled",
        "Telemetry",
        "Allow anonymous usage telemetry",
        Toggle
    ),
    row!(
        11,
        0,
        "shell.external_ip_enabled",
        "External IP Lookup",
        "Allow external IP resolution for network widgets",
        Toggle
    ),
    row!(
        11,
        0,
        "shell.screen_time_enabled",
        "Screen Time Tracking",
        "Record active window usage locally",
        Toggle
    ),
    row!(
        11,
        0,
        "shell.show_location",
        "Show Location",
        "Display the configured location where applicable",
        Toggle
    ),
    row!(
        11,
        0,
        "shell.setup_wizard_enabled",
        "Setup Wizard",
        "Show the welcome setup wizard on startup",
        Toggle
    ),
];

#[derive(Clone, Debug, Default)]
pub struct SettingsParity<'a> {
    pub tab: usize,
    pub active_subtab: usize,
    pub layout_preset: kaze_ui::LayoutPreset,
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

pub fn setting_stepper_bounds(path: &str) -> Option<(i64, i64)> {
    DESCRIPTORS.iter().find_map(|descriptor| {
        if descriptor.path == path {
            match descriptor.kind {
                Stepper(min, max) => Some((min, max)),
                _ => None,
            }
        } else {
            None
        }
    })
}

fn get_value<'a>(config: &'a Value, path: &str) -> &'a Value {
    path.split('.')
        .try_fold(config, |root, key| {
            root.get(key)
                .or_else(|| key.parse::<usize>().ok().and_then(|idx| root.get(idx)))
        })
        .unwrap_or(&Value::Null)
}

fn input(
    canvas: &mut ControlCanvas<'_>,
    id: &str,
    area: Rect,
    value: &str,
    placeholder: &str,
    state: ControlState,
    clear: bool,
) {
    let mut input = TextInput::new(value);
    input.placeholder = placeholder.to_owned();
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
        0,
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
        Action(text, _) => 56.0 + text.len() as f32 * 8.0,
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

fn draw_row(
    canvas: &mut ControlCanvas<'_>,
    state: &SettingsParity<'_>,
    config: &Value,
    i: usize,
    desc: &Descriptor,
    area: Rect,
) {
    use ColorRole::*;
    let id = format!("setting:{i}");
    let control_state = state.control_state(&id);
    let value = get_value(config, desc.path);
    let text = if desc.path == "kaze.layout_preset" {
        state.layout_preset.as_str()
    } else {
        value.as_str().unwrap_or_default()
    };
    let width = row_width(desc.kind);
    let right = area.x + area.width - width;
    let control = rect(
        right,
        area.y + ((area.height - 38.0) / 2.0).floor(),
        width,
        38.0,
    );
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
        Action(text, glyph) => button(
            canvas,
            control,
            Button {
                leading: Some(glyph),
                glyph_size: Some(14.0),
                state: control_state,
                ..Button::new(&id, text, ButtonVariant::Tonal)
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
        ),
    }
}

fn scrollbar(canvas: &mut ControlCanvas<'_>, id: &str, area: Rect, extent: f32, offset: f32) {
    if extent <= area.height {
        return;
    }
    let height = (area.height * area.height / extent).max(24.0);
    let y = area.y + (area.height - height) * offset / (extent - area.height);
    let radius = area.width * 0.5;
    canvas.rect(
        area,
        radius,
        canvas
            .color(ColorRole::OutlineVariant)
            .multiply_alpha(Style::DISABLED_OUTLINE_ALPHA),
    );
    canvas.rect(
        rect(area.x, y, area.width, height),
        radius,
        canvas
            .color(ColorRole::OnSurfaceVariant)
            .multiply_alpha(0.5),
    );
    canvas.hit(
        id,
        rect(area.x - 4.0, area.y, area.width + 8.0, area.height),
        ControlState::default(),
    );
}

fn sidebar(canvas: &mut ControlCanvas<'_>, state: &SettingsParity<'_>, tab: usize, height: f32) {
    let bounds = rect(16.0, 110.0, 200.0, (height - 126.0).max(200.0));
    let extent = SETTINGS_TABS.len() as f32 * 34.0 + 12.0;
    let offset = state
        .sidebar_scroll
        .clamp(0.0, (extent - bounds.height).max(0.0));
    canvas.clipped(bounds, 0.0, |canvas| {
        for (index, (title, icon)) in SETTINGS_TABS.iter().enumerate() {
            let area = rect(22.0, 116.0 + index as f32 * 34.0 - offset, 177.0, 32.0);
            let id = format!("tab:{index}");
            let selected = index == tab && state.query.trim().is_empty();
            let ctrl = state.control_state(&id);
            canvas.kds_list_row(
                area,
                6.0,
                selected,
                !selected && (ctrl.hovered || ctrl.pressed),
            );
            let icon_color = canvas.color(if selected {
                ColorRole::Primary
            } else {
                ColorRole::OnSurfaceVariant
            });
            let text_color = canvas.color(if selected {
                ColorRole::Primary
            } else {
                ColorRole::OnSurface
            });
            canvas.glyph(
                rect(area.x + 12.0, area.y, 18.0, area.height),
                icon,
                18.0,
                icon_color,
            );
            label(
                title,
                13.0,
                text_color,
                if selected { 700 } else { 600 },
                TextAlign::Start,
            )
            .draw(
                canvas,
                rect(area.x + 36.0, area.y, area.width - 44.0, area.height),
            );
            canvas.hit(&id, area, ctrl);
        }
    });
    scrollbar(
        canvas,
        "sidebar-scroll",
        rect(213.0, bounds.y, 3.0, bounds.height),
        extent,
        offset,
    );
}

fn header(
    canvas: &mut ControlCanvas<'_>,
    state: &SettingsParity<'_>,
    config: &Config,
    advanced: bool,
    width: f32,
) {
    let on = canvas.color(ColorRole::OnSurface);
    let muted = canvas.color(ColorRole::OnSurfaceVariant);
    label("Settings", 16.0, on, 700, TextAlign::Start).draw(canvas, rect(16.0, 16.0, 160.0, 32.0));
    button(
        canvas,
        rect(width - 88.0, 16.0, 32.0, 32.0),
        Button {
            leading: Some("dots-vertical"),
            glyph_size: Some(14.0),
            state: state.control_state("menu"),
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
        "External network requests are disabled. Turn off Offline Mode in the System section.",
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
    let width = surface_w.max(640);
    let height = surface_h.max(480);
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
    let mut groups = vec![
        Vec::new();
        if tab == 0 && query.is_empty() {
            APPEARANCE.len()
        } else {
            1
        }
    ];
    let source = get_value(&value, "theme.source").as_str();
    for (index, desc) in DESCRIPTORS.iter().enumerate() {
        if (!advanced && desc.advanced)
            || (state.overridden_only && !state.overridden_paths.contains(&desc.path))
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
    let offline = config.shell.offline_mode && tab == 0 && query.is_empty();
    let subtabs = tab == 0 && query.is_empty();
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
    let extent =
        24.0 + banner_space + (0..heads.len()).map(|i| block_height(i) + 8.0).sum::<f32>() - 8.0;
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
        canvas.kds_surface_frame(rect(0.0, 0.0, w, h), 12.0, base, true);
        header(canvas, state, config, advanced, w);
        sidebar(canvas, state, tab, h);
        Separator::new(Axis::Vertical)
            .draw(canvas, rect(228.0, 110.0, 1.0, (h - 126.0).max(200.0)));
        let primary = canvas.color(ColorRole::Primary);
        let (title, icon) = if query.is_empty() {
            SETTINGS_TABS[tab]
        } else {
            ("Search Results", "search")
        };
        canvas.glyph(rect(257.0, 117.0, 20.0, 36.0), icon, 20.0, primary);
        label(title, 20.0, primary, 700, TextAlign::Start)
            .draw(canvas, rect(285.0, 117.0, (w - 430.0).max(200.0), 36.0));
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
                label(title, 12.0, paint.content, 400, TextAlign::Center).draw(canvas, area);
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
                if area.y + area.height > viewport.y && area.y < viewport.y + viewport.height {
                    if canvas.theme.card_borders {
                        frame(canvas, area, 12.0, ColorRole::SurfaceContainerLow);
                    } else {
                        canvas.rect(area, 12.0, canvas.color(ColorRole::SurfaceContainerLow));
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
                            if row_y + h > viewport.y && row_y < viewport.y + viewport.height {
                                draw_row(
                                    canvas,
                                    state,
                                    &value,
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
        scrollbar(
            canvas,
            "content-scroll",
            rect(w - 19.0, viewport.y, 3.0, viewport.height - 8.0),
            extent - 8.0,
            offset,
        );
    })
}
