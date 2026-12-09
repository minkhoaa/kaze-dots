use std::collections::HashMap;
use std::rc::Rc;

use crate::color::{
    argb_from_rgb, blue_from_int, cam_from_int, diff_degrees, fix_if_disliked, green_from_int,
    int_from_lab, is_opaque, lab_from_int, lerp, red_from_int, sanitize_degrees_double,
    sanitize_degrees_int, Argb, Hct, Lab, TemperatureCache, TonalPalette,
};
use crate::contrast::{darker, darker_unsafe, lighter, lighter_unsafe, ratio_of_tones};
use crate::fixed_palette::{set_generated_hover_tokens, synthesize_terminal_palette_tokens};
use crate::palette::{GeneratedPalette, TokenMap};
use crate::scheme::Scheme;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum M3Variant {
    Monochrome,
    Neutral,
    TonalSpot,
    Vibrant,
    Expressive,
    Fidelity,
    Content,
    Rainbow,
    FruitSalad,
}

#[derive(Clone, Copy, Debug)]
pub struct ContrastCurve {
    pub low: f64,
    pub normal: f64,
    pub medium: f64,
    pub high: f64,
}

impl ContrastCurve {
    pub const fn new(low: f64, normal: f64, medium: f64, high: f64) -> Self {
        Self {
            low,
            normal,
            medium,
            high,
        }
    }

