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
    assert_eq!((scene.width, scene.height), (864, 170));
    assert_eq!(hits.len(), 5);
    for (i, hit) in hits.iter().enumerate() {
        assert_eq!(hit.id, format!("action:{i}"));
        assert_eq!(hit.rect, rect(28.0 + 164.0 * i as f32, 28.0, 152.0, 112.0));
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
        5
    );
    for id in [
        "advanced-toggle",
        "overridden-toggle",
        "close",
        "setting:3",
        "setting:5",
    ] {
        hit(&hits, id);
    }
    let (_, compact_hits) =
        render_settings_parity_sized(&config, &SettingsParity::default(), &palette(), 1080, 520);
    hit(&compact_hits, "content-scroll");
    hit(&compact_hits, "settings-scrollbar");
    assert!(hit(&hits, "tab:0").rect.width > 150.0);
    assert!(hit(&hits, "subtab:0").rect.height >= 32.0);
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
    assert_eq!(scene.width, 508);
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
                theme: "dark",
                use_wallpaper_colors: false,
                selected_palette: "Kanagawa",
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

#[test]
fn settings_caret_navigation_and_blinking_caret_render() {
    use crate::dialogs::TextFieldBuffer;
    use kaze_ui::input::{InputEvent, Modifiers, TextEvent};

    let mut buf = TextFieldBuffer::new("hello world");
    assert_eq!(buf.caret, 11);
    buf.handle_input(
        &InputEvent::KeyPress {
            key: "Left".into(),
            modifiers: Modifiers::default(),
        },
        10,
    );
    assert_eq!(buf.caret, 10);
    buf.handle_input(
        &InputEvent::KeyPress {
            key: "Home".into(),
            modifiers: Modifiers::default(),
        },
        20,
    );
    assert_eq!(buf.caret, 0);
    buf.handle_input(
        &InputEvent::KeyPress {
            key: "End".into(),
            modifiers: Modifiers::default(),
        },
        30,
    );
    assert_eq!(buf.caret, 11);
    buf.handle_input(
        &InputEvent::KeyPress {
            key: "w".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
        40,
    );
    assert_eq!(buf.text, "hello ");
    assert_eq!(buf.caret, 6);
    buf.handle_input(
        &InputEvent::KeyPress {
            key: "a".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
        50,
    );
    assert_eq!(buf.caret, 0);
    buf.handle_input(
        &InputEvent::KeyPress {
            key: "e".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
        60,
    );
    assert_eq!(buf.caret, 6);
    buf.handle_input(&InputEvent::TextInput(TextEvent::Commit("rust".into())), 70);
    assert_eq!(buf.text, "hello rust");
    buf.handle_input(
        &InputEvent::KeyPress {
            key: "Left".into(),
            modifiers: Modifiers::default(),
        },
        80,
    );
    buf.handle_input(
        &InputEvent::KeyPress {
            key: "u".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
        90,
    );
    assert_eq!(buf.text, "t");
    assert_eq!(buf.caret, 0);

    let config = Config::default();
    let state = SettingsParity {
        query: "theme",
        search_focused: true,
        focused_hit: Some("search"),
        ..SettingsParity::default()
    };
    let (visible_scene, _) = render_settings_parity_with_extras(
        &config,
        &state,
        &SettingsParityExtras {
            search_caret: Some(2),
            now_ms: 100,
            ..SettingsParityExtras::default()
        },
        &palette(),
        1080,
        918,
    );
    let (hidden_scene, _) = render_settings_parity_with_extras(
        &config,
        &state,
        &SettingsParityExtras {
            search_caret: Some(2),
            now_ms: 1200,
            ..SettingsParityExtras::default()
        },
        &palette(),
        1080,
        918,
    );
    let visible_ops = visible_scene
        .paint_scene
        .as_ref()
        .map_or(0, |s| s.ops.len());
    let hidden_ops = hidden_scene.paint_scene.as_ref().map_or(0, |s| s.ops.len());
    assert!(visible_ops > hidden_ops);
}

#[test]
fn settings_actions_menu_widget_inspector_scrollbar_and_slider_work() {
    let config = Config::default();
    let (scene_default, hits_default) =
        render_settings_parity(&config, &SettingsParity::default(), &palette());
    assert_eq!(scene_default.width, 1080);
    hit(&hits_default, "action:palette-inspector");
    let (_, hits_compact) =
        render_settings_parity_sized(&config, &SettingsParity::default(), &palette(), 1080, 520);
    hit(&hits_compact, "settings-scrollbar");

    let (_, hits_hooks) = render_settings_parity(
        &config,
        &SettingsParity {
            tab: SETTINGS_HOOKS_TAB,
            ..SettingsParity::default()
        },
        &palette(),
    );
    hit(&hits_hooks, "action:hooks");

    let (_, hits_plugins) = render_settings_parity(
        &config,
        &SettingsParity {
            tab: SETTINGS_PLUGINS_TAB,
            ..SettingsParity::default()
        },
        &palette(),
    );
    hit(&hits_plugins, "action:plugins");

    let (_, hits_menu) = render_settings_parity_with_extras(
        &config,
        &SettingsParity::default(),
        &SettingsParityExtras {
            menu_open: true,
            ..SettingsParityExtras::default()
        },
        &palette(),
        1080,
        918,
    );
    for id in [
        "menu:export-config",
        "menu:reset-defaults",
        "menu:expand-collapse-all",
    ] {
        hit(&hits_menu, id);
    }
    assert!(hits_menu.iter().all(|h| h.id != "menu:support-report"));

    let (_, hits_plugins_subview) = render_settings_parity_with_extras(
        &config,
        &SettingsParity::default(),
        &SettingsParityExtras {
            subview: SettingsSubview::Plugins,
            ..SettingsParityExtras::default()
        },
        &palette(),
        1080,
        918,
    );
    hit(&hits_plugins_subview, "subview:back");
    assert!(hits_plugins_subview
        .iter()
        .all(|h| h.id != "plugin-store:refresh"));

    let (_, hits_inspector) = render_settings_parity_with_extras(
        &config,
        &SettingsParity::default(),
        &SettingsParityExtras {
            subview: SettingsSubview::PaletteInspector,
            ..SettingsParityExtras::default()
        },
        &palette(),
        1080,
        918,
    );
    hit(&hits_inspector, "subview:back");
    hit(&hits_inspector, "palette-token:m3Primary");

    assert!(hits_default.iter().all(|h| h.id != "reset-page"));
    let (_, hits_reset_page) = render_settings_parity(
        &config,
        &SettingsParity {
            overridden_paths: &["theme.mode"],
            ..SettingsParity::default()
        },
        &palette(),
    );
    hit(&hits_reset_page, "reset-page");
    let (_, hits_other_tab_override) = render_settings_parity(
        &config,
        &SettingsParity {
            tab: 1,
            overridden_paths: &["theme.mode"],
            ..SettingsParity::default()
        },
        &palette(),
    );
    assert!(hits_other_tab_override.iter().all(|h| h.id != "reset-page"));
    assert_eq!(setting_choice_keys("shell.lang"), vec!["", "en"]);
    assert!(!settings_tab_paths(0, &config).is_empty());

    let (hovered_scroll_scene, hovered_scroll_hits) = render_settings_parity_with_extras(
        &config,
        &SettingsParity::default(),
        &SettingsParityExtras {
            scrollbar_hovered: true,
            sidebar_scrollbar_hovered: true,
            ..SettingsParityExtras::default()
        },
        &palette(),
        1080,
        520,
    );
    let sb_hit = hit(&hovered_scroll_hits, "settings-scrollbar");
    let Some(paint_scene) = &hovered_scroll_scene.paint_scene else {
        panic!("missing paint scene");
    };
    assert!(paint_scene.ops.iter().any(|op| {
        matches!(
            op,
            PaintOp::Rect { rect: r, .. }
                if (r.y - sb_hit.rect.y).abs() < 1.0 && (r.width - 8.0).abs() < 0.01
        )
    }));

    let mut drag_anim = SettingsScrollbarDrag::default();
    drag_anim.set_hovered(true, false);
    assert!((drag_anim.bar.expansion() - 1.0).abs() < 0.01);

    let (_, hits_widget) = render_settings_parity_with_extras(
        &config,
        &SettingsParity::default(),
        &SettingsParityExtras {
            subview: SettingsSubview::WidgetInspector("clock"),
            ..SettingsParityExtras::default()
        },
        &palette(),
        1080,
        918,
    );
    hit(&hits_widget, "widget-inspector:back");
    hit(&hits_widget, "widget-inspector:enabled");
    hit(&hits_widget, "widget-inspector:reset");
    assert!(hits_widget
        .iter()
        .any(|h| h.id.starts_with("widget-setting:")));

    let mut drag = SettingsScrollbarDrag::default();
    let vp = rect(1000.0, 200.0, 16.0, 400.0);
    assert!(drag
        .press("settings-scrollbar", 240.0, vp, 1200.0, 0.0, true)
        .is_some());
    let moved = drag.drag(340.0).expect("drag produces new scroll offset");
    assert!(moved > 0.0);
    assert!(drag.release(true));

    let slider_bounds = rect(100.0, 200.0, 180.0, 38.0);
    let mid = setting_slider_value_for_x(
        "notification.background_opacity",
        190.0,
        slider_bounds,
        false,
    )
    .expect("slider value computed");
    assert!((mid - 0.5).abs() < 0.06);

    for index in 0..256 {
        if let Some(path) = setting_path(index) {
            for forbidden in [
                "offline_mode",
                "telemetry",
                "external_ip",
                "community_palette",
                "enable_community_templates",
                "setup_wizard",
            ] {
                assert!(!path.contains(forbidden), "unexpected removed path {path}");
            }
        } else if setting_action_title(index).is_none() {
            break;
        }
    }
    assert!(settings_sidebar_extent() > 300.0);
    assert!(
        settings_content_extent(
            &config,
            &SettingsParity::default(),
            &SettingsParityExtras::default(),
            1080,
            918
        ) > 100.0
    );
}

#[test]
fn setup_wizard_parity_exposes_palette_chips_and_file_dialog() {
    let entries = [
        FileEntry {
            name: "lake.png",
            directory: false,
            thumbnail: None,
        },
        FileEntry {
            name: "mountains.jpg",
            directory: false,
            thumbnail: None,
        },
    ];
    let state = SetupWizardParity {
        wallpaper: "/home/user/Pictures/lake.png",
        theme: "dark",
        selected_palette: "Kanagawa",
        file_dialog_open: true,
        directory: "/home/user/Pictures",
        entries: &entries,
        selected_file: Some(0),
        ..SetupWizardParity::default()
    };
    let (scene, hits) = render_setup_wizard_parity(&state, &palette());
    paint(&scene, None);
    hit(&hits, "browse");
    hit(&hits, "palette:Kanagawa");
    hit(&hits, "file:0");
    hit(&hits, "file-dialog:apply");
    hit(&hits, "file-dialog:cancel");
    hit(&hits, "file-dialog:scrim");
    for underlying in ["close", "palette:Kanagawa"] {
        let target = hit(&hits, underlying).rect;
        let blocked = hits
            .iter()
            .rev()
            .find(|h| {
                h.rect.contains(kaze_ui::Point {
                    x: target.x + 4.0,
                    y: target.y + 4.0,
                })
            })
            .map(|h| h.id.as_str());
        assert_eq!(blocked, Some("file-dialog:scrim"));
    }
    for underlying in ["apply", "cancel", "browse", "wallpaper-colors", "mode:dark"] {
        let target = hit(&hits, underlying).rect;
        let top = hits
            .iter()
            .rev()
            .find(|h| {
                h.rect.contains(kaze_ui::Point {
                    x: target.x + 4.0,
                    y: target.y + 4.0,
                })
            })
            .map(|h| h.id.as_str());
        assert_ne!(top, Some(underlying));
    }

    let (plugins_scene, plugins_hits) = render_setup_wizard_parity(
        &SetupWizardParity {
            step: crate::setup_wizard::SetupStep::Plugins,
            file_dialog_open: false,
            ..state
        },
        &palette(),
    );
    paint(&plugins_scene, None);
    hit(&plugins_hits, "apply");
    assert!(plugins_hits
        .iter()
        .all(|h| h.id != "browse" && h.id != "telemetry"));
}

#[test]
fn lockscreen_parity_applies_shake_layout_chip_and_fingerprint_error() {
    let base = LockscreenParity {
        width: 1280,
        height: 720,
        keyboard_layout: Some("US"),
        keyboard_layout_switchable: true,
        fingerprint_status: Some("No match"),
        fingerprint_error: true,
        pam_error: Some("Incorrect password"),
        error_shake_offset: 0.0,
        ..LockscreenParity::default()
    };
    let (_, hits_zero) = render_lockscreen_parity(&base, &palette());
    let pw_zero = hit(&hits_zero, "password").rect.x;
    let chip = hit(&hits_zero, "keyboard-layout").rect;
    assert!(chip.width >= 56.0);
    assert!(lockscreen_can_cycle_layout(2));
    assert!(!lockscreen_can_cycle_layout(1));

    let shaken = LockscreenParity {
        error_shake_offset: 12.0,
        ..base
    };
    let (scene_shaken, hits_shaken) = render_lockscreen_parity(&shaken, &palette());
    let pw_shaken = hit(&hits_shaken, "password").rect.x;
    assert!((pw_shaken - pw_zero - 12.0).abs() < 0.01);
    paint(&scene_shaken, None);
}

#[test]
fn color_picker_rgb_hsl_hex_drag_opacity_preservation_and_eyedropper() {
    use kaze_ui::input::{InputEvent, Modifiers, TextEvent};
    use kaze_ui::Point;

    let pal = palette();
    let mut picker = ColorPickerState::from_color(ColorF::rgba(0.2, 0.4, 0.8, 0.5));
    let (scene, hits) = render_color_picker_state(&picker, &pal);
    paint(&scene, None);
    for id in [
        "eyedropper",
        "hex",
        "rgb-r",
        "rgb-g",
        "rgb-b",
        "hsl-h",
        "hsl-s",
        "hsl-l",
        "saturation-value",
        "hue",
        "opacity",
        "format-toggle",
        "apply",
        "cancel",
    ] {
        hit(&hits, id);
    }

    let eye = hit(&hits, "eyedropper").rect;
    let out = picker.handle_input(
        &InputEvent::Press {
            position: Point {
                x: eye.x + 10.0,
                y: eye.y + 10.0,
            },
            button: 1,
        },
        &pal,
    );
    assert_eq!(out, None);
    let out = picker.handle_input(
        &InputEvent::Release {
            position: Point {
                x: eye.x + 10.0,
                y: eye.y + 10.0,
            },
            button: 1,
        },
        &pal,
    );
    assert_eq!(out, Some(ColorPickerOutcome::Eyedropper));

    let fmt_rect = hit(&hits, "format-toggle").rect;
    let fmt_pt = Point {
        x: fmt_rect.x + 10.0,
        y: fmt_rect.y + 10.0,
    };
    assert_eq!(picker.format, ColorPickerFormat::Hex);
    assert!(picker.formatted_color().starts_with('#'));
    assert_eq!(
        picker.handle_input(
            &InputEvent::Press {
                position: fmt_pt,
                button: 1
            },
            &pal
        ),
        None
    );
    assert!(matches!(
        picker.handle_input(
            &InputEvent::Release {
                position: fmt_pt,
                button: 1
            },
            &pal
        ),
        Some(ColorPickerOutcome::Changed(_))
    ));
    assert_eq!(picker.format, ColorPickerFormat::Rgb);
    assert!(picker.formatted_color().starts_with("rgba("));
    picker.handle_input(
        &InputEvent::Press {
            position: fmt_pt,
            button: 1,
        },
        &pal,
    );
    picker.handle_input(
        &InputEvent::Release {
            position: fmt_pt,
            button: 1,
        },
        &pal,
    );
    assert_eq!(picker.format, ColorPickerFormat::Hsl);
    assert!(picker.formatted_color().starts_with("hsla("));

    let apply_rect = hit(&hits, "apply").rect;
    assert_eq!(
        picker.handle_input(
            &InputEvent::Press {
                position: Point {
                    x: apply_rect.x + 10.0,
                    y: apply_rect.y + 10.0,
                },
                button: 1,
            },
            &pal,
        ),
        None
    );
    assert_eq!(
        picker.handle_input(
            &InputEvent::Release {
                position: Point { x: 5.0, y: 5.0 },
                button: 1,
            },
            &pal,
        ),
        None
    );

    picker.apply_eyedropper_sample(ColorF::rgba(1.0, 0.0, 0.0, 1.0), true);
    assert!((picker.alpha - 0.5).abs() < 0.01);

    let hex_rect = hit(&hits, "hex").rect;
    picker.handle_input(
        &InputEvent::Press {
            position: Point {
                x: hex_rect.x + 10.0,
                y: hex_rect.y + 10.0,
            },
            button: 1,
        },
        &pal,
    );
    picker.handle_input(
        &InputEvent::KeyPress {
            key: "u".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
        &pal,
    );
    picker.handle_input(
        &InputEvent::TextInput(TextEvent::Commit("#00FF80".into())),
        &pal,
    );
    assert!((picker.alpha - 0.5).abs() < 0.01);
    let c = picker.current_color();
    assert!(c.g > 0.95 && c.r < 0.05);

    let sv = hit(&hits, "saturation-value").rect;
    picker.handle_input(
        &InputEvent::Press {
            position: Point {
                x: sv.x + sv.width * 0.25,
                y: sv.y + sv.height * 0.25,
            },
            button: 1,
        },
        &pal,
    );
    picker.handle_input(
        &InputEvent::Move(Point {
            x: sv.x + sv.width * 0.75,
            y: sv.y + sv.height * 0.1,
        }),
        &pal,
    );
    assert!((picker.saturation - 0.75).abs() < 0.02);
    assert!((picker.value - 0.9).abs() < 0.02);
    assert!((picker.alpha - 0.5).abs() < 0.01);
    picker.handle_input(&InputEvent::Leave, &pal);
    assert_eq!(picker.dragging, None);

    let op = hit(&hits, "opacity").rect;
    picker.handle_input(
        &InputEvent::Press {
            position: Point {
                x: op.x + op.width * 0.8,
                y: op.y + op.height * 0.5,
            },
            button: 1,
        },
        &pal,
    );
    assert!((picker.alpha - 0.8).abs() < 0.03);
    picker.handle_input(
        &InputEvent::Release {
            position: Point {
                x: op.x + op.width * 0.8,
                y: op.y + op.height * 0.5,
            },
            button: 1,
        },
        &pal,
    );

    let hsl_h = hit(&hits, "hsl-h").rect;
    picker.handle_input(
        &InputEvent::Press {
            position: Point {
                x: hsl_h.x + 8.0,
                y: hsl_h.y + 8.0,
            },
            button: 1,
        },
        &pal,
    );
    picker.handle_input(
        &InputEvent::KeyPress {
            key: "u".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
        &pal,
    );
    picker.handle_input(
        &InputEvent::TextInput(TextEvent::Commit("240".into())),
        &pal,
    );
    let hsl_after = picker.current_color();
    assert!(hsl_after.b >= hsl_after.r && (hsl_after.a - 0.8).abs() < 0.03);

    let rgb_r = hit(&hits, "rgb-r").rect;
    picker.handle_input(
        &InputEvent::Press {
            position: Point {
                x: rgb_r.x + 8.0,
                y: rgb_r.y + 8.0,
            },
            button: 1,
        },
        &pal,
    );
    picker.handle_input(
        &InputEvent::KeyPress {
            key: "u".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
        &pal,
    );
    picker.handle_input(
        &InputEvent::TextInput(TextEvent::Commit("255".into())),
        &pal,
    );
    let rgb_after = picker.current_color();
    assert!(rgb_after.r > 0.95 && (rgb_after.a - 0.8).abs() < 0.03);
}
