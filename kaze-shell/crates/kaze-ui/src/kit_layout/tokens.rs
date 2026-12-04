use kaze_render::core::styles::{ColorF, Radii};
use kaze_theme::color::RgbaColor;

pub use crate::palette::{ColorRole, Palette};

pub struct Style;

impl Style {
    pub const BAR_THICKNESS_DEFAULT: i32 = 36;
    pub const ANIM_FAST: u32 = 80;
    pub const ANIM_NORMAL: u32 = 160;
    pub const ANIM_SLOW: u32 = 240;
    pub const RADIUS_SM: f32 = 4.0;
    pub const RADIUS_MD: f32 = 8.0;
    pub const RADIUS_LG: f32 = 12.0;
    pub const RADIUS_XL: f32 = 24.0;
    pub const BORDER_WIDTH: f32 = 1.0;
    pub const EMPHASIZED_BORDER_WIDTH: f32 = 2.0;
    pub const FOCUS_RING_WIDTH: f32 = 2.0;
    pub const PROGRESS_MARKER_WIDTH: f32 = 2.0;
    pub const DISABLED_OUTLINE_ALPHA: f32 = 0.45;
    pub const DISABLED_ALPHA: f32 = 0.55;
    pub const SPACE_XS: f32 = 4.0;
    pub const SPACE_SM: f32 = 8.0;
    pub const SPACE_MD: f32 = 12.0;
    pub const SPACE_LG: f32 = 16.0;
    pub const CARD_PADDING: f32 = 12.0;
    pub const PANEL_PADDING: f32 = 16.0;
    pub const BAR_CAPSULE_PADDING: f32 = 6.0;
    pub const BASE_GLYPH_SIZE: f32 = 16.0;
    pub const FONT_SIZE_MINI: f32 = 11.0;
    pub const FONT_SIZE_CAPTION: f32 = 12.0;
    pub const FONT_SIZE_BODY: f32 = 14.0;
    pub const FONT_SIZE_TITLE: f32 = 16.0;
    pub const FONT_SIZE_HEADER: f32 = 20.0;
    pub const CONTROL_HEIGHT_SM: f32 = 32.0;
    pub const CONTROL_HEIGHT: f32 = 36.0;
    pub const CONTROL_HEIGHT_LG: f32 = 40.0;
    pub const SCROLL_WHEEL_STEP: f32 = 56.0;
    pub const DRAG_START_THRESHOLD: f32 = 6.0;
    pub const TOUCH_TAKEOVER_THRESHOLD: f32 = 8.0;
    pub const SCROLLBAR_WIDTH: f32 = 4.0;
    pub const SCROLLBAR_HOVER_WIDTH: f32 = 6.0;
    pub const SCROLLBAR_GAP: f32 = Self::SPACE_SM;
    pub const SCROLLBAR_MIN_THUMB_HEIGHT: f32 = 24.0;
    pub const SCROLLBAR_HIT_SLOP: f32 = 6.0;
    pub const SCROLL_VIEW_DEFAULT_WIDTH: f32 = 260.0;
    pub const MENU_AUTO_MAX_WIDTH: f32 = 420.0;
    pub const SURFACE_SHADOW_BLUR: f32 = 0.0;
    pub const POPUP_SHADOW_SAFETY_PAD: i32 = 0;
    pub const WINDOW_SWITCHER_DIM_OPACITY: f32 = 0.3;
    pub const WINDOW_SWITCHER_SELECTED_CARD_WIDTH: f32 = 500.0;
    pub const WINDOW_SWITCHER_NEAR_CARD_WIDTH: f32 = 380.0;
    pub const WINDOW_SWITCHER_FAR_CARD_WIDTH: f32 = 280.0;
    pub const WINDOW_SWITCHER_COMPACT_CARD_WIDTH: f32 = 220.0;
    pub const WINDOW_SWITCHER_ICON_CARD_SIZE: f32 = 72.0;
    pub const WINDOW_SWITCHER_ICON_SCALE: f32 = 0.75;
    pub const WINDOW_SWITCHER_PREVIEW_ASPECT: f32 = 1.6;
    pub const WINDOW_SWITCHER_CARD_OVERLAP: f32 = Self::CONTROL_HEIGHT_LG + Self::SPACE_LG;
    pub const WINDOW_SWITCHER_NARROW_LAYOUT_THRESHOLD: f32 = 0.72;
    pub const WINDOW_SWITCHER_PREVIEW_ICON_SCALE: f32 = 0.12;
    pub const WINDOW_SWITCHER_FALLBACK_ICON_SCALE: f32 = 0.28;
    pub const WINDOW_SWITCHER_CAPTION_HEIGHT: f32 = Self::CONTROL_HEIGHT_LG;
    pub const WINDOW_SWITCHER_CAPTION_LINE_GAP: f32 = -Self::SPACE_XS;
    pub const WINDOW_SWITCHER_INCOMING_CARD_SCALE: f32 = 0.9;
    pub const WINDOW_SWITCHER_INCOMING_CARD_SLIDE: f32 = 0.25;
    pub const WINDOW_SWITCHER_OUTGOING_CARD_SLIDE: f32 = 0.3;
    pub const WINDOW_SWITCHER_REVEAL_SCALE: f32 = 0.95;
    pub const SLIDER_DEFAULT_WIDTH: f32 = 180.0;
    pub const SLIDER_TRACK_HEIGHT: f32 = 4.0;
    pub const SLIDER_THUMB_SIZE: f32 = 12.0;
    pub const SLIDER_HORIZONTAL_PADDING: f32 = 2.0;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ToggleSize {
    Sm,
    #[default]
    Md,
    Lg,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToggleMetrics {
    pub thumb: f32,
    pub inset: f32,
    pub travel: f32,
}

impl ToggleSize {
    pub const fn metrics(self) -> ToggleMetrics {
        let (thumb, inset, travel) = match self {
            Self::Sm => (12.0, 2.0, 12.0),
            Self::Md => (16.0, 2.0, 16.0),
            Self::Lg => (20.0, 2.0, 20.0),
        };
        ToggleMetrics {
            thumb,
            inset,
            travel,
        }
    }
}

impl ToggleMetrics {
    pub const fn track_height(self) -> f32 {
        self.thumb + 2.0 * self.inset
    }

    pub const fn track_width(self) -> f32 {
        self.track_height() + self.travel
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuntimeStyle {
    corner_radius_scale: f32,
    pub preset: crate::LayoutPreset,
    pub button_borders: bool,
    pub card_borders: bool,
    pub input_borders: bool,
    pub popup_borders: bool,
    pub popup_shadows: bool,
    pub close_buttons: bool,
    pub rtl: bool,
}

impl Default for RuntimeStyle {
    fn default() -> Self {
        Self {
            corner_radius_scale: 1.0,
            preset: crate::LayoutPreset::Island,
            button_borders: true,
            card_borders: true,
            input_borders: true,
            popup_borders: true,
            popup_shadows: false,
            close_buttons: true,
            rtl: false,
        }
    }
}

impl RuntimeStyle {
    pub fn corner_radius_scale(&self) -> f32 {
        self.corner_radius_scale
    }

    pub fn set_corner_radius_scale(&mut self, scale: f32) -> bool {
        let next = scale.clamp(0.0, 2.0);
        if next.is_nan() || self.corner_radius_scale == next {
            return false;
        }
        self.corner_radius_scale = next;
        true
    }

    pub fn scaled_radius(&self, radius: f32, local_scale: f32) -> f32 {
        let geom = self.preset.geometry();
        if geom.panel_radius <= 0.0 {
            return 0.0;
        }
        (radius * local_scale * self.corner_radius_scale).min(geom.panel_radius * local_scale)
    }

    pub fn scaled_radii(&self, radii: Radii, local_scale: f32) -> Radii {
        let scale = |radius| self.scaled_radius(radius, local_scale);
        Radii {
            tl: scale(radii.tl),
            tr: scale(radii.tr),
            br: scale(radii.br),
            bl: scale(radii.bl),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorSpec {
    pub role: Option<ColorRole>,
    pub fixed: ColorF,
    pub alpha: f32,
}

impl Default for ColorSpec {
    fn default() -> Self {
        Self::fixed(ColorF::transparent())
    }
}

impl From<ColorRole> for ColorSpec {
    fn from(role: ColorRole) -> Self {
        Self::role(role)
    }
}

impl From<ColorF> for ColorSpec {
    fn from(color: ColorF) -> Self {
        Self::fixed(color)
    }
}

impl ColorSpec {
    pub const fn role(role: ColorRole) -> Self {
        Self::role_alpha(role, 1.0)
    }

    pub const fn role_alpha(role: ColorRole, alpha: f32) -> Self {
        Self {
            role: Some(role),
            fixed: ColorF::transparent(),
            alpha,
        }
    }

    pub const fn fixed(color: ColorF) -> Self {
        Self {
            role: None,
            fixed: color,
            alpha: 1.0,
        }
    }

    pub fn scale_alpha(self, factor: f32) -> Self {
        Self {
            alpha: (self.alpha * factor.clamp(0.0, 1.0)).clamp(0.0, 1.0),
            ..self
        }
    }

    pub fn resolve(self, palette: &Palette) -> ColorF {
        self.role
            .map_or(self.fixed, |role| rgba_to_color(palette.color(role)))
            .multiply_alpha(self.alpha)
    }

    pub fn lerp_srgb(self, to: Self, t: f32, palette: &Palette) -> ColorF {
        self.resolve(palette).lerp_srgb(to.resolve(palette), t)
    }

    pub const SCROLLBAR_TRACK: Self =
        Self::role_alpha(ColorRole::OutlineVariant, Style::DISABLED_OUTLINE_ALPHA);
    pub const SCROLLBAR_THUMB: Self = Self::role_alpha(ColorRole::OnSurfaceVariant, 0.5);
    pub const FOCUS_RING: Self = Self::role(ColorRole::Secondary);
}

fn rgba_to_color(c: RgbaColor) -> ColorF {
    ColorF::rgba(c.r, c.g, c.b, c.a)
}

pub fn lerp_palette_srgb(a: &Palette, b: &Palette, t: f32) -> Palette {
    let lerp = |a, b| {
        let c = rgba_to_color(a).lerp_srgb(rgba_to_color(b), t);
        RgbaColor::rgba(c.r, c.g, c.b, c.a)
    };
    Palette {
        primary: lerp(a.primary, b.primary),
        on_primary: lerp(a.on_primary, b.on_primary),
        primary_container: lerp(a.primary_container, b.primary_container),
        on_primary_container: lerp(a.on_primary_container, b.on_primary_container),
        secondary: lerp(a.secondary, b.secondary),
        on_secondary: lerp(a.on_secondary, b.on_secondary),
        secondary_container: lerp(a.secondary_container, b.secondary_container),
        on_secondary_container: lerp(a.on_secondary_container, b.on_secondary_container),
        tertiary: lerp(a.tertiary, b.tertiary),
        on_tertiary: lerp(a.on_tertiary, b.on_tertiary),
        tertiary_container: lerp(a.tertiary_container, b.tertiary_container),
        on_tertiary_container: lerp(a.on_tertiary_container, b.on_tertiary_container),
        error: lerp(a.error, b.error),
        on_error: lerp(a.on_error, b.on_error),
        error_container: lerp(a.error_container, b.error_container),
        on_error_container: lerp(a.on_error_container, b.on_error_container),
        surface: lerp(a.surface, b.surface),
        on_surface: lerp(a.on_surface, b.on_surface),
        on_surface_variant: lerp(a.on_surface_variant, b.on_surface_variant),
        surface_container_low: lerp(a.surface_container_low, b.surface_container_low),
        surface_container: lerp(a.surface_container, b.surface_container),
        surface_container_high: lerp(a.surface_container_high, b.surface_container_high),
        surface_container_highest: lerp(a.surface_container_highest, b.surface_container_highest),
        outline_variant: lerp(a.outline_variant, b.outline_variant),
        shadow: lerp(a.shadow, b.shadow),
        scrim: lerp(a.scrim, b.scrim),
        hover: lerp(a.hover, b.hover),
        on_hover: lerp(a.on_hover, b.on_hover),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_defaults_and_effective_radius_changes() {
        let mut runtime = RuntimeStyle::default();
        assert!(runtime.button_borders && runtime.card_borders && runtime.input_borders);
        assert!(runtime.popup_borders && !runtime.popup_shadows && runtime.close_buttons);
        assert!(!runtime.rtl);
        assert_eq!(runtime.corner_radius_scale(), 1.0);
        assert!(runtime.set_corner_radius_scale(4.0));
        assert!(!runtime.set_corner_radius_scale(3.0));
        assert_eq!(runtime.scaled_radius(Style::RADIUS_MD, 0.5), 8.0);
        assert!(!runtime.set_corner_radius_scale(f32::NAN));
        assert!(runtime.set_corner_radius_scale(-1.0));
        assert_eq!(
            runtime.scaled_radii(Radii::uniform(Style::RADIUS_XL), 1.0),
            Radii::default()
        );
    }

    #[test]
    fn role_and_fixed_alpha_are_multiplicative() {
        let dark = Palette::dark_default();
        let light = Palette::light_default();
        let spec = ColorSpec::role_alpha(ColorRole::OutlineVariant, 0.5).scale_alpha(0.5);
        let resolved = spec.resolve(&dark);
        assert_eq!(resolved.a, dark.outline_variant.a * 0.25);
        assert_eq!(resolved.r, dark.outline_variant.r);
        assert_ne!(resolved, spec.resolve(&light));
        assert_eq!(spec.scale_alpha(2.0), spec);
        assert_eq!(spec.scale_alpha(-0.5).resolve(&dark).a, 0.0);
        assert_eq!(
            ColorSpec::fixed(ColorF::white().with_alpha(0.5))
                .scale_alpha(0.5)
                .resolve(&dark)
                .a,
            0.25
        );
    }

    #[test]
    fn palette_lerp_and_color_lerp_keep_straight_srgb() {
        let dark = Palette::dark_default();
        let light = Palette::light_default();
        let mixed = lerp_palette_srgb(&dark, &light, 0.5);
        let spec = ColorSpec::SCROLLBAR_TRACK;
        assert_eq!(
            spec.resolve(&mixed),
            spec.resolve(&dark).lerp_srgb(spec.resolve(&light), 0.5)
        );
        let color = ColorSpec::fixed(ColorF::black()).lerp_srgb(
            ColorF::white().with_alpha(0.5).into(),
            0.5,
            &dark,
        );
        assert_eq!(color, ColorF::rgba(0.5, 0.5, 0.5, 0.75));
    }

    #[test]
    fn toggle_and_switcher_geometry() {
        assert_eq!(
            [ToggleSize::Sm, ToggleSize::Md, ToggleSize::Lg].map(|size| {
                let m = size.metrics();
                (m.track_width(), m.track_height())
            }),
            [(28.0, 16.0), (36.0, 20.0), (44.0, 24.0)]
        );
        assert_eq!(Style::WINDOW_SWITCHER_CARD_OVERLAP, 56.0);
        assert_eq!(Style::WINDOW_SWITCHER_CAPTION_LINE_GAP, -4.0);
    }
}