    pub fn get(self, contrast_level: f64) -> f64 {
        if contrast_level <= -1.0 {
            self.low
        } else if contrast_level < 0.0 {
            lerp(self.low, self.normal, contrast_level + 1.0)
        } else if contrast_level < 0.5 {
            lerp(self.normal, self.medium, contrast_level / 0.5)
        } else if contrast_level < 1.0 {
            lerp(self.medium, self.high, (contrast_level - 0.5) / 0.5)
        } else {
            self.high
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TonePolarity {
    Darker,
    Lighter,
    Nearer,
    Farther,
}

#[derive(Clone)]
pub struct ToneDeltaPair {
    pub role_a: DynamicColor,
    pub role_b: DynamicColor,
    pub delta: f64,
    pub polarity: TonePolarity,
    pub stay_together: bool,
}

#[derive(Clone)]
pub struct DynamicScheme {
    pub source_color_hct: Hct,
    pub variant: M3Variant,
    pub is_dark: bool,
    pub contrast_level: f64,
    pub primary_palette: TonalPalette,
    pub secondary_palette: TonalPalette,
    pub tertiary_palette: TonalPalette,
    pub neutral_palette: TonalPalette,
    pub neutral_variant_palette: TonalPalette,
    pub error_palette: TonalPalette,
}

impl DynamicScheme {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source_color_hct: Hct,
        variant: M3Variant,
        contrast_level: f64,
        is_dark: bool,
        primary_palette: TonalPalette,
        secondary_palette: TonalPalette,
        tertiary_palette: TonalPalette,
        neutral_palette: TonalPalette,
        neutral_variant_palette: TonalPalette,
        error_palette: Option<TonalPalette>,
    ) -> Self {
        Self {
            source_color_hct,
            variant,
            is_dark,
            contrast_level,
            primary_palette,
            secondary_palette,
            tertiary_palette,
            neutral_palette,
            neutral_variant_palette,
            error_palette: error_palette
                .unwrap_or_else(|| TonalPalette::from_hue_and_chroma(25.0, 84.0)),
        }
    }

    pub fn get_rotated_hue(source_color: Hct, hues: &[f64], rotations: &[f64]) -> f64 {
        let source_hue = source_color.hue();
        if rotations.len() == 1 {
            return sanitize_degrees_double(source_hue + rotations[0]);
        }
        for i in 0..hues.len().saturating_sub(1) {
            if hues[i] < source_hue && source_hue < hues[i + 1] {
                return sanitize_degrees_double(source_hue + rotations[i]);
            }
        }
        source_hue
    }

    pub fn tonal_spot(source: Hct, is_dark: bool, contrast_level: f64) -> Self {
        Self::new(
            source,
            M3Variant::TonalSpot,
            contrast_level,
            is_dark,
            TonalPalette::from_hue_and_chroma(source.hue(), 36.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 16.0),
            TonalPalette::from_hue_and_chroma(sanitize_degrees_double(source.hue() + 60.0), 24.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 6.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 8.0),
            None,
        )
    }

    pub fn vibrant(source: Hct, is_dark: bool, contrast_level: f64) -> Self {
        const HUES: [f64; 9] = [0.0, 41.0, 61.0, 101.0, 131.0, 181.0, 251.0, 301.0, 360.0];
        const SECONDARY_ROTATIONS: [f64; 9] =
            [18.0, 15.0, 10.0, 12.0, 15.0, 18.0, 15.0, 12.0, 12.0];
        const TERTIARY_ROTATIONS: [f64; 9] = [35.0, 30.0, 20.0, 25.0, 30.0, 35.0, 30.0, 25.0, 25.0];
        Self::new(
            source,
            M3Variant::Vibrant,
            contrast_level,
            is_dark,
            TonalPalette::from_hue_and_chroma(source.hue(), 200.0),
            TonalPalette::from_hue_and_chroma(
                Self::get_rotated_hue(source, &HUES, &SECONDARY_ROTATIONS),
                24.0,
            ),
            TonalPalette::from_hue_and_chroma(
                Self::get_rotated_hue(source, &HUES, &TERTIARY_ROTATIONS),
                32.0,
            ),
            TonalPalette::from_hue_and_chroma(source.hue(), 10.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 12.0),
            None,
        )
    }

    pub fn expressive(source: Hct, is_dark: bool, contrast_level: f64) -> Self {
        const HUES: [f64; 9] = [0.0, 21.0, 51.0, 121.0, 151.0, 191.0, 271.0, 321.0, 360.0];
        const SECONDARY_ROTATIONS: [f64; 9] =
            [45.0, 95.0, 45.0, 20.0, 45.0, 90.0, 45.0, 45.0, 45.0];
        const TERTIARY_ROTATIONS: [f64; 9] =
            [120.0, 120.0, 20.0, 45.0, 20.0, 15.0, 20.0, 120.0, 120.0];
        Self::new(
            source,
            M3Variant::Expressive,
            contrast_level,
            is_dark,
            TonalPalette::from_hue_and_chroma(sanitize_degrees_double(source.hue() + 240.0), 40.0),
            TonalPalette::from_hue_and_chroma(
                Self::get_rotated_hue(source, &HUES, &SECONDARY_ROTATIONS),
                24.0,
            ),
            TonalPalette::from_hue_and_chroma(
                Self::get_rotated_hue(source, &HUES, &TERTIARY_ROTATIONS),
                32.0,
            ),
            TonalPalette::from_hue_and_chroma(sanitize_degrees_double(source.hue() + 15.0), 8.0),
            TonalPalette::from_hue_and_chroma(sanitize_degrees_double(source.hue() + 15.0), 12.0),
            None,
        )
    }

    pub fn fidelity(source: Hct, is_dark: bool, contrast_level: f64) -> Self {
        let mut cache = TemperatureCache::new(source);
        let tertiary = fix_if_disliked(cache.get_complement());
        Self::new(
            source,
            M3Variant::Fidelity,
            contrast_level,
            is_dark,
            TonalPalette::from_hue_and_chroma(source.hue(), source.chroma()),
            TonalPalette::from_hue_and_chroma(
                source.hue(),
                (source.chroma() - 32.0).max(source.chroma() * 0.5),
            ),
            TonalPalette::from_hct(tertiary),
            TonalPalette::from_hue_and_chroma(source.hue(), source.chroma() / 8.0),
            TonalPalette::from_hue_and_chroma(source.hue(), source.chroma() / 8.0 + 4.0),
            None,
        )
    }

    pub fn content(source: Hct, is_dark: bool, contrast_level: f64) -> Self {
        let mut cache = TemperatureCache::new(source);
        let analogous = cache.get_analogous_colors(3, 6);
        let tertiary = fix_if_disliked(analogous.get(2).copied().unwrap_or(source));
        Self::new(
            source,
            M3Variant::Content,
            contrast_level,
            is_dark,
            TonalPalette::from_hue_and_chroma(source.hue(), source.chroma()),
            TonalPalette::from_hue_and_chroma(
                source.hue(),
                (source.chroma() - 32.0).max(source.chroma() * 0.5),
            ),
            TonalPalette::from_hct(tertiary),
            TonalPalette::from_hue_and_chroma(source.hue(), source.chroma() / 8.0),
            TonalPalette::from_hue_and_chroma(source.hue(), source.chroma() / 8.0 + 4.0),
            None,
        )
    }

    pub fn monochrome(source: Hct, is_dark: bool, contrast_level: f64) -> Self {
        Self::new(
            source,
            M3Variant::Monochrome,
            contrast_level,
            is_dark,
            TonalPalette::from_hue_and_chroma(source.hue(), 0.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 0.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 0.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 0.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 0.0),
            None,
        )
    }

    pub fn neutral(source: Hct, is_dark: bool, contrast_level: f64) -> Self {
        Self::new(
            source,
            M3Variant::Neutral,
            contrast_level,
            is_dark,
            TonalPalette::from_hue_and_chroma(source.hue(), 12.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 8.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 16.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 2.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 2.0),
            None,
        )
    }

    pub fn fruit_salad(source: Hct, is_dark: bool, contrast_level: f64) -> Self {
        Self::new(
            source,
            M3Variant::FruitSalad,
            contrast_level,
            is_dark,
            TonalPalette::from_hue_and_chroma(sanitize_degrees_double(source.hue() - 50.0), 48.0),
            TonalPalette::from_hue_and_chroma(sanitize_degrees_double(source.hue() - 50.0), 36.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 36.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 10.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 16.0),
            None,
        )
    }

    pub fn rainbow(source: Hct, is_dark: bool, contrast_level: f64) -> Self {
        Self::new(
            source,
            M3Variant::Rainbow,
            contrast_level,
            is_dark,
            TonalPalette::from_hue_and_chroma(source.hue(), 48.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 16.0),
            TonalPalette::from_hue_and_chroma(sanitize_degrees_double(source.hue() + 60.0), 24.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 0.0),
            TonalPalette::from_hue_and_chroma(source.hue(), 0.0),
            None,
        )
    }

    pub fn from_variant(
        source: Hct,
        variant: M3Variant,
        is_dark: bool,
        contrast_level: f64,
    ) -> Self {
        match variant {
            M3Variant::TonalSpot => Self::tonal_spot(source, is_dark, contrast_level),
            M3Variant::Vibrant => Self::vibrant(source, is_dark, contrast_level),
            M3Variant::Expressive => Self::expressive(source, is_dark, contrast_level),
            M3Variant::Fidelity => Self::fidelity(source, is_dark, contrast_level),
            M3Variant::Content => Self::content(source, is_dark, contrast_level),
            M3Variant::Monochrome => Self::monochrome(source, is_dark, contrast_level),
            M3Variant::Neutral => Self::neutral(source, is_dark, contrast_level),
            M3Variant::FruitSalad => Self::fruit_salad(source, is_dark, contrast_level),
            M3Variant::Rainbow => Self::rainbow(source, is_dark, contrast_level),
        }
    }

    pub fn from_scheme(source: Hct, scheme: Scheme, is_dark: bool, contrast_level: f64) -> Self {
        match scheme {
            Scheme::TonalSpot => Self::tonal_spot(source, is_dark, contrast_level),
            Scheme::Content => Self::content(source, is_dark, contrast_level),
            Scheme::FruitSalad => Self::fruit_salad(source, is_dark, contrast_level),
            Scheme::Rainbow => Self::rainbow(source, is_dark, contrast_level),
            Scheme::Monochrome => Self::monochrome(source, is_dark, contrast_level),
            _ => Self::tonal_spot(source, is_dark, contrast_level),
        }
    }
}

pub fn tone_prefers_light_foreground(tone: f64) -> bool {
    tone.round() < 60.0
}

pub fn tone_allows_light_foreground(tone: f64) -> bool {
    tone.round() <= 49.0
}

pub fn enable_light_foreground(tone: f64) -> f64 {
    if tone_prefers_light_foreground(tone) && !tone_allows_light_foreground(tone) {
        49.0
    } else {
        tone
    }
}

pub fn foreground_tone(bg_tone: f64, ratio: f64) -> f64 {
    let lighter_tone = lighter_unsafe(bg_tone, ratio);
    let darker_tone = darker_unsafe(bg_tone, ratio);
    let lighter_ratio = ratio_of_tones(lighter_tone, bg_tone);
    let darker_ratio = ratio_of_tones(darker_tone, bg_tone);
    let prefer_lighter = tone_prefers_light_foreground(bg_tone);

    if prefer_lighter {
        let negligible_difference = (lighter_ratio - darker_ratio).abs() < 0.1
            && lighter_ratio < ratio
            && darker_ratio < ratio;
        if lighter_ratio >= ratio || lighter_ratio >= darker_ratio || negligible_difference {
            lighter_tone
        } else {
            darker_tone
        }
    } else if darker_ratio >= ratio || darker_ratio >= lighter_ratio {
        darker_tone
    } else {
        lighter_tone
    }
}

type PaletteFn = Rc<dyn Fn(&DynamicScheme) -> TonalPalette>;
type ToneFn = Rc<dyn Fn(&DynamicScheme) -> f64>;
type BgFn = Rc<dyn Fn(&DynamicScheme) -> DynamicColor>;
type PairFn = Rc<dyn Fn(&DynamicScheme) -> ToneDeltaPair>;

#[derive(Clone)]
pub struct DynamicColor {
    pub name: &'static str,
    palette: PaletteFn,
    tone: ToneFn,
    is_background: bool,
    background: Option<BgFn>,
    second_background: Option<BgFn>,
    contrast_curve: Option<ContrastCurve>,
    tone_delta_pair: Option<PairFn>,
}

impl DynamicColor {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        name: &'static str,
        palette: impl Fn(&DynamicScheme) -> TonalPalette + 'static,
        tone: impl Fn(&DynamicScheme) -> f64 + 'static,
        is_background: bool,
        background: Option<BgFn>,
        second_background: Option<BgFn>,
        contrast_curve: Option<ContrastCurve>,
        tone_delta_pair: Option<PairFn>,
    ) -> Self {
        Self {
            name,
            palette: Rc::new(palette),
            tone: Rc::new(tone),
            is_background,
            background,
            second_background,
            contrast_curve,
            tone_delta_pair,
        }
    }

    pub fn from_palette(
        name: &'static str,
        palette: impl Fn(&DynamicScheme) -> TonalPalette + 'static,
        tone: impl Fn(&DynamicScheme) -> f64 + 'static,
    ) -> Self {
        Self::new(name, palette, tone, false, None, None, None, None)
    }

    pub fn get_argb(&self, scheme: &DynamicScheme) -> Argb {
        (self.palette)(scheme).get(self.get_tone(scheme))
    }

    pub fn get_hct(&self, scheme: &DynamicScheme) -> Hct {
        Hct::from_argb(self.get_argb(scheme))
    }

    pub fn get_tone(&self, scheme: &DynamicScheme) -> f64 {
        let decreasing_contrast = scheme.contrast_level < 0.0;

        if let Some(ref pair_fn) = self.tone_delta_pair {
            let pair = pair_fn(scheme);
            let role_a = pair.role_a;
            let role_b = pair.role_b;
            let delta = pair.delta;
            let polarity = pair.polarity;
            let stay_together = pair.stay_together;

            let bg_tone = self
                .background
                .as_ref()
                .map_or(0.0, |bg| bg(scheme).get_tone(scheme));

            let a_is_nearer = polarity == TonePolarity::Nearer
                || (polarity == TonePolarity::Lighter && !scheme.is_dark)
                || (polarity == TonePolarity::Darker && scheme.is_dark);
            let (nearer, farther) = if a_is_nearer {
                (role_a, role_b)
            } else {
                (role_b, role_a)
            };
            let am_nearer = self.name == nearer.name;
            let expansion_dir = if scheme.is_dark { 1.0 } else { -1.0 };

            let n_contrast = nearer
                .contrast_curve
                .map_or(1.0, |c| c.get(scheme.contrast_level));
            let f_contrast = farther
                .contrast_curve
                .map_or(1.0, |c| c.get(scheme.contrast_level));

            let n_initial_tone = (nearer.tone)(scheme);
            let mut n_tone = if ratio_of_tones(bg_tone, n_initial_tone) >= n_contrast {
                n_initial_tone
            } else {
                foreground_tone(bg_tone, n_contrast)
            };
            let f_initial_tone = (farther.tone)(scheme);
            let mut f_tone = if ratio_of_tones(bg_tone, f_initial_tone) >= f_contrast {
                f_initial_tone
            } else {
                foreground_tone(bg_tone, f_contrast)
            };

            if decreasing_contrast {
                n_tone = foreground_tone(bg_tone, n_contrast);
                f_tone = foreground_tone(bg_tone, f_contrast);
            }

            if (f_tone - n_tone) * expansion_dir < delta {
                f_tone = (n_tone + delta * expansion_dir).clamp(0.0, 100.0);
                if (f_tone - n_tone) * expansion_dir < delta {
                    n_tone = (f_tone - delta * expansion_dir).clamp(0.0, 100.0);
                }
            }

            if (50.0..60.0).contains(&n_tone) {
                if expansion_dir > 0.0 {
                    n_tone = 60.0;
                    f_tone = f_tone.max(n_tone + delta * expansion_dir);
                } else {
                    n_tone = 49.0;
                    f_tone = f_tone.min(n_tone + delta * expansion_dir);
                }
            } else if (50.0..60.0).contains(&f_tone) {
                if stay_together {
                    if expansion_dir > 0.0 {
                        n_tone = 60.0;
                        f_tone = f_tone.max(n_tone + delta * expansion_dir);
                    } else {
                        n_tone = 49.0;
                        f_tone = f_tone.min(n_tone + delta * expansion_dir);
                    }
                } else if expansion_dir > 0.0 {
                    f_tone = 60.0;
                } else {
                    f_tone = 49.0;
                }
            }

            return if am_nearer { n_tone } else { f_tone };
        }

        let mut answer = (self.tone)(scheme);
        let Some(ref bg_fn) = self.background else {
            return answer;
        };
        let bg_tone = bg_fn(scheme).get_tone(scheme);
        let desired_ratio = self
            .contrast_curve
            .map_or(1.0, |c| c.get(scheme.contrast_level));

        if ratio_of_tones(bg_tone, answer) < desired_ratio {
            answer = foreground_tone(bg_tone, desired_ratio);
        }
        if decreasing_contrast {
            answer = foreground_tone(bg_tone, desired_ratio);
        }
        if self.is_background && (50.0..60.0).contains(&answer) {
            answer = if ratio_of_tones(49.0, bg_tone) >= desired_ratio {
                49.0
            } else {
                60.0
            };
        }

        if let Some(ref bg2_fn) = self.second_background {
            let bg_tone_1 = bg_tone;
            let bg_tone_2 = bg2_fn(scheme).get_tone(scheme);
            let upper = bg_tone_1.max(bg_tone_2);
            let lower = bg_tone_1.min(bg_tone_2);

            if ratio_of_tones(upper, answer) >= desired_ratio
                && ratio_of_tones(lower, answer) >= desired_ratio
            {
                return answer;
            }

            let light_option = lighter(upper, desired_ratio);
            let dark_option = darker(lower, desired_ratio);

            let mut availables = Vec::with_capacity(2);
            if light_option != -1.0 {
                availables.push(light_option);
            }
            if dark_option != -1.0 {
                availables.push(dark_option);
            }

            let prefers_light = tone_prefers_light_foreground(bg_tone_1)
                || tone_prefers_light_foreground(bg_tone_2);
            if prefers_light {
                return if light_option < 0.0 {
                    100.0
                } else {
                    light_option
                };
            }
            if availables.len() == 1 {
                return availables[0];
            }
            return if dark_option < 0.0 { 0.0 } else { dark_option };
        }

        answer
    }
}

fn is_fidelity(scheme: &DynamicScheme) -> bool {
    matches!(scheme.variant, M3Variant::Fidelity | M3Variant::Content)
}

fn is_monochrome(scheme: &DynamicScheme) -> bool {
    scheme.variant == M3Variant::Monochrome
}

fn find_desired_chroma_by_tone(hue: f64, chroma: f64, tone: f64, by_decreasing_tone: bool) -> f64 {
    if !hue.is_finite() || !chroma.is_finite() || !tone.is_finite() {
        return if tone.is_finite() {
            tone.clamp(0.0, 100.0)
        } else {
            50.0
        };
    }
    let mut answer = tone.clamp(0.0, 100.0);
    let mut closest = Hct::new(hue, chroma, answer);
    if closest.chroma() < chroma {
        let mut chroma_peak = closest.chroma();
        while closest.chroma() < chroma {
            answer += if by_decreasing_tone { -1.0 } else { 1.0 };
            if !(0.0..=100.0).contains(&answer) {
                break;
            }
            let potential = Hct::new(hue, chroma, answer);
            if chroma_peak > potential.chroma() {
                break;
            }
            if (potential.chroma() - chroma).abs() < 0.4 {
                break;
            }
            if (potential.chroma() - chroma).abs() < (closest.chroma() - chroma).abs() {
                closest = potential;
            }
            chroma_peak = chroma_peak.max(potential.chroma());
        }
    }
    answer.clamp(0.0, 100.0)
}

fn highest_surface(s: &DynamicScheme) -> DynamicColor {
    if s.is_dark {
        MaterialDynamicColors::surface_bright()
    } else {
        MaterialDynamicColors::surface_dim()
    }
}

pub struct MaterialDynamicColors;

impl MaterialDynamicColors {
    pub fn primary_palette_key_color() -> DynamicColor {
        DynamicColor::from_palette(
            "primary_palette_key_color",
            |s| s.primary_palette,
            |s| s.primary_palette.key_color().tone(),
        )
    }

