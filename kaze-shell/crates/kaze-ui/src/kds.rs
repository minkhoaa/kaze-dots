use std::env;
use std::fs;
use std::path::PathBuf;

use kaze_render::core::styles::ColorF;

use crate::{ColorRole, Palette};

pub const DEFAULT_UI_FONT_FAMILY: &str = "Rubik";
pub const TABULAR_FONT_FAMILY: &str = "Cascadia Code";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum LayoutPreset {
    #[default]
    Island,
    Zentui,
    Swiss,
    Ghost,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresetGeometry {
    pub panel_inset: f32,
    pub section_gap: f32,
    pub item_gap: f32,
    pub row_h: f32,
    pub control_h: f32,
    pub control_pad_x: f32,
    pub panel_radius: f32,
    pub card_radius: f32,
    pub control_radius: f32,
    pub bar_thickness: i32,
    pub bar_position: &'static str,
    pub blur_enabled: bool,
    pub panel_opacity: f32,
    pub hypr_gaps_in: i32,
    pub hypr_gaps_out: i32,
    pub hypr_border: i32,
    pub hypr_rounding: i32,
}

impl LayoutPreset {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "island" | "dynamic-island" | "hardware-notch" | "glass-studio" | "concave-notch"
            | "glass" | "macos" => Some(Self::Island),
            "zentui" | "omarchy" | "omarchy-rail" | "rail" | "brutalist" | "tui-hacker" | "tui"
            | "hacker" | "floating-rail" => Some(Self::Zentui),
            "swiss" | "swiss-grid" | "notion" | "corner-hud" | "floating-islands" | "retro-90s"
            | "retro" | "win95" | "pixel" | "cinema-frame" | "cinema" => Some(Self::Swiss),
            "ghost" | "ghost-zero" | "zero-bar" => Some(Self::Ghost),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Island => "island",
            Self::Zentui => "zentui",
            Self::Swiss => "swiss",
            Self::Ghost => "ghost",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Island => Self::Zentui,
            Self::Zentui => Self::Swiss,
            Self::Swiss => Self::Ghost,
            Self::Ghost => Self::Island,
        }
    }

    pub const fn geometry(self) -> PresetGeometry {
        match self {
            Self::Island => PresetGeometry {
                panel_inset: 16.0,
                section_gap: 16.0,
                item_gap: 8.0,
                row_h: 40.0,
                control_h: 36.0,
                control_pad_x: 12.0,
                panel_radius: 24.0,
                card_radius: 12.0,
                control_radius: 8.0,
                bar_thickness: 36,
                bar_position: "top",
                blur_enabled: true,
                panel_opacity: 0.92,
                hypr_gaps_in: 6,
                hypr_gaps_out: 10,
                hypr_border: 2,
                hypr_rounding: 12,
            },
            Self::Zentui => PresetGeometry {
                panel_inset: 12.0,
                section_gap: 12.0,
                item_gap: 6.0,
                row_h: 36.0,
                control_h: 32.0,
                control_pad_x: 10.0,
                panel_radius: 16.0,
                card_radius: 12.0,
                control_radius: 8.0,
                bar_thickness: 42,
                bar_position: "left",
                blur_enabled: false,
                panel_opacity: 0.98,
                hypr_gaps_in: 4,
                hypr_gaps_out: 8,
                hypr_border: 2,
                hypr_rounding: 0,
            },
            Self::Swiss => PresetGeometry {
                panel_inset: 12.0,
                section_gap: 12.0,
                item_gap: 4.0,
                row_h: 32.0,
                control_h: 32.0,
                control_pad_x: 8.0,
                panel_radius: 0.0,
                card_radius: 0.0,
                control_radius: 0.0,
                bar_thickness: 30,
                bar_position: "top",
                blur_enabled: false,
                panel_opacity: 1.0,
                hypr_gaps_in: 6,
                hypr_gaps_out: 12,
                hypr_border: 1,
                hypr_rounding: 0,
            },
            Self::Ghost => PresetGeometry {
                panel_inset: 16.0,
                section_gap: 16.0,
                item_gap: 8.0,
                row_h: 40.0,
                control_h: 36.0,
                control_pad_x: 12.0,
                panel_radius: 20.0,
                card_radius: 12.0,
                control_radius: 8.0,
                bar_thickness: 30,
                bar_position: "top",
                blur_enabled: false,
                panel_opacity: 0.98,
                hypr_gaps_in: 0,
                hypr_gaps_out: 0,
                hypr_border: 1,
                hypr_rounding: 0,
            },
        }
    }

    pub fn state_path() -> Option<PathBuf> {
        let base = env::var_os("XDG_STATE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
        Some(base.join("kaze/layout-state.toml"))
    }

    pub fn load_persisted() -> Self {
        let Some(path) = Self::state_path() else {
            return Self::default();
        };
        let Ok(content) = fs::read_to_string(path) else {
            return Self::default();
        };
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("preset") {
                if let Some((_, rhs)) = rest.split_once('=') {
                    let val = rhs.trim().trim_matches('"').trim_matches('\'');
                    if let Some(preset) = Self::parse(val) {
                        return preset;
                    }
                }
            }
        }
        Self::default()
    }

    pub fn persist(self) {
        let Some(path) = Self::state_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("toml.tmp");
        let body = format!("preset = \"{}\"\n", self.as_str());
        if fs::write(&tmp, body).is_ok() {
            let _ = fs::rename(&tmp, &path);
        }
    }
}

