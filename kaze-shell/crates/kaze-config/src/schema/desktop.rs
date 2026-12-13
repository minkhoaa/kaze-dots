use super::field::ANY_VALUE;
use super::ranges::*;
use super::{Field, Range};

const TRANSITIONS: Field = Field::choices(
    "",
    &[
        "crt",
        "diamond",
        "disc",
        "fade",
        "golden",
        "honeycomb",
        "melt",
        "pixel",
        "stripes",
        "vortex",
        "wipe",
        "zoom",
    ],
);

pub(super) const BACKDROP: Field = Field::table(
    "backdrop",
    &[
        Field::bool("enabled"),
        Field::float("blur_intensity").ranged(UNIT),
        Field::float("tint_intensity").ranged(UNIT),
    ],
);

pub(super) const LOCKSCREEN: Field = Field::table(
    "lockscreen",
    &[
        Field::bool("enabled"),
        Field::bool("lock_before_suspend"),
        Field::bool("dnd"),
        Field::bool("auto_dnd"),
        Field::int("grace_period_seconds").ranged(Range::bounds(0.0, 60.0)),
        Field::bool("fingerprint"),
        Field::bool("allow_empty_password"),
        Field::bool("blurred_desktop"),
        Field::array("transition", &TRANSITIONS),
        Field::float("transition_duration").ranged(LOCKSCREEN_TRANSITION_DURATION),
        Field::float("edge_smoothness").ranged(UNIT),
        Field::float("blur_intensity").ranged(UNIT),
        Field::float("tint_intensity").ranged(UNIT),
        Field::color("tint_color", false),
        Field::string("wallpaper"),
        Field::strings("monitors"),
    ],
);

const WIDGET: Field = Field::table(
    "",
    &[
        Field::string("id"),
        Field::string("type"),
        Field::string("output"),
        Field::float("cx"),
        Field::float("cy"),
        Field::float("placement_width"),
        Field::float("placement_height"),
        Field::float("box_width"),
        Field::float("box_height"),
        Field::float("rotation"),
        Field::bool("flip_x"),
        Field::bool("flip_y"),
        Field::bool("enabled"),
        Field::named_table("settings", &[], &ANY_VALUE),
    ],
);

const WIDGET_PLACEMENT: &[Field] = &[
    Field::bool("enabled"),
    Field::int("schema_version"),
    Field::table(
        "grid",
        &[
            Field::bool("visible"),
            Field::int("cell_size").ranged(Range::bounds(8.0, 256.0)),
            Field::int("major_interval").ranged(Range::bounds(1.0, 16.0)),
        ],
    ),
    Field::strings("widget_order"),
    Field::named_table("widget", &[], &WIDGET),
];

pub(super) const DESKTOP_WIDGETS: Field = Field::table("desktop_widgets", WIDGET_PLACEMENT);
pub(super) const LOCKSCREEN_WIDGETS: Field = Field::table("lockscreen_widgets", WIDGET_PLACEMENT);

const CORNER: &[Field] = &[Field::string("action"), Field::string("command")];

pub(super) const HOT_CORNERS: Field = Field::table(
    "hot_corners",
    &[
        Field::bool("enabled"),
        Field::int("delay_ms").ranged(HOT_CORNERS_DELAY_MS),
        Field::table("top_left", CORNER),
        Field::table("top_right", CORNER),
        Field::table("bottom_left", CORNER),
        Field::table("bottom_right", CORNER),
    ],
);

const WALLPAPER_MONITOR: Field = Field::table(
    "",
    &[
        Field::string("match"),
        Field::bool("enabled"),
        Field::color("fill_color", true),
        Field::string("directory"),
        Field::string("directory_light"),
        Field::string("directory_dark"),
    ],
);

pub(super) const WALLPAPER: Field = Field::table(
    "wallpaper",
    &[
        Field::bool("enabled"),
        Field::choices(
            "fill_mode",
            &["center", "crop", "fit", "stretch", "repeat", "span"],
        ),
        Field::color("fill_color", true),
        Field::array("transition", &TRANSITIONS),
        Field::float("transition_duration").ranged(WALLPAPER_TRANSITION_DURATION),
        Field::float("edge_smoothness").ranged(UNIT),
        Field::bool("transition_on_startup"),
        Field::bool("sync_transitions"),
        Field::string("directory"),
        Field::string("directory_light"),
        Field::string("directory_dark"),
        Field::bool("per_monitor_directories"),
        Field::table(
            "automation",
            &[
                Field::bool("enabled"),
                Field::int("interval_seconds").ranged(WALLPAPER_AUTOMATION_INTERVAL),
                Field::insensitive_choices("order", &["random", "alphabetical"]),
                Field::bool("recursive"),
                Field::bool("pause_on_fullscreen"),
            ],
        ),
        Field::named_table("monitor", &[], &WALLPAPER_MONITOR),
        Field::any("default"),
        Field::any("last"),
        Field::any("monitors"),
        Field::any("favorite"),
    ],
);
