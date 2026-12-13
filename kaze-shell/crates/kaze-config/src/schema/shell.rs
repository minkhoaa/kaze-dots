use toml::Value;

use super::config_fields::{absolute_path, chord, lockscreen_chord, string_at};
use super::ranges::*;
use super::{Diagnostics, Field, Range};

const CLIPBOARD_AUTO_PASTE: &[&str] = &["off", "auto", "ctrl_v", "ctrl_shift_v", "shift_insert"];
const PANEL_PLACEMENTS: &[&str] = &["attached", "floating"];

const ANIMATION: &[Field] = &[
    Field::bool("enabled"),
    Field::float("speed").ranged(ANIMATION_SPEED),
];

const SHADOW: &[Field] = &[
    Field::choices(
        "direction",
        &[
            "center",
            "down",
            "up",
            "left",
            "right",
            "down_left",
            "down_right",
            "up_left",
            "up_right",
        ],
    ),
    Field::float("alpha").ranged(UNIT),
];

const PANEL: &[Field] = &[
    Field::choices("transparency_mode", &["solid", "soft", "glass"]),
    Field::bool("borders"),
    Field::color("border_color", false),
    Field::float("border_width").ranged(PANEL_BORDER_WIDTH),
    Field::bool("shadow"),
    Field::bool("list_item_background"),
    Field::bool("wallpaper_show_names"),
    Field::exact_choices("floating_layer", &["top", "overlay"]),
    Field::choices("launcher_placement", PANEL_PLACEMENTS),
    Field::choices("clipboard_placement", PANEL_PLACEMENTS),
    Field::choices("control_center_placement", PANEL_PLACEMENTS),
    Field::choices("wallpaper_placement", PANEL_PLACEMENTS),
    Field::choices("session_placement", PANEL_PLACEMENTS),
    Field::choices("polkit_placement", PANEL_PLACEMENTS),
    Field::string("launcher_position"),
    Field::string("clipboard_position"),
    Field::string("control_center_position"),
    Field::string("wallpaper_position"),
    Field::string("session_position"),
    Field::string("polkit_position"),
    Field::int("floating_offset").ranged(Range::bounds(0.0, 100.0)),
    Field::bool("open_near_click_control_center"),
    Field::bool("open_near_click_launcher"),
    Field::bool("open_near_click_clipboard"),
    Field::bool("open_near_click_wallpaper"),
    Field::bool("open_near_click_session"),
];

const DMENU_ENTRY: Field = Field::table(
    "",
    &[
        Field::string("command"),
        Field::string("exec"),
        Field::string("prefix"),
        Field::string("label"),
        Field::string("glyph"),
        Field::bool("global"),
        Field::bool("freeform"),
    ],
);

const LAUNCHER_PROVIDER: Field =
    Field::table("", &[Field::string("prefix"), Field::bool("global")]);

const LAUNCHER: &[Field] = &[
    Field::choices("layout", &["full", "simple"]),
    Field::int("width").ranged(LAUNCHER_WIDTH),
    Field::choices("search_position", &["top", "bottom"]),
    Field::choices("default_view", &["recent", "pinned", "all", "categories"]),
    Field::bool("categories"),
    Field::bool("category_icons_only"),
    Field::bool("show_navigation_labels"),
    Field::bool("show_settings_button"),
    Field::bool("show_session_button"),
    Field::bool("show_icons"),
    Field::bool("colorize_icons"),
    Field::bool("show_app_origin_indicator"),
    Field::bool("compact"),
    Field::bool("app_grid"),
    Field::bool("show_app_actions"),
    Field::bool("track_usage"),
    Field::bool("sort_by_usage"),
    Field::bool("ignore_mouse"),
    Field::strings("pinned"),
    Field::bool("fetch_exchange_rates"),
    Field::string("provider_prefix"),
    Field::choices("auto_paste", CLIPBOARD_AUTO_PASTE),
    Field::table("dmenu", &[Field::named_table("entry", &[], &DMENU_ENTRY)]),
    Field::table("panels", &[Field::strings("ignored")]),
    Field::named_table("providers", &[], &LAUNCHER_PROVIDER),
];

const WINDOW_SWITCHER: &[Field] = &[
    Field::choices("style", &["carousel", "compact", "icons", "grid"]),
    Field::bool("mru"),
    Field::bool("show_caption"),
    Field::bool("show_count"),
    Field::bool("show_app_icon"),
    Field::bool("colorize_icons"),
    Field::bool("show_all_outputs"),
    Field::bool("current_workspace_only"),
];

const SCREENSHOT: &[Field] = &[
    Field::bool("save_to_file"),
    Field::bool("copy_to_clipboard"),
    Field::bool("freeze_screen"),
    Field::bool("confirm_region"),
    Field::bool("remember_last_region"),
    Field::choices(
        "region_modifier",
        &["none", "super", "ctrl", "alt", "shift", "space"],
    ),
    Field::float("region_border_width").ranged(SCREENSHOT_REGION_BORDER_WIDTH),
    Field::float("region_dim_opacity").ranged(UNIT),
    Field::bool("show_region_hint"),
    Field::bool("show_region_dimensions"),
    Field::bool("show_cursor"),
    Field::bool("annotate"),
    Field::bool("skip_annotate_on_copy_save"),
    Field::bool("close_on_copy"),
    Field::bool("close_on_save"),
    Field::bool("copy_on_close"),
    Field::bool("pipe_to_command"),
    Field::string("pipe_command"),
    Field::string("directory"),
    Field::string("filename_pattern"),
    Field::bool("append_mode_suffix"),
    Field::choices("format", &["png", "jpeg", "webp", "jxl"]),
    Field::int("quality").ranged(SCREENSHOT_QUALITY),
];

