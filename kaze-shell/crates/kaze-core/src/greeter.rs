use crate::{Color, LayoutPreset, PaletteColors};
use serde::{Deserialize, Serialize};

pub const CACHE_DIR: &str = "/var/cache/kaze-greeter";
pub const BUNDLE: &str = "greeter.toml";

/// The only state allowed to cross from a logged-in session to the greeter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GreeterBundle {
    pub font: String,
    pub sans_font: String,
    pub clock_font: String,
    pub font_scale: f32,
    pub layout: LayoutPreset,
    pub locale: String,
    pub colors: GreeterColors,
    pub wallpaper: Option<String>,
    pub avatar: Option<String>,
}

impl Default for GreeterBundle {
    fn default() -> Self {
        Self {
            font: "CaskaydiaCove Nerd Font".into(),
            sans_font: "Rubik".into(),
            clock_font: "Rubik".into(),
            font_scale: 1.0,
            layout: LayoutPreset::Omarchy,
            locale: "en".into(),
            colors: GreeterColors::default(),
            wallpaper: None,
            avatar: None,
        }
    }
}

fn sanitize_font(font: &str, fallback: String) -> String {
    let font = font.trim();
    if !font.is_empty()
        && font.len() <= 96
        && font
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '+' | '_' | '.'))
    {
        font.into()
    } else {
        fallback
    }
}

impl GreeterBundle {
    pub fn new(font: &str, scale: f32, layout: LayoutPreset, colors: &PaletteColors) -> Self {
        let defaults = Self::default();
        Self::with_fonts(
            font,
            &defaults.sans_font,
            &defaults.clock_font,
            scale,
            layout,
            colors,
        )
    }

    pub fn with_fonts(
        font: &str,
        sans_font: &str,
        clock_font: &str,
        scale: f32,
        layout: LayoutPreset,
        colors: &PaletteColors,
    ) -> Self {
        let defaults = Self::default();
        Self {
            font: sanitize_font(font, defaults.font),
            sans_font: sanitize_font(sans_font, defaults.sans_font),
            clock_font: sanitize_font(clock_font, defaults.clock_font),
            font_scale: if scale.is_finite() {
                scale.clamp(0.75, 2.0)
            } else {
                1.0
            },
            layout,
            locale: "en".into(),
            colors: GreeterColors::from(colors),
            wallpaper: None,
            avatar: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GreeterColors {
    pub surface: String,
    pub surface_container: String,
    pub on_surface: String,
    pub on_surface_variant: String,
    pub accent: String,
    pub on_accent: String,
    pub error: String,
    pub outline: String,
}

impl Default for GreeterColors {
    fn default() -> Self {
        Self {
            surface: "#1f1f28".into(),
            surface_container: "#252533".into(),
            on_surface: "#ebeef5".into(),
            on_surface_variant: "#c8cddc".into(),
            accent: "#7aa2f7".into(),
            on_accent: "#16161e".into(),
            error: "#f38ba8".into(),
            outline: "#646b8b".into(),
        }
    }
}

impl From<&PaletteColors> for GreeterColors {
    fn from(colors: &PaletteColors) -> Self {
        let c = Color::to_hex_rgb;
        Self {
            surface: c(colors.surface_color()),
            surface_container: c(colors.surface_container_color()),
            on_surface: c(colors.on_surface_color()),
            on_surface_variant: c(colors.on_surface_variant_color()),
            accent: c(colors.primary_color()),
            on_accent: c(colors.on_primary_color()),
            error: c(colors.error_color()),
            outline: c(colors.outline_color()),
        }
    }
}