    pub fn secondary_palette_key_color() -> DynamicColor {
        DynamicColor::from_palette(
            "secondary_palette_key_color",
            |s| s.secondary_palette,
            |s| s.secondary_palette.key_color().tone(),
        )
    }

    pub fn tertiary_palette_key_color() -> DynamicColor {
        DynamicColor::from_palette(
            "tertiary_palette_key_color",
            |s| s.tertiary_palette,
            |s| s.tertiary_palette.key_color().tone(),
        )
    }

    pub fn neutral_palette_key_color() -> DynamicColor {
        DynamicColor::from_palette(
            "neutral_palette_key_color",
            |s| s.neutral_palette,
            |s| s.neutral_palette.key_color().tone(),
        )
    }

    pub fn neutral_variant_palette_key_color() -> DynamicColor {
        DynamicColor::from_palette(
            "neutral_variant_palette_key_color",
            |s| s.neutral_variant_palette,
            |s| s.neutral_variant_palette.key_color().tone(),
        )
    }

    pub fn background() -> DynamicColor {
        DynamicColor::new(
            "background",
            |s| s.neutral_palette,
            |s| if s.is_dark { 6.0 } else { 98.0 },
            true,
            None,
            None,
            None,
            None,
        )
    }

    pub fn on_background() -> DynamicColor {
        DynamicColor::new(
            "on_background",
            |s| s.neutral_palette,
            |s| if s.is_dark { 90.0 } else { 10.0 },
            false,
            Some(Rc::new(|_| Self::background())),
            None,
            Some(ContrastCurve::new(3.0, 3.0, 4.5, 7.0)),
            None,
        )
    }

    pub fn surface() -> DynamicColor {
        DynamicColor::new(
            "surface",
            |s| s.neutral_palette,
            |s| if s.is_dark { 6.0 } else { 98.0 },
            true,
            None,
            None,
            None,
            None,
        )
    }

    pub fn surface_dim() -> DynamicColor {
        DynamicColor::new(
            "surface_dim",
            |s| s.neutral_palette,
            |s| {
                if s.is_dark {
                    6.0
                } else {
                    ContrastCurve::new(87.0, 87.0, 80.0, 75.0).get(s.contrast_level)
                }
            },
            true,
            None,
            None,
            None,
            None,
        )
    }

    pub fn surface_bright() -> DynamicColor {
        DynamicColor::new(
            "surface_bright",
            |s| s.neutral_palette,
            |s| {
                if s.is_dark {
                    ContrastCurve::new(24.0, 24.0, 29.0, 34.0).get(s.contrast_level)
                } else {
                    98.0
                }
            },
            true,
            None,
            None,
            None,
            None,
        )
    }

    pub fn surface_container_lowest() -> DynamicColor {
        DynamicColor::new(
            "surface_container_lowest",
            |s| s.neutral_palette,
            |s| {
                if s.is_dark {
                    ContrastCurve::new(4.0, 4.0, 2.0, 0.0).get(s.contrast_level)
                } else {
                    100.0
                }
            },
            true,
            None,
            None,
            None,
            None,
        )
    }

    pub fn surface_container_low() -> DynamicColor {
        DynamicColor::new(
            "surface_container_low",
            |s| s.neutral_palette,
            |s| {
                if s.is_dark {
                    ContrastCurve::new(10.0, 10.0, 11.0, 12.0).get(s.contrast_level)
                } else {
                    ContrastCurve::new(96.0, 96.0, 96.0, 95.0).get(s.contrast_level)
                }
            },
            true,
            None,
            None,
            None,
            None,
        )
    }

    pub fn surface_container() -> DynamicColor {
        DynamicColor::new(
            "surface_container",
            |s| s.neutral_palette,
            |s| {
                if s.is_dark {
                    ContrastCurve::new(12.0, 12.0, 16.0, 20.0).get(s.contrast_level)
                } else {
                    ContrastCurve::new(94.0, 94.0, 92.0, 90.0).get(s.contrast_level)
                }
            },
            true,
            None,
            None,
            None,
            None,
        )
    }

    pub fn surface_container_high() -> DynamicColor {
        DynamicColor::new(
            "surface_container_high",
            |s| s.neutral_palette,
            |s| {
                if s.is_dark {
                    ContrastCurve::new(17.0, 17.0, 21.0, 25.0).get(s.contrast_level)
                } else {
                    ContrastCurve::new(92.0, 92.0, 88.0, 85.0).get(s.contrast_level)
                }
            },
            true,
            None,
            None,
            None,
            None,
        )
    }

    pub fn surface_container_highest() -> DynamicColor {
        DynamicColor::new(
            "surface_container_highest",
            |s| s.neutral_palette,
            |s| {
                if s.is_dark {
                    ContrastCurve::new(22.0, 22.0, 26.0, 30.0).get(s.contrast_level)
                } else {
                    ContrastCurve::new(90.0, 90.0, 84.0, 80.0).get(s.contrast_level)
                }
            },
            true,
            None,
            None,
            None,
            None,
        )
    }

