use kaze_theme::{color::RgbaColor, palette::UiPalette};

use crate::style::ThemeStyle;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorRole {
    Primary,
    OnPrimary,
    PrimaryContainer,
    OnPrimaryContainer,
    Secondary,
    OnSecondary,
    SecondaryContainer,
    OnSecondaryContainer,
    Tertiary,
    OnTertiary,
    TertiaryContainer,
    OnTertiaryContainer,
    Error,
    OnError,
    ErrorContainer,
    OnErrorContainer,
    Surface,
    OnSurface,
    OnSurfaceVariant,
    SurfaceContainerLow,
    SurfaceContainer,
    SurfaceContainerHigh,
    SurfaceContainerHighest,
    OutlineVariant,
    Shadow,
    Scrim,
    Hover,
    OnHover,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub primary: RgbaColor,
    pub on_primary: RgbaColor,
    pub primary_container: RgbaColor,
    pub on_primary_container: RgbaColor,
    pub secondary: RgbaColor,
    pub on_secondary: RgbaColor,
    pub secondary_container: RgbaColor,
    pub on_secondary_container: RgbaColor,
    pub tertiary: RgbaColor,
    pub on_tertiary: RgbaColor,
    pub tertiary_container: RgbaColor,
    pub on_tertiary_container: RgbaColor,
    pub error: RgbaColor,
    pub on_error: RgbaColor,
    pub error_container: RgbaColor,
    pub on_error_container: RgbaColor,
    pub surface: RgbaColor,
    pub on_surface: RgbaColor,
    pub on_surface_variant: RgbaColor,
    pub surface_container_low: RgbaColor,
    pub surface_container: RgbaColor,
    pub surface_container_high: RgbaColor,
    pub surface_container_highest: RgbaColor,
    pub outline_variant: RgbaColor,
    pub shadow: RgbaColor,
    pub scrim: RgbaColor,
    pub hover: RgbaColor,
    pub on_hover: RgbaColor,
}

impl Palette {
    pub fn color(&self, role: ColorRole) -> RgbaColor {
        match role {
            ColorRole::Primary => self.primary,
            ColorRole::OnPrimary => self.on_primary,
            ColorRole::PrimaryContainer => self.primary_container,
            ColorRole::OnPrimaryContainer => self.on_primary_container,
            ColorRole::Secondary => self.secondary,
            ColorRole::OnSecondary => self.on_secondary,
            ColorRole::SecondaryContainer => self.secondary_container,
            ColorRole::OnSecondaryContainer => self.on_secondary_container,
            ColorRole::Tertiary => self.tertiary,
            ColorRole::OnTertiary => self.on_tertiary,
            ColorRole::TertiaryContainer => self.tertiary_container,
            ColorRole::OnTertiaryContainer => self.on_tertiary_container,
            ColorRole::Error => self.error,
            ColorRole::OnError => self.on_error,
            ColorRole::ErrorContainer => self.error_container,
            ColorRole::OnErrorContainer => self.on_error_container,
            ColorRole::Surface => self.surface,
            ColorRole::OnSurface => self.on_surface,
            ColorRole::OnSurfaceVariant => self.on_surface_variant,
            ColorRole::SurfaceContainerLow => self.surface_container_low,
            ColorRole::SurfaceContainer => self.surface_container,
            ColorRole::SurfaceContainerHigh => self.surface_container_high,
            ColorRole::SurfaceContainerHighest => self.surface_container_highest,
            ColorRole::OutlineVariant => self.outline_variant,
            ColorRole::Shadow => self.shadow,
            ColorRole::Scrim => self.scrim,
            ColorRole::Hover => self.hover,
            ColorRole::OnHover => self.on_hover,
        }
    }

    pub fn with_alpha(color: RgbaColor, alpha: f32) -> RgbaColor {
        RgbaColor {
            a: alpha.clamp(0.0, 1.0),
            ..color
        }
    }

