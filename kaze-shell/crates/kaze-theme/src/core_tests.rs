use crate::color::{Color, Hct, TonalPalette};
use crate::contrast::{contrast_ratio, darker, ensure_contrast, lighter, ratio_of_tones};
use crate::image_loader::{resize_rgba_to_112_rgb, TARGET_SIZE};
use crate::m3_schemes::{generate_material_from_seed, quantize_wu, M3Variant};
use crate::palette_generator::{generate, TARGET_BUFFER_LEN};
use crate::palette_transform::{apply_high_contrast, apply_pure_black_dark};
use crate::scheme::{Scheme, SCHEME_ENTRIES};
use crate::tokens::TOKENS;

#[test]
fn rgb_parsing_and_hsl_roundtrip() {
    let chromatic = Color::from_hex("#Ab031F").expect("valid six-digit RGB");
    assert_eq!(chromatic.to_argb(), 0xff_ab031f);
    assert_eq!(chromatic.to_hex(), "#ab031f");
    for invalid in ["#abc", "ffeeddcc", "gg3344", "12345 ", "12\u{e9}345"] {
        assert!(Color::from_hex(invalid).is_err(), "{invalid:?}");
    }
    for argb in [
        0xff00_0000,
        0xffff_ffff,
        0xff_ab031f,
        0xff00_8080,
        0xff_0411fd,
    ] {
        let rgb = Color::from_argb(argb);
        let (h, s, l) = rgb.to_hsl();
        assert_eq!(Color::from_hsl(h, s, l).to_argb(), argb);
    }
}

#[test]
fn hct_red_matches_cam16_reference_and_neutral_endpoints() {
    let red = Hct::from_argb(0xffff_0000);
    assert!((red.hue() - 27.408).abs() < 0.01);
    assert!((red.chroma() - 113.358).abs() < 0.01);
    assert!((red.tone() - 53.233).abs() < 0.01);
    assert_eq!(
        Hct::new(red.hue(), red.chroma(), red.tone()).to_int(),
        0xffff_0000
    );
    let palette = TonalPalette::from_hue_and_chroma(240.0, 130.0);
    assert_eq!(palette.get(0.0), 0xff00_0000);
    assert_eq!(palette.get(100.0), 0xffff_ffff);
    let blue = Hct::from_argb(palette.get(50.0));
    assert!((blue.tone() - 50.0).abs() < 0.3);
    assert!((blue.hue() - 240.0).abs() < 2.0);
}

#[test]
fn contrast_keeps_passing_colors_and_can_reach_both_polarities() {
    let black = Color::new(0, 0, 0);
    let white = Color::new(255, 255, 255);
    assert!((contrast_ratio(black, white) - 21.0).abs() < 1e-9);
    assert_eq!(ensure_contrast(black, white, 4.5, 0), black);
    for (bg, preference) in [(Color::new(24, 26, 27), 1), (Color::new(220, 224, 227), -1)] {
        let adjusted = ensure_contrast(bg, bg, 4.5, preference);
        assert!(
            contrast_ratio(adjusted, bg) >= 4.48,
            "{adjusted:?} / {bg:?}"
        );
        assert_eq!(adjusted.r > bg.r, preference > 0);
    }
    assert!(ratio_of_tones(15.0, lighter(15.0, 7.0)) >= 7.0);
    assert!(ratio_of_tones(95.0, darker(95.0, 7.0)) >= 7.0);
    assert_eq!(lighter(95.0, 7.0), -1.0);
    assert_eq!(darker(15.0, 7.0), -1.0);
}

#[test]
fn wu_preserves_solid_clusters_and_averages_when_bounded() {
    let mut colors = vec![0xffff_0000; 40];
    colors.extend([0xff00_00ff; 40]);
    assert!(quantize_wu(&colors, 0).is_empty());
    assert!(quantize_wu(&[], 2).is_empty());
    assert_eq!(quantize_wu(&colors, 1), [0xff7f_007f]);
    let mut distinct = quantize_wu(&colors, 2);
    distinct.sort_unstable();
    assert_eq!(distinct, [0xff00_00ff, 0xffff_0000]);
}

#[test]
fn material_variants_resolve_legible_tone_pairs_and_distinct_hues() {
    let seed = 0xff67_50a4;
    let spot = generate_material_from_seed(seed, M3Variant::TonalSpot);
    let mono = generate_material_from_seed(seed, M3Variant::Monochrome);
    assert_eq!(spot.dark["source_color"], seed);
    assert_eq!(spot.light["source_color"], seed);
    for palette in [&spot, &mono] {
        for mode in [&palette.dark, &palette.light] {
            for (background, foreground) in [
                ("primary", "on_primary"),
                ("surface", "on_surface"),
                ("error", "on_error"),
            ] {
                assert!(
                    contrast_ratio(
                        Color::from_argb(mode[background]),
                        Color::from_argb(mode[foreground])
                    ) >= 4.5
                );
            }
            assert_eq!(mode["hover"], mode["tertiary"]);
        }
        assert!(
            Hct::from_argb(palette.dark["surface"]).tone()
                < Hct::from_argb(palette.light["surface"]).tone()
        );
    }
    let primary = Color::from_argb(mono.dark["primary"]);
    assert_eq!(primary.r, primary.g);
    assert_eq!(primary.g, primary.b);
    assert_ne!(spot.dark["primary"], mono.dark["primary"]);
}

#[test]
fn wallpaper_pipeline_emits_role_and_terminal_maps_and_validates_input() {
    use crate::scheme::{scheme_from_str, scheme_to_str};
    assert!(generate(&[17; 3], Scheme::Content).is_err());
    assert!(resize_rgba_to_112_rgb(&[], usize::MAX, 2, Scheme::Soft).is_err());
    assert!(resize_rgba_to_112_rgb(&[0; 3], 1, 1, Scheme::Soft).is_err());
    for (name, scheme) in SCHEME_ENTRIES {
        assert_eq!(scheme_from_str(name), Some(scheme));
        assert_eq!(scheme_to_str(scheme), name);
    }
    let rgba = [178, 69, 91, 255];
    for scheme in [Scheme::Content, Scheme::Soft] {
        let resized = resize_rgba_to_112_rgb(&rgba, 1, 1, scheme).expect("valid image");
        assert_eq!(
            (resized.width, resized.height, resized.rgb.len()),
            (TARGET_SIZE, TARGET_SIZE, TARGET_BUFFER_LEN)
        );
        assert!(resized
            .rgb
            .as_chunks::<3>()
            .0
            .iter()
            .all(|pixel| pixel == &rgba[..3]));
        let mut palette = generate(&resized.rgb, scheme).expect("full image buffer");
        for map in [&palette.dark, &palette.light] {
            for token in [
                "primary",
                "surface",
                "on_surface",
                "terminal_normal_red",
                "terminal_bright_cyan",
                "source_color",
            ] {
                assert!(TOKENS.contains(&token));
                assert!(map.contains_key(token), "missing {token}");
            }
        }
        let light = palette.light.clone();
        apply_pure_black_dark(&mut palette);
        assert_eq!(palette.dark["surface"], 0xff00_0000);
        assert_eq!(palette.light, light);
        apply_high_contrast(&mut palette);
        assert!(Hct::from_argb(palette.dark["outline"]).tone() >= 79.8);
        assert!(Hct::from_argb(palette.light["outline"]).tone() <= 20.2);
    }
}