    pub fn on_surface() -> DynamicColor {
        DynamicColor::new(
            "on_surface",
            |s| s.neutral_palette,
            |s| if s.is_dark { 90.0 } else { 10.0 },
            false,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(4.5, 7.0, 11.0, 21.0)),
            None,
        )
    }

    pub fn surface_variant() -> DynamicColor {
        DynamicColor::new(
            "surface_variant",
            |s| s.neutral_variant_palette,
            |s| if s.is_dark { 30.0 } else { 90.0 },
            true,
            None,
            None,
            None,
            None,
        )
    }

    pub fn on_surface_variant() -> DynamicColor {
        DynamicColor::new(
            "on_surface_variant",
            |s| s.neutral_variant_palette,
            |s| if s.is_dark { 80.0 } else { 30.0 },
            false,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 11.0)),
            None,
        )
    }

    pub fn inverse_surface() -> DynamicColor {
        DynamicColor::new(
            "inverse_surface",
            |s| s.neutral_palette,
            |s| if s.is_dark { 90.0 } else { 20.0 },
            false,
            None,
            None,
            None,
            None,
        )
    }

    pub fn inverse_on_surface() -> DynamicColor {
        DynamicColor::new(
            "inverse_on_surface",
            |s| s.neutral_palette,
            |s| if s.is_dark { 20.0 } else { 95.0 },
            false,
            Some(Rc::new(|_| Self::inverse_surface())),
            None,
            Some(ContrastCurve::new(4.5, 7.0, 11.0, 21.0)),
            None,
        )
    }

    pub fn outline() -> DynamicColor {
        DynamicColor::new(
            "outline",
            |s| s.neutral_variant_palette,
            |s| if s.is_dark { 60.0 } else { 50.0 },
            false,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(1.5, 3.0, 4.5, 7.0)),
            None,
        )
    }

    pub fn outline_variant() -> DynamicColor {
        DynamicColor::new(
            "outline_variant",
            |s| s.neutral_variant_palette,
            |s| if s.is_dark { 30.0 } else { 80.0 },
            false,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(1.0, 1.0, 3.0, 4.5)),
            None,
        )
    }

    pub fn shadow() -> DynamicColor {
        DynamicColor::new(
            "shadow",
            |s| s.neutral_palette,
            |_| 0.0,
            false,
            None,
            None,
            None,
            None,
        )
    }

    pub fn scrim() -> DynamicColor {
        DynamicColor::new(
            "scrim",
            |s| s.neutral_palette,
            |_| 0.0,
            false,
            None,
            None,
            None,
            None,
        )
    }

    pub fn surface_tint() -> DynamicColor {
        DynamicColor::new(
            "surface_tint",
            |s| s.primary_palette,
            |s| if s.is_dark { 80.0 } else { 40.0 },
            true,
            None,
            None,
            None,
            None,
        )
    }

    pub fn primary() -> DynamicColor {
        DynamicColor::new(
            "primary",
            |s| s.primary_palette,
            |s| {
                if is_monochrome(s) {
                    if s.is_dark {
                        100.0
                    } else {
                        0.0
                    }
                } else if s.is_dark {
                    80.0
                } else {
                    40.0
                }
            },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 7.0)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::primary_container(),
                role_b: Self::primary(),
                delta: 10.0,
                polarity: TonePolarity::Nearer,
                stay_together: false,
            })),
        )
    }

    pub fn on_primary() -> DynamicColor {
        DynamicColor::new(
            "on_primary",
            |s| s.primary_palette,
            |s| {
                if is_monochrome(s) {
                    if s.is_dark {
                        10.0
                    } else {
                        90.0
                    }
                } else if s.is_dark {
                    20.0
                } else {
                    100.0
                }
            },
            false,
            Some(Rc::new(|_| Self::primary())),
            None,
            Some(ContrastCurve::new(4.5, 7.0, 11.0, 21.0)),
            None,
        )
    }

    pub fn primary_container() -> DynamicColor {
        DynamicColor::new(
            "primary_container",
            |s| s.primary_palette,
            |s| {
                if is_fidelity(s) {
                    s.source_color_hct.tone()
                } else if is_monochrome(s) {
                    if s.is_dark {
                        85.0
                    } else {
                        25.0
                    }
                } else if s.is_dark {
                    30.0
                } else {
                    90.0
                }
            },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(1.0, 1.0, 3.0, 4.5)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::primary_container(),
                role_b: Self::primary(),
                delta: 10.0,
                polarity: TonePolarity::Nearer,
                stay_together: false,
            })),
        )
    }

    pub fn on_primary_container() -> DynamicColor {
        DynamicColor::new(
            "on_primary_container",
            |s| s.primary_palette,
            |s| {
                if is_fidelity(s) {
                    foreground_tone((Self::primary_container().tone)(s), 4.5)
                } else if is_monochrome(s) {
                    if s.is_dark {
                        0.0
                    } else {
                        100.0
                    }
                } else if s.is_dark {
                    90.0
                } else {
                    30.0
                }
            },
            false,
            Some(Rc::new(|_| Self::primary_container())),
            None,
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 11.0)),
            None,
        )
    }

    pub fn inverse_primary() -> DynamicColor {
        DynamicColor::new(
            "inverse_primary",
            |s| s.primary_palette,
            |s| if s.is_dark { 40.0 } else { 80.0 },
            false,
            Some(Rc::new(|_| Self::inverse_surface())),
            None,
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 7.0)),
            None,
        )
    }

    pub fn secondary() -> DynamicColor {
        DynamicColor::new(
            "secondary",
            |s| s.secondary_palette,
            |s| if s.is_dark { 80.0 } else { 40.0 },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 7.0)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::secondary_container(),
                role_b: Self::secondary(),
                delta: 10.0,
                polarity: TonePolarity::Nearer,
                stay_together: false,
            })),
        )
    }

    pub fn on_secondary() -> DynamicColor {
        DynamicColor::new(
            "on_secondary",
            |s| s.secondary_palette,
            |s| {
                if is_monochrome(s) {
                    if s.is_dark {
                        10.0
                    } else {
                        100.0
                    }
                } else if s.is_dark {
                    20.0
                } else {
                    100.0
                }
            },
            false,
            Some(Rc::new(|_| Self::secondary())),
            None,
            Some(ContrastCurve::new(4.5, 7.0, 11.0, 21.0)),
            None,
        )
    }

    pub fn secondary_container() -> DynamicColor {
        DynamicColor::new(
            "secondary_container",
            |s| s.secondary_palette,
            |s| {
                let initial_tone = if s.is_dark { 30.0 } else { 90.0 };
                if is_monochrome(s) {
                    return if s.is_dark { 30.0 } else { 85.0 };
                }
                if !is_fidelity(s) {
                    return initial_tone;
                }
                find_desired_chroma_by_tone(
                    s.secondary_palette.hue(),
                    s.secondary_palette.chroma(),
                    initial_tone,
                    !s.is_dark,
                )
            },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(1.0, 1.0, 3.0, 4.5)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::secondary_container(),
                role_b: Self::secondary(),
                delta: 10.0,
                polarity: TonePolarity::Nearer,
                stay_together: false,
            })),
        )
    }

    pub fn on_secondary_container() -> DynamicColor {
        DynamicColor::new(
            "on_secondary_container",
            |s| s.secondary_palette,
            |s| {
                if is_monochrome(s) {
                    return if s.is_dark { 90.0 } else { 10.0 };
                }
                if !is_fidelity(s) {
                    return if s.is_dark { 90.0 } else { 30.0 };
                }
                foreground_tone((Self::secondary_container().tone)(s), 4.5)
            },
            false,
            Some(Rc::new(|_| Self::secondary_container())),
            None,
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 11.0)),
            None,
        )
    }

    pub fn tertiary() -> DynamicColor {
        DynamicColor::new(
            "tertiary",
            |s| s.tertiary_palette,
            |s| {
                if is_monochrome(s) {
                    if s.is_dark {
                        90.0
                    } else {
                        25.0
                    }
                } else if s.is_dark {
                    80.0
                } else {
                    40.0
                }
            },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 7.0)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::tertiary_container(),
                role_b: Self::tertiary(),
                delta: 10.0,
                polarity: TonePolarity::Nearer,
                stay_together: false,
            })),
        )
    }

    pub fn on_tertiary() -> DynamicColor {
        DynamicColor::new(
            "on_tertiary",
            |s| s.tertiary_palette,
            |s| {
                if is_monochrome(s) {
                    if s.is_dark {
                        10.0
                    } else {
                        90.0
                    }
                } else if s.is_dark {
                    20.0
                } else {
                    100.0
                }
            },
            false,
            Some(Rc::new(|_| Self::tertiary())),
            None,
            Some(ContrastCurve::new(4.5, 7.0, 11.0, 21.0)),
            None,
        )
    }

    pub fn tertiary_container() -> DynamicColor {
        DynamicColor::new(
            "tertiary_container",
            |s| s.tertiary_palette,
            |s| {
                if is_monochrome(s) {
                    return if s.is_dark { 60.0 } else { 49.0 };
                }
                if !is_fidelity(s) {
                    return if s.is_dark { 30.0 } else { 90.0 };
                }
                let proposed = Hct::from_argb(s.tertiary_palette.get(s.source_color_hct.tone()));
                fix_if_disliked(proposed).tone()
            },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(1.0, 1.0, 3.0, 4.5)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::tertiary_container(),
                role_b: Self::tertiary(),
                delta: 10.0,
                polarity: TonePolarity::Nearer,
                stay_together: false,
            })),
        )
    }

    pub fn on_tertiary_container() -> DynamicColor {
        DynamicColor::new(
            "on_tertiary_container",
            |s| s.tertiary_palette,
            |s| {
                if is_monochrome(s) {
                    return if s.is_dark { 0.0 } else { 100.0 };
                }
                if !is_fidelity(s) {
                    return if s.is_dark { 90.0 } else { 30.0 };
                }
                foreground_tone((Self::tertiary_container().tone)(s), 4.5)
            },
            false,
            Some(Rc::new(|_| Self::tertiary_container())),
            None,
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 11.0)),
            None,
        )
    }

    pub fn error() -> DynamicColor {
        DynamicColor::new(
            "error",
            |s| s.error_palette,
            |s| if s.is_dark { 80.0 } else { 40.0 },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 7.0)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::error_container(),
                role_b: Self::error(),
                delta: 10.0,
                polarity: TonePolarity::Nearer,
                stay_together: false,
            })),
        )
    }

    pub fn on_error() -> DynamicColor {
        DynamicColor::new(
            "on_error",
            |s| s.error_palette,
            |s| if s.is_dark { 20.0 } else { 100.0 },
            false,
            Some(Rc::new(|_| Self::error())),
            None,
            Some(ContrastCurve::new(4.5, 7.0, 11.0, 21.0)),
            None,
        )
    }

    pub fn error_container() -> DynamicColor {
        DynamicColor::new(
            "error_container",
            |s| s.error_palette,
            |s| if s.is_dark { 30.0 } else { 90.0 },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(1.0, 1.0, 3.0, 4.5)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::error_container(),
                role_b: Self::error(),
                delta: 10.0,
                polarity: TonePolarity::Nearer,
                stay_together: false,
            })),
        )
    }

    pub fn on_error_container() -> DynamicColor {
        DynamicColor::new(
            "on_error_container",
            |s| s.error_palette,
            |s| {
                if is_monochrome(s) {
                    if s.is_dark {
                        90.0
                    } else {
                        10.0
                    }
                } else if s.is_dark {
                    90.0
                } else {
                    30.0
                }
            },
            false,
            Some(Rc::new(|_| Self::error_container())),
            None,
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 11.0)),
            None,
        )
    }

    pub fn primary_fixed() -> DynamicColor {
        DynamicColor::new(
            "primary_fixed",
            |s| s.primary_palette,
            |s| if is_monochrome(s) { 40.0 } else { 90.0 },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(1.0, 1.0, 3.0, 4.5)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::primary_fixed(),
                role_b: Self::primary_fixed_dim(),
                delta: 10.0,
                polarity: TonePolarity::Lighter,
                stay_together: true,
            })),
        )
    }

    pub fn primary_fixed_dim() -> DynamicColor {
        DynamicColor::new(
            "primary_fixed_dim",
            |s| s.primary_palette,
            |s| if is_monochrome(s) { 30.0 } else { 80.0 },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(1.0, 1.0, 3.0, 4.5)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::primary_fixed(),
                role_b: Self::primary_fixed_dim(),
                delta: 10.0,
                polarity: TonePolarity::Lighter,
                stay_together: true,
            })),
        )
    }

    pub fn on_primary_fixed() -> DynamicColor {
        DynamicColor::new(
            "on_primary_fixed",
            |s| s.primary_palette,
            |s| if is_monochrome(s) { 100.0 } else { 10.0 },
            false,
            Some(Rc::new(|_| Self::primary_fixed_dim())),
            Some(Rc::new(|_| Self::primary_fixed())),
            Some(ContrastCurve::new(4.5, 7.0, 11.0, 21.0)),
            None,
        )
    }

    pub fn on_primary_fixed_variant() -> DynamicColor {
        DynamicColor::new(
            "on_primary_fixed_variant",
            |s| s.primary_palette,
            |s| if is_monochrome(s) { 90.0 } else { 30.0 },
            false,
            Some(Rc::new(|_| Self::primary_fixed_dim())),
            Some(Rc::new(|_| Self::primary_fixed())),
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 11.0)),
            None,
        )
    }

    pub fn secondary_fixed() -> DynamicColor {
        DynamicColor::new(
            "secondary_fixed",
            |s| s.secondary_palette,
            |s| if is_monochrome(s) { 80.0 } else { 90.0 },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(1.0, 1.0, 3.0, 4.5)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::secondary_fixed(),
                role_b: Self::secondary_fixed_dim(),
                delta: 10.0,
                polarity: TonePolarity::Lighter,
                stay_together: true,
            })),
        )
    }

    pub fn secondary_fixed_dim() -> DynamicColor {
        DynamicColor::new(
            "secondary_fixed_dim",
            |s| s.secondary_palette,
            |s| if is_monochrome(s) { 70.0 } else { 80.0 },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(1.0, 1.0, 3.0, 4.5)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::secondary_fixed(),
                role_b: Self::secondary_fixed_dim(),
                delta: 10.0,
                polarity: TonePolarity::Lighter,
                stay_together: true,
            })),
        )
    }

    pub fn on_secondary_fixed() -> DynamicColor {
        DynamicColor::new(
            "on_secondary_fixed",
            |s| s.secondary_palette,
            |_| 10.0,
            false,
            Some(Rc::new(|_| Self::secondary_fixed_dim())),
            Some(Rc::new(|_| Self::secondary_fixed())),
            Some(ContrastCurve::new(4.5, 7.0, 11.0, 21.0)),
            None,
        )
    }

    pub fn on_secondary_fixed_variant() -> DynamicColor {
        DynamicColor::new(
            "on_secondary_fixed_variant",
            |s| s.secondary_palette,
            |s| if is_monochrome(s) { 25.0 } else { 30.0 },
            false,
            Some(Rc::new(|_| Self::secondary_fixed_dim())),
            Some(Rc::new(|_| Self::secondary_fixed())),
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 11.0)),
            None,
        )
    }

    pub fn tertiary_fixed() -> DynamicColor {
        DynamicColor::new(
            "tertiary_fixed",
            |s| s.tertiary_palette,
            |s| if is_monochrome(s) { 40.0 } else { 90.0 },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(1.0, 1.0, 3.0, 4.5)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::tertiary_fixed(),
                role_b: Self::tertiary_fixed_dim(),
                delta: 10.0,
                polarity: TonePolarity::Lighter,
                stay_together: true,
            })),
        )
    }

    pub fn tertiary_fixed_dim() -> DynamicColor {
        DynamicColor::new(
            "tertiary_fixed_dim",
            |s| s.tertiary_palette,
            |s| if is_monochrome(s) { 30.0 } else { 80.0 },
            true,
            Some(Rc::new(highest_surface)),
            None,
            Some(ContrastCurve::new(1.0, 1.0, 3.0, 4.5)),
            Some(Rc::new(|_| ToneDeltaPair {
                role_a: Self::tertiary_fixed(),
                role_b: Self::tertiary_fixed_dim(),
                delta: 10.0,
                polarity: TonePolarity::Lighter,
                stay_together: true,
            })),
        )
    }

    pub fn on_tertiary_fixed() -> DynamicColor {
        DynamicColor::new(
            "on_tertiary_fixed",
            |s| s.tertiary_palette,
            |s| if is_monochrome(s) { 100.0 } else { 10.0 },
            false,
            Some(Rc::new(|_| Self::tertiary_fixed_dim())),
            Some(Rc::new(|_| Self::tertiary_fixed())),
            Some(ContrastCurve::new(4.5, 7.0, 11.0, 21.0)),
            None,
        )
    }

    pub fn on_tertiary_fixed_variant() -> DynamicColor {
        DynamicColor::new(
            "on_tertiary_fixed_variant",
            |s| s.tertiary_palette,
            |s| if is_monochrome(s) { 90.0 } else { 30.0 },
            false,
            Some(Rc::new(|_| Self::tertiary_fixed_dim())),
            Some(Rc::new(|_| Self::tertiary_fixed())),
            Some(ContrastCurve::new(3.0, 4.5, 7.0, 11.0)),
            None,
        )
    }
}

