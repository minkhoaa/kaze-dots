use crate::{state::ThemeMode, surface::Color};

use super::{PaletteColors, ResolvedPalette, TerminalColors};

pub(super) const BUILTIN_NAMES: &[&str] = &[
    "Kanagawa",
    "Minimal",
    "Monochrome",
    "Nord",
    "Catppuccin",
    "Gruvbox",
    "dynamic",
];

pub(super) fn builtin(name: &str) -> Option<ResolvedPalette> {
    let (name, seed) = match name.to_ascii_lowercase().as_str() {
        "kanagawa" => return Some(ResolvedPalette::kanagawa()),
        "minimal" => ("Minimal", Color::rgba(0x64, 0x77, 0x85, 255)),
        "monochrome" => ("Monochrome", Color::rgba(0x68, 0x68, 0x68, 255)),
        "nord" => ("Nord", Color::rgba(0x5e, 0x81, 0xac, 255)),
        "catppuccin" => ("Catppuccin", Color::rgba(0x88, 0x39, 0xef, 255)),
        "gruvbox" => ("Gruvbox", Color::rgba(0xd7, 0x99, 0x21, 255)),
        "dynamic" | "material dynamic" => ("dynamic", Color::rgba(0x67, 0x50, 0xa4, 255)),
        _ => return None,
    };
    let mut palette = ResolvedPalette::from_seed(name, seed);
    if let Some((dark, light)) = preset_swatches(name) {
        dark.apply(&mut palette.dark, ThemeMode::Dark);
        light.apply(&mut palette.light, ThemeMode::Light);
    }
    Some(palette)
}

