use crate::custom_schemes::generate_custom;
use crate::m3_schemes::generate_material;
use crate::palette::GeneratedPalette;
use crate::scheme::{is_material_scheme, Scheme};

pub const TARGET_BUFFER_LEN: usize = 112 * 112 * 3;

fn validate_generated_palette(palette: GeneratedPalette) -> Result<GeneratedPalette, String> {
    if palette.dark.is_empty() && palette.light.is_empty() {
        return Err("palette generation produced no token maps".to_owned());
    }
    if palette.dark.is_empty() {
        return Err("palette generation produced an empty dark token map".to_owned());
    }
    if palette.light.is_empty() {
        return Err("palette generation produced an empty light token map".to_owned());
    }
    Ok(palette)
}

pub fn generate(rgb112: &[u8], scheme: Scheme) -> Result<GeneratedPalette, String> {
    if rgb112.len() != TARGET_BUFFER_LEN {
        return Err("expected 112x112x3 pixel buffer".to_owned());
    }
    let palette = if is_material_scheme(scheme) {
        generate_material(rgb112, scheme)
    } else {
        generate_custom(rgb112, scheme)
    };
    validate_generated_palette(palette)
}
