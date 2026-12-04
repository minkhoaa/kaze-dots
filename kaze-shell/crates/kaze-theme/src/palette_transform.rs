use crate::color::Hct;
use crate::palette::{GeneratedPalette, TokenMap};

const SURFACE_RAMP: [&str; 12] = [
    "background",
    "surface",
    "surface_variant",
    "surface_dim",
    "surface_bright",
    "surface_container_lowest",
    "surface_container_low",
    "surface_container",
    "surface_container_high",
    "surface_container_highest",
    "terminal_background",
    "terminal_cursor_text",
];

fn lower_tone(argb: u32, shift: f64) -> u32 {
    let mut hct = Hct::from_argb(argb);
    hct.set_tone((hct.tone() - shift).max(0.0));
    hct.to_int()
}

pub fn apply_pure_black_dark_tokens(dark_tokens: &mut TokenMap) {
    let Some(&base) = dark_tokens.get("surface") else {
        return;
    };
    let shift = Hct::from_argb(base).tone();
    if shift <= 0.0 {
        return;
    }
    for key in SURFACE_RAMP {
        if let Some(value) = dark_tokens.get_mut(key) {
            *value = lower_tone(*value, shift);
        }
    }
}

pub fn apply_pure_black_dark(palette: &mut GeneratedPalette) {
    if !palette.dark.is_empty() {
        apply_pure_black_dark_tokens(&mut palette.dark);
    }
}

pub fn apply_high_contrast_tokens(tokens: &mut TokenMap, is_dark: bool) {
    for (key, value) in tokens.iter_mut() {
        let mut hct = Hct::from_argb(*value);
        let mut tone = hct.tone();

        if key == "outline" || key == "outline_variant" {
            tone = if is_dark {
                tone.max(80.0)
            } else {
                tone.min(20.0)
            };
        } else if tone < 50.0 {
            tone = (tone - 20.0).max(0.0);
        } else {
            tone = (tone + 20.0).min(100.0);
        }

        hct.set_tone(tone);
        *value = hct.to_int();
    }
}

pub fn apply_high_contrast(palette: &mut GeneratedPalette) {
    if !palette.dark.is_empty() {
        apply_high_contrast_tokens(&mut palette.dark, true);
    }
    if !palette.light.is_empty() {
        apply_high_contrast_tokens(&mut palette.light, false);
    }
}
