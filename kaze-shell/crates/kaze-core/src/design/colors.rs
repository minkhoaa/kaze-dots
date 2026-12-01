use crate::theme::material::{linear_to_srgb, oklab_to_linear_rgb, srgb_to_linear, srgb_to_oklab};
use crate::{Color, ThemeMode};

use super::overrides::{ACCENT_CHROMA_MAX, ACCENT_CHROMA_MIN};
use super::{Alpha, ControlPhase, ControlState, DesignOverrides, ElevationLevel, TEXT_CONTRAST};

const BLACK: Color = Color::rgba(0, 0, 0, 255);
const WHITE: Color = Color::rgba(255, 255, 255, 255);
const SEED_MIN_CHROMA: f64 = 0.020;
const NEUTRAL_HUE: f64 = 255.0;
const TONAL_HOVER: f64 = 0.020;
const TONAL_PRESSED: f64 = 0.035;
const LIGHTNESS_STEP: f64 = 0.005;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeSeed {
    #[default]
    Default,
    Static(Color),
    Wallpaper(Color),
}

#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundRole {
    Base,
    Bar,
    Panel,
    Card,
    Popover,
    Modal,
    Top,
    Inset,
    Track,
    Scrim,
    ImageWell,
}

#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForegroundRole {
    Primary,
    Secondary,
    Muted,
    Disabled,
    OnDark,
    OnLight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderRole {
    Decorative,
    Divider,
    Control,
    ControlEmphasis,
    Focus,
    Specular(ElevationLevel),
}

#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccentRole {
    Accent,
    Info,
    Success,
    Warning,
    Danger,
}