pub fn build_token_map(s: &DynamicScheme) -> TokenMap {
    let mut m = TokenMap::new();
    let mut set = |k: &str, dc: DynamicColor| {
        m.insert(k.to_owned(), dc.get_argb(s));
    };

    set("primary", MaterialDynamicColors::primary());
    set("on_primary", MaterialDynamicColors::on_primary());
    set(
        "primary_container",
        MaterialDynamicColors::primary_container(),
    );
    set(
        "on_primary_container",
        MaterialDynamicColors::on_primary_container(),
    );
    set("inverse_primary", MaterialDynamicColors::inverse_primary());
    set("surface_tint", MaterialDynamicColors::surface_tint());

    set("secondary", MaterialDynamicColors::secondary());
    set("on_secondary", MaterialDynamicColors::on_secondary());
    set(
        "secondary_container",
        MaterialDynamicColors::secondary_container(),
    );
    set(
        "on_secondary_container",
        MaterialDynamicColors::on_secondary_container(),
    );

    set("tertiary", MaterialDynamicColors::tertiary());
    set("on_tertiary", MaterialDynamicColors::on_tertiary());
    set(
        "tertiary_container",
        MaterialDynamicColors::tertiary_container(),
    );
    set(
        "on_tertiary_container",
        MaterialDynamicColors::on_tertiary_container(),
    );

    set("error", MaterialDynamicColors::error());
    set("on_error", MaterialDynamicColors::on_error());
    set("error_container", MaterialDynamicColors::error_container());
    set(
        "on_error_container",
        MaterialDynamicColors::on_error_container(),
    );

    set("surface", MaterialDynamicColors::surface());
    set("on_surface", MaterialDynamicColors::on_surface());
    set("surface_variant", MaterialDynamicColors::surface_variant());
    set(
        "on_surface_variant",
        MaterialDynamicColors::on_surface_variant(),
    );
    set("surface_dim", MaterialDynamicColors::surface_dim());
    set("surface_bright", MaterialDynamicColors::surface_bright());

    set(
        "surface_container_lowest",
        MaterialDynamicColors::surface_container_lowest(),
    );
    set(
        "surface_container_low",
        MaterialDynamicColors::surface_container_low(),
    );
    set(
        "surface_container",
        MaterialDynamicColors::surface_container(),
    );
    set(
        "surface_container_high",
        MaterialDynamicColors::surface_container_high(),
    );
    set(
        "surface_container_highest",
        MaterialDynamicColors::surface_container_highest(),
    );

    set("outline", MaterialDynamicColors::outline());
    set("outline_variant", MaterialDynamicColors::outline_variant());
    set("shadow", MaterialDynamicColors::shadow());
    set("scrim", MaterialDynamicColors::scrim());

    set("inverse_surface", MaterialDynamicColors::inverse_surface());
    set(
        "inverse_on_surface",
        MaterialDynamicColors::inverse_on_surface(),
    );

    set("background", MaterialDynamicColors::background());
    set("on_background", MaterialDynamicColors::on_background());

    set("primary_fixed", MaterialDynamicColors::primary_fixed());
    set(
        "primary_fixed_dim",
        MaterialDynamicColors::primary_fixed_dim(),
    );
    set(
        "on_primary_fixed",
        MaterialDynamicColors::on_primary_fixed(),
    );
    set(
        "on_primary_fixed_variant",
        MaterialDynamicColors::on_primary_fixed_variant(),
    );
    set("secondary_fixed", MaterialDynamicColors::secondary_fixed());
    set(
        "secondary_fixed_dim",
        MaterialDynamicColors::secondary_fixed_dim(),
    );
    set(
        "on_secondary_fixed",
        MaterialDynamicColors::on_secondary_fixed(),
    );
    set(
        "on_secondary_fixed_variant",
        MaterialDynamicColors::on_secondary_fixed_variant(),
    );
    set("tertiary_fixed", MaterialDynamicColors::tertiary_fixed());
    set(
        "tertiary_fixed_dim",
        MaterialDynamicColors::tertiary_fixed_dim(),
    );
    set(
        "on_tertiary_fixed",
        MaterialDynamicColors::on_tertiary_fixed(),
    );
    set(
        "on_tertiary_fixed_variant",
        MaterialDynamicColors::on_tertiary_fixed_variant(),
    );

    m
}

