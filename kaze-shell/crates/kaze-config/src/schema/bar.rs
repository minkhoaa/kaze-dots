use super::ranges::*;
use super::{Field, Range};

const THICKNESS: Range = Range::bounds(10.0, 300.0);
const RADIUS: Range = Range::bounds(0.0, 500.0);
const PANEL_OVERLAP: Range = Range::bounds(-2.0, 3.0);
const CAPSULE_THICKNESS: Range = Range::bounds(0.1, 1.0);
const BORDER_WIDTH: Range = Range::bounds(0.0, 20.0);
const BAR_SCALE: Range = Range::bounds(0.5, 4.0);
const CAPSULE_PADDING: Range = Range::bounds(0.0, 48.0);
const CAPSULE_RADIUS: Range = Range::bounds(0.0, 80.0);

const CAPSULE_GROUP: Field = Field::table(
    "",
    &[
        Field::string("id"),
        Field::bool("enabled"),
        Field::strings("members"),
        Field::color("fill", false),
        Field::color("border", true),
        Field::float("border_width").ranged(BAR_CAPSULE_BORDER_WIDTH),
        Field::color("foreground", false),
        Field::float("padding").ranged(CAPSULE_PADDING),
        Field::float("radius").ranged(CAPSULE_RADIUS),
        Field::float("opacity").ranged(UNIT),
        Field::bool("accordion"),
        Field::choices("accordion_direction", &["end", "start"]),
        Field::int("accordion_duration").ranged(BAR_CAPSULE_ACCORDION_MS),
        Field::int("accordion_delay_ms").ranged(BAR_CAPSULE_ACCORDION_MS),
        Field::int("widget_spacing"),
    ],
);

const DEAD_ZONE: &[Field] = &[Field::string_map("actions"), Field::bool("click_through")];

macro_rules! bar_fields {
    ([$($head:expr),*], [$($tail:expr),*]) => {
        &[
            $($head,)*
            Field::string("position"),
            Field::bool("enabled"),
            Field::bool("auto_hide"),
            Field::int("auto_hide_delay_ms").ranged(BAR_AUTO_HIDE_DELAY_MS),
            Field::bool("smart_auto_hide"),
            Field::bool("show_on_workspace_switch"),
            Field::bool("reserve_space"),
            Field::bool("auto_hide_reserve_space"),
            Field::exact_choices("layer", &["top", "overlay", "auto"]),
            Field::int("thickness").ranged(THICKNESS),
            Field::float("background_opacity").ranged(UNIT),
            Field::bool("compositor_blur"),
            Field::color("border", false),
            Field::float("border_width").ranged(BORDER_WIDTH),
            Field::int("radius").ranged(RADIUS),
            Field::int("radius_top_left").ranged(RADIUS),
            Field::int("radius_top_right").ranged(RADIUS),
            Field::int("radius_bottom_left").ranged(RADIUS),
            Field::int("radius_bottom_right").ranged(RADIUS),
            Field::bool("concave_edge_corners"),
            Field::length("margin_ends", BAR_MARGIN_ENDS_PERCENT),
            Field::int("margin_edge"),
            Field::int("margin_opposite_edge"),
            Field::int("padding"),
            Field::int("widget_spacing"),
            Field::bool("shadow"),
            Field::bool("contact_shadow"),
            Field::int("panel_overlap").ranged(PANEL_OVERLAP),
            Field::float("capsule_thickness").ranged(CAPSULE_THICKNESS),
            Field::float("scale").ranged(BAR_SCALE),
            Field::float("font_scale").ranged(BAR_FONT_SCALE),
            Field::string("font_family"),
            Field::strings("start"),
            Field::strings("center"),
            Field::strings("end"),
            Field::bool("capsule"),
            Field::color("capsule_fill", false),
            Field::color("capsule_foreground", false),
            Field::color("color", false),
            Field::color("icon_color", false),
            Field::array("capsule_group", &CAPSULE_GROUP),
            Field::float("capsule_padding").ranged(CAPSULE_PADDING),
            Field::float("capsule_radius").ranged(CAPSULE_RADIUS),
            Field::float("capsule_opacity").ranged(UNIT),
            Field::color("capsule_border", true),
            Field::float("capsule_border_width").ranged(BAR_CAPSULE_BORDER_WIDTH),
            Field::bool("hover_highlight"),
            Field::bool("show_tooltip"),
            Field::table("dead_zone", DEAD_ZONE),
            $($tail,)*
        ]
    };
}

const MONITOR: Field = Field::table("", bar_fields!([Field::string("match")], []));
const BAR: Field = Field::table(
    "",
    bar_fields!(
        [Field::string("name")],
        [
            Field::int("font_weight"),
            Field::string_map("actions"),
            Field::named_table("monitor", &[], &MONITOR)
        ]
    ),
);

pub(super) const SECTION: Field = Field::named_table("bar", &[Field::strings("order")], &BAR);
