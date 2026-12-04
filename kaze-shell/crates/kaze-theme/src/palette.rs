use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::color::{lerp_rgba, RgbaColor};

pub type TokenMap = HashMap<String, u32>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GeneratedPalette {
    pub dark: TokenMap,
    pub light: TokenMap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

pub const COLOR_ROLE_TOKENS: [(ColorRole, &str); 28] = [
    (ColorRole::Primary, "primary"),
    (ColorRole::OnPrimary, "on_primary"),
    (ColorRole::PrimaryContainer, "primary_container"),
    (ColorRole::OnPrimaryContainer, "on_primary_container"),
    (ColorRole::Secondary, "secondary"),
    (ColorRole::OnSecondary, "on_secondary"),
    (ColorRole::SecondaryContainer, "secondary_container"),
    (ColorRole::OnSecondaryContainer, "on_secondary_container"),
    (ColorRole::Tertiary, "tertiary"),
    (ColorRole::OnTertiary, "on_tertiary"),
    (ColorRole::TertiaryContainer, "tertiary_container"),
    (ColorRole::OnTertiaryContainer, "on_tertiary_container"),
    (ColorRole::Error, "error"),
    (ColorRole::OnError, "on_error"),
    (ColorRole::ErrorContainer, "error_container"),
    (ColorRole::OnErrorContainer, "on_error_container"),
    (ColorRole::Surface, "surface"),
    (ColorRole::OnSurface, "on_surface"),
    (ColorRole::OnSurfaceVariant, "on_surface_variant"),
    (ColorRole::SurfaceContainerLow, "surface_container_low"),
    (ColorRole::SurfaceContainer, "surface_container"),
    (ColorRole::SurfaceContainerHigh, "surface_container_high"),
    (
        ColorRole::SurfaceContainerHighest,
        "surface_container_highest",
    ),
    (ColorRole::OutlineVariant, "outline_variant"),
    (ColorRole::Shadow, "shadow"),
    (ColorRole::Scrim, "scrim"),
    (ColorRole::Hover, "hover"),
    (ColorRole::OnHover, "on_hover"),
];

pub fn color_role_from_token(token: &str) -> Option<ColorRole> {
    COLOR_ROLE_TOKENS
        .iter()
        .find_map(|&(role, name)| (name == token).then_some(role))
}

pub fn color_role_token(role: ColorRole) -> &'static str {
    COLOR_ROLE_TOKENS
        .iter()
        .find_map(|&(candidate, name)| (candidate == role).then_some(name))
        .unwrap_or("primary")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UiPalette {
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

impl UiPalette {
    pub fn color_for_role(&self, role: ColorRole) -> RgbaColor {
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
}

pub fn lerp_ui_palette(a: &UiPalette, b: &UiPalette, t: f32) -> UiPalette {
    UiPalette {
        primary: lerp_rgba(a.primary, b.primary, t),
        on_primary: lerp_rgba(a.on_primary, b.on_primary, t),
        primary_container: lerp_rgba(a.primary_container, b.primary_container, t),
        on_primary_container: lerp_rgba(a.on_primary_container, b.on_primary_container, t),
        secondary: lerp_rgba(a.secondary, b.secondary, t),
        on_secondary: lerp_rgba(a.on_secondary, b.on_secondary, t),
        secondary_container: lerp_rgba(a.secondary_container, b.secondary_container, t),
        on_secondary_container: lerp_rgba(a.on_secondary_container, b.on_secondary_container, t),
        tertiary: lerp_rgba(a.tertiary, b.tertiary, t),
        on_tertiary: lerp_rgba(a.on_tertiary, b.on_tertiary, t),
        tertiary_container: lerp_rgba(a.tertiary_container, b.tertiary_container, t),
        on_tertiary_container: lerp_rgba(a.on_tertiary_container, b.on_tertiary_container, t),
        error: lerp_rgba(a.error, b.error, t),
        on_error: lerp_rgba(a.on_error, b.on_error, t),
        error_container: lerp_rgba(a.error_container, b.error_container, t),
        on_error_container: lerp_rgba(a.on_error_container, b.on_error_container, t),
        surface: lerp_rgba(a.surface, b.surface, t),
        on_surface: lerp_rgba(a.on_surface, b.on_surface, t),
        on_surface_variant: lerp_rgba(a.on_surface_variant, b.on_surface_variant, t),
        surface_container_low: lerp_rgba(a.surface_container_low, b.surface_container_low, t),
        surface_container: lerp_rgba(a.surface_container, b.surface_container, t),
        surface_container_high: lerp_rgba(a.surface_container_high, b.surface_container_high, t),
        surface_container_highest: lerp_rgba(
            a.surface_container_highest,
            b.surface_container_highest,
            t,
        ),
        outline_variant: lerp_rgba(a.outline_variant, b.outline_variant, t),
        shadow: lerp_rgba(a.shadow, b.shadow, t),
        scrim: lerp_rgba(a.scrim, b.scrim, t),
        hover: lerp_rgba(a.hover, b.hover, t),
        on_hover: lerp_rgba(a.on_hover, b.on_hover, t),
    }
}