const SESSION_ACTION: Field = Field::table(
    "",
    &[
        Field::string("action"),
        Field::bool("enabled"),
        Field::string("command"),
        Field::string("label"),
        Field::string("glyph"),
        Field::choices(
            "variant",
            &[
                "default",
                "primary",
                "secondary",
                "destructive",
                "outline",
                "ghost",
            ],
        ),
        Field::string("shortcut").checked(chord),
        Field::string("lockscreen_shortcut").checked(lockscreen_chord),
        Field::float("countdown_seconds"),
    ],
);

const SESSION: &[Field] = &[
    Field::array("actions", &SESSION_ACTION),
    Field::bool("grid"),
    Field::int("grid_columns").ranged(SESSION_GRID_COLUMNS),
    Field::bool("show_shortcuts"),
    Field::table(
        "power",
        &[
            Field::string("suspend"),
            Field::string("reboot"),
            Field::string("shutdown"),
        ],
    ),
];

pub(super) const SHELL: Field = Field::table(
    "shell",
    &[
        Field::float("corner_radius_scale").ranged(CORNER_RADIUS_SCALE),
        Field::bool("button_borders"),
        Field::bool("input_borders"),
        Field::bool("popup_borders"),
        Field::bool("popup_shadows"),
        Field::bool("card_borders"),
        Field::bool("show_close_buttons"),
        Field::string("font_family"),
        Field::string("lang"),
        Field::string("time_format"),
        Field::string("date_format"),
        Field::string("panel_anchor_bar"),
        Field::bool("setup_wizard_enabled"),
        Field::bool("niri_overview_type_to_launch_enabled"),
        Field::bool("umbriel_overview_type_to_launch_enabled"),
        Field::bool("umbriel_audio_provider_enabled"),
        Field::bool("niri_overview_close_on_launch_enabled"),
        Field::bool("umbriel_overview_close_on_launch_enabled"),
        Field::bool("polkit_agent"),
        Field::bool("polkit_colorize_icons"),
        Field::choices("password_style", &["default", "random"]),
        Field::bool("readline_shortcuts"),
        Field::bool("settings_show_advanced"),
        Field::bool("settings_expand_all_groups"),
        Field::bool("settings_window_translucent"),
        Field::bool("show_location"),
        Field::color("app_icon_color", true),
        Field::bool("launch_apps_as_systemd_services"),
        Field::string("launch_apps_custom_command"),
        Field::bool("clipboard_enabled"),
        Field::bool("clipboard_keep_from_closed_apps"),
        Field::int("clipboard_history_max_entries").ranged(CLIPBOARD_HISTORY_MAX_ENTRIES),
        Field::bool("clipboard_confirm_clear_history"),
        Field::bool("clipboard_text_archive"),
        Field::string("clipboard_text_archive_path"),
        Field::bool("screen_time_enabled"),
        Field::bool("screen_time_colorize_icons"),
        Field::bool("shared_gl_context"),
        Field::choices("render_backend", &["auto", "shm", "gpu"]),
        Field::bool("disable_mipmaps"),
        Field::choices("clipboard_auto_paste", CLIPBOARD_AUTO_PASTE),
        Field::string("clipboard_image_action_command"),
        Field::string("avatar_path"),
        Field::bool("circular_avatar"),
        Field::table("animation", ANIMATION),
        Field::table("shadow", SHADOW),
        Field::table("panel", PANEL),
        Field::table("launcher", LAUNCHER),
        Field::table("keyboard_layout", &[Field::string_map("custom_labels")]),
        Field::table("window_switcher", WINDOW_SWITCHER),
        Field::table(
            "screen_corners",
            &[
                Field::bool("enabled"),
                Field::int("size").ranged(SCREEN_CORNERS_SIZE),
                Field::int("frame_thickness").ranged(SCREEN_FRAME_THICKNESS),
                Field::bool("surface_color"),
                Field::bool("follow_bar_edge"),
            ],
        ),
        Field::table("mpris", &[Field::strings("blacklist")]),
        Field::table("screenshot", SCREENSHOT),
        Field::table(
            "privacy",
            &[
                Field::string("mic_filter_regex"),
                Field::string("cam_filter_regex"),
                Field::string("screen_filter_regex"),
            ],
        ),
        Field::table("session", SESSION),
        Field::table(
            "greeter_sync",
            &[Field::bool("auto_sync"), Field::string("privilege_command")],
        ),
    ],
)
.checked(check_shell);

fn check_shell(value: &Value, path: &str, diag: &mut Diagnostics) {
    let Some(table) = value.as_table() else {
        return;
    };
    let archive_path = string_at(table, "clipboard_text_archive_path").trim();
    if !archive_path.is_empty() {
        absolute_path(archive_path, path, "clipboard_text_archive_path", diag);
    }
}

pub(super) const ACCESSIBILITY: Field = Field::table(
    "accessibility",
    &[
        Field::float("ui_scale").ranged(SCALE),
        Field::float("font_scale").ranged(SCALE),
        Field::bool("high_contrast"),
    ],
);
