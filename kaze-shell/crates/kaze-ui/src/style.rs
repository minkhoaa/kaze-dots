use kaze_theme::color::RgbaColor;
use kaze_theme::palette::UiPalette;

use crate::palette::Palette;

pub const BAR_THICKNESS_DEFAULT: f32 = 40.0;
pub const BAR_CAPSULE_PADDING: f32 = 4.0;
pub const BASE_GLYPH_SIZE: f32 = 16.0;
pub const RADIUS_SM: f32 = 4.0;
pub const RADIUS_MD: f32 = 8.0;
pub const RADIUS_LG: f32 = 12.0;
pub const RADIUS_XL: f32 = 16.0;
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_LG: f32 = 16.0;
pub const CARD_PADDING: f32 = 16.0;
pub const PANEL_PADDING: f32 = 20.0;
pub const BORDER_WIDTH: f32 = 1.0;
pub const FOCUS_RING_WIDTH: f32 = 2.0;
pub const FONT_SIZE_MINI: f32 = 10.0;
pub const FONT_SIZE_CAPTION: f32 = 12.0;
pub const FONT_SIZE_BODY: f32 = 14.0;
pub const FONT_SIZE_TITLE: f32 = 20.0;
pub const FONT_SIZE_HEADER: f32 = 24.0;
pub const CONTROL_HEIGHT_SM: f32 = 32.0;
pub const CONTROL_HEIGHT: f32 = 40.0;
pub const CONTROL_HEIGHT_LG: f32 = 48.0;
pub const TOGGLE_WIDTH: f32 = 40.0;
pub const TOGGLE_HEIGHT: f32 = 24.0;
pub const TOGGLE_THUMB_SIZE: f32 = 16.0;
pub const TOGGLE_THUMB_PADDING: f32 = 4.0;
pub const SLIDER_TRACK_HEIGHT: f32 = 4.0;
pub const SLIDER_THUMB_RADIUS: f32 = 8.0;
pub const SLIDER_MIN_THUMB_RADIUS: f32 = 6.0;
pub const SCROLL_WHEEL_STEP: f32 = 40.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeStyle {
    pub surface: RgbaColor,
    pub surface_variant: RgbaColor,
    pub primary: RgbaColor,
    pub on_primary: RgbaColor,
    pub text: RgbaColor,
    pub muted: RgbaColor,
    pub outline: RgbaColor,
    pub danger: RgbaColor,
    pub radius: f32,
    pub spacing: f32,
    pub elevation: f32,
    pub typography_scale: f32,
    pub resolved_palette: Option<crate::Palette>,
}

impl ThemeStyle {
    pub fn from_palette(palette: &Palette) -> Self {
        Self {
            resolved_palette: None,
            surface: palette.surface,
            surface_variant: palette.surface_container_high,
            primary: palette.primary,
            on_primary: palette.on_primary,
            text: palette.on_surface,
            muted: palette.on_surface_variant,
            outline: palette.outline_variant,
            danger: palette.error,
            radius: RADIUS_MD,
            spacing: SPACE_SM,
            elevation: 4.0,
            typography_scale: 1.0,
        }
    }

    pub fn dark_default() -> Self {
        Self::from_palette(&Palette::dark_default())
    }

    pub fn light_default() -> Self {
        Self::from_palette(&Palette::light_default())
    }
}

impl From<&UiPalette> for ThemeStyle {
    fn from(palette: &UiPalette) -> Self {
        Self {
            resolved_palette: None,
            surface: palette.surface,
            surface_variant: palette.surface_container_high,
            primary: palette.primary,
            on_primary: palette.on_primary,
            text: palette.on_surface,
            muted: palette.on_surface_variant,
            outline: palette.outline_variant,
            danger: palette.error,
            radius: RADIUS_MD,
            spacing: SPACE_SM,
            elevation: 4.0,
            typography_scale: 1.0,
        }
    }
}