pub fn concentric_radius(outer: f32, inset: f32) -> f32 {
    (outer - inset).max(0.0)
}

pub fn is_dark_surface(surface: ColorF) -> bool {
    let luma = 0.2126 * surface.r + 0.7152 * surface.g + 0.0722 * surface.b;
    luma < 0.5
}

pub fn kds_inset_color(palette: &Palette) -> ColorF {
    let s = palette.color(ColorRole::Surface);
    let surface = ColorF::rgba(s.r, s.g, s.b, s.a);
    let low = palette.color(ColorRole::SurfaceContainerLow);
    let low_f = ColorF::rgba(low.r, low.g, low.b, 1.0);
    if is_dark_surface(surface) {
        if low_f.r < surface.r || low_f.g < surface.g || low_f.b < surface.b {
            low_f
        } else {
            ColorF::rgba(
                (surface.r * 0.62).clamp(0.0, 1.0),
                (surface.g * 0.62).clamp(0.0, 1.0),
                (surface.b * 0.62).clamp(0.0, 1.0),
                1.0,
            )
        }
    } else {
        ColorF::rgba(
            (surface.r * 0.94).clamp(0.0, 1.0),
            (surface.g * 0.94).clamp(0.0, 1.0),
            (surface.b * 0.94).clamp(0.0, 1.0),
            1.0,
        )
    }
}

pub fn kds_hairline_decorative(palette: &Palette) -> ColorF {
    let s = palette.color(ColorRole::Surface);
    if is_dark_surface(ColorF::rgba(s.r, s.g, s.b, s.a)) {
        ColorF::rgba(1.0, 1.0, 1.0, 0.08)
    } else {
        ColorF::rgba(0.0, 0.0, 0.0, 0.09)
    }
}

pub fn kds_hairline_control(palette: &Palette) -> ColorF {
    let s = palette.color(ColorRole::Surface);
    if is_dark_surface(ColorF::rgba(s.r, s.g, s.b, s.a)) {
        ColorF::rgba(1.0, 1.0, 1.0, 0.16)
    } else {
        ColorF::rgba(0.0, 0.0, 0.0, 0.16)
    }
}

pub fn kds_specular_top(palette: &Palette) -> ColorF {
    let s = palette.color(ColorRole::Surface);
    if is_dark_surface(ColorF::rgba(s.r, s.g, s.b, s.a)) {
        ColorF::rgba(1.0, 1.0, 1.0, 0.06)
    } else {
        ColorF::transparent()
    }
}

pub fn kds_tonal_shift(base: ColorF, delta_l: f32, dark: bool) -> ColorF {
    let shift = if dark { delta_l } else { -delta_l };
    ColorF::rgba(
        (base.r + shift).clamp(0.0, 1.0),
        (base.g + shift).clamp(0.0, 1.0),
        (base.b + shift).clamp(0.0, 1.0),
        base.a,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_aliases_cycle_and_radii_follow_kds() {
        assert_eq!(
            LayoutPreset::parse("dynamic-island"),
            Some(LayoutPreset::Island)
        );
        assert_eq!(
            LayoutPreset::parse("omarchy-rail"),
            Some(LayoutPreset::Zentui)
        );
        assert_eq!(LayoutPreset::parse("swiss-grid"), Some(LayoutPreset::Swiss));
        assert_eq!(LayoutPreset::parse("ghost-zero"), Some(LayoutPreset::Ghost));
        assert_eq!(LayoutPreset::Island.next(), LayoutPreset::Zentui);
        assert_eq!(LayoutPreset::Zentui.next(), LayoutPreset::Swiss);
        assert_eq!(LayoutPreset::Swiss.next(), LayoutPreset::Ghost);
        assert_eq!(LayoutPreset::Ghost.next(), LayoutPreset::Island);

        let island = LayoutPreset::Island.geometry();
        assert_eq!(
            (
                island.panel_radius,
                island.card_radius,
                island.control_radius
            ),
            (24.0, 12.0, 8.0)
        );
        let swiss = LayoutPreset::Swiss.geometry();
        assert_eq!(
            (swiss.panel_radius, swiss.card_radius, swiss.control_radius),
            (0.0, 0.0, 0.0)
        );
        assert_eq!(concentric_radius(12.0, 6.0), 6.0);
        assert_eq!(concentric_radius(4.0, 8.0), 0.0);
    }
}
