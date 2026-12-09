use crate::color::{lstar_from_y, y_from_lstar, Color};

const CONTRAST_RATIO_EPSILON: f64 = 0.04;
const LUMINANCE_GAMUT_MAP_TOLERANCE: f64 = 0.4;

#[derive(Clone, Copy, Debug)]
struct Oklch {
    lightness: f64,
    chroma: f64,
    hue_radians: f64,
}

#[derive(Clone, Copy, Debug)]
struct LinearRgb {
    red: f64,
    green: f64,
    blue: f64,
}

fn linearize_channel(channel: i32) -> f64 {
    let normalized = channel.clamp(0, 255) as f64 / 255.0;
    if normalized <= 0.04045 {
        normalized / 12.92
    } else {
        ((normalized + 0.055) / 1.055).powf(2.4)
    }
}

fn delinearize_channel(channel: f64) -> f64 {
    if channel <= 0.0031308 {
        channel * 12.92
    } else {
        1.055 * channel.powf(1.0 / 2.4) - 0.055
    }
}

fn to_oklch(color: Color) -> Oklch {
    let red = linearize_channel(color.r);
    let green = linearize_channel(color.g);
    let blue = linearize_channel(color.b);

    let l = (0.4122214708 * red + 0.5363325363 * green + 0.0514459929 * blue).cbrt();
    let m = (0.2119034982 * red + 0.6806995451 * green + 0.1073969566 * blue).cbrt();
    let s = (0.0883024619 * red + 0.2817188376 * green + 0.6299787005 * blue).cbrt();

    let lightness = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
    let a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    Oklch {
        lightness,
        chroma: a.hypot(b),
        hue_radians: b.atan2(a),
    }
}

fn from_oklch(color: Oklch) -> LinearRgb {
    let a = color.chroma * color.hue_radians.cos();
    let b = color.chroma * color.hue_radians.sin();
    let l_root = color.lightness + 0.3963377774 * a + 0.2158037573 * b;
    let m_root = color.lightness - 0.1055613458 * a - 0.0638541728 * b;
    let s_root = color.lightness - 0.0894841775 * a - 1.2914855480 * b;
    let l = l_root * l_root * l_root;
    let m = m_root * m_root * m_root;
    let s = s_root * s_root * s_root;
    LinearRgb {
        red: 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        green: -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        blue: -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    }
}

fn is_in_srgb_gamut(color: LinearRgb) -> bool {
    let tolerance = 1e-7;
    color.red >= -tolerance
        && color.red <= 1.0 + tolerance
        && color.green >= -tolerance
        && color.green <= 1.0 + tolerance
        && color.blue >= -tolerance
        && color.blue <= 1.0 + tolerance
}

fn to_srgb_color(color: LinearRgb) -> Color {
    let to_byte = |channel: f64| -> i32 {
        let srgb = delinearize_channel(channel).clamp(0.0, 1.0);
        (srgb * 255.0).round() as i32
    };
    Color::new(
        to_byte(color.red),
        to_byte(color.green),
        to_byte(color.blue),
    )
}

fn gamut_map_to_srgb(mut color: Oklch) -> Color {
    let linear = from_oklch(color);
    if is_in_srgb_gamut(linear) {
        return to_srgb_color(linear);
    }

    let mut low = 0.0;
    let mut high = color.chroma;
    color.chroma = 0.0;
    let mut best = from_oklch(color);
    for _ in 0..20 {
        let candidate_chroma = (low + high) / 2.0;
        color.chroma = candidate_chroma;
        let candidate = from_oklch(color);
        if is_in_srgb_gamut(candidate) {
            low = candidate_chroma;
            best = candidate;
        } else {
            high = candidate_chroma;
        }
    }
    to_srgb_color(best)
}

pub fn relative_luminance(r: i32, g: i32, b: i32) -> f64 {
    0.2126 * linearize_channel(r) + 0.7152 * linearize_channel(g) + 0.0722 * linearize_channel(b)
}

pub fn contrast_ratio(a: Color, b: Color) -> f64 {
    let l1 = relative_luminance(a.r, a.g, a.b);
    let l2 = relative_luminance(b.r, b.g, b.b);
    let lighter = l1.max(l2);
    let darker = l1.min(l2);
    (lighter + 0.05) / (darker + 0.05)
}

pub fn is_dark(c: Color) -> bool {
    relative_luminance(c.r, c.g, c.b) < 0.179
}