const WU_INDEX_BITS: usize = 5;
const WU_INDEX_COUNT: usize = (1 << WU_INDEX_BITS) + 1;
const WU_TOTAL_SIZE: usize = WU_INDEX_COUNT * WU_INDEX_COUNT * WU_INDEX_COUNT;
const WU_MAX_COLORS: usize = 256;

#[derive(Clone, Copy, Default)]
struct WuBox {
    r0: usize,
    r1: usize,
    g0: usize,
    g1: usize,
    b0: usize,
    b1: usize,
    vol: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WuDirection {
    Red,
    Green,
    Blue,
}

const fn wu_index(r: usize, g: usize, b: usize) -> usize {
    (r << (WU_INDEX_BITS * 2)) + (r << (WU_INDEX_BITS + 1)) + (g << WU_INDEX_BITS) + r + g + b
}

fn wu_vol(cube: &WuBox, moment: &[i64]) -> i64 {
    moment[wu_index(cube.r1, cube.g1, cube.b1)]
        - moment[wu_index(cube.r1, cube.g1, cube.b0)]
        - moment[wu_index(cube.r1, cube.g0, cube.b1)]
        + moment[wu_index(cube.r1, cube.g0, cube.b0)]
        - moment[wu_index(cube.r0, cube.g1, cube.b1)]
        + moment[wu_index(cube.r0, cube.g1, cube.b0)]
        + moment[wu_index(cube.r0, cube.g0, cube.b1)]
        - moment[wu_index(cube.r0, cube.g0, cube.b0)]
}

fn wu_bottom(cube: &WuBox, direction: WuDirection, moment: &[i64]) -> i64 {
    match direction {
        WuDirection::Red => {
            -moment[wu_index(cube.r0, cube.g1, cube.b1)]
                + moment[wu_index(cube.r0, cube.g1, cube.b0)]
                + moment[wu_index(cube.r0, cube.g0, cube.b1)]
                - moment[wu_index(cube.r0, cube.g0, cube.b0)]
        }
        WuDirection::Green => {
            -moment[wu_index(cube.r1, cube.g0, cube.b1)]
                + moment[wu_index(cube.r1, cube.g0, cube.b0)]
                + moment[wu_index(cube.r0, cube.g0, cube.b1)]
                - moment[wu_index(cube.r0, cube.g0, cube.b0)]
        }
        WuDirection::Blue => {
            -moment[wu_index(cube.r1, cube.g1, cube.b0)]
                + moment[wu_index(cube.r1, cube.g0, cube.b0)]
                + moment[wu_index(cube.r0, cube.g1, cube.b0)]
                - moment[wu_index(cube.r0, cube.g0, cube.b0)]
        }
    }
}

fn wu_top(cube: &WuBox, direction: WuDirection, position: usize, moment: &[i64]) -> i64 {
    match direction {
        WuDirection::Red => {
            moment[wu_index(position, cube.g1, cube.b1)]
                - moment[wu_index(position, cube.g1, cube.b0)]
                - moment[wu_index(position, cube.g0, cube.b1)]
                + moment[wu_index(position, cube.g0, cube.b0)]
        }
        WuDirection::Green => {
            moment[wu_index(cube.r1, position, cube.b1)]
                - moment[wu_index(cube.r1, position, cube.b0)]
                - moment[wu_index(cube.r0, position, cube.b1)]
                + moment[wu_index(cube.r0, position, cube.b0)]
        }
        WuDirection::Blue => {
            moment[wu_index(cube.r1, cube.g1, position)]
                - moment[wu_index(cube.r1, cube.g0, position)]
                - moment[wu_index(cube.r0, cube.g1, position)]
                + moment[wu_index(cube.r0, cube.g0, position)]
        }
    }
}

fn wu_variance(
    cube: &WuBox,
    weights: &[i64],
    m_r: &[i64],
    m_g: &[i64],
    m_b: &[i64],
    moments: &[f64],
) -> f64 {
    let dr = wu_vol(cube, m_r) as f64;
    let dg = wu_vol(cube, m_g) as f64;
    let db = wu_vol(cube, m_b) as f64;
    let xx = moments[wu_index(cube.r1, cube.g1, cube.b1)]
        - moments[wu_index(cube.r1, cube.g1, cube.b0)]
        - moments[wu_index(cube.r1, cube.g0, cube.b1)]
        + moments[wu_index(cube.r1, cube.g0, cube.b0)]
        - moments[wu_index(cube.r0, cube.g1, cube.b1)]
        + moments[wu_index(cube.r0, cube.g1, cube.b0)]
        + moments[wu_index(cube.r0, cube.g0, cube.b1)]
        - moments[wu_index(cube.r0, cube.g0, cube.b0)];
    let hypotenuse = dr * dr + dg * dg + db * db;
    let volume = wu_vol(cube, weights) as f64;
    xx - hypotenuse / volume
}

#[allow(clippy::too_many_arguments)]
fn wu_maximize(
    cube: &WuBox,
    direction: WuDirection,
    first: usize,
    last: usize,
    whole_w: i64,
    whole_r: i64,
    whole_g: i64,
    whole_b: i64,
    weights: &[i64],
    m_r: &[i64],
    m_g: &[i64],
    m_b: &[i64],
) -> (f64, Option<usize>) {
    let bottom_r = wu_bottom(cube, direction, m_r);
    let bottom_g = wu_bottom(cube, direction, m_g);
    let bottom_b = wu_bottom(cube, direction, m_b);
    let bottom_w = wu_bottom(cube, direction, weights);

    let mut max = 0.0;
    let mut cut = None;
    for i in first..last {
        let mut half_r = bottom_r + wu_top(cube, direction, i, m_r);
        let mut half_g = bottom_g + wu_top(cube, direction, i, m_g);
        let mut half_b = bottom_b + wu_top(cube, direction, i, m_b);
        let mut half_w = bottom_w + wu_top(cube, direction, i, weights);
        if half_w == 0 {
            continue;
        }
        let mut temp = (half_r as f64 * half_r as f64
            + half_g as f64 * half_g as f64
            + half_b as f64 * half_b as f64)
            / half_w as f64;

        half_r = whole_r - half_r;
        half_g = whole_g - half_g;
        half_b = whole_b - half_b;
        half_w = whole_w - half_w;
        if half_w == 0 {
            continue;
        }
        temp += (half_r as f64 * half_r as f64
            + half_g as f64 * half_g as f64
            + half_b as f64 * half_b as f64)
            / half_w as f64;

        if temp > max {
            max = temp;
            cut = Some(i);
        }
    }
    (max, cut)
}

fn wu_cut(
    box1: &mut WuBox,
    box2: &mut WuBox,
    weights: &[i64],
    m_r: &[i64],
    m_g: &[i64],
    m_b: &[i64],
) -> bool {
    let whole_r = wu_vol(box1, m_r);
    let whole_g = wu_vol(box1, m_g);
    let whole_b = wu_vol(box1, m_b);
    let whole_w = wu_vol(box1, weights);

    let (max_r, cut_r) = wu_maximize(
        box1,
        WuDirection::Red,
        box1.r0 + 1,
        box1.r1,
        whole_w,
        whole_r,
        whole_g,
        whole_b,
        weights,
        m_r,
        m_g,
        m_b,
    );
    let (max_g, cut_g) = wu_maximize(
        box1,
        WuDirection::Green,
        box1.g0 + 1,
        box1.g1,
        whole_w,
        whole_r,
        whole_g,
        whole_b,
        weights,
        m_r,
        m_g,
        m_b,
    );
    let (max_b, cut_b) = wu_maximize(
        box1,
        WuDirection::Blue,
        box1.b0 + 1,
        box1.b1,
        whole_w,
        whole_r,
        whole_g,
        whole_b,
        weights,
        m_r,
        m_g,
        m_b,
    );

    let (direction, cut_pos) = if max_r >= max_g && max_r >= max_b {
        let Some(pos) = cut_r else {
            return false;
        };
        (WuDirection::Red, pos)
    } else if max_g >= max_r && max_g >= max_b {
        let Some(pos) = cut_g else {
            return false;
        };
        (WuDirection::Green, pos)
    } else {
        let Some(pos) = cut_b else {
            return false;
        };
        (WuDirection::Blue, pos)
    };

    box2.r1 = box1.r1;
    box2.g1 = box1.g1;
    box2.b1 = box1.b1;

    match direction {
        WuDirection::Red => {
            box2.r0 = cut_pos;
            box1.r1 = cut_pos;
            box2.g0 = box1.g0;
            box2.b0 = box1.b0;
        }
        WuDirection::Green => {
            box2.r0 = box1.r0;
            box2.g0 = cut_pos;
            box1.g1 = cut_pos;
            box2.b0 = box1.b0;
        }
        WuDirection::Blue => {
            box2.r0 = box1.r0;
            box2.g0 = box1.g0;
            box2.b0 = cut_pos;
            box1.b1 = cut_pos;
        }
    }

    box1.vol = (box1.r1 - box1.r0) * (box1.g1 - box1.g0) * (box1.b1 - box1.b0);
    box2.vol = (box2.r1 - box2.r0) * (box2.g1 - box2.g0) * (box2.b1 - box2.b0);
    true
}

pub fn quantize_wu(pixels: &[Argb], max_colors: u16) -> Vec<Argb> {
    if max_colors == 0 || max_colors > 256 || pixels.is_empty() {
        return Vec::new();
    }

    let mut weights = vec![0_i64; WU_TOTAL_SIZE];
    let mut m_r = vec![0_i64; WU_TOTAL_SIZE];
    let mut m_g = vec![0_i64; WU_TOTAL_SIZE];
    let mut m_b = vec![0_i64; WU_TOTAL_SIZE];
    let mut moments = vec![0.0_f64; WU_TOTAL_SIZE];

    let bits_to_remove = 8 - WU_INDEX_BITS;
    for &pixel in pixels {
        let red = red_from_int(pixel);
        let green = green_from_int(pixel);
        let blue = blue_from_int(pixel);
        let index = wu_index(
            (red as usize >> bits_to_remove) + 1,
            (green as usize >> bits_to_remove) + 1,
            (blue as usize >> bits_to_remove) + 1,
        );
        weights[index] += 1;
        m_r[index] += red as i64;
        m_g[index] += green as i64;
        m_b[index] += blue as i64;
        moments[index] += (red * red + green * green + blue * blue) as f64;
    }

    for r in 1..WU_INDEX_COUNT {
        let mut area = [0_i64; WU_INDEX_COUNT];
        let mut area_r = [0_i64; WU_INDEX_COUNT];
        let mut area_g = [0_i64; WU_INDEX_COUNT];
        let mut area_b = [0_i64; WU_INDEX_COUNT];
        let mut area_2 = [0.0_f64; WU_INDEX_COUNT];
        for g in 1..WU_INDEX_COUNT {
            let mut line = 0_i64;
            let mut line_r = 0_i64;
            let mut line_g = 0_i64;
            let mut line_b = 0_i64;
            let mut line_2 = 0.0_f64;
            for b in 1..WU_INDEX_COUNT {
                let index = wu_index(r, g, b);
                line += weights[index];
                line_r += m_r[index];
                line_g += m_g[index];
                line_b += m_b[index];
                line_2 += moments[index];

                area[b] += line;
                area_r[b] += line_r;
                area_g[b] += line_g;
                area_b[b] += line_b;
                area_2[b] += line_2;

                let prev = wu_index(r - 1, g, b);
                weights[index] = weights[prev] + area[b];
                m_r[index] = m_r[prev] + area_r[b];
                m_g[index] = m_g[prev] + area_g[b];
                m_b[index] = m_b[prev] + area_b[b];
                moments[index] = moments[prev] + area_2[b];
            }
        }
    }

    let mut cubes = vec![WuBox::default(); WU_MAX_COLORS];
    cubes[0].r1 = WU_INDEX_COUNT - 1;
    cubes[0].g1 = WU_INDEX_COUNT - 1;
    cubes[0].b1 = WU_INDEX_COUNT - 1;

    let mut volume_variance = vec![0.0_f64; WU_MAX_COLORS];
    let mut next = 0_usize;
    let mut result_count = max_colors as usize;
    let mut i = 1_usize;
    while i < result_count {
        let mut next_box = cubes[next];
        let mut new_box = cubes[i];
        if wu_cut(&mut next_box, &mut new_box, &weights, &m_r, &m_g, &m_b) {
            cubes[next] = next_box;
            cubes[i] = new_box;
            volume_variance[next] = if cubes[next].vol > 1 {
                wu_variance(&cubes[next], &weights, &m_r, &m_g, &m_b, &moments)
            } else {
                0.0
            };
            volume_variance[i] = if cubes[i].vol > 1 {
                wu_variance(&cubes[i], &weights, &m_r, &m_g, &m_b, &moments)
            } else {
                0.0
            };
            i += 1;
        } else {
            volume_variance[next] = 0.0;
        }

        next = 0;
        let mut temp = volume_variance[0];
        let limit = i.min(result_count);
        for (j, &vv) in volume_variance.iter().enumerate().take(limit).skip(1) {
            if vv > temp {
                temp = vv;
                next = j;
            }
        }
        if temp <= 0.0 {
            result_count = i;
            break;
        }
    }

    let mut out_colors = Vec::new();
    for cube in cubes.iter().take(result_count) {
        let weight = wu_vol(cube, &weights);
        if weight > 0 {
            let red = (wu_vol(cube, &m_r) / weight) as i32;
            let green = (wu_vol(cube, &m_g) / weight) as i32;
            let blue = (wu_vol(cube, &m_b) / weight) as i32;
            out_colors.push(argb_from_rgb(red, green, blue));
        }
    }
    out_colors
}

#[derive(Clone, Copy, Debug)]
pub struct ClusterEntry {
    pub argb: Argb,
    pub population: u32,
}

#[derive(Clone, Copy, Debug, Default)]
struct DistanceToIndex {
    distance: f64,
    _index: usize,
}

pub fn wsmeans_matugen_order(
    input_pixels: &[Argb],
    starting_clusters: &[Argb],
    max_colors: u16,
) -> Vec<ClusterEntry> {
    if max_colors == 0 || input_pixels.is_empty() {
        return Vec::new();
    }
    let max_colors = max_colors.min(256) as usize;

    let mut pixel_to_count: HashMap<Argb, u32> = HashMap::new();
    let mut pixels = Vec::new();
    let mut points = Vec::new();
    for &pixel in input_pixels {
        if let Some(count) = pixel_to_count.get_mut(&pixel) {
            *count += 1;
        } else {
            pixels.push(pixel);
            points.push(lab_from_int(pixel));
            pixel_to_count.insert(pixel, 1);
        }
    }

    let mut cluster_count = max_colors.min(points.len());
    let mut clusters: Vec<Lab> = starting_clusters.iter().map(|&c| lab_from_int(c)).collect();
    if !starting_clusters.is_empty() {
        cluster_count = cluster_count.min(starting_clusters.len());
    }
    if cluster_count == 0 {
        return Vec::new();
    }
    if clusters.len() < cluster_count {
        for point in points.iter().take(cluster_count - clusters.len()) {
            clusters.push(*point);
        }
    }

    let mut cluster_indices: Vec<usize> = (0..points.len()).map(|i| i % cluster_count).collect();
    let mut dmat = vec![vec![DistanceToIndex::default(); cluster_count]; cluster_count];
    let mut pixel_count_sums = [0_u32; 256];

    for iter in 0..10_usize {
        for i in 0..cluster_count {
            for j in (i + 1)..cluster_count {
                let d = clusters[i].delta_e(clusters[j]);
                dmat[j][i] = DistanceToIndex {
                    distance: d,
                    _index: i,
                };
                dmat[i][j] = DistanceToIndex {
                    distance: d,
                    _index: j,
                };
            }
        }
        for row in dmat.iter_mut().take(cluster_count) {
            row.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        }

        let mut points_moved = 0_usize;
        for (i, &point) in points.iter().enumerate() {
            let prev_idx = cluster_indices[i];
            let prev_d = point.delta_e(clusters[prev_idx]);
            let mut min_d = prev_d;
            let mut new_idx = cluster_count;
            for (j, cluster) in clusters.iter().enumerate().take(cluster_count) {
                if dmat[prev_idx][j].distance >= 4.0 * prev_d {
                    continue;
                }
                let d = point.delta_e(*cluster);
                if d < min_d {
                    min_d = d;
                    new_idx = j;
                }
            }
            if new_idx != cluster_count {
                points_moved += 1;
                cluster_indices[i] = new_idx;
            }
        }
        if points_moved == 0 && iter > 0 {
            break;
        }

        let mut sa = [0.0_f64; 256];
        let mut sb = [0.0_f64; 256];
        let mut sc = [0.0_f64; 256];
        pixel_count_sums[..cluster_count].fill(0);

        for (i, &point) in points.iter().enumerate() {
            let ci = cluster_indices[i];
            let cnt = pixel_to_count.get(&pixels[i]).copied().unwrap_or(0);
            pixel_count_sums[ci] += cnt;
            sa[ci] += point.l * cnt as f64;
            sb[ci] += point.a * cnt as f64;
            sc[ci] += point.b * cnt as f64;
        }
        for i in 0..cluster_count {
            let cnt = pixel_count_sums[i];
            if cnt == 0 {
                clusters[i] = Lab::default();
            } else {
                clusters[i] = Lab {
                    l: sa[i] / cnt as f64,
                    a: sb[i] / cnt as f64,
                    b: sc[i] / cnt as f64,
                };
            }
        }
    }

    let mut result: Vec<ClusterEntry> = Vec::new();
    for i in 0..cluster_count {
        let cnt = pixel_count_sums[i];
        if cnt == 0 {
            continue;
        }
        let argb = int_from_lab(clusters[i]);
        if result.iter().any(|e| e.argb == argb) {
            continue;
        }
        result.push(ClusterEntry {
            argb,
            population: cnt,
        });
    }
    result
}

pub fn score_matugen(clusters: &[ClusterEntry], desired: usize, filter: bool) -> Vec<Argb> {
    const TARGET_CHROMA: f64 = 48.0;
    const WEIGHT_PROPORTION: f64 = 0.7;
    const WEIGHT_CHROMA_ABOVE: f64 = 0.3;
    const WEIGHT_CHROMA_BELOW: f64 = 0.1;
    const CUTOFF_CHROMA: f64 = 5.0;
    const CUTOFF_EXCITED_PROPORTION: f64 = 0.01;

    let mut colors_hct = Vec::with_capacity(clusters.len());
    let mut hue_population = [0_u32; 360];
    let mut population_sum = 0.0_f64;
    for c in clusters {
        let hct = Hct::from_argb(c.argb);
        colors_hct.push(hct);
        let hue = sanitize_degrees_int(hct.hue().floor() as i32) as usize;
        hue_population[hue] += c.population;
        population_sum += c.population as f64;
    }

    if population_sum == 0.0 {
        return vec![0xff42_85f4];
    }

    let mut hue_excited = [0.0_f64; 360];
    for (hue, &pop) in hue_population.iter().enumerate() {
        let prop = pop as f64 / population_sum;
        let hue_int = hue as i32;
        for i in (hue_int - 14)..(hue_int + 16) {
            let nh = sanitize_degrees_int(i) as usize;
            hue_excited[nh] += prop;
        }
    }

    let mut scored: Vec<(Hct, f64)> = Vec::with_capacity(colors_hct.len());
    for hct in colors_hct {
        let hue = sanitize_degrees_int(hct.hue().round() as i32) as usize;
        let prop = hue_excited[hue];
        if filter && (hct.chroma() < CUTOFF_CHROMA || prop <= CUTOFF_EXCITED_PROPORTION) {
            continue;
        }
        let prop_score = prop * 100.0 * WEIGHT_PROPORTION;
        let cw = if hct.chroma() < TARGET_CHROMA {
            WEIGHT_CHROMA_BELOW
        } else {
            WEIGHT_CHROMA_ABOVE
        };
        let chroma_score = (hct.chroma() - TARGET_CHROMA) * cw;
        scored.push((hct, prop_score + chroma_score));
    }
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));

    let mut chosen: Vec<Hct> = Vec::new();
    for diff in (15..=90).rev() {
        chosen.clear();
        for &(hct, _) in &scored {
            let dup = chosen
                .iter()
                .any(|ch| diff_degrees(hct.hue(), ch.hue()) < diff as f64);
            if !dup {
                chosen.push(hct);
                if chosen.len() >= desired {
                    break;
                }
            }
        }
        if chosen.len() >= desired {
            break;
        }
    }

    if chosen.is_empty() {
        vec![0xff42_85f4]
    } else {
        chosen.into_iter().map(|h| h.to_int()).collect()
    }
}