struct Swatches {
    accents: [&'static str; 4],
    surfaces: [&'static str; 6],
    foreground: &'static str,
}

impl Swatches {
    fn apply(self, palette: &mut PaletteColors, mode: ThemeMode) {
        let [primary, secondary, tertiary, error] = self.accents;
        let [lowest, low, surface, container, high, highest] = self.surfaces;
        let foreground = self.foreground;
        palette.primary = primary.into();
        palette.secondary = secondary.into();
        palette.tertiary = tertiary.into();
        palette.error = error.into();
        palette.on_primary = surface.into();
        palette.on_secondary = surface.into();
        palette.on_tertiary = surface.into();
        palette.on_error = surface.into();
        palette.surface = surface.into();
        palette.on_surface = foreground.into();
        palette.on_surface_container = foreground.into();
        let (dim, bright) = match mode {
            ThemeMode::Dark => (surface, highest),
            ThemeMode::Light => (highest, surface),
        };
        palette.surface_dim = dim.into();
        palette.surface_bright = bright.into();
        palette.surface_container_lowest = lowest.into();
        palette.surface_container_low = low.into();
        palette.surface_container = container.into();
        palette.surface_container_high = high.into();
        palette.surface_container_highest = highest.into();
        palette.surface_variant = highest.into();
        palette.terminal.background = surface.into();
        palette.terminal.foreground = foreground.into();
        palette.terminal.red = error.into();
        palette.terminal.blue = primary.into();
        palette.terminal.magenta = tertiary.into();
        palette.terminal.cyan = secondary.into();
        palette.terminal.cursor = foreground.into();
        palette.terminal.cursor_text = surface.into();
    }
}

fn preset_swatches(name: &str) -> Option<(Swatches, Swatches)> {
    Some(match name {
        // https://www.nordtheme.com/docs/colors-and-palettes/
        "Nord" => (
            Swatches {
                accents: ["#88c0d0", "#8fbcbb", "#a3be8c", "#d27780"],
                surfaces: [
                    "#242933", "#2b303b", "#2e3440", "#363d4b", "#3b4252", "#434c5e",
                ],
                foreground: "#eceff4",
            },
            Swatches {
                accents: ["#3b5874", "#326465", "#51643b", "#993f48"],
                surfaces: [
                    "#f4f6fa", "#eff2f6", "#eceff4", "#e5e9f0", "#e0e5ed", "#d8dee9",
                ],
                foreground: "#2e3440",
            },
        ),
        // https://github.com/catppuccin/palette
        "Catppuccin" => (
            Swatches {
                accents: ["#cba6f7", "#94e2d5", "#f5c2e7", "#f38ba8"],
                surfaces: [
                    "#11111b", "#181825", "#1e1e2e", "#292a3c", "#313244", "#45475a",
                ],
                foreground: "#cdd6f4",
            },
            Swatches {
                accents: ["#8839ef", "#176a72", "#9c3a74", "#d20f39"],
                surfaces: [
                    "#ffffff", "#f6f7f9", "#eff1f5", "#e6e9ef", "#e1e4eb", "#dce0e8",
                ],
                foreground: "#4c4f69",
            },
        ),
        // https://github.com/morhetz/gruvbox
        "Gruvbox" => (
            Swatches {
                accents: ["#fabd2f", "#8ec07c", "#d3869b", "#fb4934"],
                surfaces: [
                    "#1d2021", "#212324", "#282828", "#32302f", "#3c3836", "#504945",
                ],
                foreground: "#ebdbb2",
            },
            Swatches {
                accents: ["#895804", "#427b58", "#8f3f71", "#9d0006"],
                surfaces: [
                    "#fff8dd", "#f9f5d7", "#fbf1c7", "#f2e5bc", "#efe0b7", "#ebdbb2",
                ],
                foreground: "#282828",
            },
        ),
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct TonalPalette {
    a: f64,
    b: f64,
    chroma: f64,
}

impl TonalPalette {
    fn new(hue: f64, chroma: f64) -> Self {
        let (b, a) = hue.sin_cos();
        Self { a, b, chroma }
    }

    fn hex(self, tone: u8) -> String {
        // Use the gray at this Material tone as the initial OKLCH lightness.
        let y = if tone <= 8 {
            f64::from(tone) / 903.296_296_296
        } else {
            ((f64::from(tone) + 16.0) / 116.0).powi(3)
        };
        let lightness = y.cbrt();
        let in_gamut = |value: &[f64; 3]| value.iter().all(|v| (-1e-7..=1.0 + 1e-7).contains(v));
        let at_chroma = |chroma| oklab_to_linear_rgb(lightness, self.a * chroma, self.b * chroma);
        let mut rgb = at_chroma(self.chroma);
        if !in_gamut(&rgb) {
            let mut low = 0.0;
            let mut high = self.chroma;
            rgb = at_chroma(0.0);
            for _ in 0..14 {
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
        Color::rgba(r, g, b, 255).to_hex_rgb()
    }
}

pub(super) fn colors(seed: Color, mode: ThemeMode) -> PaletteColors {
    let [_, a, b] = srgb_to_oklab(seed);
    let seed_chroma = a.hypot(b);
    let hue = b.atan2(a);
    let chroma = if seed_chroma < 0.004 {
        0.0
    } else {
        seed_chroma.clamp(0.075, 0.22)
    };
    let primary = TonalPalette::new(hue, chroma);
    let secondary = TonalPalette::new(hue, chroma * 0.40);
    let tertiary = TonalPalette::new(hue + std::f64::consts::FRAC_PI_3, chroma * 0.72);
    let neutral = TonalPalette::new(hue, chroma.min(0.011));
    let neutral_variant = TonalPalette::new(hue, chroma.min(0.026));
    let error = TonalPalette::new(0.45, 0.20);
    let tone = |dark, light| match mode {
        ThemeMode::Dark => dark,
        ThemeMode::Light => light,
    };
    let accent = tone(80, 40);
    let on_accent = tone(20, 100);
    let container = tone(30, 90);
    let on_container = tone(90, 10);
    let surface = neutral.hex(tone(6, 98));
    let on_surface = neutral.hex(tone(90, 10));
    let on_surface_variant = neutral_variant.hex(tone(80, 30));
    let surface_variant = neutral_variant.hex(tone(30, 90));
    // Brightening vivid seeds all the way to tone 80 clips their chroma into pastels.
    let primary_accent = tone(80 - (chroma / 0.22 * 22.0).round() as u8, 40);
    let primary_hex = primary.hex(primary_accent);
    let primary_container = primary.hex(container);
    let secondary_hex = secondary.hex(accent);
    let tertiary_hex = tertiary.hex(accent);
    let error_hex = error.hex(accent);

    let ansi_yellow = TonalPalette::new(1.6, 0.15);
    let ansi_green = TonalPalette::new(2.5, 0.15);
    let bright = tone(88, 32);
    let terminal = TerminalColors {
        black: neutral.hex(tone(5, 10)),
        red: error_hex.clone(),
        green: ansi_green.hex(accent),
        yellow: ansi_yellow.hex(accent),
        blue: primary_hex.clone(),
        magenta: tertiary_hex.clone(),
        cyan: secondary_hex.clone(),
        white: on_surface.clone(),
        bright_black: neutral.hex(tone(58, 45)),
        bright_red: error.hex(bright),
        bright_green: ansi_green.hex(bright),
        bright_yellow: ansi_yellow.hex(bright),
        bright_blue: primary.hex(bright),
        bright_magenta: tertiary.hex(bright),
        bright_cyan: secondary.hex(bright),
        bright_white: neutral.hex(tone(98, 5)),
        foreground: on_surface.clone(),
        background: surface.clone(),
        selection_fg: primary.hex(on_container),
        selection_bg: primary_container.clone(),
        cursor: on_surface.clone(),
        cursor_text: surface.clone(),
    };

    PaletteColors {
        primary: primary_hex,
        on_primary: neutral.hex(tone(5, 100)),
        primary_container,
        on_primary_container: primary.hex(on_container),
        secondary: secondary_hex,
        on_secondary: secondary.hex(on_accent),
        secondary_container: secondary.hex(container),
        on_secondary_container: secondary.hex(on_container),
        tertiary: tertiary_hex,
        on_tertiary: tertiary.hex(on_accent),
        tertiary_container: tertiary.hex(container),
        on_tertiary_container: tertiary.hex(on_container),
        error: error_hex,
        on_error: error.hex(on_accent),
        error_container: error.hex(container),
        on_error_container: error.hex(on_container),
        surface,
        surface_dim: neutral.hex(tone(6, 87)),
        surface_bright: neutral.hex(tone(24, 98)),
        surface_container_lowest: neutral.hex(tone(4, 100)),
        surface_container_low: neutral.hex(tone(10, 96)),
        surface_container: neutral.hex(tone(12, 94)),
        surface_container_high: neutral.hex(tone(17, 92)),
        surface_container_highest: neutral.hex(tone(22, 90)),
        on_surface_container: on_surface.clone(),
        on_surface,
        surface_variant,
        on_surface_variant,
        outline: neutral_variant.hex(tone(60, 50)),
        outline_variant: neutral_variant.hex(tone(30, 80)),
        scrim: "#000000".into(),
        shadow: "#000000".into(),
        terminal,
    }
}

pub(crate) fn srgb_to_linear(channel: u8) -> f64 {
    let v = f64::from(channel) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn linear_to_srgb(value: f64) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let channel = if value <= 0.0031308 {
        12.92 * value
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (channel * 255.0).round() as u8
}

pub(crate) fn srgb_to_oklab(rgb: Color) -> [f64; 3] {
    let [r, g, b] = [rgb.r, rgb.g, rgb.b].map(srgb_to_linear);
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
    ]
}

pub(crate) fn oklab_to_linear_rgb(lightness: f64, a: f64, b: f64) -> [f64; 3] {
    let l = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s = (lightness - 0.089_484_177_5 * a - 1.291_485_548_0 * b).powi(3);
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(foreground: &str, background: &str) -> f64 {
        let luminance = |hex| {
            let rgb = Color::from_hex(hex).expect("valid color");
            let [r, g, b] = [rgb.r, rgb.g, rgb.b].map(srgb_to_linear);
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let fg = luminance(foreground);
        let bg = luminance(background);
        (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05)
    }

    #[test]
    fn vivid_wallpaper_seed_keeps_its_chroma_in_the_primary_role() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let red = colors(Color::rgba(230, 25, 25, 255), mode).primary_color();
            assert!(red.r > 170 && red.b < 70, "{mode:?}: {red:?}");
        }
    }

    #[test]
    fn both_material_modes_produce_accessible_roles_from_extreme_and_neutral_seeds() {
        for hex in [
            "#ff0000", "#00ff00", "#0000ff", "#00373a", "#f9fafb", "#000000",
        ] {
            let palette = ResolvedPalette::from_seed("test", Color::from_hex(hex).expect("seed"));
            for colors in [palette.dark, palette.light] {
                assert!(contrast(&colors.on_surface, &colors.surface) >= 7.0);
                for foreground in [
                    &colors.primary,
                    &colors.secondary,
                    &colors.tertiary,
                    &colors.error,
                    &colors.on_surface_variant,
                ] {
                    assert!(
                        contrast(foreground, &colors.surface) >= 4.5,
                        "{hex}: {foreground} on {}",
                        colors.surface
                    );
                }
                for (fg, bg) in [
                    (&colors.on_primary, &colors.primary),
                    (&colors.on_secondary, &colors.secondary),
                    (&colors.on_tertiary, &colors.tertiary),
                    (&colors.on_primary_container, &colors.primary_container),
                    (&colors.on_secondary_container, &colors.secondary_container),
                    (&colors.on_tertiary_container, &colors.tertiary_container),
                    (&colors.on_error_container, &colors.error_container),
                ] {
                    assert!(contrast(fg, bg) >= 4.5, "{hex}: {fg} on {bg}");
                }
            }
        }
    }
}
