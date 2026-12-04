use kaze_config::Config;
use kaze_render::{render_paint_scene, PaintOp, Scene};
use kaze_theme::builtin_palettes::find_builtin_palette;
use kaze_theme::color::RgbaColor;
use kaze_ui::{HitRegion, Palette};

use super::*;

fn palette() -> Palette {
    let Some(kanagawa) = find_builtin_palette("Kanagawa") else {
        panic!("missing oracle palette");
    };
    let p = &kanagawa.dark.palette;
    Palette {
        primary: p.primary,
        on_primary: p.on_primary,
        secondary: p.secondary,
        on_secondary: p.on_secondary,
        tertiary: p.tertiary,
        on_tertiary: p.on_tertiary,
        error: p.error,
        on_error: p.on_error,
        surface: p.surface,
        on_surface: p.on_surface,
        surface_container_low: RgbaColor::rgb_hex(0x24242e),
        surface_container: p.surface_container,
        on_surface_variant: p.on_surface_variant,
        outline_variant: p.outline_variant,
        hover: p.hover,
        on_hover: p.on_hover,
        shadow: p.shadow,
        ..Palette::dark_default()
    }
}

fn hit<'a>(hits: &'a [HitRegion], id: &str) -> &'a HitRegion {
    match hits.iter().find(|hit| hit.id == id) {
        Some(hit) => hit,
        None => panic!("missing hit: {id}"),
    }
}

fn paint(scene: &Scene, filename: Option<&str>) {
    let Some(paint) = scene.paint_scene.as_ref() else {
        panic!("missing paint scene");
    };
    let raster = match render_paint_scene(paint) {
        Ok(raster) => raster,
        Err(err) => panic!("render failed: {err:?}"),
    };
    assert_eq!(
        (raster.width(), raster.height()),
        (scene.width, scene.height)
    );
    assert!(raster
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[3] == 255));
    if let (Ok(dir), Some(filename)) = (std::env::var("PARITY_PNG_DIR"), filename) {
        let png = std::path::Path::new(&dir).join(filename);
        assert!(raster.save_png(png).is_ok());
    }
}

#[test]
fn session_default_matches_surface_geometry_and_shortcuts() {
    let model = SessionParity::default();
    let (scene, hits) = render_session_parity(&model, &palette());
    assert_eq!((scene.width, scene.height), (836, 140));
    assert_eq!(hits.len(), 5);
    for (i, hit) in hits.iter().enumerate() {
        assert_eq!(hit.id, format!("action:{i}"));
        assert_eq!(hit.rect, rect(14.0 + 164.0 * i as f32, 14.0, 152.0, 112.0));
        assert_eq!(model.entries[i].shortcut, Some((i + 1).to_string()));
    }
    paint(&scene, Some("session.png"));
}