impl AccentRole {
    pub const ALL: [Self; 5] = [
        Self::Accent,
        Self::Info,
        Self::Success,
        Self::Warning,
        Self::Danger,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccentPart {
    Ink,
    Mark,
    Fill,
    OnFill,
    Focus,
    Tint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataRole {
    Line,
    Fill,
    Axis,
    Marker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextColorRole {
    Caret,
    Selection,
    Preedit,
    Placeholder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureRole {
    Chrome,
    CropScrim,
    SelectionFill,
    Guides,
    Handle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorRole {
    Background(BackgroundRole),
    Foreground(ForegroundRole),
    Border(BorderRole),
    Accent(AccentRole, AccentPart),
    Data(DataRole),
    Text(TextColorRole),
    Capture(CaptureRole),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Oklch {
    l: f64,
    c: f64,
    h: f64,
}

const fn tone(l: f64, c: f64) -> Oklch {
    Oklch {
        l,
        c,
        h: NEUTRAL_HUE,
    }
}

const fn hue(l: f64, c: f64, h: f64) -> Oklch {
    Oklch { l, c, h }
}

impl Oklch {
    fn from_color(color: Color) -> Self {
        let [l, a, b] = srgb_to_oklab(color);
        Self {
            l,
            c: a.hypot(b),
            h: b.atan2(a).to_degrees().rem_euclid(360.0),
        }
    }

    fn srgb(self) -> Color {
        let l = self.l.clamp(0.0, 1.0);
        let (b, a) = self.h.to_radians().sin_cos();
        let at_chroma = |chroma| oklab_to_linear_rgb(l, a * chroma, b * chroma);
        let in_gamut = |rgb: &[f64; 3]| rgb.iter().all(|v| (0.0..=1.0).contains(v));
        let mut rgb = at_chroma(self.c);
        if !in_gamut(&rgb) {
            let mut low = 0.0;
            let mut high = self.c;
            rgb = at_chroma(low);
            for _ in 0..16 {
                let mid = (low + high) * 0.5;
                let candidate = at_chroma(mid);
                if in_gamut(&candidate) {
                    low = mid;
                    rgb = candidate;
                } else {
                    high = mid;
                }
            }
        }
        let [r, g, b] = rgb.map(linear_to_srgb);
        Color::rgba(r, g, b, 255)
    }

    fn with_lightness(self, l: f64) -> Self {
        Self {
            l: l.clamp(0.0, 1.0),
            ..self
        }
    }
}

const DARK_SURFACES: [Oklch; 9] = [
    tone(0.145, 0.008),
    tone(0.165, 0.008),
    tone(0.170, 0.008),
    tone(0.215, 0.008),
    tone(0.235, 0.008),
    tone(0.205, 0.008),
    tone(0.235, 0.008),
    tone(0.135, 0.008),
    tone(0.135, 0.008),
];

const LIGHT_SURFACES: [Oklch; 9] = [
    tone(0.935, 0.008),
    tone(0.955, 0.007),
    tone(0.955, 0.007),
    tone(0.985, 0.005),
    tone(0.995, 0.003),
    tone(0.980, 0.005),
    tone(0.995, 0.003),
    tone(0.920, 0.008),
    tone(0.920, 0.008),
];

const DARK_INKS: [Oklch; 7] = [
    tone(0.950, 0.006),
    tone(0.820, 0.008),
    tone(0.720, 0.008),
    tone(0.570, 0.008),
    tone(0.965, 0.004),
    tone(0.155, 0.006),
    tone(0.670, 0.008),
];

const LIGHT_INKS: [Oklch; 7] = [
    tone(0.240, 0.010),
    tone(0.320, 0.012),
    tone(0.420, 0.012),
    tone(0.530, 0.010),
    tone(0.965, 0.004),
    tone(0.155, 0.006),
    tone(0.480, 0.010),
];

const EDGE_INK: usize = 6;

const DARK_ACCENTS: [(Oklch, Oklch); 5] = [
    (hue(0.825, 0.080, 255.0), hue(0.700, 0.095, 255.0)),
    (hue(0.825, 0.075, 240.0), hue(0.695, 0.085, 240.0)),
    (hue(0.803, 0.095, 158.0), hue(0.675, 0.105, 158.0)),
    (hue(0.815, 0.105, 81.0), hue(0.705, 0.115, 81.0)),
    (hue(0.642, 0.245, 29.0), hue(0.667, 0.151, 29.0)),
];

const LIGHT_ACCENTS: [(Oklch, Oklch); 5] = [
    (hue(0.445, 0.092, 255.0), hue(0.465, 0.098, 255.0)),
    (hue(0.440, 0.080, 240.0), hue(0.455, 0.092, 240.0)),
    (hue(0.445, 0.095, 158.0), hue(0.465, 0.101, 158.0)),
    (hue(0.475, 0.105, 75.0), hue(0.830, 0.126, 80.0)),
    (hue(0.453, 0.135, 28.0), hue(0.445, 0.146, 28.0)),
];

#[derive(Clone, Copy, Debug, PartialEq)]
struct AccentColors {
    ink_tone: Oklch,
    ink: Color,
    fill: [Color; 3],
    on_fill: Color,
    tint: Color,
}

impl AccentColors {
    fn resolve(ink: Oklch, fill: Oklch, preferred_on_fill: Color, selection: Alpha) -> Self {
        let step = if luminance(preferred_on_fill) < 0.5 {
            LIGHTNESS_STEP
        } else {
            -LIGHTNESS_STEP
        };
        let candidate_fills = |fill: Color| {
            [Alpha::CLEAR, Alpha::A08, Alpha::A12].map(|a| fill.blend_over(preferred_on_fill, a.0))
        };
        let mut tone = fill;
        let mut states = candidate_fills(tone.srgb());
        while states
            .iter()
            .any(|value| contrast_ratio(preferred_on_fill, *value) < TEXT_CONTRAST)
        {
            let next = tone.with_lightness(tone.l + step);
            if next.l == tone.l {
                break;
            }
            tone = next;
            states = candidate_fills(tone.srgb());
        }
        let rgb = ink.srgb();
        Self {
            ink_tone: ink,
            ink: rgb,
            fill: states,
            on_fill: preferred_on_fill,
            tint: rgb.with_opacity(selection.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorTokens {
    pub seed: ThemeSeed,
    dark: ModeColors,
    light: ModeColors,
}

impl ColorTokens {
    pub(super) fn resolve(seed: ThemeSeed, overrides: &DesignOverrides) -> Self {
        Self {
            seed,
            dark: ModeColors::resolve(ThemeMode::Dark, seed, overrides),
            light: ModeColors::resolve(ThemeMode::Light, seed, overrides),
        }
    }

    pub const fn for_mode(&self, mode: ThemeMode) -> &ModeColors {
        match mode {
            ThemeMode::Dark => &self.dark,
            ThemeMode::Light => &self.light,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModeColors {
    mode: ThemeMode,
    surfaces: [[Color; 3]; 9],
    inks: [Color; 7],
    ink_tones: [Oklch; 7],
    accents: [AccentColors; 5],
    selection: Alpha,
}

impl ModeColors {
    fn resolve(mode: ThemeMode, seed: ThemeSeed, overrides: &DesignOverrides) -> Self {
        let (mut surfaces, mut accents, ink_tones) = match mode {
            ThemeMode::Dark => (DARK_SURFACES, DARK_ACCENTS, DARK_INKS),
            ThemeMode::Light => (LIGHT_SURFACES, LIGHT_ACCENTS, LIGHT_INKS),
        };
        let selection = overrides.selection_alpha();
        let cap = overrides.max_accent_chroma();
        let (rgb, gain) = match seed {
            ThemeSeed::Default => (None, 1.0),
            ThemeSeed::Static(rgb) => (Some(rgb), 1.0),
            ThemeSeed::Wallpaper(rgb) => (Some(rgb), 0.65),
        };
        let (accent_ink, accent_fill) = &mut accents[AccentRole::Accent as usize];
        let mut seed_cap = cap;
        if let Some((src, value)) = rgb
            .map(|c| (c, Oklch::from_color(c)))
            .filter(|(_, value)| value.c >= SEED_MIN_CHROMA)
        {
            for surface in &mut surfaces {
                surface.h = value.h;
                surface.c = 0.012;
            }
            let hi = src.r.max(src.g).max(src.b);
            let lo = src.r.min(src.g).min(src.b);
            let sat = if hi > 0 {
                f64::from(hi - lo) / f64::from(hi)
            } else {
                0.0
            };
            let vivid = if cap >= ACCENT_CHROMA_MAX - 1e-6 {
                let by_chroma = ((value.c - ACCENT_CHROMA_MAX) / 0.045).clamp(0.0, 1.0);
                let by_sat = ((sat - 0.50) / 0.25).clamp(0.0, 1.0);
                by_chroma.max(by_sat)
            } else {
                0.0
            };
            let effective_gain = gain + (1.0 - gain) * vivid;
            seed_cap = cap + (0.22 - cap) * vivid;
            accent_ink.h = value.h;
            accent_fill.h = value.h;
            if mode == ThemeMode::Dark && vivid > 0.0 {
                accent_ink.l -= 0.155 * vivid;
                accent_fill.l -= 0.075 * vivid;
            }
            accent_ink.c = (effective_gain * value.c)
                .max(ACCENT_CHROMA_MIN)
                .max(cap * vivid + 0.19 * vivid * vivid);
            accent_fill.c = (effective_gain * value.c + 0.010)
                .max(ACCENT_CHROMA_MIN)
                .max(cap * vivid + 0.21 * vivid * vivid);
        }
        accent_ink.c = accent_ink.c.min(seed_cap);
        accent_fill.c = accent_fill.c.min(seed_cap);
        let inks = ink_tones.map(Oklch::srgb);
        Self {
            mode,
            surfaces: surfaces.map(|tone| {
                let sign = if mode == ThemeMode::Dark { 1.0 } else { -1.0 };
                [0.0, TONAL_HOVER, TONAL_PRESSED]
                    .map(|delta| tone.with_lightness(tone.l + sign * delta).srgb())
            }),
            inks,
            ink_tones,
            accents: std::array::from_fn(|idx| {
                let (ink, fill) = accents[idx];
                let on_fill = if mode == ThemeMode::Dark || idx == AccentRole::Warning as usize {
                    ForegroundRole::OnLight
                } else {
                    ForegroundRole::OnDark
                };
                AccentColors::resolve(ink, fill, inks[on_fill as usize], selection)
            }),
            selection,
        }
    }

    pub fn color(&self, role: ColorRole) -> Color {
        let accent = self.accents[AccentRole::Accent as usize];
        match role {
            ColorRole::Background(role) => {
                self.tonal_background(role, ControlState::default(), AccentRole::Accent)
            }
            ColorRole::Foreground(role) => self.inks[role as usize],
            ColorRole::Border(role) => self.border_color(role),
            ColorRole::Accent(role, part) => {
                let value = self.accents[role as usize];
                match part {
                    AccentPart::Ink | AccentPart::Mark | AccentPart::Focus => value.ink,
                    AccentPart::Fill => value.fill[ControlPhase::Rest as usize],
                    AccentPart::OnFill => value.on_fill,
                    AccentPart::Tint => value.tint,
                }
            }
            ColorRole::Data(role) => match role {
                DataRole::Line => accent.ink,
                DataRole::Fill => accent.ink.with_opacity(Alpha::A16.0),
                DataRole::Axis => self.border_color(BorderRole::Divider),
                DataRole::Marker => self.inks[ForegroundRole::Primary as usize],
            },
            ColorRole::Text(role) => match role {
                TextColorRole::Caret => self.inks[ForegroundRole::Primary as usize],
                TextColorRole::Selection => accent.tint,
                TextColorRole::Preedit => accent.ink,
                TextColorRole::Placeholder => self.inks[ForegroundRole::Muted as usize],
            },
            ColorRole::Capture(role) => match role {
                CaptureRole::Chrome => self.surfaces[BackgroundRole::Modal as usize][0],
                CaptureRole::CropScrim => BLACK.with_opacity(Alpha::A65.0),
                CaptureRole::SelectionFill => WHITE.with_opacity(Alpha::A08.0),
                CaptureRole::Guides => self.inks[ForegroundRole::Primary as usize],
                CaptureRole::Handle => accent.ink,
            },
        }
    }

    fn border_color(&self, role: BorderRole) -> Color {
        let tone = if self.mode == ThemeMode::Dark {
            WHITE
        } else {
            BLACK
        };
        match role {
            BorderRole::Decorative => tone.with_opacity(match self.mode {
                ThemeMode::Dark => Alpha::A08.0,
                ThemeMode::Light => 0.09,
            }),
            BorderRole::Divider | BorderRole::Control => tone.with_opacity(Alpha::A16.0),
            BorderRole::ControlEmphasis => self.inks[EDGE_INK],
            BorderRole::Focus => self.accents[AccentRole::Accent as usize].ink,
            BorderRole::Specular(level) => {
                let alpha = if self.mode == ThemeMode::Dark {
                    [Alpha::CLEAR, Alpha::A06, Alpha::A06, Alpha::A06][level as usize]
                } else {
                    Alpha::CLEAR
                };
                tone.with_opacity(alpha.0)
            }
        }
    }

    pub fn tonal_background(
        &self,
        role: BackgroundRole,
        state: ControlState,
        tint: AccentRole,
    ) -> Color {
        let idx = match role {
            BackgroundRole::Scrim => return BLACK.with_opacity(Alpha::A40.0),
            BackgroundRole::ImageWell => BackgroundRole::Bar as usize,
            role => role as usize,
        };
        let bg = self.surfaces[idx][state.phase() as usize];
        if state.selected && !state.disabled {
            bg.blend_over(self.accents[tint as usize].ink, self.selection.0)
        } else {
            bg
        }
    }

    pub fn solid_background(&self, role: AccentRole, state: ControlState) -> Color {
        if state.disabled {
            return self.surfaces[BackgroundRole::Inset as usize][ControlPhase::Rest as usize];
        }
        self.accents[role as usize].fill[state.phase() as usize]
    }

    pub fn foreground_for(&self, role: ColorRole, bg: Color, threshold: f32) -> Color {
        let original = self.color(role);
        if minimum_contrast(original, bg) >= threshold {
            return original;
        }
        let tone = match role {
            ColorRole::Foreground(r) => self.ink_tones[r as usize],
            ColorRole::Border(BorderRole::ControlEmphasis) => self.ink_tones[EDGE_INK],
            ColorRole::Accent(r, AccentPart::Ink | AccentPart::Mark | AccentPart::Focus) => {
                self.accents[r as usize].ink_tone
            }
            ColorRole::Border(BorderRole::Focus)
            | ColorRole::Data(DataRole::Line)
            | ColorRole::Text(TextColorRole::Preedit) => {
                self.accents[AccentRole::Accent as usize].ink_tone
            }
            ColorRole::Text(TextColorRole::Placeholder) => {
                self.ink_tones[ForegroundRole::Muted as usize]
            }
            _ => Oklch::from_color(original),
        };
        let delta = if self.mode == ThemeMode::Dark {
            LIGHTNESS_STEP
        } else {
            -LIGHTNESS_STEP
        };
        let is_muted = matches!(
            role,
            ColorRole::Foreground(ForegroundRole::Muted)
                | ColorRole::Text(TextColorRole::Placeholder)
        );
        let end = if is_muted {
            self.ink_tones[ForegroundRole::Secondary as usize].l
        } else if self.mode == ThemeMode::Dark {
            1.0
        } else {
            0.0
        };
        let mut lightness = tone.l;
        while lightness != end {
            lightness = if delta > 0.0 {
                (lightness + delta).min(end)
            } else {
                (lightness + delta).max(end)
            };
            let candidate = tone.with_lightness(lightness).srgb();
            if minimum_contrast(candidate, bg) >= threshold {
                return candidate;
            }
        }
        if minimum_contrast(WHITE, bg) >= minimum_contrast(BLACK, bg) {
            WHITE
        } else {
            BLACK
        }
    }
}

fn luminance(color: Color) -> f64 {
    0.2126 * srgb_to_linear(color.r)
        + 0.7152 * srgb_to_linear(color.g)
        + 0.0722 * srgb_to_linear(color.b)
}

pub fn contrast_ratio(foreground: Color, background: Color) -> f32 {
    let fg = luminance(background.blend_over(foreground, 1.0));
    let bg = luminance(background);
    ((fg.max(bg) + 0.05) / (fg.min(bg) + 0.05)) as f32
}

pub(super) fn minimum_contrast(ink: Color, bg: Color) -> f32 {
    if bg.a == 255 {
        return contrast_ratio(ink, bg);
    }
    contrast_ratio(ink, BLACK.blend_over(bg, 1.0))
        .min(contrast_ratio(ink, WHITE.blend_over(bg, 1.0)))
}