pub fn ensure_contrast(
    foreground: Color,
    background: Color,
    min_ratio: f64,
    prefer_light: i32,
) -> Color {
    if !min_ratio.is_finite()
        || min_ratio <= 1.0
        || contrast_ratio(foreground, background) >= min_ratio
    {
        return foreground;
    }

    let source = to_oklch(foreground);
    let lighten = if prefer_light > 0 {
        true
    } else if prefer_light < 0 {
        false
    } else {
        is_dark(background)
    };

    let endpoint_at = |lightness: f64| {
        gamut_map_to_srgb(Oklch {
            lightness,
            chroma: source.chroma,
            hue_radians: source.hue_radians,
        })
    };
    let preferred_endpoint = endpoint_at(if lighten { 1.0 } else { 0.0 });
    let preferred_endpoint_ratio = contrast_ratio(preferred_endpoint, background);
    if preferred_endpoint_ratio < min_ratio {
        let opposite_endpoint = endpoint_at(if lighten { 0.0 } else { 1.0 });
        return if contrast_ratio(opposite_endpoint, background) > preferred_endpoint_ratio {
            opposite_endpoint
        } else {
            preferred_endpoint
        };
    }

    let mut low = if lighten { source.lightness } else { 0.0 };
    let mut high = if lighten { 1.0 } else { source.lightness };

    let mut best = preferred_endpoint;
    for _ in 0..20 {
        let lightness = (low + high) / 2.0;
        let test = gamut_map_to_srgb(Oklch {
            lightness,
            chroma: source.chroma,
            hue_radians: source.hue_radians,
        });
        if contrast_ratio(test, background) >= min_ratio {
            best = test;
            if lighten {
                high = lightness;
            } else {
                low = lightness;
            }
        } else if lighten {
            low = lightness;
        } else {
            high = lightness;
        }
    }
    best
}

pub fn ratio_of_ys(y1: f64, y2: f64) -> f64 {
    if !y1.is_finite() || !y2.is_finite() {
        return 1.0;
    }
    let y1 = y1.max(0.0);
    let y2 = y2.max(0.0);
    let lighter = y1.max(y2);
    let darker = y1.min(y2);
    (lighter + 5.0) / (darker + 5.0)
}

pub fn ratio_of_tones(tone_a: f64, tone_b: f64) -> f64 {
    if !tone_a.is_finite() || !tone_b.is_finite() {
        return 1.0;
    }
    let ta = tone_a.clamp(0.0, 100.0);
    let tb = tone_b.clamp(0.0, 100.0);
    ratio_of_ys(y_from_lstar(ta), y_from_lstar(tb))
}

pub fn lighter(tone: f64, ratio: f64) -> f64 {
    if !(0.0..=100.0).contains(&tone) || !ratio.is_finite() || ratio < 1.0 {
        return -1.0;
    }
    let dark_y = y_from_lstar(tone);
    let light_y = ratio * (dark_y + 5.0) - 5.0;
    let real_contrast = ratio_of_ys(light_y, dark_y);
    let delta = (real_contrast - ratio).abs();
    if real_contrast < ratio && delta > CONTRAST_RATIO_EPSILON {
        return -1.0;
    }
    let value = lstar_from_y(light_y) + LUMINANCE_GAMUT_MAP_TOLERANCE;
    if !(0.0..=100.0).contains(&value) {
        return -1.0;
    }
    value
}

pub fn darker(tone: f64, ratio: f64) -> f64 {
    if !(0.0..=100.0).contains(&tone) || !ratio.is_finite() || ratio < 1.0 {
        return -1.0;
    }
    let light_y = y_from_lstar(tone);
    let dark_y = ((light_y + 5.0) / ratio) - 5.0;
    let real_contrast = ratio_of_ys(light_y, dark_y);
    let delta = (real_contrast - ratio).abs();
    if real_contrast < ratio && delta > CONTRAST_RATIO_EPSILON {
        return -1.0;
    }
    let value = lstar_from_y(dark_y) - LUMINANCE_GAMUT_MAP_TOLERANCE;
    if !(0.0..=100.0).contains(&value) {
        return -1.0;
    }
    value
}

pub fn lighter_unsafe(tone: f64, ratio: f64) -> f64 {
    let lighter_safe = lighter(tone, ratio);
    if lighter_safe < 0.0 {
        100.0
    } else {
        lighter_safe
    }
}

pub fn darker_unsafe(tone: f64, ratio: f64) -> f64 {
    let darker_safe = darker(tone, ratio);
    if darker_safe < 0.0 {
        0.0
    } else {
        darker_safe
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guards_out_of_range_channels_and_non_finite_ratios() {
        assert!(contrast_ratio(Color::new(-50, 0, 0), Color::new(300, 0, 0)).is_finite());
        assert_eq!(lighter(50.0, f64::NAN), -1.0);
        assert_eq!(lighter(50.0, f64::INFINITY), -1.0);
        assert_eq!(darker(50.0, 0.0), -1.0);
        assert_eq!(darker(50.0, f64::NAN), -1.0);
        let fg = Color::new(100, 100, 100);
        let bg = Color::new(110, 110, 110);
        assert_eq!(ensure_contrast(fg, bg, f64::NAN, 0), fg);
        assert_eq!(ensure_contrast(fg, bg, f64::INFINITY, 0), fg);
        assert_eq!(ratio_of_ys(-5.0, -5.0), 1.0);
        assert_eq!(ratio_of_ys(f64::NAN, 50.0), 1.0);
        assert_eq!(ratio_of_tones(f64::NAN, 50.0), 1.0);
        assert_eq!(ratio_of_tones(f64::INFINITY, 50.0), 1.0);
    }
}