#[test]
fn session_confirmation_has_one_ring_and_cancel_hit() {
    let model = SessionParity {
        grid_columns: 2,
        confirming: Some(Countdown {
            entry: 4,
            remaining_seconds: 2.5,
            duration_seconds: 5.0,
        }),
        shadow: None,
        ..SessionParity::default()
    };
    let (scene, hits) = render_session_parity(&model, &palette());
    assert_eq!((scene.width, scene.height), (344, 388));
    assert_eq!(
        hit(&hits, "confirm-cancel").rect,
        rect(142.0, 266.0, 20.0, 20.0)
    );
    let Some(paint) = &scene.paint_scene else {
        panic!("missing paint scene");
    };
    let rings: Vec<_> = paint
        .ops
        .iter()
        .filter_map(|op| {
            if let PaintOp::Ring { rect, style, .. } = op {
                Some((rect, style))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(rings.len(), 1);
    assert_eq!(rings[0].0.width, 64.0);
    assert_eq!(rings[0].1.progress, 0.5);
}

#[test]
fn settings_default_matches_window_and_controls() {
    let mut config = Config::default();
    config.shell.offline_mode = true;
    config.theme.builtin_palette = "Kanagawa".to_owned();
    let (scene, hits) = render_settings_parity(&config, &SettingsParity::default(), &palette());
    assert_eq!((scene.width, scene.height), (1080, 918));
    assert_eq!(
        hits.iter().filter(|hit| hit.id.starts_with("tab:")).count(),
        12
    );
    assert_eq!(
        hits.iter()
            .filter(|hit| hit.id.starts_with("subtab:"))
            .count(),
        6
    );
    for id in [
        "advanced-toggle",
        "overridden-toggle",
        "close",
        "content-scroll",
        "setting:3",
        "setting:6",
    ] {
        hit(&hits, id);
    }
    assert_eq!(hit(&hits, "tab:0").rect, rect(22.0, 116.0, 177.0, 32.0));
    assert_eq!(hit(&hits, "subtab:0").rect, rect(257.0, 164.0, 59.0, 38.0));
    paint(&scene, Some("settings.png"));
}

#[test]
fn settings_search_and_override_filter_share_stable_stepper_ids() {
    let config = Config::default();
    let state = SettingsParity {
        query: "launcher width",
        overridden_only: true,
        overridden_paths: &["shell.launcher.width"],
        ..SettingsParity::default()
    };
    let (_, hits) = render_settings_parity(&config, &state, &palette());
    let index = (0..100)
        .find(|i| setting_path(*i) == Some("shell.launcher.width"))
        .unwrap_or(usize::MAX);
    for suffix in ["", "-dec", "-inc"] {
        hit(&hits, &format!("setting:{index}{suffix}"));
    }
    let (_, hits) = render_settings_parity(
        &config,
        &SettingsParity {
            overridden_paths: &[],
            ..state
        },
        &palette(),
    );
    assert!(hits.iter().all(|hit| !hit.id.starts_with("setting:")));
}

#[test]
fn lockscreen_rasterizes_masked_input_over_blurred_backdrop() {
    let tex = match kaze_render::core::Texture::new(1, 1, vec![60, 80, 100, 255]) {
        Some(tex) => tex,
        None => panic!("invalid fixture texture"),
    };
    let state = LockscreenParity {
        width: 800,
        height: 600,
        wallpaper: Some(&tex),
        password_chars: 4,
        caps_lock: true,
        pam_error: Some("Authentication failed"),
        ..LockscreenParity::default()
    };
    let (scene, hits) = render_lockscreen_parity(&state, &palette());
    assert_eq!((scene.width, scene.height), (800, 600));
    assert!(matches!(
        scene.paint_scene.as_ref().map(|p| &p.ops[2]),
        Some(PaintOp::BlurRegion { .. })
    ));
    for id in ["password", "unlock", "session:0", "session:1", "session:2"] {
        hit(&hits, id);
    }
    paint(&scene, Some("lockscreen.png"));
}

#[test]
fn polkit_only_allows_submission_with_a_response() {
    let state = PolkitParity::default();
    let (scene, hits) = render_polkit_parity(&state, &palette());
    assert_eq!(scene.width, 448);
    hit(&hits, "password");
    hit(&hits, "cancel");
    assert!(hits.iter().all(|hit| hit.id != "authenticate"));
    let (scene, hits) = render_polkit_parity(
        &PolkitParity {
            password_chars: 5,
            ..state
        },
        &palette(),
    );
    hit(&hits, "authenticate");
    paint(&scene, Some("polkit.png"));
}

#[test]
fn all_dialog_variants_rasterize_and_publish_apply_state() {
    let files = [FileEntry {
        name: "wallpaper.png",
        directory: false,
        thumbnail: None,
    }];
    let states = [
        (
            "file.png",
            DialogParity::File {
                directory: "/home/Pictures",
                entries: &files,
                mode: FilePickerMode::Open,
                query: "",
                selected: Some(0),
                grid: true,
                show_hidden: false,
                name: "",
                scroll: 0.0,
            },
        ),
        (
            "color.png",
            DialogParity::ColorPicker {
                color: ColorF::rgba(0.1, 0.4, 0.7, 1.0),
                hue: 0.58,
                saturation: 0.86,
                value: 0.7,
            },
        ),
        (
            "glyph.png",
            DialogParity::GlyphPicker {
                glyphs: &["lock", "user", "power"],
                query: "",
                selected: Some(1),
                scroll: 0.0,
            },
        ),
        (
            "wizard.png",
            DialogParity::SetupWizard {
                wallpaper: "",
                telemetry: false,
                theme: "dark",
                use_wallpaper_colors: false,
            },
        ),
    ];
    for (filename, model) in &states {
        let (scene, hits) = render_dialog_parity(model, &palette());
        hit(&hits, "apply");
        hit(&hits, "cancel");
        paint(&scene, Some(filename));
    }
}
