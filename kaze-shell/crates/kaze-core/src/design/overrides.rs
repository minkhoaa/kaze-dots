use serde::{Deserialize, Serialize};

use super::Alpha;

pub const ACCENT_CHROMA_MIN: f64 = 0.045;
pub const ACCENT_CHROMA_MAX: f64 = 0.100;
pub const BLUR_OPACITY_MIN: f32 = 0.88;
pub const DEFAULT_BLUR_OPACITY: f32 = 0.90;
pub const PRIMARY_BUTTON_MIN_WIDTH: u16 = 64;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DesignOverrides {
    pub accent: AccentOverrides,
    pub interactive: InteractiveOverrides,
    pub elevation: ElevationOverrides,
    pub components: ComponentOverrides,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AccentOverrides {
    pub max_chroma: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InteractiveOverrides {
    pub selection_tint: Option<SelectionTint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectionTint {
    #[serde(rename = "alpha_04")]
    Alpha04,
    #[serde(rename = "alpha_06")]
    Alpha06,
    #[serde(rename = "alpha_08")]
    Alpha08,
    #[serde(rename = "alpha_12")]
    Alpha12,
}

impl SelectionTint {
    const fn alpha(self) -> Alpha {
        match self {
            Self::Alpha04 => Alpha::A04,
            Self::Alpha06 => Alpha::A06,
            Self::Alpha08 => Alpha::A08,
            Self::Alpha12 => Alpha::A12,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ElevationOverrides {
    pub blur_opacity: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ComponentOverrides {
    pub button: ButtonOverrides,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ButtonOverrides {
    pub primary: PrimaryButtonOverrides,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrimaryButtonOverrides {
    pub min_width: Option<u16>,
}

impl DesignOverrides {
    pub fn validate(&self) -> Result<(), String> {
        if self
            .accent
            .max_chroma
            .is_some_and(|chroma| !(ACCENT_CHROMA_MIN..=ACCENT_CHROMA_MAX).contains(&chroma))
        {
            return Err("design.accent.max_chroma must be in 0.045..=0.100".into());
        }
        if self
            .elevation
            .blur_opacity
            .is_some_and(|opacity| !(BLUR_OPACITY_MIN..=1.0).contains(&opacity))
        {
            return Err("design.elevation.blur_opacity must be in 0.88..=1.0".into());
        }
        if self
            .components
            .button
            .primary
            .min_width
            .is_some_and(|width| !(40..=240).contains(&width))
        {
            return Err("design.components.button.primary.min_width must be in 40..=240".into());
        }
        Ok(())
    }

    pub(super) fn max_accent_chroma(&self) -> f64 {
        self.accent
            .max_chroma
            .filter(|chroma| (ACCENT_CHROMA_MIN..=ACCENT_CHROMA_MAX).contains(chroma))
            .unwrap_or(ACCENT_CHROMA_MAX)
    }

    pub(super) fn selection_alpha(&self) -> Alpha {
        self.interactive
            .selection_tint
            .unwrap_or(SelectionTint::Alpha12)
            .alpha()
    }

    pub(super) fn blur_opacity(&self) -> Alpha {
        Alpha(
            self.elevation
                .blur_opacity
                .filter(|alpha| (BLUR_OPACITY_MIN..=1.0).contains(alpha))
                .unwrap_or(DEFAULT_BLUR_OPACITY),
        )
    }

    pub(super) fn primary_width(&self) -> u16 {
        self.components
            .button
            .primary
            .min_width
            .filter(|width| (40..=240).contains(width))
            .unwrap_or(PRIMARY_BUTTON_MIN_WIDTH)
    }
}