    pub fn dark_default() -> Self {
        Self {
            primary: RgbaColor::rgb_hex(0x76a1d9),
            on_primary: RgbaColor::rgb_hex(0x0a0c0f),
            primary_container: RgbaColor::rgb_hex(0x1e2a3d),
            on_primary_container: RgbaColor::rgb_hex(0xa3c9f9),
            secondary: RgbaColor::rgb_hex(0x6aa4cd),
            on_secondary: RgbaColor::rgb_hex(0x0a0c0f),
            secondary_container: RgbaColor::rgb_hex(0x222c38),
            on_secondary_container: RgbaColor::rgb_hex(0x99cdf2),
            tertiary: RgbaColor::rgb_hex(0x59aa7e),
            on_tertiary: RgbaColor::rgb_hex(0x0a0c0f),
            tertiary_container: RgbaColor::rgb_hex(0x1b2e24),
            on_tertiary_container: RgbaColor::rgb_hex(0x89d2a7),
            error: RgbaColor::rgb_hex(0xe26b5c),
            on_error: RgbaColor::rgb_hex(0x0a0c0f),
            error_container: RgbaColor::rgb_hex(0x3a1c19),
            on_error_container: RgbaColor::rgb_hex(0xfb8c7a),
            surface: RgbaColor::rgb_hex(0x0d1013),
            on_surface: RgbaColor::rgb_hex(0xeceff2),
            on_surface_variant: RgbaColor::rgb_hex(0xa1a5aa),
            surface_container_low: RgbaColor::rgb_hex(0x06080b),
            surface_container: RgbaColor::rgb_hex(0x171a1d),
            surface_container_high: RgbaColor::rgb_hex(0x1c1e22),
            surface_container_highest: RgbaColor::rgb_hex(0x23262b),
            outline_variant: RgbaColor::rgba(1.0, 1.0, 1.0, 0.12),
            shadow: RgbaColor::rgba(0.0, 0.0, 0.0, 0.40),
            scrim: RgbaColor::rgba(0.0, 0.0, 0.0, 0.40),
            hover: RgbaColor::rgba(1.0, 1.0, 1.0, 0.08),
            on_hover: RgbaColor::rgb_hex(0xeceff2),
        }
    }

    pub fn light_default() -> Self {
        Self {
            primary: RgbaColor::rgb_hex(0x315b8f),
            on_primary: RgbaColor::rgb_hex(0xf2f4f6),
            primary_container: RgbaColor::rgb_hex(0xdce8f8),
            on_primary_container: RgbaColor::rgb_hex(0x2e5586),
            secondary: RgbaColor::rgb_hex(0x195c84),
            on_secondary: RgbaColor::rgb_hex(0xf2f4f6),
            secondary_container: RgbaColor::rgb_hex(0xd9ecf7),
            on_secondary_container: RgbaColor::rgb_hex(0x22587a),
            tertiary: RgbaColor::rgb_hex(0x146a43),
            on_tertiary: RgbaColor::rgb_hex(0xf2f4f6),
            tertiary_container: RgbaColor::rgb_hex(0xd6efe2),
            on_tertiary_container: RgbaColor::rgb_hex(0x15633f),
            error: RgbaColor::rgb_hex(0x942720),
            on_error: RgbaColor::rgb_hex(0xf2f4f6),
            error_container: RgbaColor::rgb_hex(0xf9dedb),
            on_error_container: RgbaColor::rgb_hex(0x922f28),
            surface: RgbaColor::rgb_hex(0xedf0f5),
            on_surface: RgbaColor::rgb_hex(0x1c2024),
            on_surface_variant: RgbaColor::rgb_hex(0x494d54),
            surface_container_low: RgbaColor::rgb_hex(0xe1e5ea),
            surface_container: RgbaColor::rgb_hex(0xf8fafd),
            surface_container_high: RgbaColor::rgb_hex(0xfcfdff),
            surface_container_highest: RgbaColor::rgb_hex(0xe6eaef),
            outline_variant: RgbaColor::rgba(0.0, 0.0, 0.0, 0.12),
            shadow: RgbaColor::rgba(0.0, 0.0, 0.0, 0.40),
            scrim: RgbaColor::rgba(0.0, 0.0, 0.0, 0.40),
            hover: RgbaColor::rgba(0.0, 0.0, 0.0, 0.06),
            on_hover: RgbaColor::rgb_hex(0x1c2024),
        }
    }

