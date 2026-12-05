#![deny(clippy::unwrap_used)]

pub mod controls;
pub mod focus;
pub mod geometry;
pub mod input;
pub mod kit_controls;
pub mod kit_layout;
pub mod layout;
pub mod paint;
pub mod palette;
pub mod signal;
pub mod style;
pub mod tree;
pub mod virtual_grid_layout;
pub mod widget;

pub use geometry::{Alignment, Axis, Constraints, EdgeInsets, Point, Rect, Size};
pub use paint::{DrawCommand, DrawList, HitRegion};
pub use palette::{ColorRole, Palette};
pub use style::{
    ThemeStyle, BAR_CAPSULE_PADDING, BAR_THICKNESS_DEFAULT, BASE_GLYPH_SIZE, BORDER_WIDTH,
    CARD_PADDING, CONTROL_HEIGHT, CONTROL_HEIGHT_LG, CONTROL_HEIGHT_SM, FOCUS_RING_WIDTH,
    FONT_SIZE_BODY, FONT_SIZE_CAPTION, FONT_SIZE_HEADER, FONT_SIZE_MINI, FONT_SIZE_TITLE,
    PANEL_PADDING, RADIUS_LG, RADIUS_MD, RADIUS_SM, RADIUS_XL, SCROLL_WHEEL_STEP,
    SLIDER_MIN_THUMB_RADIUS, SLIDER_THUMB_RADIUS, SLIDER_TRACK_HEIGHT, SPACE_LG, SPACE_MD,
    SPACE_SM, SPACE_XS, TOGGLE_HEIGHT, TOGGLE_THUMB_PADDING, TOGGLE_THUMB_SIZE, TOGGLE_WIDTH,
};
pub use tree::{UiRoot, WidgetId};
pub use virtual_grid_layout::{GridSection, VirtualGridLayout};
pub use widget::WidgetKind;
