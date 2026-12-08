use crate::color::{
    cam_from_int, diff_degrees, rotation_direction, sanitize_degrees_double, Cam, Color, Hct,
    RgbaColor,
};
use crate::contrast::{ensure_contrast, is_dark};
use crate::palette::{GeneratedPalette, TokenMap, UiPalette};

macro_rules! color_fields {
    ($name:ident { $($field:ident),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $name {
            $(pub $field: RgbaColor),+
        }

        impl $name {
            pub(crate) fn from_fields(mut read: impl FnMut(&str) -> RgbaColor) -> Self {
                Self { $($field: read(stringify!($field))),+ }
            }

            pub(crate) fn fields(self) -> impl Iterator<Item = (&'static str, RgbaColor)> {
                [$((stringify!($field), self.$field)),+].into_iter()
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::from_fields(|_| RgbaColor::clear())
            }
        }
    };
}

color_fields!(FixedPalette {
    primary,
    on_primary,
    secondary,
    on_secondary,
    tertiary,
    on_tertiary,
    error,
    on_error,
    surface,
    on_surface,
    surface_container,
    on_surface_variant,
    outline_variant,
    shadow,
    hover,
    on_hover,
});

color_fields!(TerminalAnsiColors {
    black,
    red,
    green,
    yellow,
    blue,
    magenta,
    cyan,
    white
});

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TerminalPalette {
    pub normal: TerminalAnsiColors,
    pub bright: TerminalAnsiColors,
    pub foreground: RgbaColor,
    pub background: RgbaColor,
    pub cursor: RgbaColor,
    pub cursor_text: RgbaColor,
    pub selection_fg: RgbaColor,
    pub selection_bg: RgbaColor,
}

impl TerminalPalette {
    pub(crate) fn from_fields(
        normal: TerminalAnsiColors,
        bright: TerminalAnsiColors,
        mut read: impl FnMut(&str) -> RgbaColor,
    ) -> Self {
        Self {
            normal,
            bright,
            foreground: read("foreground"),
            background: read("background"),
            cursor: read("cursor"),
            cursor_text: read("cursor_text"),
            selection_fg: read("selection_fg"),
            selection_bg: read("selection_bg"),
        }
    }

    pub(crate) fn direct_fields(self) -> impl Iterator<Item = (&'static str, RgbaColor)> {
        [
            ("foreground", self.foreground),
            ("background", self.background),
            ("cursor", self.cursor),
            ("cursor_text", self.cursor_text),
            ("selection_fg", self.selection_fg),
            ("selection_bg", self.selection_bg),
        ]
        .into_iter()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FixedPaletteMode {
    pub palette: FixedPalette,
    pub terminal: TerminalPalette,
}

impl FixedPaletteMode {
    pub fn expand(&self, dark: bool) -> TokenMap {
        let mut tokens = expand_fixed_palette_mode(&self.palette, dark);
        apply_terminal_palette(&mut tokens, &self.terminal);
        synthesize_terminal_palette_mode_tokens(&mut tokens);
        tokens
    }
}

const BLACK: u32 = 0xff00_0000;
const WHITE: u32 = 0xffff_ffff;
const MISSING_COLOR: u32 = 0xffff_00ff;

fn token_or(tokens: &TokenMap, key: &str, fallback: u32) -> u32 {
    tokens.get(key).copied().unwrap_or(fallback)
}

fn token_color(tokens: &TokenMap, key: &str) -> RgbaColor {
    RgbaColor::rgb_hex(token_or(tokens, key, MISSING_COLOR))
}

fn put_missing(tokens: &mut TokenMap, key: &str, value: u32) {
    if !tokens.contains_key(key) {
        tokens.insert(key.into(), value);
    }
}

fn interpolate(a: Color, b: Color, t: f64) -> Color {
    let mix = |lhs: i32, rhs: i32| (f64::from(lhs) + f64::from(rhs - lhs) * t) as i32;
    Color::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b))
}

fn readable(foreground: Color, background: Color) -> Color {
    ensure_contrast(foreground, background, 4.5, 0)
}

pub fn expand_fixed_palette_mode(palette: &FixedPalette, dark: bool) -> TokenMap {
    let surface = palette.surface.to_color();
    let container = palette.surface_container.to_color();
    let primary = palette.primary.to_color();
    let (h, s, l) = surface.to_hsl();
    let (ch, cs, cl) = container.to_hsl();
    let (ph, ps, _) = primary.to_hsl();
    let mut tokens = TokenMap::with_capacity(crate::tokens::TOKEN_COUNT);
    tokens.extend(
        palette
            .fields()
            .map(|(key, color)| (key.into(), color.to_argb())),
    );
    let surface_container_high = Color::from_hsl(
        ch,
        cs,
        if dark {
            (cl + 0.04).min(0.40)
        } else {
            (cl - 0.04).max(0.60)
        },
    );
    let resolved_hover = if palette.hover.a > 0.0 {
        palette.hover.to_color()
    } else if palette.tertiary.a > 0.0 {
        palette.tertiary.to_color()
    } else {
        surface_container_high
    };
    let resolved_on_hover = if palette.on_hover.a > 0.0 {
        palette.on_hover.to_color()
    } else if palette.hover.a == 0.0 && palette.tertiary.a > 0.0 && palette.on_tertiary.a > 0.0 {
        readable(palette.on_tertiary.to_color(), resolved_hover)
    } else {
        readable(palette.on_surface.to_color(), resolved_hover)
    };
    let resolved_shadow = if palette.shadow.a > 0.0 {
        palette.shadow.to_color()
    } else if dark {
        Color::new(0, 0, 0)
    } else {
        surface
    };
    let derived = [
        ("source_color", primary),
        ("surface_variant", container),
        (
            "surface_container_lowest",
            interpolate(surface, container, 0.2),
        ),
        (
            "surface_container_low",
            interpolate(surface, container, 0.5),
        ),
        ("surface_container_high", surface_container_high),
        (
            "surface_container_highest",
            Color::from_hsl(
                ch,
                cs,
                if dark {
                    (cl + 0.08).min(0.45)
                } else {
                    (cl - 0.08).max(0.55)
                },
            ),
        ),
        (
            "surface_dim",
            if dark {
                Color::from_hsl(h, s, (l - 0.04).max(0.02))
            } else {
                Color::from_hsl(ch, cs, (cl - 0.12).max(0.50))
            },
        ),
        (
            "surface_bright",
            if dark {
                Color::from_hsl(ch, cs, (cl + 0.12).min(0.50))
            } else {
                Color::from_hsl(h, s, (l + 0.03).min(0.98))
            },
        ),
        ("surface_tint", primary),
        (
            "outline",
            ensure_contrast(palette.outline_variant.to_color(), surface, 3.0, 0),
        ),
        ("scrim", Color::new(0, 0, 0)),
        ("shadow", resolved_shadow),
        ("hover", resolved_hover),
        ("on_hover", resolved_on_hover),
        (
            "inverse_surface",
            Color::from_hsl(h, 0.08, if dark { 0.90 } else { 0.15 }),
        ),
        (
            "inverse_on_surface",
            Color::from_hsl(h, 0.05, if dark { 0.15 } else { 0.90 }),
        ),
        (
            "inverse_primary",
            Color::from_hsl(ph, (ps * 0.8).max(0.5), if dark { 0.40 } else { 0.70 }),
        ),
        ("background", surface),
        ("on_background", palette.on_surface.to_color()),
    ];
    tokens.extend(derived.map(|(key, color)| (key.into(), color.to_argb())));
    let (fixed_l, dim_l, on_l, on_dim_l) = if dark {
        (0.85, 0.75, 0.15, 0.20)
    } else {
        (0.40, 0.30, 0.90, 0.85)
    };

    for (role, accent) in [
        ("primary", primary),
        ("secondary", palette.secondary.to_color()),
        ("tertiary", palette.tertiary.to_color()),
        ("error", palette.error.to_color()),
    ] {
        let container = interpolate(surface, accent, 0.30);
        tokens.insert(format!("{role}_container"), container.to_argb());
        tokens.insert(
            format!("on_{role}_container"),
            readable(accent, container).to_argb(),
        );
        if role != "error" {
            let (h, s, _) = accent.to_hsl();
            let fixed = Color::from_hsl(h, s.max(0.70), fixed_l);
            let dim = Color::from_hsl(h, s.max(0.65), dim_l);
            tokens.insert(format!("{role}_fixed"), fixed.to_argb());
            tokens.insert(format!("{role}_fixed_dim"), dim.to_argb());
            tokens.insert(
                format!("on_{role}_fixed"),
                readable(Color::from_hsl(h, 0.15, on_l), fixed).to_argb(),
            );
            tokens.insert(
                format!("on_{role}_fixed_variant"),
                readable(Color::from_hsl(h, 0.15, on_dim_l), dim).to_argb(),
            );
        }
    }
    tokens
}

pub fn expand_fixed_palettes(dark: &FixedPalette, light: &FixedPalette) -> GeneratedPalette {
    GeneratedPalette {
        dark: expand_fixed_palette_mode(dark, true),
        light: expand_fixed_palette_mode(light, false),
    }
}

pub fn fixed_palette_from_tokens(tokens: &TokenMap) -> FixedPalette {
    FixedPalette::from_fields(|key| token_color(tokens, key))
}

pub fn map_generated_palette_mode(tokens: &TokenMap) -> UiPalette {
    macro_rules! ui_fields {
        ($($field:ident),+ $(,)?) => {
            UiPalette { $($field: token_color(tokens, stringify!($field))),+ }
        };
    }
    ui_fields!(
        primary,
        on_primary,
        primary_container,
        on_primary_container,
        secondary,
        on_secondary,
        secondary_container,
        on_secondary_container,
        tertiary,
        on_tertiary,
        tertiary_container,
        on_tertiary_container,
        error,
        on_error,
        error_container,
        on_error_container,
        surface,
        on_surface,
        on_surface_variant,
        surface_container_low,
        surface_container,
        surface_container_high,
        surface_container_highest,
        outline_variant,
        shadow,
        scrim,
        hover,
        on_hover,
    )
}

pub fn set_generated_hover_tokens(palette: &mut GeneratedPalette) {
    for tokens in [&mut palette.dark, &mut palette.light] {
        for (source, target) in [("tertiary", "hover"), ("on_tertiary", "on_hover")] {
            if let Some(color) = tokens.get(source).copied() {
                tokens.insert(target.into(), color);
            }
        }
    }
}

pub fn apply_terminal_palette(tokens: &mut TokenMap, terminal: &TerminalPalette) {
    for (group, colors) in [("normal", terminal.normal), ("bright", terminal.bright)] {
        for (key, color) in colors.fields() {
            if color.a > 0.0 {
                tokens.insert(format!("terminal_{group}_{key}"), color.to_argb());
            }
        }
    }
    for (key, color) in terminal.direct_fields() {
        if color.a > 0.0 {
            tokens.insert(format!("terminal_{key}"), color.to_argb());
        }
    }
}

pub fn terminal_palette_from_tokens(tokens: &TokenMap) -> TerminalPalette {
    let ansi = |group| {
        TerminalAnsiColors::from_fields(|key| {
            token_color(tokens, &format!("terminal_{group}_{key}"))
        })
    };
    TerminalPalette::from_fields(ansi("normal"), ansi("bright"), |key| {
        token_color(tokens, &format!("terminal_{key}"))
    })
}

const ANSI: [(&str, &str, f64); 6] = [
    ("terminal_normal_red", "terminal_bright_red", 27.0),
    ("terminal_normal_green", "terminal_bright_green", 142.0),
    ("terminal_normal_yellow", "terminal_bright_yellow", 100.0),
    ("terminal_normal_blue", "terminal_bright_blue", 270.0),
    ("terminal_normal_magenta", "terminal_bright_magenta", 334.0),
    ("terminal_normal_cyan", "terminal_bright_cyan", 196.0),
];

fn ucs_distance(a: &Cam, b: &Cam) -> f64 {
    (a.jstar - b.jstar)
        .hypot(a.astar - b.astar)
        .hypot(a.bstar - b.bstar)
}

fn distinct_color(
    color: &Hct,
    taken: &[Cam],
    background: Color,
    range: std::ops::RangeInclusive<f64>,
    tone_step: f64,
) -> (Hct, Cam) {
    let at = |hue, tone: f64| {
        let candidate = Hct::new(hue, color.chroma(), tone.clamp(0.0, 100.0));
        let candidate = readable(Color::from_argb(candidate.to_int()), background).to_argb();
        (Hct::from_argb(candidate), cam_from_int(candidate))
    };
    let distance = |cam: &Cam| {
        taken
            .iter()
            .map(|other| ucs_distance(cam, other))
            .fold(f64::MAX, f64::min)
    };
    let mut best = at(color.hue(), color.tone());
    let mut best_distance = distance(&best.1);
    for (hue_step, tone_step) in [(24.0, 0.0), (0.0, tone_step)] {
        if hue_step != 0.0 && color.chroma() < 12.0 {
            continue;
        }
        for step in 1..=6 {
            for sign in [1.0, -1.0] {
                if best_distance >= 8.0 {
                    return best;
                }
                let delta = f64::from(step) * sign;
                let tone = color.tone() + delta * tone_step;
                if range.contains(&tone) {
                    let candidate = at(
                        sanitize_degrees_double(color.hue() + delta * hue_step),
                        tone,
                    );
                    if range.contains(&candidate.0.tone()) {
                        let candidate_distance = distance(&candidate.1);
                        if candidate_distance > best_distance {
                            best = candidate;
                            best_distance = candidate_distance;
                        }
                    }
                }
            }
        }
    }
    best
}

fn palette_ansi_colors(tokens: &TokenMap, foreground: u32, background: Color) -> [(u32, u32); 6] {
    let primary = token_or(tokens, "primary", foreground);
    let secondary = token_or(tokens, "secondary", primary);
    let roles = [
        token_or(tokens, "error", foreground),
        primary,
        secondary,
        token_or(tokens, "tertiary", secondary),
        token_or(tokens, "primary_fixed_dim", primary),
        token_or(tokens, "secondary_fixed_dim", secondary),
    ];
    let dark = is_dark(background);
    let mut normals = [Cam::default(); 6];
    let mut brights = [Cam::default(); 6];
    std::array::from_fn(|i| {
        let mut role = Hct::from_argb(roles[i]);
        role.set_tone(role.tone().clamp(
            if dark { 0.0 } else { 6.0 },
            if dark { 94.0 } else { 100.0 },
        ));
        let (normal, normal_cam) =
            distinct_color(&role, &normals[..i], background, 0.0..=100.0, 8.0);
        let tone = normal.tone();
        let bright_base = Hct::new(
            normal.hue(),
            normal.chroma() * 1.35,
            tone + if dark { 6.0 } else { -6.0 },
        );
        let range = if dark {
            tone + 1.0..=100.0
        } else {
            0.0..=tone - 1.0
        };
        let mut bright =
            distinct_color(&bright_base, &brights[..i], background, range.clone(), 2.0);
        if ucs_distance(&bright.1, &normal_cam) < 3.0 {
            brights[i] = normal_cam;
            bright = distinct_color(&bright_base, &brights[..=i], background, range, 2.0);
        }
        normals[i] = normal_cam;
        brights[i] = bright.1;
        (normal.to_int(), bright.0.to_int())
    })
}

pub fn synthesize_terminal_palette_mode_tokens(tokens: &mut TokenMap) {
    let background = token_or(tokens, "background", token_or(tokens, "surface", BLACK));
    let foreground = token_or(tokens, "on_surface", WHITE);
    let surface = token_or(tokens, "surface", background);
    let surface_variant = token_or(tokens, "surface_variant", surface);
    let on_surface_variant = token_or(tokens, "on_surface_variant", foreground);
    let outline = token_or(tokens, "outline", on_surface_variant);
    for (key, color) in [
        ("terminal_foreground", foreground),
        ("terminal_background", background),
        ("terminal_cursor", foreground),
        ("terminal_cursor_text", background),
        ("terminal_selection_fg", on_surface_variant),
        ("terminal_selection_bg", surface_variant),
        ("terminal_normal_black", surface_variant),
        ("terminal_normal_white", on_surface_variant),
        ("terminal_bright_black", outline),
        ("terminal_bright_white", foreground),
    ] {
        put_missing(tokens, key, color);
    }
    if ANSI
        .iter()
        .all(|(normal, bright, _)| tokens.contains_key(*normal) && tokens.contains_key(*bright))
    {
        return;
    }
    let background = Color::from_argb(token_or(tokens, "terminal_background", background));
    for ((normal, bright, _), (normal_color, bright_color)) in ANSI
        .into_iter()
        .zip(palette_ansi_colors(tokens, foreground, background))
    {
        put_missing(tokens, normal, normal_color);
        put_missing(tokens, bright, bright_color);
    }
}

pub fn synthesize_terminal_palette_tokens(palette: &mut GeneratedPalette) {
    for mode in [&mut palette.dark, &mut palette.light] {
        if !mode.is_empty() {
            synthesize_terminal_palette_mode_tokens(mode);
        }
    }
}

pub fn apply_standard_terminal_mode_colors(tokens: &mut TokenMap) {
    let background = token_or(tokens, "background", token_or(tokens, "surface", BLACK));
    let background = Color::from_argb(token_or(tokens, "terminal_background", background));
    let foreground = token_or(tokens, "on_surface", WHITE);
    let accent = Hct::from_argb(token_or(tokens, "primary", foreground));
    let chroma = accent.chroma().clamp(36.0, 64.0);
    let (tone, bright_tone) = if is_dark(background) {
        (70.0, 82.0)
    } else {
        (45.0, 33.0)
    };
    for (normal_key, bright_key, hue) in ANSI {
        let hue = if accent.chroma() < 12.0 {
            hue
        } else {
            let rotation = (diff_degrees(hue, accent.hue()) * 0.5).min(15.0);
            sanitize_degrees_double(hue + rotation * rotation_direction(hue, accent.hue()))
        };
        let at = |tone| {
            readable(
                Color::from_argb(Hct::new(hue, chroma, tone).to_int()),
                background,
            )
            .to_argb()
        };
        tokens.insert(normal_key.into(), at(tone));
        tokens.insert(bright_key.into(), at(bright_tone));
    }
}

pub fn apply_standard_terminal_colors(palette: &mut GeneratedPalette) {
    for mode in [&mut palette.dark, &mut palette.light] {
        if !mode.is_empty() {
            apply_standard_terminal_mode_colors(mode);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contrast::contrast_ratio;

    #[test]
    fn terminal_synthesis_preserves_explicit_colors_and_standard_replaces_only_chromatic_colors() {
        let mut mode = TokenMap::from([
            ("primary".into(), 0xff22_8844),
            ("terminal_background".into(), 0xfff0_f0f0),
            ("terminal_normal_red".into(), 0xff01_0203),
            ("terminal_cursor".into(), 0xff04_0506),
        ]);
        synthesize_terminal_palette_mode_tokens(&mut mode);
        assert_eq!(mode["terminal_normal_red"], 0xff01_0203);
        let before = mode.clone();
        apply_standard_terminal_mode_colors(&mut mode);
        assert_ne!(mode["terminal_normal_red"], before["terminal_normal_red"]);
        assert_eq!(mode["terminal_cursor"], 0xff04_0506);
        assert_eq!(
            mode["terminal_normal_black"],
            before["terminal_normal_black"]
        );
        let bg = Color::from_argb(mode["terminal_background"]);
        for (normal, bright, _) in ANSI {
            for key in [normal, bright] {
                assert!(contrast_ratio(Color::from_argb(mode[key]), bg) >= 4.5);
            }
        }
    }
}