    pub fn from_theme_palette(p: &UiPalette) -> Self {
        Self {
            primary: p.primary,
            on_primary: p.on_primary,
            primary_container: p.primary_container,
            on_primary_container: p.on_primary_container,
            secondary: p.secondary,
            on_secondary: p.on_secondary,
            secondary_container: p.secondary_container,
            on_secondary_container: p.on_secondary_container,
            tertiary: p.tertiary,
            on_tertiary: p.on_tertiary,
            tertiary_container: p.tertiary_container,
            on_tertiary_container: p.on_tertiary_container,
            error: p.error,
            on_error: p.on_error,
            error_container: p.error_container,
            on_error_container: p.on_error_container,
            surface: p.surface,
            on_surface: p.on_surface,
            on_surface_variant: p.on_surface_variant,
            surface_container_low: p.surface_container_low,
            surface_container: p.surface_container,
            surface_container_high: p.surface_container_high,
            surface_container_highest: p.surface_container_highest,
            outline_variant: p.outline_variant,
            shadow: p.shadow,
            scrim: p.scrim,
            hover: p.hover,
            on_hover: p.on_hover,
        }
    }

    pub fn from_theme_style(style: &ThemeStyle) -> Self {
        if let Some(p) = style.resolved_palette {
            if p.surface == style.surface && p.primary == style.primary {
                return p;
            }
        }
        let light = luminance(style.surface) > 0.179;
        let base = if light {
            Self::light_default()
        } else {
            Self::dark_default()
        };
        let (low, high, highest) = if light {
            (
                mix(style.surface, RgbaColor::rgb_hex(0xffffff), 0.35),
                mix(style.surface, RgbaColor::rgb_hex(0x000000), 0.04),
                mix(style.surface, RgbaColor::rgb_hex(0x000000), 0.08),
            )
        } else {
            (
                mix(style.surface, RgbaColor::rgb_hex(0xffffff), 0.025),
                mix(style.surface, RgbaColor::rgb_hex(0xffffff), 0.095),
                mix(style.surface, RgbaColor::rgb_hex(0xffffff), 0.14),
            )
        };
        Self {
            primary: style.primary,
            on_primary: style.on_primary,
            primary_container: mix(style.primary, style.surface_variant, 0.55),
            on_primary_container: style.text,
            secondary_container: mix(style.surface_variant, style.primary, 0.12),
            on_secondary_container: style.text,
            tertiary_container: mix(style.surface_variant, style.primary, 0.2),
            on_tertiary_container: style.text,
            surface: style.surface,
            on_surface: style.text,
            on_surface_variant: style.muted,
            surface_container_low: low,
            surface_container: style.surface_variant,
            surface_container_high: high,
            surface_container_highest: highest,
            outline_variant: if style.outline.a > 0.0 {
                style.outline
            } else {
                base.outline_variant
            },
            error: style.danger,
            hover: if light {
                base.hover
            } else {
                RgbaColor::rgba(1.0, 1.0, 1.0, 0.08)
            },
            ..base
        }
    }
}

fn luminance(color: RgbaColor) -> f32 {
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

fn mix(a: RgbaColor, b: RgbaColor, amount: f32) -> RgbaColor {
    RgbaColor::rgba(
        a.r + (b.r - a.r) * amount,
        a.g + (b.g - a.g) * amount,
        a.b + (b.b - a.b) * amount,
        a.a + (b.a - a.a) * amount,
    )
}

#[cfg(test)]
mod tests {
    use super::{Palette, RgbaColor, ThemeStyle};

    #[test]
    fn resolved_palette_requires_matching_surface_and_primary() {
        let resolved = Palette::dark_default();
        let fallback = ThemeStyle::from_palette(&resolved);
        assert_eq!(fallback.resolved_palette, None);
        let style = ThemeStyle {
            resolved_palette: Some(resolved),
            ..fallback
        };
        assert_eq!(Palette::from_theme_style(&style), resolved);

        let color = RgbaColor::rgb_hex(0x123456);
        let changed_surface = ThemeStyle {
            surface: color,
            ..style.clone()
        };
        assert_eq!(Palette::from_theme_style(&changed_surface).surface, color);
        let changed_primary = ThemeStyle {
            primary: color,
            ..style
        };
        assert_eq!(Palette::from_theme_style(&changed_primary).primary, color);
    }

    #[test]
    fn fallback_honors_container_and_nontransparent_outline() {
        let mut style = ThemeStyle {
            surface_variant: RgbaColor::rgb_hex(0x202030),
            outline: RgbaColor::rgba(0.3, 0.4, 0.5, 0.6),
            ..ThemeStyle::dark_default()
        };
        let palette = Palette::from_theme_style(&style);
        assert_eq!(palette.surface_container, style.surface_variant);
        assert_eq!(palette.outline_variant, style.outline);

        style.outline = RgbaColor::clear();
        assert_eq!(
            Palette::from_theme_style(&style).outline_variant,
            Palette::dark_default().outline_variant
        );
    }
}