pub fn extract_seed(rgb112: &[u8]) -> Argb {
    let mut opaque = Vec::with_capacity(rgb112.len() / 3);
    for chunk in rgb112.as_chunks::<3>().0 {
        let pixel =
            0xff00_0000 | ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        if is_opaque(pixel) {
            opaque.push(pixel);
        }
    }
    let wu_seeds = quantize_wu(&opaque, 128);
    let mut clusters = wsmeans_matugen_order(&opaque, &wu_seeds, 128);
    clusters.retain(|c| cam_from_int(c.argb).chroma >= 5.0);
    let ranked = score_matugen(&clusters, 4, true);
    ranked.first().copied().unwrap_or(0xff42_85f4)
}

pub fn generate_material_from_seed(seed: Argb, variant: M3Variant) -> GeneratedPalette {
    let source = Hct::from_argb(seed);
    let dark_scheme = DynamicScheme::from_variant(source, variant, true, 0.0);
    let light_scheme = DynamicScheme::from_variant(source, variant, false, 0.0);

    let mut out = GeneratedPalette {
        dark: build_token_map(&dark_scheme),
        light: build_token_map(&light_scheme),
    };
    out.dark.insert("source_color".to_owned(), seed);
    out.light.insert("source_color".to_owned(), seed);
    set_generated_hover_tokens(&mut out);
    synthesize_terminal_palette_tokens(&mut out);
    out
}

