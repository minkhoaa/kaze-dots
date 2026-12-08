use super::ranges::*;
use super::Field;

pub(super) const EDGES: &[&str] = &["top", "bottom", "left", "right"];
const LAUNCHER_POSITIONS: &[&str] = &["none", "start", "end"];

macro_rules! dock_fields {
    ([$($head:expr),*], [$($tail:expr),*]) => {
        &[
            $($head,)*
            Field::bool("enabled"),
            Field::choices("position", EDGES),
            Field::bool("active_monitor_only"),
            Field::int("icon_size").ranged(DOCK_ICON_SIZE),
            Field::bool("icon_shadow"),
            Field::float("icon_saturation").ranged(UNIT),
            Field::bool("colorize_icons"),
            Field::int("main_axis_padding").ranged(DOCK_PADDING),
            Field::int("cross_axis_padding").ranged(DOCK_PADDING),
            Field::int("item_spacing").ranged(DOCK_ITEM_SPACING),
            Field::float("background_opacity").ranged(UNIT),
            Field::bool("compositor_blur"),
            Field::color("border", false),
            Field::float("border_width").ranged(DOCK_BORDER_WIDTH),
            Field::int("radius").ranged(DOCK_RADIUS),
            Field::int("radius_top_left").ranged(DOCK_RADIUS),
            Field::int("radius_top_right").ranged(DOCK_RADIUS),
            Field::int("radius_bottom_left").ranged(DOCK_RADIUS),
            Field::int("radius_bottom_right").ranged(DOCK_RADIUS),
            Field::bool("concave_edge_corners"),
            Field::int("margin_ends").ranged(DOCK_MARGIN_ENDS),
            Field::int("margin_edge").ranged(DOCK_MARGIN_EDGE),
            Field::bool("shadow"),
            Field::bool("show_running"),
            Field::bool("auto_hide"),
            Field::bool("smart_auto_hide"),
            Field::int("auto_hide_reveal_delay_ms").ranged(DOCK_AUTO_HIDE_REVEAL_DELAY_MS),
            Field::exact_choices("layer", &["top", "overlay"]),
            Field::bool("reserve_space"),
            Field::float("active_scale").ranged(DOCK_ACTIVE_SCALE),
            Field::float("inactive_scale").ranged(DOCK_INACTIVE_SCALE),
            Field::bool("magnification"),
            Field::float("magnification_scale").ranged(DOCK_MAGNIFICATION_SCALE),
            Field::float("active_opacity").ranged(UNIT),
            Field::float("inactive_opacity").ranged(UNIT),
            Field::bool("show_dots"),
            Field::bool("show_instance_count"),
            Field::choices("launcher_position", LAUNCHER_POSITIONS),
            Field::string("launcher_icon"),
            Field::string("launcher_custom_image"),
            Field::bool("launcher_custom_image_colorize"),
            Field::strings("pinned"),
            $($tail,)*
        ]
    };
}

const MONITOR: Field = Field::table("", dock_fields!([Field::string("match")], []));

pub(super) const SECTION: Field = Field::table(
    "dock",
    dock_fields!([], [Field::named_table("monitor", &[], &MONITOR)]),
);
