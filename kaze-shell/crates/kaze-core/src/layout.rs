use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::theme::write_atomic;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LayoutPreset {
    #[default]
    Omarchy,
    Island,
    Swiss,
    Ghost,
}

impl LayoutPreset {
    pub const ALL: [Self; 4] = [Self::Omarchy, Self::Island, Self::Swiss, Self::Ghost];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Omarchy => "omarchy",
            Self::Island => "island",
            Self::Swiss => "swiss",
            Self::Ghost => "ghost",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Omarchy => "Omarchy (42px Left Rail)",
            Self::Island => "Island (Dynamic Island)",
            Self::Swiss => "Swiss (30px Text Strip)",
            Self::Ghost => "Ghost (Zero-Chrome Peek)",
        }
    }

    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "omarchy" | "omarchy-rail" | "rail" | "brutalist" => Some(Self::Omarchy),
            "island" | "dynamic-island" => Some(Self::Island),
            "swiss" | "swiss-grid" => Some(Self::Swiss),
            "ghost" | "ghost-zero" | "zero-bar" => Some(Self::Ghost),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Omarchy => Self::Island,
            Self::Island => Self::Swiss,
            Self::Swiss => Self::Ghost,
            Self::Ghost => Self::Omarchy,
        }
    }

    /// Hyprland global geometry options owned by this preset (strictly scoped to
    /// gaps/border/rounding/blur so `hypr/user.lua` monitors/input and edge-to-edge
    /// `kaze-share`/`present` workspace rules remain untouched).
    pub const fn hypr_geometry(self) -> HyprGeometrySpec {
        match self {
            Self::Omarchy => HyprGeometrySpec {
                gaps_in: 4,
                gaps_out: 8,
                border_size: 2,
                rounding: 0,
                blur_enabled: false,
            },
            Self::Island => HyprGeometrySpec {
                gaps_in: 6,
                gaps_out: 10,
                border_size: 2,
                rounding: 12,
                blur_enabled: true,
            },
            Self::Swiss => HyprGeometrySpec {
                gaps_in: 6,
                gaps_out: 12,
                border_size: 1,
                rounding: 0,
                blur_enabled: false,
            },
            Self::Ghost => HyprGeometrySpec {
                gaps_in: 0,
                gaps_out: 0,
                border_size: 1,
                rounding: 0,
                blur_enabled: false,
            },
        }
    }

    /// Corner radius shared by overlays (Control Center, OSD, Notify, Launcher)
    /// so every shell surface stays visually cohesive with the active preset.
    pub const fn overlay_corner_radius(self) -> f32 {
        match self {
            Self::Omarchy | Self::Swiss | Self::Ghost => 0.0,
            Self::Island => 14.0,
        }
    }

    pub const fn overlay_border_width(self) -> f32 {
        match self {
            Self::Swiss => 1.0,
            Self::Omarchy | Self::Island | Self::Ghost => 1.5,
        }
    }

    /// Effective overlay/popup opacity: solid contrast (`>= 0.96`) when the active
    /// preset disables compositor blur, or preserved translucency when blur is active.
    pub fn overlay_bg_opacity(self, configured: f32) -> f32 {
        let clamped = configured.clamp(0.1, 1.0);
        if self.hypr_geometry().blur_enabled {
            clamped.min(0.92)
        } else {
            clamped.max(0.96)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HyprGeometrySpec {
    pub gaps_in: u32,
    pub gaps_out: u32,
    pub border_size: u32,
    pub rounding: u32,
    pub blur_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedLayoutState {
    preset: LayoutPreset,
}

pub fn xdg_state_home() -> Result<PathBuf, String> {
    if let Some(xdg) = env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        let path = PathBuf::from(xdg);
        return if path.is_absolute() {
            Ok(path)
        } else {
            Err("XDG_STATE_HOME must be an absolute path".into())
        };
    }
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(".local").join("state"))
        .ok_or_else(|| "set HOME or XDG_STATE_HOME to an absolute path".into())
}

pub fn layout_state_path() -> Result<PathBuf, String> {
    Ok(xdg_state_home()?.join("kaze").join("layout-state.toml"))
}

pub fn load_persisted_preset(path: &Path) -> Option<LayoutPreset> {
    let raw = fs::read_to_string(path).ok()?;
    let parsed: PersistedLayoutState = toml::from_str(&raw).ok()?;
    Some(parsed.preset)
}

pub fn save_persisted_preset(path: &Path, preset: LayoutPreset) -> Result<(), String> {
    let content = format!(
        "# Auto-generated by kaze-shell layout engine.\npreset = \"{}\"\n",
        preset.as_str()
    );
    write_atomic(path, &content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::DirBuilderExt;

    #[test]
    fn preset_cycle_and_aliases_match_spec() {
        assert_eq!(LayoutPreset::Omarchy.next(), LayoutPreset::Island);
        assert_eq!(LayoutPreset::Island.next(), LayoutPreset::Swiss);
        assert_eq!(LayoutPreset::Swiss.next(), LayoutPreset::Ghost);
        assert_eq!(LayoutPreset::Ghost.next(), LayoutPreset::Omarchy);

        assert_eq!(
            LayoutPreset::from_name("omarchy"),
            Some(LayoutPreset::Omarchy)
        );
        assert_eq!(
            LayoutPreset::from_name("dynamic-island"),
            Some(LayoutPreset::Island)
        );
        assert_eq!(LayoutPreset::from_name("swiss"), Some(LayoutPreset::Swiss));
        assert_eq!(LayoutPreset::from_name("ghost"), Some(LayoutPreset::Ghost));
        assert_eq!(LayoutPreset::from_name("invalid"), None);
    }

    #[test]
    fn preset_hypr_geometry_matches_stage4a_spec() {
        let om = LayoutPreset::Omarchy.hypr_geometry();
        assert_eq!((om.gaps_in, om.gaps_out, om.rounding), (4, 8, 0));
        let is = LayoutPreset::Island.hypr_geometry();
        assert_eq!(
            (is.gaps_in, is.gaps_out, is.rounding, is.blur_enabled),
            (6, 10, 12, true)
        );
        let sw = LayoutPreset::Swiss.hypr_geometry();
        assert_eq!((sw.gaps_in, sw.gaps_out, sw.rounding), (6, 12, 0));
        let gh = LayoutPreset::Ghost.hypr_geometry();
        assert_eq!((gh.gaps_in, gh.gaps_out, gh.rounding), (0, 0, 0));

        assert_eq!(LayoutPreset::Swiss.overlay_border_width(), 1.0);
        assert_eq!(LayoutPreset::Omarchy.overlay_border_width(), 1.5);
        assert_eq!(LayoutPreset::Island.overlay_border_width(), 1.5);
        assert_eq!(LayoutPreset::Ghost.overlay_border_width(), 1.5);
        assert!(LayoutPreset::Omarchy.overlay_bg_opacity(0.88) >= 0.96);
        assert!(LayoutPreset::Swiss.overlay_bg_opacity(0.85) >= 0.96);
        assert!(LayoutPreset::Ghost.overlay_bg_opacity(0.90) >= 0.96);
        assert!((LayoutPreset::Island.overlay_bg_opacity(0.88) - 0.88).abs() < 1e-4);
        assert!((LayoutPreset::Island.overlay_bg_opacity(0.94) - 0.92).abs() < 1e-4);
    }

    #[test]
    fn persists_and_reloads_layout_state_toml() {
        let dir = env::temp_dir().join(format!("kaze-layout-state-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .expect("private state dir");
        let path = dir.join("layout-state.toml");
        assert_eq!(load_persisted_preset(&path), None);

        save_persisted_preset(&path, LayoutPreset::Swiss).expect("save swiss");
        assert_eq!(load_persisted_preset(&path), Some(LayoutPreset::Swiss));

        save_persisted_preset(&path, LayoutPreset::Island).expect("save island");
        assert_eq!(load_persisted_preset(&path), Some(LayoutPreset::Island));

        let _ = fs::remove_dir_all(&dir);
    }
}