pub fn generate_material(rgb112: &[u8], scheme: Scheme) -> GeneratedPalette {
    let seed = extract_seed(rgb112);
    let variant = match scheme {
        Scheme::TonalSpot => M3Variant::TonalSpot,
        Scheme::Content => M3Variant::Content,
        Scheme::FruitSalad => M3Variant::FruitSalad,
        Scheme::Rainbow => M3Variant::Rainbow,
        Scheme::Monochrome => M3Variant::Monochrome,
        _ => M3Variant::TonalSpot,
    };
    generate_material_from_seed(seed, variant)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_desired_chroma_by_tone_terminates_at_tone_boundaries() {
        let low = find_desired_chroma_by_tone(120.0, 200.0, 1.0, true);
        assert!((0.0..=100.0).contains(&low));
        let high = find_desired_chroma_by_tone(120.0, 200.0, 99.0, false);
        assert!((0.0..=100.0).contains(&high));
        let nan_tone = find_desired_chroma_by_tone(120.0, 50.0, f64::NAN, true);
        assert!(nan_tone.is_finite() && (0.0..=100.0).contains(&nan_tone));
        let nan_hue = find_desired_chroma_by_tone(f64::NAN, 50.0, 20.0, false);
        assert_eq!(nan_hue, 20.0);
    }
}
