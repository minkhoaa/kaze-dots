use std::collections::HashMap;
use std::f64::consts::PI;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type Argb = u32;

pub const WHITE_POINT_D65: [f64; 3] = [95.047, 100.0, 108.883];

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ColorParseError {
    #[error("invalid hex color: {0}")]
    InvalidHex(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Color {
    pub r: i32,
    pub g: i32,
    pub b: i32,
}

impl Color {
    pub const fn new(r: i32, g: i32, b: i32) -> Self {
        Self { r, g, b }
    }

    pub fn from_hex(hex: &str) -> Result<Self, ColorParseError> {
        let trimmed = hex.strip_prefix('#').unwrap_or(hex);
        if trimmed.len() != 6 || !trimmed.is_ascii() {
            return Err(ColorParseError::InvalidHex(hex.to_owned()));
        }
        let r = parse_hex_byte(trimmed.as_bytes(), 0)
            .ok_or_else(|| ColorParseError::InvalidHex(hex.to_owned()))?;
        let g = parse_hex_byte(trimmed.as_bytes(), 2)
            .ok_or_else(|| ColorParseError::InvalidHex(hex.to_owned()))?;
        let b = parse_hex_byte(trimmed.as_bytes(), 4)
            .ok_or_else(|| ColorParseError::InvalidHex(hex.to_owned()))?;
        Ok(Self::new(r, g, b))
    }

    pub const fn from_argb(argb: u32) -> Self {
        Self {
            r: ((argb >> 16) & 0xff) as i32,
            g: ((argb >> 8) & 0xff) as i32,
            b: (argb & 0xff) as i32,
        }
    }

    pub const fn to_argb(self) -> u32 {
        0xff00_0000
            | (((self.r & 0xff) as u32) << 16)
            | (((self.g & 0xff) as u32) << 8)
            | ((self.b & 0xff) as u32)
    }

    pub fn to_hex(self) -> String {
        format!(
            "#{:02x}{:02x}{:02x}",
            self.r & 0xff,
            self.g & 0xff,
            self.b & 0xff
        )
    }

    pub fn to_hsl(self) -> (f64, f64, f64) {
        let rn = self.r as f64 / 255.0;
        let gn = self.g as f64 / 255.0;
        let bn = self.b as f64 / 255.0;
        let max_c = rn.max(gn).max(bn);
        let min_c = rn.min(gn).min(bn);
        let delta = max_c - min_c;

        let l = (max_c + min_c) / 2.0;
        let mut h = 0.0;
        let mut s = 0.0;
        if delta != 0.0 {
            if l != 0.0 && l != 1.0 {
                s = delta / (1.0 - (2.0 * l - 1.0).abs());
            }
            if max_c == rn {
                let mut t = ((gn - bn) / delta) % 6.0;
                if t < 0.0 {
                    t += 6.0;
                }
                h = 60.0 * t;
            } else if max_c == gn {
                h = 60.0 * ((bn - rn) / delta + 2.0);
            } else {
                h = 60.0 * ((rn - gn) / delta + 4.0);
            }
        }
        (h, s, l)
    }

    pub fn from_hsl(h: f64, s: f64, l: f64) -> Self {
        if !h.is_finite() || !s.is_finite() || !l.is_finite() {
            return Self::new(0, 0, 0);
        }
        let s = s.clamp(0.0, 1.0);
        let l = l.clamp(0.0, 1.0);
        if s == 0.0 {
            let v = round_clamp_255(l);
            return Self::new(v, v, v);
        }
        let q = if l < 0.5 {
            l * (1.0 + s)
        } else {
            l + s - l * s
        };
        let p = 2.0 * l - q;
        let hn = h.rem_euclid(360.0) / 360.0;

        let hue_to_rgb = |mut t: f64| -> f64 {
            if t < 0.0 {
                t += 1.0;
            }
            if t > 1.0 {
                t -= 1.0;
            }
            if t < 1.0 / 6.0 {
                return p + (q - p) * 6.0 * t;
            }
            if t < 1.0 / 2.0 {
                return q;
            }
            if t < 2.0 / 3.0 {
                return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
            }
            p
        };

        Self::new(
            round_clamp_255(hue_to_rgb(hn + 1.0 / 3.0)),
            round_clamp_255(hue_to_rgb(hn)),
            round_clamp_255(hue_to_rgb(hn - 1.0 / 3.0)),
        )
    }
}

pub fn hue_distance(h1: f64, h2: f64) -> f64 {
    let diff = (h1 - h2).abs();
    diff.min(360.0 - diff)
}

pub fn shift_hue(c: Color, degrees: f64) -> Color {
    let (h, s, l) = c.to_hsl();
    let mut new_h = (h + degrees) % 360.0;
    if new_h < 0.0 {
        new_h += 360.0;
    }
    Color::from_hsl(new_h, s, l)
}

pub fn adjust_surface(base: Color, s_max: f64, l_target: f64) -> Color {
    let (h, s, _) = base.to_hsl();
    Color::from_hsl(h, s.min(s_max), l_target)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RgbaColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Default for RgbaColor {
    fn default() -> Self {
        Self {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        }
    }
}

impl RgbaColor {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn clear() -> Self {
        Self {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        }
    }

    pub const fn rgb_hex(value: u32) -> Self {
        Self {
            r: ((value >> 16) & 0xff) as f32 / 255.0,
            g: ((value >> 8) & 0xff) as f32 / 255.0,
            b: (value & 0xff) as f32 / 255.0,
            a: 1.0,
        }
    }

    pub const fn rgba_hex(value: u32) -> Self {
        Self {
            r: ((value >> 24) & 0xff) as f32 / 255.0,
            g: ((value >> 16) & 0xff) as f32 / 255.0,
            b: ((value >> 8) & 0xff) as f32 / 255.0,
            a: (value & 0xff) as f32 / 255.0,
        }
    }

    pub fn from_hex(value: &str) -> Result<Self, ColorParseError> {
        let bytes = value.as_bytes();
        if bytes.first() != Some(&b'#') {
            return Err(ColorParseError::InvalidHex(value.to_owned()));
        }
        match bytes.len() {
            4 => {
                let r = hex_digit(bytes[1])
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?
                    * 17;
                let g = hex_digit(bytes[2])
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?
                    * 17;
                let b = hex_digit(bytes[3])
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?
                    * 17;
                Ok(Self::rgba(
                    r as f32 / 255.0,
                    g as f32 / 255.0,
                    b as f32 / 255.0,
                    1.0,
                ))
            }
            5 => {
                let r = hex_digit(bytes[1])
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?
                    * 17;
                let g = hex_digit(bytes[2])
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?
                    * 17;
                let b = hex_digit(bytes[3])
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?
                    * 17;
                let a = hex_digit(bytes[4])
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?
                    * 17;
                Ok(Self::rgba(
                    r as f32 / 255.0,
                    g as f32 / 255.0,
                    b as f32 / 255.0,
                    a as f32 / 255.0,
                ))
            }
            7 => {
                let r = parse_hex_byte(bytes, 1)
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?;
                let g = parse_hex_byte(bytes, 3)
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?;
                let b = parse_hex_byte(bytes, 5)
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?;
                Ok(Self::rgba(
                    r as f32 / 255.0,
                    g as f32 / 255.0,
                    b as f32 / 255.0,
                    1.0,
                ))
            }
            9 => {
                let r = parse_hex_byte(bytes, 1)
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?;
                let g = parse_hex_byte(bytes, 3)
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?;
                let b = parse_hex_byte(bytes, 5)
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?;
                let a = parse_hex_byte(bytes, 7)
                    .ok_or_else(|| ColorParseError::InvalidHex(value.to_owned()))?;
                Ok(Self::rgba(
                    r as f32 / 255.0,
                    g as f32 / 255.0,
                    b as f32 / 255.0,
                    a as f32 / 255.0,
                ))
            }
            _ => Err(ColorParseError::InvalidHex(value.to_owned())),
        }
    }

    pub fn try_parse_hex(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        if trimmed.starts_with('#') {
            Self::from_hex(trimmed).ok()
        } else {
            let mut buf = String::with_capacity(trimmed.len() + 1);
            buf.push('#');
            buf.push_str(trimmed);
            Self::from_hex(&buf).ok()
        }
    }

    pub fn with_alpha(self, alpha: f32) -> Self {
        Self::rgba(self.r, self.g, self.b, alpha.clamp(0.0, 1.0))
    }

    pub fn brighten(self, amount: f32) -> Self {
        Self::rgba(
            (self.r * amount).clamp(0.0, 1.0),
            (self.g * amount).clamp(0.0, 1.0),
            (self.b * amount).clamp(0.0, 1.0),
            self.a,
        )
    }

    pub fn to_color(self) -> Color {
        let to_byte = |v: f32| -> i32 { (v.clamp(0.0, 1.0) * 255.0 + 0.5) as i32 };
        Color::new(to_byte(self.r), to_byte(self.g), to_byte(self.b))
    }

    pub fn to_argb(self) -> u32 {
        let to_byte = |v: f32| -> u32 {
            if v <= 0.0 {
                0
            } else if v >= 1.0 {
                255
            } else {
                (v * 255.0 + 0.5) as u32
            }
        };
        0xff00_0000 | (to_byte(self.r) << 16) | (to_byte(self.g) << 8) | to_byte(self.b)
    }

    pub fn format_rgb_hex(self) -> String {
        let c = self.to_color();
        c.to_hex()
    }

    pub fn format_rgba_hex(self) -> String {
        let to_byte = |v: f32| -> u8 { (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8 };
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            to_byte(self.r),
            to_byte(self.g),
            to_byte(self.b),
            to_byte(self.a)
        )
    }
}

pub fn lerp_rgba(a: RgbaColor, b: RgbaColor, t: f32) -> RgbaColor {
    let alpha = a.a + (b.a - a.a) * t;
    if alpha <= 0.0 {
        return RgbaColor::clear();
    }
    let a_weight = a.a * (1.0 - t);
    let b_weight = b.a * t;
    RgbaColor::rgba(
        (a.r * a_weight + b.r * b_weight) / alpha,
        (a.g * a_weight + b.g * b_weight) / alpha,
        (a.b * a_weight + b.b * b_weight) / alpha,
        alpha,
    )
}

pub fn rgb_to_hsv(c: RgbaColor) -> (f32, f32, f32) {
    let max_channel = c.r.max(c.g).max(c.b);
    let min_channel = c.r.min(c.g).min(c.b);
    let delta = max_channel - min_channel;
    let v = max_channel;
    if max_channel <= 1e-6 {
        return (0.0, 0.0, v);
    }
    let s = delta / max_channel;
    if delta <= 1e-6 {
        return (0.0, s, v);
    }
    let mut h = if max_channel == c.r {
        (c.g - c.b) / delta + if c.g < c.b { 6.0 } else { 0.0 }
    } else if max_channel == c.g {
        (c.b - c.r) / delta + 2.0
    } else {
        (c.r - c.g) / delta + 4.0
    } / 6.0;
    h -= h.floor();
    (h, s, v)
}

pub fn rgb_to_hsl(c: RgbaColor) -> (f32, f32, f32) {
    let (h, sv, v) = rgb_to_hsv(c);
    let h = h * 360.0;
    let l = v * (1.0 - sv * 0.5);
    let range = l.min(1.0 - l);
    let s = if range <= 1e-6 { 0.0 } else { (v - l) / range };
    (h, s, l)
}

fn hsv_color(h: f32, s: f32, v: f32, a: f32) -> RgbaColor {
    let h = h - h.floor();
    let saturation = s.clamp(0.0, 1.0);
    let value = v.clamp(0.0, 1.0);
    let chroma = value * saturation;
    let hh = h * 6.0;
    let x = chroma * (1.0 - ((hh % 2.0) - 1.0).abs());
    let (rp, gp, bp) = match (hh as i32) % 6 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = value - chroma;
    RgbaColor::rgba(rp + m, gp + m, bp + m, a.clamp(0.0, 1.0))
}

pub fn format_rgba_hex(c: RgbaColor) -> String {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02X}{:02X}{:02X}{:02X}",
        byte(c.r),
        byte(c.g),
        byte(c.b),
        byte(c.a)
    )
}

fn linearized_color_channel(channel: f32) -> f32 {
    let channel = channel.clamp(0.0, 1.0);
    if channel <= 0.03928 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

pub fn relative_luminance(c: RgbaColor) -> f32 {
    0.2126 * linearized_color_channel(c.r)
        + 0.7152 * linearized_color_channel(c.g)
        + 0.0722 * linearized_color_channel(c.b)
}

pub fn readable_text_color_for_background(c: RgbaColor) -> RgbaColor {
    if relative_luminance(c) > 0.179 {
        RgbaColor::rgba(0.0, 0.0, 0.0, 1.0)
    } else {
        RgbaColor::rgba(1.0, 1.0, 1.0, 1.0)
    }
}

pub fn lerp_color(a: RgbaColor, b: RgbaColor, t: f32) -> RgbaColor {
    let alpha = a.a + (b.a - a.a) * t;
    if alpha <= 0.0 {
        return RgbaColor::clear();
    }
    let aw = a.a * (1.0 - t);
    let bw = b.a * t;
    RgbaColor::rgba(
        (a.r * aw + b.r * bw) / alpha,
        (a.g * aw + b.g * bw) / alpha,
        (a.b * aw + b.b * bw) / alpha,
        alpha,
    )
}

pub fn lerp_hsv(a: RgbaColor, b: RgbaColor, t: f32) -> RgbaColor {
    let (mut h0, s0, v0) = rgb_to_hsv(a);
    let (mut h1, s1, v1) = rgb_to_hsv(b);
    if s0 * v0 <= 1e-6 {
        h0 = h1;
    }
    if s1 * v1 <= 1e-6 {
        h1 = h0;
    }
    let mut delta = h1 - h0;
    if delta > 0.5 {
        delta -= 1.0;
    } else if delta < -0.5 {
        delta += 1.0;
    }
    hsv_color(
        h0 + delta * t,
        s0 + (s1 - s0) * t,
        v0 + (v1 - v0) * t,
        a.a + (b.a - a.a) * t,
    )
}

pub fn lerp_hsv_chroma_weighted(a: RgbaColor, b: RgbaColor, t: f32) -> RgbaColor {
    let (h0, s0, v0) = rgb_to_hsv(a);
    let (h1, s1, v1) = rgb_to_hsv(b);
    let mut delta = h1 - h0;
    if delta > 0.5 {
        delta -= 1.0;
    } else if delta < -0.5 {
        delta += 1.0;
    }
    let from_weight = (1.0 - t) * s0 * v0;
    let to_weight = t * s1 * v1;
    let sum = from_weight + to_weight;
    let hue_t = if sum > 0.0 { to_weight / sum } else { t };
    hsv_color(
        h0 + delta * hue_t,
        s0 + (s1 - s0) * t,
        v0 + (v1 - v0) * t,
        a.a + (b.a - a.a) * t,
    )
}

pub fn try_parse_css_color_with_named_colors(text: &str) -> Option<RgbaColor> {
    let text = text.trim();
    if text.starts_with('#') {
        return RgbaColor::from_hex(text).ok();
    }
    let lower = text.to_ascii_lowercase();
    let named = match lower.as_str() {
        "transparent" => return Some(RgbaColor::clear()),
        "black" => "#000000",
        "silver" => "#C0C0C0",
        "gray" | "grey" => "#808080",
        "white" => "#FFFFFF",
        "maroon" => "#800000",
        "red" => "#FF0000",
        "purple" => "#800080",
        "rebeccapurple" => "#663399",
        "fuchsia" | "magenta" => "#FF00FF",
        "green" => "#008000",
        "lime" => "#00FF00",
        "olive" => "#808000",
        "yellow" => "#FFFF00",
        "navy" => "#000080",
        "blue" => "#0000FF",
        "teal" => "#008080",
        "aqua" | "cyan" => "#00FFFF",
        "orange" => "#FFA500",
        "aliceblue" => "#F0F8FF",
        "antiquewhite" => "#FAEBD7",
        "aquamarine" => "#7FFFD4",
        "azure" => "#F0FFFF",
        "beige" => "#F5F5DC",
        "bisque" => "#FFE4C4",
        "blueviolet" => "#8A2BE2",
        "brown" => "#A52A2A",
        "burlywood" => "#DEB887",
        "cadetblue" => "#5F9EA0",
        "chartreuse" => "#7FFF00",
        "chocolate" => "#D2691E",
        "coral" => "#FF7F50",
        "cornflowerblue" => "#6495ED",
        "crimson" => "#DC143C",
        "darkblue" => "#00008B",
        "darkcyan" => "#008B8B",
        "darkgray" | "darkgrey" => "#A9A9A9",
        "darkgreen" => "#006400",
        "darkmagenta" => "#8B008B",
        "darkorange" => "#FF8C00",
        "darkred" => "#8B0000",
        "deeppink" => "#FF1493",
        "deepskyblue" => "#00BFFF",
        "gold" => "#FFD700",
        "goldenrod" => "#DAA520",
        "hotpink" => "#FF69B4",
        "indigo" => "#4B0082",
        "ivory" => "#FFFFF0",
        "khaki" => "#F0E68C",
        "lavender" => "#E6E6FA",
        "lightblue" => "#ADD8E6",
        "lightgreen" => "#90EE90",
        "lightpink" => "#FFB6C1",
        "lightsalmon" => "#FFA07A",
        "lightyellow" => "#FFFFE0",
        "limegreen" => "#32CD32",
        "orchid" => "#DA70D6",
        "pink" => "#FFC0CB",
        "plum" => "#DDA0DD",
        "salmon" => "#FA8072",
        "skyblue" => "#87CEEB",
        "tan" => "#D2B48C",
        "tomato" => "#FF6347",
        "turquoise" => "#40E0D0",
        "violet" => "#EE82EE",
        "wheat" => "#F5DEB3",
        "yellowgreen" => "#9ACD32",
        _ => "",
    };
    if !named.is_empty() {
        return RgbaColor::from_hex(named).ok();
    }
    if lower.starts_with("rgb(") || lower.starts_with("rgba(") {
        let start = lower.find('(')? + 1;
        let inner = lower.strip_suffix(')')?.get(start..)?;
        let normalized = inner.replace(',', " ").replace('/', " / ");
        let parts: Vec<&str> = normalized.split_whitespace().collect();
        let mut channels = Vec::new();
        let mut alpha = 1.0;
        let mut is_alpha = false;
        for part in parts {
            if part == "/" {
                is_alpha = true;
                continue;
            }
            if is_alpha || (lower.starts_with("rgba(") && channels.len() == 3) {
                let percent = part.ends_with('%');
                let value = parse_css_number(part, 1.0)?;
                alpha = value / if percent { 100.0 } else { 1.0 };
                if alpha < 0.0 || alpha > 1.0 {
                    return None;
                }
                is_alpha = true;
            } else {
                let percent = part.ends_with('%');
                let value = parse_css_number(part, if percent { 100.0 } else { 255.0 })?;
                if value < 0.0 || value > if percent { 100.0 } else { 255.0 } {
                    return None;
                }
                channels.push(value / if percent { 100.0 } else { 255.0 });
            }
        }
        if channels.len() != 3 {
            return None;
        }
        return Some(RgbaColor::rgba(
            channels[0],
            channels[1],
            channels[2],
            alpha,
        ));
    }
    if lower.starts_with("hsl(") || lower.starts_with("hsla(") {
        let start = lower.find('(')? + 1;
        let inner = lower.strip_suffix(')')?.get(start..)?;
        let normalized = inner.replace(',', " ").replace('/', " / ");
        let parts: Vec<&str> = normalized.split_whitespace().collect();
        let mut values = Vec::new();
        let mut alpha = 1.0;
        let mut is_alpha = false;
        for part in parts {
            if part == "/" {
                is_alpha = true;
                continue;
            }
            if is_alpha || (lower.starts_with("hsla(") && values.len() == 3) {
                let percent = part.ends_with('%');
                let value = parse_css_number(part, 1.0)?;
                alpha = value / if percent { 100.0 } else { 1.0 };
                is_alpha = true;
            } else {
                values.push(part);
            }
        }
        if values.len() != 3
            || !(0.0..=1.0).contains(&alpha)
            || !values[1].ends_with('%')
            || !values[2].ends_with('%')
        {
            return None;
        }
        let hue_text = values[0];
        let hue = if let Some(v) = hue_text.strip_suffix("turn") {
            v.parse::<f32>().ok()? * 360.0
        } else if let Some(v) = hue_text.strip_suffix("grad") {
            v.parse::<f32>().ok()? * 0.9
        } else if let Some(v) = hue_text.strip_suffix("rad") {
            v.parse::<f32>().ok()? * 180.0 / std::f32::consts::PI
        } else {
            hue_text
                .strip_suffix("deg")
                .unwrap_or(hue_text)
                .parse::<f32>()
                .ok()?
        };
        if !hue.is_finite() {
            return None;
        }
        let s = values[1].strip_suffix('%')?.parse::<f32>().ok()? / 100.0;
        let l = values[2].strip_suffix('%')?.parse::<f32>().ok()? / 100.0;
        if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&l) {
            return None;
        }
        let h = hue.rem_euclid(360.0);
        let chroma = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let x = chroma * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = l - chroma / 2.0;
        let (r, g, b) = if h < 60.0 {
            (chroma, x, 0.0)
        } else if h < 120.0 {
            (x, chroma, 0.0)
        } else if h < 180.0 {
            (0.0, chroma, x)
        } else if h < 240.0 {
            (0.0, x, chroma)
        } else if h < 300.0 {
            (x, 0.0, chroma)
        } else {
            (chroma, 0.0, x)
        };
        return Some(RgbaColor::rgba(r + m, g + m, b + m, alpha));
    }
    None
}

fn parse_css_number(text: &str, _maximum: f32) -> Option<f32> {
    let value = text.strip_suffix('%').unwrap_or(text).parse::<f32>().ok()?;
    value.is_finite().then_some(value)
}

fn hex_digit(byte: u8) -> Option<i32> {
    match byte {
        b'0'..=b'9' => Some((byte - b'0') as i32),
        b'a'..=b'f' => Some((byte - b'a' + 10) as i32),
        b'A'..=b'F' => Some((byte - b'A' + 10) as i32),
        _ => None,
    }
}

fn parse_hex_byte(bytes: &[u8], offset: usize) -> Option<i32> {
    let hi = hex_digit(*bytes.get(offset)?)?;
    let lo = hex_digit(*bytes.get(offset + 1)?)?;
    Some(hi * 16 + lo)
}

fn round_clamp_255(v: f64) -> i32 {
    (v * 255.0).round().clamp(0.0, 255.0) as i32
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub a: f64,
    pub b: f64,
    pub c: f64,
}

pub const fn red_from_int(argb: Argb) -> i32 {
    ((argb & 0x00ff_0000) >> 16) as i32
}

pub const fn green_from_int(argb: Argb) -> i32 {
    ((argb & 0x0000_ff00) >> 8) as i32
}

pub const fn blue_from_int(argb: Argb) -> i32 {
    (argb & 0x0000_00ff) as i32
}

pub const fn alpha_from_int(argb: Argb) -> i32 {
    ((argb & 0xff00_0000) >> 24) as i32
}

pub const fn is_opaque(argb: Argb) -> bool {
    alpha_from_int(argb) == 255
}

pub const fn argb_from_rgb(red: i32, green: i32, blue: i32) -> Argb {
    0xff00_0000
        | (((red & 0xff) as u32) << 16)
        | (((green & 0xff) as u32) << 8)
        | ((blue & 0xff) as u32)
}

pub fn linearized(rgb_component: i32) -> f64 {
    let normalized = rgb_component as f64 / 255.0;
    if normalized <= 0.040449936 {
        normalized / 12.92 * 100.0
    } else {
        ((normalized + 0.055) / 1.055).powf(2.4) * 100.0
    }
}

pub fn delinearized(rgb_component: f64) -> i32 {
    let normalized = rgb_component / 100.0;
    let delinearized = if normalized <= 0.0031308 {
        normalized * 12.92
    } else {
        1.055 * normalized.powf(1.0 / 2.4) - 0.055
    };
    (delinearized * 255.0).round().clamp(0.0, 255.0) as i32
}

pub fn argb_from_linrgb(linrgb: Vec3) -> Argb {
    let r = delinearized(linrgb.a);
    let g = delinearized(linrgb.b);
    let b = delinearized(linrgb.c);
    argb_from_rgb(r, g, b)
}

pub fn lstar_from_y(y: f64) -> f64 {
    let e = 216.0 / 24389.0;
    let y_normalized = y / 100.0;
    if y_normalized <= e {
        (24389.0 / 27.0) * y_normalized
    } else {
        116.0 * y_normalized.powf(1.0 / 3.0) - 16.0
    }
}

pub fn y_from_lstar(lstar: f64) -> f64 {
    if lstar > 8.0 {
        let cube_root = (lstar + 16.0) / 116.0;
        cube_root * cube_root * cube_root * 100.0
    } else {
        lstar / (24389.0 / 27.0) * 100.0
    }
}

pub fn lstar_from_argb(argb: Argb) -> f64 {
    let red_l = linearized(red_from_int(argb));
    let green_l = linearized(green_from_int(argb));
    let blue_l = linearized(blue_from_int(argb));
    let y = 0.2126 * red_l + 0.7152 * green_l + 0.0722 * blue_l;
    lstar_from_y(y)
}

pub fn int_from_lstar(lstar: f64) -> Argb {
    let y = y_from_lstar(lstar);
    let component = delinearized(y);
    argb_from_rgb(component, component, component)
}

pub const fn sanitize_degrees_int(degrees: i32) -> i32 {
    let d = degrees % 360;
    if d < 0 {
        d + 360
    } else {
        d
    }
}

pub fn sanitize_degrees_double(degrees: f64) -> f64 {
    let mut d = degrees % 360.0;
    if d < 0.0 {
        d += 360.0;
    }
    if d >= 360.0 {
        d -= 360.0;
    }
    d
}

pub fn diff_degrees(a: f64, b: f64) -> f64 {
    180.0 - ((a - b).abs() - 180.0).abs()
}

pub fn rotation_direction(from: f64, to: f64) -> f64 {
    let increasing_difference = sanitize_degrees_double(to - from);
    if increasing_difference <= 180.0 {
        1.0
    } else {
        -1.0
    }
}

pub fn signum(num: f64) -> i32 {
    if num < 0.0 {
        -1
    } else if num == 0.0 {
        0
    } else {
        1
    }
}

pub fn lerp(start: f64, stop: f64, amount: f64) -> f64 {
    (1.0 - amount) * start + amount * stop
}

pub fn matrix_multiply(input: Vec3, matrix: &[[f64; 3]; 3]) -> Vec3 {
    Vec3 {
        a: input.a * matrix[0][0] + input.b * matrix[0][1] + input.c * matrix[0][2],
        b: input.a * matrix[1][0] + input.b * matrix[1][1] + input.c * matrix[1][2],
        c: input.a * matrix[2][0] + input.b * matrix[2][1] + input.c * matrix[2][2],
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

impl Lab {
    pub fn delta_e(self, other: Self) -> f64 {
        let dl = self.l - other.l;
        let da = self.a - other.a;
        let db = self.b - other.b;
        dl * dl + da * da + db * db
    }
}

pub fn int_from_lab(lab: Lab) -> Argb {
    let e = 216.0 / 24389.0;
    let kappa = 24389.0 / 27.0;
    let ke = 8.0;

    let fy = (lab.l + 16.0) / 116.0;
    let fx = (lab.a / 500.0) + fy;
    let fz = fy - (lab.b / 200.0);
    let fx3 = fx * fx * fx;
    let x_normalized = if fx3 > e {
        fx3
    } else {
        (116.0 * fx - 16.0) / kappa
    };
    let y_normalized = if lab.l > ke {
        fy * fy * fy
    } else {
        lab.l / kappa
    };
    let fz3 = fz * fz * fz;
    let z_normalized = if fz3 > e {
        fz3
    } else {
        (116.0 * fz - 16.0) / kappa
    };
    let x = x_normalized * WHITE_POINT_D65[0];
    let y = y_normalized * WHITE_POINT_D65[1];
    let z = z_normalized * WHITE_POINT_D65[2];

    let r_l = 3.2406 * x - 1.5372 * y - 0.4986 * z;
    let g_l = -0.9689 * x + 1.8758 * y + 0.0415 * z;
    let b_l = 0.0557 * x - 0.2040 * y + 1.0570 * z;

    argb_from_rgb(delinearized(r_l), delinearized(g_l), delinearized(b_l))
}

pub fn lab_from_int(argb: Argb) -> Lab {
    let red_l = linearized(red_from_int(argb));
    let green_l = linearized(green_from_int(argb));
    let blue_l = linearized(blue_from_int(argb));
    let x = 0.41233895 * red_l + 0.35762064 * green_l + 0.18051042 * blue_l;
    let y = 0.2126 * red_l + 0.7152 * green_l + 0.0722 * blue_l;
    let z = 0.01932141 * red_l + 0.11916382 * green_l + 0.95034478 * blue_l;

    let e = 216.0 / 24389.0;
    let kappa = 24389.0 / 27.0;
    let f = |v: f64| {
        if v > e {
            v.powf(1.0 / 3.0)
        } else {
            (kappa * v + 16.0) / 116.0
        }
    };
    let fx = f(x / WHITE_POINT_D65[0]);
    let fy = f(y / WHITE_POINT_D65[1]);
    let fz = f(z / WHITE_POINT_D65[2]);

    Lab {
        l: 116.0 * fy - 16.0,
        a: 500.0 * (fx - fy),
        b: 200.0 * (fy - fz),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewingConditions {
    pub adapting_luminance: f64,
    pub background_lstar: f64,
    pub surround: f64,
    pub discounting_illuminant: bool,
    pub background_y_to_white_point_y: f64,
    pub aw: f64,
    pub nbb: f64,
    pub ncb: f64,
    pub c: f64,
    pub n_c: f64,
    pub fl: f64,
    pub fl_root: f64,
    pub z: f64,
    pub white_point: [f64; 3],
    pub rgb_d: [f64; 3],
}

pub const DEFAULT_VIEWING_CONDITIONS: ViewingConditions = ViewingConditions {
    adapting_luminance: 11.725676537,
    background_lstar: 50.0,
    surround: 2.0,
    discounting_illuminant: false,
    background_y_to_white_point_y: 0.184186503,
    aw: 29.981000900,
    nbb: 1.016919255,
    ncb: 1.016919255,
    c: 0.689999998,
    n_c: 1.0,
    fl: 0.388481468,
    fl_root: 0.789482653,
    z: 1.909169555,
    white_point: [95.047, 100.0, 108.883],
    rgb_d: [1.021177769, 0.986307740, 0.933960497],
};

pub fn create_viewing_conditions(
    white_point: [f64; 3],
    adapting_luminance: f64,
    background_lstar: f64,
    surround: f64,
    discounting_illuminant: bool,
) -> ViewingConditions {
    let background_lstar_corrected = background_lstar.max(30.0);
    let rgb_w = [
        0.401288 * white_point[0] + 0.650173 * white_point[1] - 0.051461 * white_point[2],
        -0.250268 * white_point[0] + 1.204414 * white_point[1] + 0.045854 * white_point[2],
        -0.002079 * white_point[0] + 0.048952 * white_point[1] + 0.953127 * white_point[2],
    ];
    let f = 0.8 + (surround / 10.0);
    let c = if f >= 0.9 {
        lerp(0.59, 0.69, (f - 0.9) * 10.0)
    } else {
        lerp(0.525, 0.59, (f - 0.8) * 10.0)
    };
    let d = if discounting_illuminant {
        1.0
    } else {
        (f * (1.0 - ((1.0 / 3.6) * ((-adapting_luminance - 42.0) / 92.0).exp()))).clamp(0.0, 1.0)
    };
    let nc = f;
    let rgb_d = [
        d * (100.0 / rgb_w[0]) + 1.0 - d,
        d * (100.0 / rgb_w[1]) + 1.0 - d,
        d * (100.0 / rgb_w[2]) + 1.0 - d,
    ];
    let k = 1.0 / (5.0 * adapting_luminance + 1.0);
    let k4 = k * k * k * k;
    let k4f = 1.0 - k4;
    let fl =
        (k4 * adapting_luminance) + (0.1 * k4f * k4f * (5.0 * adapting_luminance).powf(1.0 / 3.0));
    let fl_root = fl.powf(0.25);
    let n = y_from_lstar(background_lstar_corrected) / white_point[1];
    let z = 1.48 + n.sqrt();
    let nbb = 0.725 / n.powf(0.2);
    let ncb = nbb;
    let rgb_a_factors = [
        (fl * rgb_d[0] * rgb_w[0] / 100.0).powf(0.42),
        (fl * rgb_d[1] * rgb_w[1] / 100.0).powf(0.42),
        (fl * rgb_d[2] * rgb_w[2] / 100.0).powf(0.42),
    ];
    let rgb_a = [
        400.0 * rgb_a_factors[0] / (rgb_a_factors[0] + 27.13),
        400.0 * rgb_a_factors[1] / (rgb_a_factors[1] + 27.13),
        400.0 * rgb_a_factors[2] / (rgb_a_factors[2] + 27.13),
    ];
    let aw = (40.0 * rgb_a[0] + 20.0 * rgb_a[1] + rgb_a[2]) / 20.0 * nbb;
    ViewingConditions {
        adapting_luminance,
        background_lstar: background_lstar_corrected,
        surround,
        discounting_illuminant,
        background_y_to_white_point_y: n,
        aw,
        nbb,
        ncb,
        c,
        n_c: nc,
        fl,
        fl_root,
        z,
        white_point,
        rgb_d,
    }
}

pub fn default_with_background_lstar(background_lstar: f64) -> ViewingConditions {
    create_viewing_conditions(
        WHITE_POINT_D65,
        200.0 / PI * y_from_lstar(50.0) / 100.0,
        background_lstar,
        2.0,
        false,
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cam {
    pub hue: f64,
    pub chroma: f64,
    pub j: f64,
    pub q: f64,
    pub m: f64,
    pub s: f64,
    pub jstar: f64,
    pub astar: f64,
    pub bstar: f64,
}

pub fn cam_from_xyz_and_viewing_conditions(x: f64, y: f64, z: f64, vc: &ViewingConditions) -> Cam {
    let r_c = 0.401288 * x + 0.650173 * y - 0.051461 * z;
    let g_c = -0.250268 * x + 1.204414 * y + 0.045854 * z;
    let b_c = -0.002079 * x + 0.048952 * y + 0.953127 * z;

    let r_d = vc.rgb_d[0] * r_c;
    let g_d = vc.rgb_d[1] * g_c;
    let b_d = vc.rgb_d[2] * b_c;

    let r_af = (vc.fl * r_d.abs() / 100.0).powf(0.42);
    let g_af = (vc.fl * g_d.abs() / 100.0).powf(0.42);
    let b_af = (vc.fl * b_d.abs() / 100.0).powf(0.42);
    let r_a = signum(r_d) as f64 * 400.0 * r_af / (r_af + 27.13);
    let g_a = signum(g_d) as f64 * 400.0 * g_af / (g_af + 27.13);
    let b_a = signum(b_d) as f64 * 400.0 * b_af / (b_af + 27.13);

    let a = (11.0 * r_a - 12.0 * g_a + b_a) / 11.0;
    let b = (r_a + g_a - 2.0 * b_a) / 9.0;
    let u = (20.0 * r_a + 20.0 * g_a + 21.0 * b_a) / 20.0;
    let p2 = (40.0 * r_a + 20.0 * g_a + b_a) / 20.0;

    let radians = b.atan2(a);
    let degrees = radians * 180.0 / PI;
    let hue = sanitize_degrees_double(degrees);
    let hue_radians = hue * PI / 180.0;
    let ac = p2 * vc.nbb;

    let j = 100.0 * (ac / vc.aw).powf(vc.c * vc.z);
    let q = (4.0 / vc.c) * (j / 100.0).sqrt() * (vc.aw + 4.0) * vc.fl_root;
    let hue_prime = if hue < 20.14 { hue + 360.0 } else { hue };
    let e_hue = 0.25 * ((hue_prime * PI / 180.0 + 2.0).cos() + 3.8);
    let p1 = 50000.0 / 13.0 * e_hue * vc.n_c * vc.ncb;
    let t = p1 * (a * a + b * b).sqrt() / (u + 0.305);
    let alpha = t.powf(0.9) * (1.64 - 0.29_f64.powf(vc.background_y_to_white_point_y)).powf(0.73);
    let c = alpha * (j / 100.0).sqrt();
    let m = c * vc.fl_root;
    let s = 50.0 * ((alpha * vc.c) / (vc.aw + 4.0)).sqrt();
    let jstar = (1.0 + 100.0 * 0.007) * j / (1.0 + 0.007 * j);
    let mstar = (1.0 / 0.0228) * (1.0 + 0.0228 * m).ln();
    let astar = mstar * hue_radians.cos();
    let bstar = mstar * hue_radians.sin();
    Cam {
        hue,
        chroma: c,
        j,
        q,
        m,
        s,
        jstar,
        astar,
        bstar,
    }
}

pub fn cam_from_int_and_viewing_conditions(argb: Argb, vc: &ViewingConditions) -> Cam {
    let red_l = linearized(red_from_int(argb));
    let green_l = linearized(green_from_int(argb));
    let blue_l = linearized(blue_from_int(argb));
    let x = 0.41233895 * red_l + 0.35762064 * green_l + 0.18051042 * blue_l;
    let y = 0.2126 * red_l + 0.7152 * green_l + 0.0722 * blue_l;
    let z = 0.01932141 * red_l + 0.11916382 * green_l + 0.95034478 * blue_l;
    cam_from_xyz_and_viewing_conditions(x, y, z, vc)
}

pub fn cam_from_int(argb: Argb) -> Cam {
    cam_from_int_and_viewing_conditions(argb, &DEFAULT_VIEWING_CONDITIONS)
}

pub fn cam_from_jch_and_viewing_conditions(j: f64, c: f64, h: f64, vc: &ViewingConditions) -> Cam {
    let q = (4.0 / vc.c) * (j / 100.0).sqrt() * (vc.aw + 4.0) * vc.fl_root;
    let m = c * vc.fl_root;
    let alpha = c / (j / 100.0).sqrt();
    let s = 50.0 * ((alpha * vc.c) / (vc.aw + 4.0)).sqrt();
    let hue_radians = h * PI / 180.0;
    let jstar = (1.0 + 100.0 * 0.007) * j / (1.0 + 0.007 * j);
    let mstar = (1.0 / 0.0228) * (1.0 + 0.0228 * m).ln();
    let astar = mstar * hue_radians.cos();
    let bstar = mstar * hue_radians.sin();
    Cam {
        hue: h,
        chroma: c,
        j,
        q,
        m,
        s,
        jstar,
        astar,
        bstar,
    }
}

pub fn cam_from_ucs_and_viewing_conditions(
    jstar: f64,
    astar: f64,
    bstar: f64,
    vc: &ViewingConditions,
) -> Cam {
    let m = (astar * astar + bstar * bstar).sqrt();
    let m_2 = ((m * 0.0228).exp() - 1.0) / 0.0228;
    let c = m_2 / vc.fl_root;
    let mut h = bstar.atan2(astar) * (180.0 / PI);
    if h < 0.0 {
        h += 360.0;
    }
    let j = jstar / (1.0 - (jstar - 100.0) * 0.007);
    cam_from_jch_and_viewing_conditions(j, c, h, vc)
}

pub fn xyz_in_viewing_conditions(cam: Cam, vc: &ViewingConditions) -> Vec3 {
    let alpha = if cam.chroma == 0.0 || cam.j == 0.0 {
        0.0
    } else {
        cam.chroma / (cam.j / 100.0).sqrt()
    };
    let t = (alpha / (1.64 - 0.29_f64.powf(vc.background_y_to_white_point_y)).powf(0.73))
        .powf(1.0 / 0.9);
    let h_rad = cam.hue * PI / 180.0;
    let e_hue = 0.25 * ((h_rad + 2.0).cos() + 3.8);
    let ac = vc.aw * (cam.j / 100.0).powf(1.0 / vc.c / vc.z);
    let p1 = e_hue * (50000.0 / 13.0) * vc.n_c * vc.ncb;
    let p2 = ac / vc.nbb;
    let h_sin = h_rad.sin();
    let h_cos = h_rad.cos();
    let gamma = 23.0 * (p2 + 0.305) * t / (23.0 * p1 + 11.0 * t * h_cos + 108.0 * t * h_sin);
    let a = gamma * h_cos;
    let b = gamma * h_sin;
    let r_a = (460.0 * p2 + 451.0 * a + 288.0 * b) / 1403.0;
    let g_a = (460.0 * p2 - 891.0 * a - 261.0 * b) / 1403.0;
    let b_a = (460.0 * p2 - 220.0 * a - 6300.0 * b) / 1403.0;

    let inv_adapt = |v: f64| {
        let base = ((27.13 * v.abs()) / (400.0 - v.abs())).max(0.0);
        signum(v) as f64 * (100.0 / vc.fl) * base.powf(1.0 / 0.42)
    };
    let r_f = inv_adapt(r_a) / vc.rgb_d[0];
    let g_f = inv_adapt(g_a) / vc.rgb_d[1];
    let b_f = inv_adapt(b_a) / vc.rgb_d[2];

    Vec3 {
        a: 1.86206786 * r_f - 1.01125463 * g_f + 0.14918677 * b_f,
        b: 0.38752654 * r_f + 0.62144744 * g_f - 0.00897398 * b_f,
        c: -0.01584150 * r_f - 0.03412294 * g_f + 1.04996444 * b_f,
    }
}

pub fn int_from_cam_and_viewing_conditions(cam: Cam, vc: &ViewingConditions) -> Argb {
    let xyz = xyz_in_viewing_conditions(cam, vc);
    let r_l = 3.2406 * xyz.a - 1.5372 * xyz.b - 0.4986 * xyz.c;
    let g_l = -0.9689 * xyz.a + 1.8758 * xyz.b + 0.0415 * xyz.c;
    let b_l = 0.0557 * xyz.a - 0.2040 * xyz.b + 1.0570 * xyz.c;
    argb_from_rgb(delinearized(r_l), delinearized(g_l), delinearized(b_l))
}

pub fn int_from_cam(cam: Cam) -> Argb {
    int_from_cam_and_viewing_conditions(cam, &DEFAULT_VIEWING_CONDITIONS)
}

pub fn cam_distance(a: Cam, b: Cam) -> f64 {
    let d_j = a.jstar - b.jstar;
    let d_a = a.astar - b.astar;
    let d_b = a.bstar - b.bstar;
    let d_e_prime = (d_j * d_j + d_a * d_a + d_b * d_b).sqrt();
    1.41 * d_e_prime.powf(0.63)
}

const SCALED_DISCOUNT_FROM_LINRGB: [[f64; 3]; 3] = [
    [
        0.001200833568784504,
        0.002389694492170889,
        0.0002795742885861124,
    ],
    [
        0.0005891086651375999,
        0.0029785502573438758,
        0.0003270666104008398,
    ],
    [
        0.00010146692491640572,
        0.0005364214359186694,
        0.0032979401770712076,
    ],
];

const LINRGB_FROM_SCALED_DISCOUNT: [[f64; 3]; 3] = [
    [1373.2198709594231, -1100.4251190754821, -7.278681089101213],
    [-271.815969077903, 559.6580465940733, -32.46047482791194],
    [1.9622899599665666, -57.173814538844006, 308.7233197812385],
];

const Y_FROM_LINRGB: [f64; 3] = [0.2126, 0.7152, 0.0722];

const CRITICAL_PLANES: [f64; 255] = [
    0.015176349177441876,
    0.045529047532325624,
    0.07588174588720938,
    0.10623444424209313,
    0.13658714259697685,
    0.16693984095186062,
    0.19729253930674434,
    0.2276452376616281,
    0.2579979360165119,
    0.28835063437139563,
    0.3188300904430532,
    0.350925934958123,
    0.3848314933096426,
    0.42057480301049466,
    0.458183274052838,
    0.4976837250274023,
    0.5391024159806381,
    0.5824650784040898,
    0.6277969426914107,
    0.6751227633498623,
    0.7244668422128921,
    0.775853049866786,
    0.829304845476233,
    0.8848452951698498,
    0.942497089126609,
    1.0022825574869039,
    1.0642236851973577,
    1.1283421258858297,
    1.1946592148522128,
    1.2631959812511864,
    1.3339731595349034,
    1.407011200216447,
    1.4823302800086415,
    1.5599503113873272,
    1.6398909516233677,
    1.7221716113234105,
    1.8068114625156377,
    1.8938294463134073,
    1.9832442801866852,
    2.075074464868551,
    2.1693382909216234,
    2.2660538449872063,
    2.36523901573795,
    2.4669114995532007,
    2.5710888059345764,
    2.6777882626779785,
    2.7870270208169257,
    2.898822059350997,
    3.0131901897720907,
    3.1301480604002863,
    3.2497121605402226,
    3.3718988244681087,
    3.4967242352587946,
    3.624204428461639,
    3.754355295633311,
    3.887192587735158,
    4.022731918402185,
    4.160988767090289,
    4.301978482107941,
    4.445716283538092,
    4.592217266055746,
    4.741496401646282,
    4.893568542229298,
    5.048448422192488,
    5.20615066083972,
    5.3666897647573375,
    5.5300801301023865,
    5.696336044816294,
    5.865471690767354,
    6.037501145825082,
    6.212438385869475,
    6.390297286737924,
    6.571091626112461,
    6.7548350853498045,
    6.941541251256611,
    7.131223617812143,
    7.323895587840543,
    7.5195704746346665,
    7.7182615035334345,
    7.919981813454504,
    8.124744458384042,
    8.332562408825165,
    8.543448553206703,
    8.757415699253682,
    8.974476575321063,
    9.194643831691977,
    9.417930041841839,
    9.644347703669503,
    9.873909240696694,
    10.106627003236781,
    10.342513269534024,
    10.58158024687427,
    10.8238400726681,
    11.069304815507364,
    11.317986476196008,
    11.569896988756009,
    11.825048221409341,
    12.083451977536606,
    12.345119996613247,
    12.610063955123938,
    12.878295467455942,
    13.149826086772048,
    13.42466730586372,
    13.702830557985108,
    13.984327217668513,
    14.269168601521828,
    14.55736596900856,
    14.848930523210871,
    15.143873411576273,
    15.44220572664832,
    15.743938506781891,
    16.04908273684337,
    16.35764934889634,
    16.66964922287304,
    16.985093187232053,
    17.30399201960269,
    17.62635644741625,
    17.95219714852476,
    18.281524751807332,
    18.614349837764564,
    18.95068293910138,
    19.290534541298456,
    19.633915083172692,
    19.98083495742689,
    20.331304511189067,
    20.685334046541502,
    21.042933821039977,
    21.404114048223256,
    21.76888489811322,
    22.137256497705877,
    22.50923893145328,
    22.884842241736916,
    23.264076429332462,
    23.6469514538663,
    24.033477234264016,
    24.42366364919083,
    24.817520537484558,
    25.21505769858089,
    25.61628489293138,
    26.021211842414342,
    26.429848230738664,
    26.842203703840827,
    27.258287870275353,
    27.678110301598522,
    28.10168053274597,
    28.529008062403893,
    28.96010235337422,
    29.39497283293396,
    29.83362889318845,
    30.276079891419332,
    30.722335150426627,
    31.172403958865512,
    31.62629557157785,
    32.08401920991837,
    32.54558406207592,
    33.010999283389665,
    33.4802739966603,
    33.953417292456834,
    34.430438229418264,
    34.911345834551085,
    35.39614910352207,
    35.88485700094671,
    36.37747846067349,
    36.87402238606382,
    37.37449765026789,
    37.87891309649659,
    38.38727753828926,
    38.89959975977785,
    39.41588851594697,
    39.93615253289054,
    40.460400508064545,
    40.98864111053629,
    41.520882981230194,
    42.05713473317016,
    42.597404951718396,
    43.141702194811224,
    43.6900349931913,
    44.24241185063697,
    44.798841244188324,
    45.35933162437017,
    45.92389141541209,
    46.49252901546552,
    47.065252796817916,
    47.64207110610409,
    48.22299226451468,
    48.808024568002054,
    49.3971762874833,
    49.9904556690408,
    50.587870934119984,
    51.189430279724725,
    51.79514187861014,
    52.40501387947288,
    53.0190544071392,
    53.637271562750364,
    54.259673423945976,
    54.88626804504493,
    55.517063457223934,
    56.15206766869424,
    56.79128866487574,
    57.43473440856916,
    58.08241284012621,
    58.734331877617365,
    59.39049941699807,
    60.05092333227251,
    60.715611475655585,
    61.38457167773311,
    62.057811747619894,
    62.7353394731159,
    63.417162620860914,
    64.10328893648692,
    64.79372614476921,
    65.48848194977529,
    66.18756403501224,
    66.89098006357258,
    67.59873767827808,
    68.31084450182222,
    69.02730813691093,
    69.74813616640164,
    70.47333615344107,
    71.20291564160104,
    71.93688215501312,
    72.67524319850172,
    73.41800625771542,
    74.16517879925733,
    74.9167682708136,
    75.67278210128072,
    76.43322770089146,
    77.1981124613393,
    77.96744375590167,
    78.74122893956174,
    79.51947534912904,
    80.30219030335869,
    81.08938110306934,
    81.88105503125999,
    82.67721935322541,
    83.4778813166706,
    84.28304815182372,
    85.09272707154808,
    85.90692527145302,
    86.72564993000343,
    87.54890820862819,
    88.3767072518277,
    89.2090541872801,
    90.04595612594655,
    90.88742016217518,
    91.73345337380438,
    92.58406282226491,
    93.43925555268066,
    94.29903859396902,
    95.16341895893969,
    96.03240364439274,
    96.9059996312159,
    97.78421388448044,
    98.6670533535366,
    99.55452497210776,
];

fn sanitize_radians(angle: f64) -> f64 {
    (angle + PI * 8.0) % (PI * 2.0)
}

fn true_delinearized(rgb_component: f64) -> f64 {
    let normalized = rgb_component / 100.0;
    let delinearized = if normalized <= 0.0031308 {
        normalized * 12.92
    } else {
        1.055 * normalized.powf(1.0 / 2.4) - 0.055
    };
    delinearized * 255.0
}

fn chromatic_adaptation(component: f64) -> f64 {
    let af = component.abs().powf(0.42);
    signum(component) as f64 * 400.0 * af / (af + 27.13)
}

fn hue_of(linrgb: Vec3) -> f64 {
    let scaled_discount = matrix_multiply(linrgb, &SCALED_DISCOUNT_FROM_LINRGB);
    let r_a = chromatic_adaptation(scaled_discount.a);
    let g_a = chromatic_adaptation(scaled_discount.b);
    let b_a = chromatic_adaptation(scaled_discount.c);
    let a = (11.0 * r_a - 12.0 * g_a + b_a) / 11.0;
    let b = (r_a + g_a - 2.0 * b_a) / 9.0;
    b.atan2(a)
}

fn are_in_cyclic_order(a: f64, b: f64, c: f64) -> bool {
    let delta_a_b = sanitize_radians(b - a);
    let delta_a_c = sanitize_radians(c - a);
    delta_a_b < delta_a_c
}

fn intercept(source: f64, mid: f64, target: f64) -> f64 {
    (mid - source) / (target - source)
}

fn lerp_point(source: Vec3, t: f64, target: Vec3) -> Vec3 {
    Vec3 {
        a: source.a + (target.a - source.a) * t,
        b: source.b + (target.b - source.b) * t,
        c: source.c + (target.c - source.c) * t,
    }
}

fn get_axis(vector: Vec3, axis: usize) -> f64 {
    match axis {
        0 => vector.a,
        1 => vector.b,
        2 => vector.c,
        _ => -1.0,
    }
}

fn set_coordinate(source: Vec3, coordinate: f64, target: Vec3, axis: usize) -> Vec3 {
    let t = intercept(get_axis(source, axis), coordinate, get_axis(target, axis));
    lerp_point(source, t, target)
}

fn is_bounded(x: f64) -> bool {
    (0.0..=100.0).contains(&x)
}

fn nth_vertex(y: f64, n: usize) -> Vec3 {
    let k_r = Y_FROM_LINRGB[0];
    let k_g = Y_FROM_LINRGB[1];
    let k_b = Y_FROM_LINRGB[2];
    let coord_a = if n % 4 <= 1 { 0.0 } else { 100.0 };
    let coord_b = if n.is_multiple_of(2) { 0.0 } else { 100.0 };
    if n < 4 {
        let g = coord_a;
        let b = coord_b;
        let r = (y - g * k_g - b * k_b) / k_r;
        if is_bounded(r) {
            Vec3 { a: r, b: g, c: b }
        } else {
            Vec3 {
                a: -1.0,
                b: -1.0,
                c: -1.0,
            }
        }
    } else if n < 8 {
        let b = coord_a;
        let r = coord_b;
        let g = (y - r * k_r - b * k_b) / k_g;
        if is_bounded(g) {
            Vec3 { a: r, b: g, c: b }
        } else {
            Vec3 {
                a: -1.0,
                b: -1.0,
                c: -1.0,
            }
        }
    } else {
        let r = coord_a;
        let g = coord_b;
        let b = (y - r * k_r - g * k_g) / k_b;
        if is_bounded(b) {
            Vec3 { a: r, b: g, c: b }
        } else {
            Vec3 {
                a: -1.0,
                b: -1.0,
                c: -1.0,
            }
        }
    }
}

fn bisect_to_segment(y: f64, target_hue: f64) -> [Vec3; 2] {
    let mut left = Vec3 {
        a: -1.0,
        b: -1.0,
        c: -1.0,
    };
    let mut right = left;
    let mut left_hue = 0.0;
    let mut right_hue = 0.0;
    let mut initialized = false;
    let mut uncut = true;
    for n in 0..12 {
        let mid = nth_vertex(y, n);
        if mid.a < 0.0 {
            continue;
        }
        let mid_hue = hue_of(mid);
        if !initialized {
            left = mid;
            right = mid;
            left_hue = mid_hue;
            right_hue = mid_hue;
            initialized = true;
            continue;
        }
        if uncut || are_in_cyclic_order(left_hue, mid_hue, right_hue) {
            uncut = false;
            if are_in_cyclic_order(left_hue, target_hue, mid_hue) {
                right = mid;
                right_hue = mid_hue;
            } else {
                left = mid;
                left_hue = mid_hue;
            }
        }
    }
    [left, right]
}

fn midpoint(a: Vec3, b: Vec3) -> Vec3 {
    Vec3 {
        a: (a.a + b.a) / 2.0,
        b: (a.b + b.b) / 2.0,
        c: (a.c + b.c) / 2.0,
    }
}

fn critical_plane_below(x: f64) -> i32 {
    (x - 0.5).floor() as i32
}

fn critical_plane_above(x: f64) -> i32 {
    (x - 0.5).ceil() as i32
}

fn bisect_to_limit(y: f64, target_hue: f64) -> Vec3 {
    let segment = bisect_to_segment(y, target_hue);
    let mut left = segment[0];
    let mut left_hue = hue_of(left);
    let mut right = segment[1];
    for axis in 0..3 {
        if get_axis(left, axis) != get_axis(right, axis) {
            let (mut l_plane, mut r_plane) = if get_axis(left, axis) < get_axis(right, axis) {
                (
                    critical_plane_below(true_delinearized(get_axis(left, axis))),
                    critical_plane_above(true_delinearized(get_axis(right, axis))),
                )
            } else {
                (
                    critical_plane_above(true_delinearized(get_axis(left, axis))),
                    critical_plane_below(true_delinearized(get_axis(right, axis))),
                )
            };
            for _ in 0..8 {
                if (r_plane - l_plane).abs() <= 1 {
                    break;
                }
                let m_plane = ((l_plane + r_plane) as f64 / 2.0).floor() as i32;
                let mid_plane_coordinate = CRITICAL_PLANES[m_plane as usize];
                let mid = set_coordinate(left, mid_plane_coordinate, right, axis);
                let mid_hue = hue_of(mid);
                if are_in_cyclic_order(left_hue, target_hue, mid_hue) {
                    right = mid;
                    r_plane = m_plane;
                } else {
                    left = mid;
                    left_hue = mid_hue;
                    l_plane = m_plane;
                }
            }
        }
    }
    midpoint(left, right)
}

fn inverse_chromatic_adaptation(adapted: f64) -> f64 {
    let adapted_abs = adapted.abs();
    let base = (27.13 * adapted_abs / (400.0 - adapted_abs)).max(0.0);
    signum(adapted) as f64 * base.powf(1.0 / 0.42)
}

fn find_result_by_j(hue_radians: f64, chroma: f64, y: f64) -> Argb {
    let mut j = y.sqrt() * 11.0;
    let vc = DEFAULT_VIEWING_CONDITIONS;
    let t_inner_coeff = 1.0 / (1.64 - 0.29_f64.powf(vc.background_y_to_white_point_y)).powf(0.73);
    let e_hue = 0.25 * ((hue_radians + 2.0).cos() + 3.8);
    let p1 = e_hue * (50000.0 / 13.0) * vc.n_c * vc.ncb;
    let h_sin = hue_radians.sin();
    let h_cos = hue_radians.cos();
    for iteration_round in 0..5 {
        let j_normalized = j / 100.0;
        let alpha = if chroma == 0.0 || j == 0.0 {
            0.0
        } else {
            chroma / j_normalized.sqrt()
        };
        let t = (alpha * t_inner_coeff).powf(1.0 / 0.9);
        let ac = vc.aw * j_normalized.powf(1.0 / vc.c / vc.z);
        let p2 = ac / vc.nbb;
        let gamma = 23.0 * (p2 + 0.305) * t / (23.0 * p1 + 11.0 * t * h_cos + 108.0 * t * h_sin);
        let a = gamma * h_cos;
        let b = gamma * h_sin;
        let r_a = (460.0 * p2 + 451.0 * a + 288.0 * b) / 1403.0;
        let g_a = (460.0 * p2 - 891.0 * a - 261.0 * b) / 1403.0;
        let b_a = (460.0 * p2 - 220.0 * a - 6300.0 * b) / 1403.0;
        let scaled = Vec3 {
            a: inverse_chromatic_adaptation(r_a),
            b: inverse_chromatic_adaptation(g_a),
            c: inverse_chromatic_adaptation(b_a),
        };
        let linrgb = matrix_multiply(scaled, &LINRGB_FROM_SCALED_DISCOUNT);
        if linrgb.a < 0.0 || linrgb.b < 0.0 || linrgb.c < 0.0 {
            return 0;
        }
        let fnj =
            Y_FROM_LINRGB[0] * linrgb.a + Y_FROM_LINRGB[1] * linrgb.b + Y_FROM_LINRGB[2] * linrgb.c;
        if fnj <= 0.0 {
            return 0;
        }
        if iteration_round == 4 || (fnj - y).abs() < 0.002 {
            if linrgb.a > 100.01 || linrgb.b > 100.01 || linrgb.c > 100.01 {
                return 0;
            }
            return argb_from_linrgb(linrgb);
        }
        j -= (fnj - y) * j / (2.0 * fnj);
    }
    0
}

pub fn solve_to_int(hue_degrees: f64, chroma: f64, lstar: f64) -> Argb {
    if chroma < 0.0001 || lstar < 0.0001 || lstar > 99.9999 {
        return int_from_lstar(lstar);
    }
    let hue_degrees = sanitize_degrees_double(hue_degrees);
    let hue_radians = hue_degrees / 180.0 * PI;
    let y = y_from_lstar(lstar);
    let exact_answer = find_result_by_j(hue_radians, chroma, y);
    if exact_answer != 0 {
        return exact_answer;
    }
    let linrgb = bisect_to_limit(y, hue_radians);
    argb_from_linrgb(linrgb)
}

pub fn solve_to_cam(hue_degrees: f64, chroma: f64, lstar: f64) -> Cam {
    cam_from_int(solve_to_int(hue_degrees, chroma, lstar))
}

#[derive(Clone, Copy, Debug)]
pub struct Hct {
    hue: f64,
    chroma: f64,
    tone: f64,
    argb: Argb,
}

impl PartialEq for Hct {
    fn eq(&self, other: &Self) -> bool {
        self.argb == other.argb
    }
}

impl Eq for Hct {}

impl std::hash::Hash for Hct {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.argb.hash(state);
    }
}

impl Hct {
    pub fn new(hue: f64, chroma: f64, tone: f64) -> Self {
        Self::from_argb(solve_to_int(hue, chroma, tone))
    }

    pub fn from_argb(argb: Argb) -> Self {
        let cam = cam_from_int(argb);
        Self {
            hue: cam.hue,
            chroma: cam.chroma,
            tone: lstar_from_argb(argb),
            argb,
        }
    }

    pub const fn hue(&self) -> f64 {
        self.hue
    }

    pub const fn chroma(&self) -> f64 {
        self.chroma
    }

    pub const fn tone(&self) -> f64 {
        self.tone
    }

    pub const fn to_int(&self) -> Argb {
        self.argb
    }

    pub fn set_hue(&mut self, new_hue: f64) {
        *self = Self::from_argb(solve_to_int(new_hue, self.chroma, self.tone));
    }

    pub fn set_chroma(&mut self, new_chroma: f64) {
        *self = Self::from_argb(solve_to_int(self.hue, new_chroma, self.tone));
    }

    pub fn set_tone(&mut self, new_tone: f64) {
        *self = Self::from_argb(solve_to_int(self.hue, self.chroma, new_tone));
    }

    pub fn in_viewing_conditions(self, vc: &ViewingConditions) -> Self {
        let cam16 = cam_from_int(self.to_int());
        let viewed = xyz_in_viewing_conditions(cam16, vc);
        let recast = cam_from_xyz_and_viewing_conditions(
            viewed.a,
            viewed.b,
            viewed.c,
            &DEFAULT_VIEWING_CONDITIONS,
        );
        Self::new(recast.hue, recast.chroma, lstar_from_y(viewed.b))
    }
}

pub fn is_disliked(hct: Hct) -> bool {
    let rounded_hue = hct.hue().round();
    let hue_passes = (90.0..=111.0).contains(&rounded_hue);
    let chroma_passes = hct.chroma().round() > 16.0;
    let tone_passes = hct.tone().round() < 65.0;
    hue_passes && chroma_passes && tone_passes
}

pub fn fix_if_disliked(hct: Hct) -> Hct {
    if is_disliked(hct) {
        Hct::new(hct.hue(), hct.chroma(), 70.0)
    } else {
        hct
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TonalPalette {
    hue: f64,
    chroma: f64,
    key_color: Hct,
}

impl TonalPalette {
    pub fn from_argb(argb: Argb) -> Self {
        let cam = cam_from_int(argb);
        let key_color = key_color_create(cam.hue, cam.chroma);
        Self {
            hue: cam.hue,
            chroma: cam.chroma,
            key_color,
        }
    }

    pub fn from_hct(hct: Hct) -> Self {
        Self {
            hue: hct.hue(),
            chroma: hct.chroma(),
            key_color: Hct::new(hct.hue(), hct.chroma(), hct.tone()),
        }
    }

    pub fn from_hue_and_chroma(hue: f64, chroma: f64) -> Self {
        let key_color = key_color_create(hue, chroma);
        Self {
            hue,
            chroma,
            key_color,
        }
    }

    pub fn get(&self, tone: f64) -> Argb {
        solve_to_int(self.hue, self.chroma, tone)
    }

    pub const fn hue(&self) -> f64 {
        self.hue
    }

    pub const fn chroma(&self) -> f64 {
        self.chroma
    }

    pub const fn key_color(&self) -> Hct {
        self.key_color
    }
}

fn key_color_create(hue: f64, requested_chroma: f64) -> Hct {
    let pivot_tone = 50_i32;
    let tone_step_size = 1_i32;
    let epsilon = 0.01_f64;
    let mut cache: HashMap<i32, f64> = HashMap::new();
    let mut max_chroma = |tone: i32| -> f64 {
        *cache
            .entry(tone)
            .or_insert_with(|| Hct::new(hue, 200.0, tone as f64).chroma())
    };

    let mut lower_tone = 0_i32;
    let mut upper_tone = 100_i32;
    while lower_tone < upper_tone {
        let mid_tone = (lower_tone + upper_tone) / 2;
        let is_ascending = max_chroma(mid_tone) < max_chroma(mid_tone + tone_step_size);
        let sufficient_chroma = max_chroma(mid_tone) >= requested_chroma - epsilon;
        if sufficient_chroma {
            if (lower_tone - pivot_tone).abs() < (upper_tone - pivot_tone).abs() {
                upper_tone = mid_tone;
            } else {
                if lower_tone == mid_tone {
                    return Hct::new(hue, requested_chroma, lower_tone as f64);
                }
                lower_tone = mid_tone;
            }
        } else if is_ascending {
            lower_tone = mid_tone + tone_step_size;
        } else {
            upper_tone = mid_tone;
        }
    }
    Hct::new(hue, requested_chroma, lower_tone as f64)
}

pub struct TemperatureCache {
    input: Hct,
    hcts_by_hue: Option<Vec<Hct>>,
    hcts_by_temp: Option<Vec<Hct>>,
    temps_by_hct: Option<HashMap<Argb, f64>>,
    complement: Option<Hct>,
}

impl TemperatureCache {
    pub fn new(input: Hct) -> Self {
        Self {
            input,
            hcts_by_hue: None,
            hcts_by_temp: None,
            temps_by_hct: None,
            complement: None,
        }
    }

    pub fn raw_temperature(color: Hct) -> f64 {
        let lab = lab_from_int(color.to_int());
        let hue = sanitize_degrees_double(lab.b.atan2(lab.a) * 180.0 / PI);
        let chroma = lab.a.hypot(lab.b);
        -0.5 + 0.02 * chroma.powf(1.07) * (sanitize_degrees_double(hue - 50.0) * PI / 180.0).cos()
    }

    fn is_between(angle: f64, a: f64, b: f64) -> bool {
        if a < b {
            a <= angle && angle <= b
        } else {
            a <= angle || angle <= b
        }
    }

    fn hcts_by_hue(&mut self) -> Vec<Hct> {
        if let Some(ref cached) = self.hcts_by_hue {
            return cached.clone();
        }
        let mut hcts = Vec::with_capacity(361);
        for hue in 0..=360 {
            hcts.push(Hct::new(hue as f64, self.input.chroma(), self.input.tone()));
        }
        self.hcts_by_hue = Some(hcts.clone());
        hcts
    }

    fn temps_by_hct(&mut self) -> HashMap<Argb, f64> {
        if let Some(ref cached) = self.temps_by_hct {
            return cached.clone();
        }
        let mut all_hcts = self.hcts_by_hue();
        all_hcts.push(self.input);
        let mut map = HashMap::with_capacity(all_hcts.len());
        for hct in all_hcts {
            map.insert(hct.to_int(), Self::raw_temperature(hct));
        }
        self.temps_by_hct = Some(map.clone());
        map
    }

    fn hcts_by_temp(&mut self) -> Vec<Hct> {
        if let Some(ref cached) = self.hcts_by_temp {
            return cached.clone();
        }
        let mut hcts = self.hcts_by_hue();
        hcts.push(self.input);
        let temps = self.temps_by_hct();
        hcts.sort_by(|a, b| {
            let ta = temps.get(&a.to_int()).copied().unwrap_or(0.0);
            let tb = temps.get(&b.to_int()).copied().unwrap_or(0.0);
            ta.total_cmp(&tb)
        });
        self.hcts_by_temp = Some(hcts.clone());
        hcts
    }

    fn coldest(&mut self) -> Hct {
        let sorted = self.hcts_by_temp();
        sorted.first().copied().unwrap_or(self.input)
    }

    fn warmest(&mut self) -> Hct {
        let sorted = self.hcts_by_temp();
        sorted.last().copied().unwrap_or(self.input)
    }

    pub fn get_relative_temperature(&mut self, hct: Hct) -> f64 {
        let warmest = self.warmest();
        let coldest = self.coldest();
        let temps = self.temps_by_hct();
        let warmest_temp = temps.get(&warmest.to_int()).copied().unwrap_or(0.0);
        let coldest_temp = temps.get(&coldest.to_int()).copied().unwrap_or(0.0);
        let hct_temp = temps.get(&hct.to_int()).copied().unwrap_or(0.0);
        let range = warmest_temp - coldest_temp;
        if range == 0.0 {
            return 0.5;
        }
        (hct_temp - coldest_temp) / range
    }

    pub fn get_complement(&mut self) -> Hct {
        if let Some(cached) = self.complement {
            return cached;
        }
        let coldest = self.coldest();
        let warmest = self.warmest();
        let temps = self.temps_by_hct();
        let coldest_hue = coldest.hue();
        let coldest_temp = temps.get(&coldest.to_int()).copied().unwrap_or(0.0);
        let warmest_hue = warmest.hue();
        let warmest_temp = temps.get(&warmest.to_int()).copied().unwrap_or(0.0);
        let range = warmest_temp - coldest_temp;

        let start_hue_is_coldest_to_warmest =
            Self::is_between(self.input.hue(), coldest_hue, warmest_hue);
        let start_hue = if start_hue_is_coldest_to_warmest {
            warmest_hue
        } else {
            coldest_hue
        };
        let end_hue = if start_hue_is_coldest_to_warmest {
            coldest_hue
        } else {
            warmest_hue
        };

        let hcts_by_hue = self.hcts_by_hue();
        let mut smallest_error = 1000.0;
        let start_idx =
            (self.input.hue().round() as usize).min(hcts_by_hue.len().saturating_sub(1));
        let mut answer = hcts_by_hue[start_idx];
        let complement_relative_temp = 1.0 - self.get_relative_temperature(self.input);

        for hue_addend in 0..=360 {
            let hue = sanitize_degrees_double(start_hue + hue_addend as f64);
            if !Self::is_between(hue, start_hue, end_hue) {
                continue;
            }
            let idx = (hue.round() as usize).min(hcts_by_hue.len().saturating_sub(1));
            let possible_answer = hcts_by_hue[idx];
            let possible_temp = temps.get(&possible_answer.to_int()).copied().unwrap_or(0.0);
            let relative_temp = if range == 0.0 {
                0.5
            } else {
                (possible_temp - coldest_temp) / range
            };
            let error = (complement_relative_temp - relative_temp).abs();
            if error < smallest_error {
                smallest_error = error;
                answer = possible_answer;
            }
        }

        self.complement = Some(answer);
        answer
    }

    pub fn get_analogous_colors(&mut self, count: usize, divisions: usize) -> Vec<Hct> {
        let start_hue = self.input.hue().round() as i32;
        let hcts_by_hue = self.hcts_by_hue();
        let start_idx =
            (sanitize_degrees_int(start_hue) as usize).min(hcts_by_hue.len().saturating_sub(1));
        let start_hct = hcts_by_hue[start_idx];
        let mut last_temp = self.get_relative_temperature(start_hct);

        let mut all_colors = vec![start_hct];
        let mut absolute_total_temp_delta = 0.0;
        for i in 0..360_i32 {
            let hue = sanitize_degrees_int(start_hue + i) as usize;
            let hct = hcts_by_hue[hue];
            let temp = self.get_relative_temperature(hct);
            let temp_delta = (temp - last_temp).abs();
            last_temp = temp;
            absolute_total_temp_delta += temp_delta;
        }

        let mut hue_addend = 1_i32;
        let temp_step = absolute_total_temp_delta / divisions as f64;
        let mut total_temp_delta = 0.0;
        last_temp = self.get_relative_temperature(start_hct);

        while all_colors.len() < divisions {
            let hue = sanitize_degrees_int(start_hue + hue_addend) as usize;
            let hct = hcts_by_hue[hue];
            let temp = self.get_relative_temperature(hct);
            let temp_delta = (temp - last_temp).abs();
            total_temp_delta += temp_delta;

            let mut desired_total_temp_delta_for_index = all_colors.len() as f64 * temp_step;
            let mut index_satisfied = total_temp_delta >= desired_total_temp_delta_for_index;
            let mut index_addend = 1_usize;
            while index_satisfied && all_colors.len() < divisions {
                all_colors.push(hct);
                desired_total_temp_delta_for_index =
                    (all_colors.len() + index_addend) as f64 * temp_step;
                index_satisfied = total_temp_delta >= desired_total_temp_delta_for_index;
                index_addend += 1;
            }
            last_temp = temp;
            hue_addend += 1;

            if hue_addend > 360 {
                while all_colors.len() < divisions {
                    all_colors.push(hct);
                }
                break;
            }
        }

        let mut answers = vec![self.input];
        let ccw_count = ((count as f64 - 1.0) / 2.0).floor() as usize;
        for i in 1..=ccw_count {
            let mut index = -(i as isize);
            while index < 0 {
                index += all_colors.len() as isize;
            }
            let idx = (index as usize) % all_colors.len();
            answers.insert(0, all_colors[idx]);
        }
        let cw_count = count.saturating_sub(ccw_count + 1);
        for i in 1..=cw_count {
            let idx = i % all_colors.len();
            answers.push(all_colors[idx]);
        }
        answers
    }
}

#[cfg(test)]
mod hardening_tests {
    use super::*;

    #[test]
    fn css_hsl_rejects_non_finite_hue_and_double_percent() {
        assert!(try_parse_css_color_with_named_colors("hsl(NaN, 50%, 50%)").is_none());
        assert!(try_parse_css_color_with_named_colors("hsl(inf, 50%, 50%)").is_none());
        assert!(try_parse_css_color_with_named_colors("hsl(120, 50%%, 50%)").is_none());
        let parsed = try_parse_css_color_with_named_colors("hsl(-720, 100%, 50% / 50%)")
            .expect("wrapped negative hue with percent alpha");
        assert!(parsed.r > 0.99 && parsed.g < 0.01 && parsed.b < 0.01);
        assert!((parsed.a - 0.5).abs() < 0.01);
        assert_eq!(Color::from_hsl(-720.0, 1.0, 0.5), Color::new(255, 0, 0));
        assert_eq!(Color::from_hsl(f64::NAN, 1.0, 0.5), Color::new(0, 0, 0));
    }
}
