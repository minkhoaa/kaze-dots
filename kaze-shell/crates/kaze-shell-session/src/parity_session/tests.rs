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
        assert_eq!(
            model.entries[i].shortcut.as_ref().map(ToString::to_string),
            Some((i + 1).to_string())
        );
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
        SETTINGS_TABS.len()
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
fn polkit_multiline_copy_stays_clear_of_the_prompt_and_actions() {
    use kaze_render::{PaintScene, SoftwareRenderer};

    let palette = palette();
    let renderer = SoftwareRenderer::new(1.25);
    for font_scale in [1.0, 1.5, 2.0, 2.5] {
        for m3 in [false, true] {
            let state = PolkitParity {
                theme: ControlTheme {
                    font_scale,
                    corner_radius_scale: if m3 { 1.25 } else { 1.0 },
                    card_borders: !m3,
                    button_borders: !m3,
                    popup_borders: !m3,
                    ..ControlTheme::default()
                },
                message: "First\nSecond\nThird\nFourth\nFifth\nSixth",
                prompt: "Sample\nprompt",
                supplementary: Some("One\nTwo\nThree\nFour"),
                ..PolkitParity::default()
            };
            let (scene, hits) = render_polkit_parity(&state, &palette);
            let paint = scene.paint_scene.as_ref().expect("polkit paint scene");
            let rows =
                |text: &str| {
                    let op = paint.ops.iter().find(|op| {
                    matches!(op, PaintOp::Text { payload, .. } if payload.text == text)
                }).expect("full multiline label");
                    let layer = Scene::from_paint_scene(PaintScene {
                        ops: vec![op.clone()],
                        ..paint.clone()
                    });
                    let raster = renderer.render(&layer, None).expect("text mask");
                    let mut ink = raster
                        .data()
                        .chunks_exact(raster.width() as usize * 4)
                        .enumerate()
                        .filter(|(_, row)| row.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0))
                        .map(|(y, _)| y);
                    let top = ink.next().expect("visible text");
                    (top, ink.next_back().unwrap_or(top))
                };
            let message = rows(state.message);
            let prompt = rows(state.prompt);
            let detail = rows(state.supplementary.expect("help text"));
            let field = hit(&hits, "password").rect;
            let cancel = hit(&hits, "cancel").rect;
            assert!(
                message.1 < prompt.0,
                "{message:?} vs {prompt:?} at {font_scale}"
            );
            assert!((prompt.1 as f32) < field.y * 1.25);
            assert!((field.y + field.height) * 1.25 <= detail.0 as f32);
            assert!((detail.1 as f32) < cancel.y * 1.25);
            assert!(cancel.y + cancel.height <= scene.height as f32);
        }
    }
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
    let (auth_scene, _) = render_polkit_parity(
        &PolkitParity {
            authenticating: true,
            ..state
        },
        &palette(),
    );
    let auth_paint = auth_scene.paint_scene.as_ref().expect("auth paint scene");
    assert!(auth_paint.ops.iter().any(
        |op| matches!(op, PaintOp::Text { payload, .. } if payload.text == "Authenticating...")
    ));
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
                query: FilePickerQuery::Plain(""),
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
            for forbidden in ["offline_mode", "telemetry", "external_ip", "setup_wizard"] {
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
fn setup_wizard_mode_labels_fit_accessibility_scale() {
    for font_scale in [1.0, 1.5, 2.0, 2.5] {
        let mut config = Config::default();
        config.accessibility.font_scale = font_scale;
        let state = SetupWizardParity {
            control_theme: control_theme_from_config(&config),
            ..SetupWizardParity::default()
        };
        let (scene, hits) = render_setup_wizard_parity(&state, &palette());
        let paint = scene.paint_scene.expect("wizard paint");
        let palette_y = hits
            .iter()
            .find(|h| h.id == "palette:Ayu")
            .map(|h| h.rect.y)
            .unwrap_or_else(|| {
                let scroll = SetupWizardParity {
                    body_scroll: f32::MAX,
                    ..state
                };
                let ((_, end_hits), body) =
                    render_setup_wizard_measured(&scroll, &palette(), scroll.control_theme);
                hit(&end_hits, "palette:Ayu").rect.y + body.offset
            });
        let mut right = 0.0;
        for (id, name) in [
            ("mode:dark", "Dark"),
            ("mode:light", "Light"),
            ("mode:auto", "Auto"),
        ] {
            let slot = hit(&hits, id).rect;
            assert!(slot.x >= right && slot.y + slot.height < palette_y);
            right = slot.x + slot.width;
            assert!(paint.ops.iter().any(|op| matches!(
                op, PaintOp::Text { payload, rect, .. }
                    if payload.text == name && rect.x >= slot.x && rect.x + rect.width <= right
                        && rect.y >= slot.y && rect.y + rect.height <= slot.y + slot.height
            )));
        }
    }
}

#[test]
fn setup_wizard_footer_keeps_action_labels_at_accessibility_scale() {
    for font_scale in [1.0, 1.5, 2.0, 2.5] {
        let mut config = Config::default();
        config.accessibility.font_scale = font_scale;
        let state = SetupWizardParity {
            control_theme: control_theme_from_config(&config),
            use_wallpaper_colors: true,
            ..SetupWizardParity::default()
        };
        let (scene, hits) = render_setup_wizard_parity(&state, &palette());
        let paint = scene.paint_scene.expect("wizard paint");
        let cancel = hit(&hits, "cancel").rect;
        let apply = hit(&hits, "apply").rect;
        assert_eq!(cancel.x + cancel.width + 8.0, apply.x);
        assert_eq!(cancel.y, apply.y);
        assert!(hits
            .iter()
            .filter(|item| item.id.starts_with("scheme:"))
            .all(|item| item.rect.y + item.rect.height < cancel.y));
        for (slot, name) in [(cancel, "Cancel"), (apply, "Finish")] {
            assert!(paint.ops.iter().any(|op| matches!(
                op, PaintOp::Text { payload, rect, .. }
                    if payload.text == name && rect.x >= slot.x
                        && rect.x + rect.width <= slot.x + slot.width
                        && rect.y >= slot.y && rect.y + rect.height <= slot.y + slot.height
            )));
        }
    }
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
fn color_picker_hue_drag_keeps_the_indicator_at_each_red_endpoint() {
    use kaze_ui::{input::InputEvent, Point};

    let pal = palette();
    let mut picker = ColorPickerState::from_color(ColorF::rgba(0.0, 1.0, 1.0, 0.5));
    let (_, hits) = render_color_picker_state(&picker, &pal);
    let bar = hit(&hits, "hue").rect;
    let position = |t: f32| Point {
        x: bar.x + t * bar.width,
        y: bar.y + bar.height * 0.5,
    };
    picker.handle_input(
        &InputEvent::Press {
            position: position(0.5),
            button: 1,
        },
        &pal,
    );
    for t in [1.0_f32, 1.02, 0.99, 0.0, -0.02, 0.01] {
        picker.handle_input(&InputEvent::Move(position(t)), &pal);
        let expected = t.clamp(0.0, 1.0);
        assert!((picker.hue - expected).abs() < 0.0001);
        if expected == 0.0 || expected == 1.0 {
            assert_eq!(picker.current_color(), ColorF::rgba(1.0, 0.0, 0.0, 0.5));
        }
        let (scene, _) = render_color_picker_state(&picker, &pal);
        let Some(paint) = scene.paint_scene else {
            panic!("missing color picker paint scene");
        };
        assert!(paint.ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect: r, style, .. }
                    if style.border_width > 0.0 && r.y < bar.y && r.bottom() > bar.y + bar.height
                        && r.width < bar.width
                        && (r.x - bar.x - expected * (bar.width - r.width)).abs() < 0.01
            )
        }));
    }
}

#[test]
fn color_picker_hue_ramp_matches_pointer_at_fractional_midpoint() {
    use kaze_ui::{input::InputEvent, Point};

    let pal = palette();
    let mut picker = ColorPickerState::from_color(ColorF::rgba(1.0, 0.0, 0.0, 1.0));
    let (scene, hits) = render_color_picker_state(&picker, &pal);
    let bar = hit(&hits, "hue").rect;
    let midpoint = Point {
        x: bar.x + bar.width * 0.5,
        y: bar.y + bar.height * 0.5,
    };
    let scale = 1.25;
    let Ok(pixels) = kaze_render::SoftwareRenderer::new(scale).render(&scene, None) else {
        panic!("failed to render color picker");
    };
    picker.handle_input(
        &InputEvent::Press {
            position: midpoint,
            button: 1,
        },
        &pal,
    );
    assert_eq!(picker.current_color(), ColorF::rgba(0.0, 1.0, 1.0, 1.0));
    for y in (bar.y * scale) as u32..((bar.y + bar.height) * scale) as u32 {
        let Some(rgb) = pixels.pixel((midpoint.x * scale) as u32, y) else {
            panic!("hue ramp outside color picker");
        };
        assert_eq!([rgb.red(), rgb.green(), rgb.blue()], [0, 255, 255]);
    }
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
                x: hex_rect.x + hex_rect.width - 2.0,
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
                x: hsl_h.x + hsl_h.width - 2.0,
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
                x: rgb_r.x + rgb_r.width - 2.0,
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

fn caelestia_config() -> Config {
    let mut config = Config::default();
    config.shell.corner_radius_scale = 1.45;
    config.shell.button_borders = false;
    config.shell.card_borders = false;
    config.shell.input_borders = false;
    config.shell.popup_borders = false;
    config.shell.panel.borders = false;
    config.shell.session.grid = true;
    config.shell.session.grid_columns = 5;
    config
}

fn sharp_config() -> Config {
    let mut config = Config::default();
    config.shell.corner_radius_scale = 0.0;
    config.shell.button_borders = true;
    config.shell.card_borders = true;
    config.shell.input_borders = true;
    config.shell.popup_borders = true;
    config.shell.panel.borders = true;
    config
}

fn caelestia_palette() -> Palette {
    Palette {
        primary: RgbaColor::rgb_hex(0xd0bcff),
        on_primary: RgbaColor::rgb_hex(0x381e72),
        primary_container: RgbaColor::rgb_hex(0x4f378b),
        on_primary_container: RgbaColor::rgb_hex(0xeaddff),
        secondary: RgbaColor::rgb_hex(0xccc2dc),
        on_secondary: RgbaColor::rgb_hex(0x332d41),
        secondary_container: RgbaColor::rgb_hex(0x4a4458),
        on_secondary_container: RgbaColor::rgb_hex(0xe8def8),
        tertiary: RgbaColor::rgb_hex(0xefb8c8),
        on_tertiary: RgbaColor::rgb_hex(0x492532),
        error: RgbaColor::rgb_hex(0xf2b8b5),
        on_error: RgbaColor::rgb_hex(0x601410),
        error_container: RgbaColor::rgb_hex(0x8c1d18),
        on_error_container: RgbaColor::rgb_hex(0xf9dedc),
        surface: RgbaColor::rgb_hex(0x141218),
        on_surface: RgbaColor::rgb_hex(0xe6e0e9),
        surface_container_low: RgbaColor::rgb_hex(0x1d1b20),
        surface_container: RgbaColor::rgb_hex(0x211f26),
        surface_container_high: RgbaColor::rgb_hex(0x2b2930),
        surface_container_highest: RgbaColor::rgb_hex(0x36343b),
        on_surface_variant: RgbaColor::rgb_hex(0xcac4d0),
        outline_variant: RgbaColor::rgb_hex(0x49454f),
        ..Palette::dark_default()
    }
}

fn caelestia_light_palette() -> Palette {
    Palette {
        primary: RgbaColor::rgb_hex(0x6750a4),
        on_primary: RgbaColor::rgb_hex(0xffffff),
        primary_container: RgbaColor::rgb_hex(0xeaddff),
        on_primary_container: RgbaColor::rgb_hex(0x21005d),
        secondary: RgbaColor::rgb_hex(0x625b71),
        on_secondary: RgbaColor::rgb_hex(0xffffff),
        secondary_container: RgbaColor::rgb_hex(0xe8def8),
        on_secondary_container: RgbaColor::rgb_hex(0x1d192b),
        tertiary: RgbaColor::rgb_hex(0x7d5260),
        on_tertiary: RgbaColor::rgb_hex(0xffffff),
        error: RgbaColor::rgb_hex(0xb3261e),
        on_error: RgbaColor::rgb_hex(0xffffff),
        error_container: RgbaColor::rgb_hex(0xf9dedc),
        on_error_container: RgbaColor::rgb_hex(0x410e0b),
        surface: RgbaColor::rgb_hex(0xfef7ff),
        on_surface: RgbaColor::rgb_hex(0x1d1b20),
        surface_container_low: RgbaColor::rgb_hex(0xf7f2fa),
        surface_container: RgbaColor::rgb_hex(0xf3edf7),
        surface_container_high: RgbaColor::rgb_hex(0xece6f0),
        surface_container_highest: RgbaColor::rgb_hex(0xe6e0e9),
        on_surface_variant: RgbaColor::rgb_hex(0x49454f),
        outline_variant: RgbaColor::rgb_hex(0xcac4d0),
        ..Palette::light_default()
    }
}

#[test]
fn caelestia_session_drawer_uses_expressive_medallions_shape_morph_and_zero_borders() {
    let pal = caelestia_palette();
    let cfg = caelestia_config();
    let model = SessionParity {
        hovered: Some(1),
        selected: Some(2),
        confirming: Some(Countdown {
            entry: 4,
            remaining_seconds: 2.0,
            duration_seconds: 5.0,
        }),
        ..SessionParity::from_config(&cfg)
    };
    let (scene, hits) = render_session_parity(&model, &pal);
    paint(&scene, Some("caelestia_session.png"));
    for i in 0..model.entries.len() {
        let h = hit(&hits, &format!("action:{i}"));
        assert!(h.rect.width >= 120.0 && h.rect.height >= 120.0);
    }
    hit(&hits, "confirm-cancel");
    let Some(paint_scene) = scene.paint_scene.as_ref() else {
        panic!("missing paint scene");
    };
    assert!(paint_scene.ops.iter().all(|op| {
        if let PaintOp::Rect { style, .. } = op {
            style.border_width == 0.0
                && style.radii.tl.is_finite()
                && style.radii.tr.is_finite()
                && style.radii.br.is_finite()
                && style.radii.bl.is_finite()
        } else {
            true
        }
    }));
    let rings = paint_scene
        .ops
        .iter()
        .filter(|op| matches!(op, PaintOp::Ring { .. }))
        .count();
    assert_eq!(rings, 1);
    let rect_radius_for = |target: Rect| -> f32 {
        paint_scene
            .ops
            .iter()
            .find_map(|op| match op {
                PaintOp::Rect { rect: r, style, .. }
                    if (r.x - target.x).abs() < 0.5
                        && (r.y - target.y).abs() < 0.5
                        && (r.width - target.width).abs() < 0.5
                        && (r.height - target.height).abs() < 0.5 =>
                {
                    Some(style.radii.tl)
                }
                _ => None,
            })
            .unwrap_or(-1.0)
    };
    let rest_r = rect_radius_for(hit(&hits, "action:0").rect);
    let hovered_r = rect_radius_for(hit(&hits, "action:1").rect);
    let confirming_r = rect_radius_for(hit(&hits, "action:4").rect);
    assert!(rest_r >= 24.0);
    assert!(hovered_r > rest_r);
    assert!(confirming_r > 0.0 && confirming_r < rest_r);
    assert!(paint_scene.ops.iter().any(|op| {
        matches!(
            op,
            PaintOp::Rect { rect: r, style, .. }
                if (r.width - 54.0).abs() < 0.5
                    && (r.height - 54.0).abs() < 0.5
                    && (style.radii.tl - 27.0).abs() < 0.5
        )
    }));

    let vertical = SessionParity {
        grid_columns: 1,
        ..SessionParity::from_config(&cfg)
    };
    let (v_scene, v_hits) = render_session_parity(&vertical, &pal);
    paint(&v_scene, None);
    assert!(v_scene.height > v_scene.width);
    assert_eq!(v_hits.len(), vertical.entries.len());

    let empty = SessionParity {
        entries: Vec::new(),
        ..SessionParity::from_config(&cfg)
    };
    let (empty_scene, empty_hits) = render_session_parity(&empty, &pal);
    paint(&empty_scene, None);
    assert!(empty_hits.is_empty());

    let nan_theme = SessionParity {
        theme: kaze_ui::kit_controls::ControlTheme {
            corner_radius_scale: f32::NAN,
            ..control_theme_from_config(&cfg)
        },
        ..SessionParity::from_config(&cfg)
    };
    let (nan_scene, _) = render_session_parity(&nan_theme, &pal);
    paint(&nan_scene, None);

    let sharp = SessionParity::from_config(&sharp_config());
    let (sharp_scene, _) = render_session_parity(&sharp, &palette());
    paint(&sharp_scene, None);
    let Some(sharp_paint) = sharp_scene.paint_scene.as_ref() else {
        panic!("missing sharp paint scene");
    };
    assert!(sharp_paint.ops.iter().all(|op| {
        if let PaintOp::Rect { style, .. } = op {
            style.radii.tl == 0.0
                && style.radii.tr == 0.0
                && style.radii.br == 0.0
                && style.radii.bl == 0.0
        } else {
            true
        }
    }));
    assert!(sharp_paint
        .ops
        .iter()
        .any(|op| { matches!(op, PaintOp::Rect { style, .. } if style.border_width >= 1.0) }));
}

#[test]
fn caelestia_lockscreen_renders_expressive_clock_password_pill_media_and_power_pills() {
    let pal = caelestia_palette();
    let theme = control_theme_from_config(&caelestia_config());
    let tex = match kaze_render::core::Texture::new(1, 1, vec![45, 50, 75, 255]) {
        Some(tex) => tex,
        None => panic!("invalid fixture texture"),
    };
    let state = LockscreenParity {
        width: 1280,
        height: 720,
        wallpaper: Some(&tex),
        clock: "09:42",
        date: "Wednesday, December 9",
        password_chars: 6,
        caps_lock: true,
        pam_error: Some("Incorrect password"),
        fingerprint_status: Some("Touch sensor"),
        media_title: Some("Ambient Loops"),
        media_playing: true,
        keyboard_layout: Some("US"),
        keyboard_layout_switchable: true,
        theme,
        ..LockscreenParity::default()
    };
    let (scene, hits) = render_lockscreen_parity(&state, &pal);
    paint(&scene, Some("caelestia_lockscreen.png"));
    let Some(paint_scene) = scene.paint_scene.as_ref() else {
        panic!("missing paint scene");
    };
    assert!(matches!(paint_scene.ops[2], PaintOp::BlurRegion { .. }));
    for id in [
        "password",
        "reveal",
        "unlock",
        "media:prev",
        "media:toggle",
        "media:next",
        "session:0",
        "session:1",
        "session:2",
        "keyboard-layout",
    ] {
        hit(&hits, id);
    }
    assert!(paint_scene
        .ops
        .iter()
        .any(|op| { matches!(op, PaintOp::Text { payload, .. } if payload.text == "09") }));
    assert!(paint_scene
        .ops
        .iter()
        .any(|op| { matches!(op, PaintOp::Text { payload, .. } if payload.text == "42") }));
    assert!(paint_scene.ops.iter().any(|op| {
        matches!(op, PaintOp::Text { payload, .. } if payload.text == "WEDNESDAY, DECEMBER 9")
    }));
    assert!(paint_scene.ops.iter().any(|op| {
        matches!(
            op,
            PaintOp::Rect { rect: r, style, .. }
                if (r.height - 48.0).abs() < 0.5 && (style.radii.tl - 24.0).abs() < 0.5
        )
    }));

    let pw_zero = hit(&hits, "password").rect.x;
    let (_, shaken_hits) = render_lockscreen_parity(
        &LockscreenParity {
            error_shake_offset: 12.0,
            ..state.clone()
        },
        &pal,
    );
    let pw_shaken = hit(&shaken_hits, "password").rect.x;
    assert!((pw_shaken - pw_zero - 12.0).abs() < 0.01);

    let (auth_scene, auth_hits) = render_lockscreen_parity(
        &LockscreenParity {
            authenticating: true,
            now_ms: 400,
            ..state.clone()
        },
        &pal,
    );
    paint(&auth_scene, None);
    assert!(auth_hits.iter().all(|h| h.id != "unlock"));
    let Some(auth_paint) = auth_scene.paint_scene.as_ref() else {
        panic!("missing auth paint scene");
    };
    assert!(auth_paint
        .ops
        .iter()
        .any(|op| matches!(op, PaintOp::Spinner { .. })));

    let (tiny_scene, _) = render_lockscreen_parity(
        &LockscreenParity {
            width: 360,
            height: 280,
            compact: true,
            ..state
        },
        &pal,
    );
    paint(&tiny_scene, None);

    let sharp_theme = control_theme_from_config(&sharp_config());
    let (sharp_scene, _) = render_lockscreen_parity(
        &LockscreenParity {
            width: 800,
            height: 600,
            theme: sharp_theme,
            ..LockscreenParity::default()
        },
        &palette(),
    );
    paint(&sharp_scene, None);
    let Some(sharp_paint) = sharp_scene.paint_scene.as_ref() else {
        panic!("missing sharp lock paint scene");
    };
    assert!(sharp_paint.ops.iter().any(|op| {
        matches!(
            op,
            PaintOp::Rect { rect: r, style, .. }
                if r.width >= 300.0 && r.width < 790.0 && style.radii.tl == 0.0 && style.border_width >= 1.0
        )
    }));
}

#[test]
fn caelestia_polkit_greeter_dialogs_and_settings_use_borderless_m3_and_preserve_sharp_presets() {
    let pal = caelestia_palette();
    let cfg = caelestia_config();
    let m3_theme = control_theme_from_config(&cfg);
    let sharp_theme = control_theme_from_config(&sharp_config());

    let polkit_empty = PolkitParity {
        identity: Some("khoa"),
        identity_switchable: true,
        supplementary: Some("Authentication failed"),
        error: true,
        theme: m3_theme,
        ..PolkitParity::default()
    };
    let (pk_scene, pk_hits) = render_polkit_parity(&polkit_empty, &pal);
    paint(&pk_scene, Some("caelestia_polkit.png"));
    hit(&pk_hits, "password");
    hit(&pk_hits, "cancel");
    hit(&pk_hits, "identity");
    assert!(pk_hits.iter().all(|h| h.id != "authenticate"));
    let Some(pk_paint) = pk_scene.paint_scene.as_ref() else {
        panic!("missing polkit paint scene");
    };
    assert!(pk_paint.ops.iter().any(|op| {
        matches!(
            op,
            PaintOp::Rect { rect: r, style, .. }
                if r.width >= 470.0 && style.radii.tl >= 24.0 && style.border_width == 0.0
        )
    }));
    let (pk_ready_scene, pk_ready_hits) = render_polkit_parity(
        &PolkitParity {
            password_chars: 6,
            ..polkit_empty
        },
        &pal,
    );
    paint(&pk_ready_scene, None);
    hit(&pk_ready_hits, "authenticate");

    let (pk_sharp, _) = render_polkit_parity(
        &PolkitParity {
            theme: sharp_theme,
            ..PolkitParity::default()
        },
        &palette(),
    );
    paint(&pk_sharp, None);
    let Some(pk_sharp_paint) = pk_sharp.paint_scene.as_ref() else {
        panic!("missing sharp polkit paint scene");
    };
    assert!(pk_sharp_paint.ops.iter().any(|op| {
        matches!(
            op,
            PaintOp::Rect { rect: r, style, .. }
                if r.width >= 470.0 && style.radii.tl == 0.0 && style.border_width >= 1.0
        )
    }));

    let greeter = GreeterParity {
        width: 1280,
        height: 720,
        clock: "14:05",
        status_error: Some("Try again"),
        ..GreeterParity::default()
    };
    let (gr_scene, gr_hits) = render_greeter_parity_with_theme(&greeter, &pal, m3_theme);
    paint(&gr_scene, Some("caelestia_greeter.png"));
    for id in [
        "user:prev",
        "user:next",
        "session:prev",
        "session:next",
        "password",
        "submit",
        "power:suspend",
        "power:reboot",
        "power:poweroff",
    ] {
        hit(&gr_hits, id);
    }

    let files = [FileEntry {
        name: "caelestia.png",
        directory: false,
        thumbnail: None,
    }];
    let dialogs = [
        DialogParity::File {
            directory: "/home/khoa/Pictures",
            entries: &files,
            mode: FilePickerMode::Open,
            query: FilePickerQuery::Plain(""),
            selected: Some(0),
            grid: true,
            show_hidden: false,
            name: "",
            scroll: 0.0,
        },
        DialogParity::ColorPicker {
            color: ColorF::rgba(0.81, 0.74, 1.0, 1.0),
            hue: 0.72,
            saturation: 0.26,
            value: 1.0,
        },
        DialogParity::GlyphPicker {
            glyphs: &["lock", "user", "power"],
            query: "",
            selected: Some(1),
            scroll: 0.0,
        },
        DialogParity::SetupWizard {
            wallpaper: "",
            theme: "dark",
            use_wallpaper_colors: false,
            selected_palette: "Kanagawa",
        },
    ];
    for dialog in &dialogs {
        let (d_scene, d_hits) = render_dialog_parity_with_theme(dialog, &pal, m3_theme);
        paint(&d_scene, None);
        hit(&d_hits, "apply");
        hit(&d_hits, "cancel");
        hit(&d_hits, "close");
        let Some(d_paint) = d_scene.paint_scene.as_ref() else {
            panic!("missing dialog paint scene");
        };
        assert!(d_paint.ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect: r, style, .. }
                    if r.width >= 350.0 && style.radii.tl >= 24.0 && style.border_width == 0.0
            )
        }));
        let (s_scene, _) = render_dialog_parity_with_theme(dialog, &palette(), sharp_theme);
        paint(&s_scene, None);
    }

    let mut picker = ColorPickerState::from_color(ColorF::rgba(0.81, 0.74, 1.0, 0.9));
    picker.theme = m3_theme;
    let (cp_scene, cp_hits) = render_color_picker_state(&picker, &pal);
    paint(&cp_scene, None);
    hit(&cp_hits, "apply");
    hit(&cp_hits, "format-toggle");

    let wizard = SetupWizardParity {
        entries: &files,
        file_dialog_open: true,
        selected_file: Some(0),
        control_theme: m3_theme,
        ..SetupWizardParity::default()
    };
    let (wz_scene, wz_hits) = render_setup_wizard_parity(&wizard, &pal);
    paint(&wz_scene, None);
    hit(&wz_hits, "file-dialog:scrim");
    hit(&wz_hits, "file-dialog:apply");

    let (st_scene, st_hits) = render_settings_parity_with_extras(
        &cfg,
        &SettingsParity::default(),
        &SettingsParityExtras {
            menu_open: true,
            ..SettingsParityExtras::default()
        },
        &pal,
        1080,
        918,
    );
    paint(&st_scene, Some("caelestia_settings.png"));
    hit(&st_hits, "menu:export-config");
    let Some(st_paint) = st_scene.paint_scene.as_ref() else {
        panic!("missing settings paint scene");
    };
    assert!(st_paint.ops.iter().any(|op| {
        matches!(
            op,
            PaintOp::Rect { rect: r, style, .. }
                if (r.width - 1080.0).abs() < 0.5
                    && (r.height - 918.0).abs() < 0.5
                    && style.radii.tl >= 20.0
                    && style.border_width == 0.0
        )
    }));
    for subview in [
        SettingsSubview::PaletteInspector,
        SettingsSubview::Hooks,
        SettingsSubview::Plugins,
        SettingsSubview::WidgetInspector("clock"),
    ] {
        let (sv_scene, sv_hits) = render_settings_parity_with_extras(
            &cfg,
            &SettingsParity::default(),
            &SettingsParityExtras {
                subview,
                ..SettingsParityExtras::default()
            },
            &pal,
            1080,
            918,
        );
        paint(&sv_scene, None);
        assert!(!sv_hits.is_empty());
    }
}

#[test]
fn caelestia_fixes_disabled_contrast_borderless_inputs_confirming_rings_and_light_mode() {
    use kaze_config::config_types::WidgetConfig;
    use kaze_config::widget_setting_value::WidgetSettingValue;
    use kaze_render::core::styles::FillStyle;
    use kaze_ui::kit_controls::ButtonVariant;

    let dark = caelestia_palette();
    let light = caelestia_light_palette();
    let cfg = caelestia_config();
    let m3_theme = control_theme_from_config(&cfg);

    for (variant, expected_tile, expected_ring) in [
        (ButtonVariant::Primary, dark.primary, dark.on_primary),
        (ButtonVariant::Secondary, dark.secondary, dark.on_secondary),
        (ButtonVariant::Danger, dark.error, dark.on_error),
    ] {
        let mut model = SessionParity::from_config(&cfg);
        model.entries[0].variant = variant;
        model.confirming = Some(Countdown {
            entry: 0,
            remaining_seconds: 3.0,
            duration_seconds: 5.0,
        });
        let (scene, hits) = render_session_parity(&model, &dark);
        paint(&scene, None);
        let tile = hit(&hits, "action:0").rect;
        let Some(ps) = scene.paint_scene.as_ref() else {
            panic!("missing session paint scene");
        };
        let expected_tile_f = ColorF::rgba(
            expected_tile.r,
            expected_tile.g,
            expected_tile.b,
            expected_tile.a,
        );
        let expected_ring_f = ColorF::rgba(
            expected_ring.r,
            expected_ring.g,
            expected_ring.b,
            expected_ring.a,
        );
        assert!(ps.ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Ring { style, .. }
                    if (style.fill_color.r - expected_ring_f.r).abs() < 0.02
                        && (style.fill_color.g - expected_ring_f.g).abs() < 0.02
                        && (style.fill_color.b - expected_ring_f.b).abs() < 0.02
                        && ((style.fill_color.r - expected_tile_f.r).abs() > 0.1
                            || (style.fill_color.g - expected_tile_f.g).abs() > 0.1
                            || (style.fill_color.b - expected_tile_f.b).abs() > 0.1)
            )
        }));
        assert!(!ps.ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect: r, .. }
                    if r.x >= tile.x
                        && r.x + r.width <= tile.x + tile.width
                        && (r.width - 54.0).abs() < 0.5
                        && (r.height - 54.0).abs() < 0.5
            )
        }));
    }

    let lock_clean = LockscreenParity {
        width: 480,
        height: 640,
        compact: true,
        clock: "09:42",
        date: "Wednesday, December 9",
        password_focused: true,
        password_chars: 0,
        keyboard_layout: Some("English (US)"),
        keyboard_layout_switchable: true,
        media_title: Some("Ambient Loops"),
        media_playing: false,
        theme: m3_theme,
        ..LockscreenParity::default()
    };
    let (lock_scene, lock_hits) = render_lockscreen_parity(&lock_clean, &light);
    paint(&lock_scene, Some("caelestia_lockscreen_light.png"));
    let Some(lock_ps) = lock_scene.paint_scene.as_ref() else {
        panic!("missing light lock paint scene");
    };
    assert!(matches!(
        &lock_ps.ops[0],
        PaintOp::Rect { style, .. }
            if matches!(style.fill, FillStyle::Solid(c) if c.r > 0.8 && c.g > 0.8 && c.b > 0.8)
    ));
    assert!(lock_ps.ops.iter().all(|op| {
        if let PaintOp::Rect { rect: r, style, .. } = op {
            if (r.height - 48.0).abs() < 0.5 {
                return style.border_width == 0.0;
            }
        }
        true
    }));
    let chip_rect = hit(&lock_hits, "keyboard-layout").rect;
    let clock_hour_y = lock_ps
        .ops
        .iter()
        .find_map(|op| match op {
            PaintOp::Text {
                rect: r, payload, ..
            } if payload.text == "09" => Some(r.y),
            _ => None,
        })
        .unwrap_or(0.0);
    assert!(clock_hour_y >= chip_rect.y + chip_rect.height - 2.0);

    let pk_narrow = PolkitParity {
        viewport: Some((380, 400)),
        identity: Some("administrator"),
        identity_switchable: true,
        authenticating: true,
        password_chars: 0,
        now_ms: 350,
        theme: m3_theme,
        ..PolkitParity::default()
    };
    let (pk_scene, pk_hits) = render_polkit_parity(&pk_narrow, &light);
    paint(&pk_scene, Some("caelestia_polkit_light.png"));
    let Some(pk_ps) = pk_scene.paint_scene.as_ref() else {
        panic!("missing narrow polkit paint scene");
    };
    assert!(pk_ps
        .ops
        .iter()
        .any(|op| matches!(op, PaintOp::Spinner { .. })));
    assert!(pk_ps.ops.iter().all(|op| {
        if let PaintOp::Rect { rect: r, style, .. } = op {
            if (r.height - 44.0).abs() < 0.5 {
                return style.border_width == 0.0;
            }
        }
        true
    }));
    let pk_cancel = hit(&pk_hits, "cancel").rect;
    let pk_switchable = PolkitParity {
        authenticating: false,
        ..pk_narrow
    };
    let (_, pk_sw_hits) = render_polkit_parity(&pk_switchable, &light);
    let pk_id = hit(&pk_sw_hits, "identity").rect;
    assert!(pk_id.x + pk_id.width <= pk_cancel.x);

    let gr_narrow = GreeterParity {
        width: 300,
        height: 320,
        clock: "14:05",
        ..GreeterParity::default()
    };
    let (gr_scene, gr_hits) = render_greeter_parity_with_theme(&gr_narrow, &light, m3_theme);
    paint(&gr_scene, None);
    for h in &gr_hits {
        assert!(h.rect.x >= 0.0 && h.rect.x + h.rect.width <= 300.5);
        assert!(h.rect.y >= 0.0 && h.rect.y + h.rect.height <= 320.5);
    }

    let (gr_light_scene, _) = render_greeter_parity_with_theme(
        &GreeterParity {
            width: 1280,
            height: 720,
            clock: "14:05",
            ..GreeterParity::default()
        },
        &light,
        m3_theme,
    );
    paint(&gr_light_scene, Some("caelestia_greeter_light.png"));

    let session_light = SessionParity {
        hovered: Some(1),
        selected: Some(2),
        confirming: Some(Countdown {
            entry: 4,
            remaining_seconds: 2.0,
            duration_seconds: 5.0,
        }),
        ..SessionParity::from_config(&cfg)
    };
    let (sl_scene, _) = render_session_parity(&session_light, &light);
    paint(&sl_scene, Some("caelestia_session_light.png"));

    let mut nan_cfg = cfg.clone();
    nan_cfg.shell.corner_radius_scale = f32::NAN;
    let (nan_st_scene, _) = render_settings_parity(&nan_cfg, &SettingsParity::default(), &dark);
    paint(&nan_st_scene, None);
    let Some(nan_st_ps) = nan_st_scene.paint_scene.as_ref() else {
        panic!("missing nan settings paint scene");
    };
    assert!(nan_st_ps.ops.iter().all(|op| {
        if let PaintOp::Rect { style, .. } = op {
            style.radii.tl.is_finite()
                && style.radii.tr.is_finite()
                && style.radii.br.is_finite()
                && style.radii.bl.is_finite()
        } else {
            true
        }
    }));

    let mut widget_cfg = cfg.clone();
    let mut clock_widget = WidgetConfig::default();
    clock_widget
        .settings
        .insert("scale".to_owned(), WidgetSettingValue::Float(1.25));
    widget_cfg.widgets.insert("clock".to_owned(), clock_widget);
    let (wi_scene, wi_hits) = render_settings_parity_with_extras(
        &widget_cfg,
        &SettingsParity::default(),
        &SettingsParityExtras {
            subview: SettingsSubview::WidgetInspector("clock"),
            ..SettingsParityExtras::default()
        },
        &light,
        1080,
        918,
    );
    paint(&wi_scene, None);
    hit(&wi_hits, "widget-setting:scale");
    hit(&wi_hits, "widget-setting:scale-dec");
    hit(&wi_hits, "widget-setting:scale-inc");

    let (st_light_scene, _) = render_settings_parity_with_extras(
        &cfg,
        &SettingsParity {
            search_focused: true,
            focused_hit: Some("search"),
            ..SettingsParity::default()
        },
        &SettingsParityExtras {
            menu_open: true,
            ..SettingsParityExtras::default()
        },
        &light,
        1080,
        918,
    );
    paint(&st_light_scene, Some("caelestia_settings_light.png"));

    let files = [FileEntry {
        name: "caelestia.png",
        directory: false,
        thumbnail: None,
    }];
    let (wz_scene, _) = render_setup_wizard_parity(
        &SetupWizardParity {
            theme: "light",
            entries: &files,
            file_dialog_open: true,
            selected_file: None,
            control_theme: m3_theme,
            ..SetupWizardParity::default()
        },
        &light,
    );
    paint(&wz_scene, Some("caelestia_wizard_light.png"));
}

#[test]
fn settings_optimizer_tab_renders_mirror_tune_progress_and_hits() {
    let cfg = Config::default();
    let mut opt = OptimizerView::default();
    opt.mirror.loaded = true;
    opt.mirror.parallel_downloads = 5;
    opt.mirror.recommended_pd = Some(8);
    opt.mirror.recommended_pd_heuristic = true;
    opt.mirror.backup_count = 3;
    opt.mirror.has_rollback = true;
    opt.mirror.staged_writes = 2;
    opt.mirror.active_timers = vec!["reflector.timer".to_owned()];
    opt.mirror.last_scan_summary = "Last Bench: 420 Mbps (staged)".to_owned();
    opt.mirror.bench_summary =
        "Stage 3 A/B: Pre 260 Mbps | PD=5 (310 Mbps) | PD=8 (420 Mbps) | PD=12 (395 Mbps)"
            .to_owned();
    opt.mirror.groups = vec![
        MirrorGroupView {
            basename: "cachyos-v3-mirrorlist".to_owned(),
            repos_summary: "cachyos-v3, cachyos-extra-v3".to_owned(),
            primary_host: "mirror5.krfoss.org".to_owned(),
            server_count: 17,
            gain_pct: Some(0.0),
            changed: false,
            urgent: false,
            multi_streams: 4,
            reason: String::new(),
            live_state: "done".to_owned(),
            live_detail: "#1 cdn77.cachyos.org (510 Mbps)".to_owned(),
            ranked: vec![MirrorRankedRowView {
                rank: 1,
                host: "cdn77.cachyos.org".to_owned(),
                score: 505.0,
                b_eff_mbps: 510.2,
                b4_mbps: Some(920.0),
                ttfb_ms: 14.0,
                is_current: true,
                burst_throttled: false,
            }],
        },
        MirrorGroupView {
            basename: "mirrorlist".to_owned(),
            repos_summary: "core, extra, multilib".to_owned(),
            primary_host: "mirror.old.example".to_owned(),
            server_count: 26,
            gain_pct: Some(42.5),
            changed: true,
            urgent: false,
            multi_streams: 6,
            reason: String::new(),
            live_state: "active".to_owned(),
            live_detail: "2A stream 3/6".to_owned(),
            ranked: vec![
                MirrorRankedRowView {
                    rank: 1,
                    host: "mirror.fast.example".to_owned(),
                    score: 410.0,
                    b_eff_mbps: 420.5,
                    b4_mbps: Some(850.0),
                    ttfb_ms: 18.0,
                    is_current: false,
                    burst_throttled: false,
                },
                MirrorRankedRowView {
                    rank: 2,
                    host: "mirror.old.example".to_owned(),
                    score: 290.0,
                    b_eff_mbps: 295.0,
                    b4_mbps: None,
                    ttfb_ms: 32.0,
                    is_current: true,
                    burst_throttled: false,
                },
            ],
        },
    ];
    opt.tune.loaded = true;
    opt.tune.applied = true;
    opt.tune.hardware_summary = "16 threads | 32.0 GiB RAM | zram".to_owned();
    opt.tune.network_summary = "enp5s0 | 1000 Mbps @ 40 ms | bbr+fq | TCP 16.0 MiB".to_owned();
    opt.tune.storage_summary = "nvme0n1 (nvme)".to_owned();
    opt.tune.detected_bw_mbps = 1000;
    opt.tune.effective_rtt_ms = 40;
    opt.tune.wifi_powersave = "auto".to_owned();
    opt.tune.planned_files = vec![
        "90-kaze-tune.conf".to_owned(),
        "90-kaze-io.rules".to_owned(),
    ];

    let state = SettingsParity {
        tab: SETTINGS_OPTIMIZER_TAB,
        ..SettingsParity::default()
    };
    let extras = SettingsParityExtras {
        optimizer: Some(&opt),
        ..SettingsParityExtras::default()
    };
    let extent = settings_content_extent(&cfg, &state, &extras, 1080, 918);
    assert!(
        extent > 520.0,
        "expected substantial optimizer extent, got {extent}"
    );

    let (scene, hits) =
        render_settings_parity_with_extras(&cfg, &state, &extras, &palette(), 1080, 918);
    paint(&scene, None);

    let m3_cfg = caelestia_config();
    let (scene_m3, _) = render_settings_parity_with_extras(
        &m3_cfg,
        &state,
        &extras,
        &caelestia_palette(),
        1080,
        918,
    );
    paint(&scene_m3, None);

    let (scene_light, _) = render_settings_parity_with_extras(
        &m3_cfg,
        &state,
        &extras,
        &caelestia_light_palette(),
        1080,
        918,
    );
    paint(&scene_light, None);

    let (scene_640, _) =
        render_settings_parity_with_extras(&cfg, &state, &extras, &palette(), 640, 900);
    paint(&scene_640, None);

    let scrolled_state = SettingsParity {
        tab: SETTINGS_OPTIMIZER_TAB,
        content_scroll: (extent - 780.0).max(0.0),
        ..SettingsParity::default()
    };
    let (scroll_scene, _) =
        render_settings_parity_with_extras(&cfg, &scrolled_state, &extras, &palette(), 1080, 918);
    paint(&scroll_scene, None);

    for id in [
        "opt:mirror:fast",
        "opt:mirror:deep",
        "opt:mirror:bench",
        "opt:mirror:apply",
        "opt:mirror:rollback",
        "opt:mirror:refresh",
        "opt:mirror:tui",
        "opt:tune:bw-dec",
        "opt:tune:bw-inc",
        "opt:tune:bw-auto",
        "opt:tune:rtt-dec",
        "opt:tune:rtt-inc",
        "opt:tune:rtt-auto",
        "opt:tune:wifi:auto",
        "opt:tune:wifi:off",
        "opt:tune:wifi:keep",
        "opt:tune:apply",
        "opt:tune:rollback",
        "opt:tune:refresh",
    ] {
        hit(&hits, id);
    }

    opt.mirror.running = true;
    opt.mirror.cancellable = true;
    opt.mirror.running_label = "Fast Scan".to_owned();
    opt.mirror.progress_pct = 64;
    opt.mirror.phase = "mirrorlist: Phase 2A: sustained (3/6)".to_owned();
    opt.mirror.elapsed_secs = 4.2;
    opt.mirror.leaders = vec![
        MirrorLeaderView {
            host: "mirror.fast.example".to_owned(),
            mbps: 420.5,
            ttfb_ms: 18.0,
        },
        MirrorLeaderView {
            host: "mirror.second.example".to_owned(),
            mbps: 310.0,
            ttfb_ms: 24.0,
        },
    ];
    let running_extras = SettingsParityExtras {
        optimizer: Some(&opt),
        ..SettingsParityExtras::default()
    };
    let (run_scene_wide, _) =
        render_settings_parity_with_extras(&cfg, &state, &running_extras, &palette(), 1080, 918);
    paint(&run_scene_wide, None);

    let (run_scene, run_hits) =
        render_settings_parity_with_extras(&cfg, &state, &running_extras, &palette(), 640, 720);
    paint(&run_scene, None);
    hit(&run_hits, "opt:mirror:cancel");
    assert!(
        !run_hits.iter().any(|h| h.id == "opt:mirror:fast"),
        "scan triggers should be replaced by Cancel while running"
    );

    opt.mirror.cancellable = false;
    let commit_extras = SettingsParityExtras {
        optimizer: Some(&opt),
        ..SettingsParityExtras::default()
    };
    let (_, commit_hits) =
        render_settings_parity_with_extras(&cfg, &state, &commit_extras, &palette(), 640, 720);
    assert!(
        !commit_hits.iter().any(|h| h.id == "opt:mirror:cancel"),
        "non-cancellable commit must not show Cancel button"
    );
}

#[test]
fn sharp_settings_active_tab_focus_ring_and_optimizer_stay_square() {
    use kaze_render::core::styles::FillStyle;

    let pal = palette();
    let sharp = sharp_config();
    let primary = ColorF::rgba(pal.primary.r, pal.primary.g, pal.primary.b, pal.primary.a);

    let active_tab_state = SettingsParity {
        tab: 0,
        active_subtab: 0,
        focused_hit: Some("tab:0"),
        ..SettingsParity::default()
    };
    let (active_scene, active_hits) = render_settings_parity_with_extras(
        &sharp,
        &active_tab_state,
        &SettingsParityExtras::default(),
        &pal,
        1080,
        918,
    );
    let tab0_rect = hit(&active_hits, "tab:0").rect;
    let active_ops = &active_scene
        .paint_scene
        .as_ref()
        .expect("sharp active tab paint scene")
        .ops;
    let tab0_ops: Vec<_> = active_ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::Rect { rect: r, style, .. }
                if (r.x - tab0_rect.x).abs() < 0.5
                    && (r.y - tab0_rect.y).abs() < 0.5
                    && (r.width - tab0_rect.width).abs() < 0.5
                    && (r.height - tab0_rect.height).abs() < 0.5 =>
            {
                Some(style)
            }
            _ => None,
        })
        .collect();
    assert!(
        tab0_ops.iter().any(|style| {
            matches!(style.fill, FillStyle::Solid(c)
                if (c.r - primary.r).abs() < 0.01
                    && (c.g - primary.g).abs() < 0.01
                    && (c.b - primary.b).abs() < 0.01)
                && style.radii.tl == 0.0
                && style.radii.tr == 0.0
                && style.radii.br == 0.0
                && style.radii.bl == 0.0
        }),
        "active focused sidebar tab must keep sharp Primary fill"
    );
    assert!(
        tab0_ops.iter().all(|style| {
            style.border_width == 0.0
                && style.radii.tl == 0.0
                && style.radii.tr == 0.0
                && style.radii.br == 0.0
                && style.radii.bl == 0.0
        }),
        "active focused sidebar tab must not draw a rounded ring: {tab0_ops:?}"
    );

    let inactive_focus_state = SettingsParity {
        tab: 0,
        focused_hit: Some("tab:1"),
        ..SettingsParity::default()
    };
    let (inactive_scene, inactive_hits) = render_settings_parity_with_extras(
        &sharp,
        &inactive_focus_state,
        &SettingsParityExtras::default(),
        &pal,
        1080,
        918,
    );
    let tab1_rect = hit(&inactive_hits, "tab:1").rect;
    let inactive_ops = &inactive_scene
        .paint_scene
        .as_ref()
        .expect("sharp inactive focus paint scene")
        .ops;
    assert!(
        inactive_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect: r, style, .. }
                    if (r.x - tab1_rect.x).abs() < 0.5
                        && (r.y - tab1_rect.y).abs() < 0.5
                        && (r.width - tab1_rect.width).abs() < 0.5
                        && (r.height - tab1_rect.height).abs() < 0.5
                        && (style.border_width - 2.0).abs() < 0.01
                        && style.radii.tl == 0.0
                        && style.radii.tr == 0.0
                        && style.radii.br == 0.0
                        && style.radii.bl == 0.0
            )
        }),
        "keyboard-focused inactive sidebar tab must draw a sharp 0px focus ring"
    );

    let subtab_state = SettingsParity {
        tab: 0,
        active_subtab: 0,
        focused_hit: Some("subtab:0"),
        ..SettingsParity::default()
    };
    let (subtab_scene, subtab_hits) = render_settings_parity_with_extras(
        &sharp,
        &subtab_state,
        &SettingsParityExtras::default(),
        &pal,
        1080,
        918,
    );
    let sub0_rect = hit(&subtab_hits, "subtab:0").rect;
    let subtab_ops = &subtab_scene
        .paint_scene
        .as_ref()
        .expect("sharp subtab paint scene")
        .ops;
    assert!(
        subtab_ops.iter().all(|op| {
            if let PaintOp::Rect { rect: r, style, .. } = op {
                if (r.x - sub0_rect.x).abs() < 0.5
                    && (r.y - sub0_rect.y).abs() < 0.5
                    && (r.width - sub0_rect.width).abs() < 0.5
                    && (r.height - sub0_rect.height).abs() < 0.5
                {
                    return style.radii.tl == 0.0
                        && style.radii.tr == 0.0
                        && style.radii.br == 0.0
                        && style.radii.bl == 0.0
                        && style.border_width == 0.0;
                }
            }
            true
        }),
        "active focused subtab must stay sharp without a rounded focus ring"
    );

    let mut opt = OptimizerView::default();
    opt.mirror.loaded = true;
    opt.mirror.parallel_downloads = 5;
    opt.mirror.backup_count = 2;
    opt.mirror.bench_summary = "Pre 200 Mbps | Post 400 Mbps".to_owned();
    opt.mirror.groups.push(MirrorGroupView {
        basename: "mirrorlist".to_owned(),
        repos_summary: "core".to_owned(),
        primary_host: "mirror.example".to_owned(),
        server_count: 5,
        changed: true,
        gain_pct: Some(25.0),
        ..MirrorGroupView::default()
    });
    opt.tune.loaded = true;
    opt.tune.applied = true;
    opt.tune.wifi_powersave = "auto".to_owned();
    for running in [false, true] {
        opt.mirror.running = running;
        opt.mirror.cancellable = running;
        opt.mirror.progress_pct = if running { 55 } else { 0 };
        opt.mirror.leaders = if running {
            vec![MirrorLeaderView {
                host: "fast.example".to_owned(),
                mbps: 380.0,
                ttfb_ms: 19.0,
            }]
        } else {
            Vec::new()
        };
        let opt_state = SettingsParity {
            tab: SETTINGS_OPTIMIZER_TAB,
            focused_hit: Some("opt:tune:wifi:auto"),
            ..SettingsParity::default()
        };
        let opt_extras = SettingsParityExtras {
            optimizer: Some(&opt),
            ..SettingsParityExtras::default()
        };
        let (opt_scene, _) =
            render_settings_parity_with_extras(&sharp, &opt_state, &opt_extras, &pal, 1080, 918);
        let opt_ops = &opt_scene
            .paint_scene
            .as_ref()
            .expect("sharp optimizer paint scene")
            .ops;
        for op in opt_ops {
            if let PaintOp::Rect { rect: r, style, .. } = op {
                if r.y >= 60.0 {
                    assert!(
                        style.radii.tl == 0.0
                            && style.radii.tr == 0.0
                            && style.radii.br == 0.0
                            && style.radii.bl == 0.0,
                        "sharp Optimizer/Settings rect below header had non-zero radii: rect={r:?} radii={:?}",
                        style.radii
                    );
                }
            }
        }
    }

    let m3_cfg = caelestia_config();
    let (m3_scene, m3_hits) = render_settings_parity_with_extras(
        &m3_cfg,
        &inactive_focus_state,
        &SettingsParityExtras::default(),
        &caelestia_palette(),
        1080,
        918,
    );
    let m3_tab1 = hit(&m3_hits, "tab:1").rect;
    let m3_ops = &m3_scene
        .paint_scene
        .as_ref()
        .expect("m3 inactive focus paint scene")
        .ops;
    assert!(
        m3_ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect: r, style, .. }
                    if (r.x - m3_tab1.x).abs() < 0.5
                        && (r.y - m3_tab1.y).abs() < 0.5
                        && (r.width - m3_tab1.width).abs() < 0.5
                        && (r.height - m3_tab1.height).abs() < 0.5
                        && (style.border_width - 2.0).abs() < 0.01
                        && style.radii.tl >= 17.5
            )
        }),
        "M3 keyboard-focused sidebar tab must use pill focus ring radius"
    );
}

fn lockbadge_is_clock_ink(op: &PaintOp, clock: &str) -> bool {
    match op {
        PaintOp::Text { payload, .. } => {
            payload.text == clock
                || clock
                    .split_once(':')
                    .is_some_and(|(hour, minute)| payload.text == hour || payload.text == minute)
        }
        _ => false,
    }
}

fn lockbadge_skip_chip(op: &PaintOp, chip: Rect) -> bool {
    matches!(op, PaintOp::Rect { rect, .. }
        if (rect.x - chip.x).abs() < 0.01 && (rect.y - chip.y).abs() < 0.01
        && (rect.width - chip.width).abs() < 0.01 && (rect.height - chip.height).abs() < 0.01)
}

fn lockbadge_overlap_mask(scene: &Scene, badge: Rect, clock: &str, display_scale: f32) -> usize {
    let original = scene.paint_scene.as_ref().expect("lockscreen paint");
    let renderer = kaze_render::SoftwareRenderer::new(display_scale);
    let mut masks = vec![];
    for use_chip in [false, true] {
        let mut paint = original.clone();
        paint.ops.retain(|op| {
            matches!(op, PaintOp::PushClip { .. } | PaintOp::PopClip)
                || if use_chip {
                    matches!(op, PaintOp::Rect { .. }) && lockbadge_skip_chip(op, badge)
                } else {
                    lockbadge_is_clock_ink(op, clock)
                }
        });
        let raster = renderer
            .render(&Scene::from_paint_scene(paint), None)
            .expect("ink mask");
        masks.push(raster);
    }
    let physical_size = (
        (scene.width as f32 * display_scale).round() as u32,
        (scene.height as f32 * display_scale).round() as u32,
    );
    assert!(masks
        .iter()
        .all(|mask| (mask.width(), mask.height()) == physical_size));
    assert!(masks.iter().all(|mask| mask
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[3] > 0)));
    masks[0]
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(masks[1].data().as_chunks::<4>().0.iter())
        .filter(|(clock, chip)| clock[3] > 0 && chip[3] > 0)
        .count()
}

#[test]
fn lockbadge_fractional_output_and_height_limit() {
    let layout = "English (US, intl., with dead keys)";
    let base = LockscreenParity {
        clock: "13:58",
        date: "Tuesday, December 15",
        keyboard_layout: Some(layout),
        keyboard_layout_switchable: true,
        password_chars: 4,
        caps_lock: true,
        pam_error: Some("Fixture status"),
        fingerprint_status: Some("Fixture fingerprint prompt"),
        media_title: Some("Fixture audio track"),
        theme: ControlTheme {
            corner_radius_scale: 1.45,
            font_scale: 2.0,
            card_borders: false,
            button_borders: false,
            popup_borders: false,
            ..Default::default()
        },
        ..Default::default()
    };
    for (scale, width, height, font_scale, clock) in [
        (1.0, 1920, 1080, 1.3, "13:58"),
        (1.0, 1920, 1080, 1.5, "13:58"),
        (1.25, 1536, 864, 1.25, "1:58 PM"),
        (1.5, 1280, 720, 2.0, "13:58"),
        (1.0, 1920, 1080, 2.5, "13:58"),
    ] {
        let state = LockscreenParity {
            width,
            height,
            clock,
            theme: ControlTheme {
                font_scale,
                ..base.theme
            },
            ..base.clone()
        };
        let (scene, hits) = render_lockscreen_parity(&state, &palette());
        let badge = hit(&hits, "keyboard-layout").rect;
        let overlap = lockbadge_overlap_mask(&scene, badge, clock, scale);
        assert_eq!(overlap, 0, "fractional display {scale} {clock}");
        for id in [
            "password",
            "reveal",
            "unlock",
            "media:prev",
            "media:toggle",
            "media:next",
            "session:0",
            "session:1",
            "session:2",
        ] {
            hit(&hits, id);
        }
        let (_, without) = render_lockscreen_parity(
            &LockscreenParity {
                keyboard_layout: None,
                ..state
            },
            &palette(),
        );
        let for_badge: Vec<_> = hits
            .iter()
            .filter(|h| h.id != "keyboard-layout")
            .map(|h| (&h.id, h.rect))
            .collect();
        let no_badge: Vec<_> = without.iter().map(|h| (&h.id, h.rect)).collect();
        assert_eq!(
            for_badge, no_badge,
            "non-badge target changed at {scale} {clock}"
        );
    }
    let short = LockscreenParity {
        height: 426,
        ..base
    };
    let (_, with_badge) = render_lockscreen_parity(&short, &palette());
    let (_, without_badge) = render_lockscreen_parity(
        &LockscreenParity {
            keyboard_layout: None,
            ..short
        },
        &palette(),
    );
    assert_eq!(
        with_badge
            .iter()
            .filter(|h| h.id != "keyboard-layout")
            .map(|h| (&h.id, h.rect))
            .collect::<Vec<_>>(),
        without_badge
            .iter()
            .map(|h| (&h.id, h.rect))
            .collect::<Vec<_>>()
    );
}

#[test]
fn setup_wizard_browse_label_stays_within_its_click_target() {
    for m3 in [false, true] {
        for font_scale in [0.5, 1.0, 1.25, 1.5, 2.0, 2.5] {
            let mut config = Config::default();
            config.accessibility.font_scale = font_scale;
            config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
            config.shell.card_borders = !m3;
            config.shell.button_borders = !m3;
            config.shell.popup_borders = !m3;
            let (scene, hits) = render_setup_wizard_parity(
                &SetupWizardParity {
                    wallpaper: "Snowy Mountain Lake Long Name.png",
                    control_theme: control_theme_from_config(&config),
                    ..SetupWizardParity::default()
                },
                &palette(),
            );
            let slot = hit(&hits, "browse").rect;
            let heading = hit(&hits, "close").rect;
            let next = hit(&hits, "mode:auto").rect;
            assert!(slot.y > heading.y + heading.height);
            assert!(slot.y + slot.height < next.y);
            assert!(slot.x + slot.width <= heading.x + heading.width);
            assert!(slot.width >= 112.0 && slot.height >= 38.0);
            let ops = &scene.paint_scene.as_ref().expect("wizard paint").ops;
            assert!(
                ops.iter().any(|op| matches!(
                    op, PaintOp::Text { payload, rect, .. }
                        if payload.text == "Browse" && rect.x >= slot.x
                            && rect.x + rect.width <= slot.x + slot.width
                            && rect.y >= slot.y && rect.y + rect.height <= slot.y + slot.height
                )),
                "Browse label was shortened (M3={m3}, scale={font_scale})",
            );
            assert!(ops.iter().any(|op| matches!(
                op, PaintOp::Glyph { payload, rect, .. }
                    if payload.name == "folder" && rect.x >= slot.x
                        && rect.x + rect.width <= slot.x + slot.width
                        && rect.y >= slot.y && rect.y + rect.height <= slot.y + slot.height
            )));
            paint(&scene, None);
        }
    }
}

#[test]
fn setup_wizard_body_measures_full_labels_and_keeps_finish_sticky() {
    for m3 in [false, true] {
        for fs in [1.0, 2.0, 2.5] {
            let mut config = Config::default();
            config.accessibility.font_scale = fs;
            config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
            config.shell.button_borders = !m3;
            config.shell.card_borders = !m3;
            config.shell.popup_borders = !m3;
            let theme = control_theme_from_config(&config);
            let state = SetupWizardParity {
                use_wallpaper_colors: true,
                control_theme: theme,
                ..SetupWizardParity::default()
            };
            let ((top, hits), body) = render_setup_wizard_measured(&state, &palette(), theme);
            let state = SetupWizardParity {
                body_scroll: f32::MAX,
                ..state
            };
            let ((bottom, end_hits), end) = render_setup_wizard_measured(&state, &palette(), theme);
            assert_eq!((top.width, top.height), (bottom.width, bottom.height));
            assert_eq!(hit(&hits, "apply").rect, hit(&end_hits, "apply").rect);
            assert_eq!(hit(&hits, "close").rect, hit(&end_hits, "close").rect);
            assert_eq!(end.offset, body.max_offset());
            let texts = |scene: &Scene| {
                scene
                    .paint_scene
                    .as_ref()
                    .expect("wizard text and paint are present")
                    .ops
                    .iter()
                    .filter_map(|op| match op {
                        PaintOp::Text { payload, rect, .. } => Some((payload.text.clone(), *rect)),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            let top_texts = texts(&top);
            let end_texts = texts(&bottom);
            let title = top_texts
                .iter()
                .find(|(s, _)| s == "Welcome to Kaze Shell")
                .expect("wizard text and paint are present")
                .1;
            let hint = top_texts
                .iter()
                .find(|(s, _)| s == "Make the shell your own before getting started.")
                .expect("wizard text and paint are present")
                .1;
            assert!(title.y + title.height <= hint.y);
            assert!(hint.y + hint.height < body.viewport.y);
            for title in ["Ayu", "Catppuccin", "Dracula", "Kanagawa"] {
                assert!(top_texts.iter().any(|(s, _)| s == title), "{title} fs={fs}");
            }
            for (key, title) in settings::WALLPAPER_SCHEMES.iter().take(5) {
                let slot = hit(&end_hits, &format!("scheme:{key}")).rect;
                assert!(
                    slot.y >= end.viewport.y
                        && slot.y + slot.height < hit(&end_hits, "apply").rect.y
                );
                assert!(
                    end_texts.iter().any(|(s, r)| s == title
                        && r.x >= slot.x
                        && r.x + r.width <= slot.x + slot.width
                        && r.y >= slot.y
                        && r.y + r.height <= slot.y + slot.height),
                    "{title} fs={fs}"
                );
            }
            paint(&top, None);
            paint(&bottom, None);
        }
    }
}

#[test]
fn settings_mirror_tui_label_fits_without_moving_its_controls() {
    for m3 in [false, true] {
        for (w, h) in [(640, 480), (1080, 918)] {
            for fs in [1.0, 1.5, 2.0, 2.5] {
                let mut config = Config::default();
                config.accessibility.font_scale = fs;
                config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
                config.shell.button_borders = !m3;
                config.shell.card_borders = !m3;
                config.shell.popup_borders = !m3;
                let (scene, hits) = render_settings_parity_with_extras(
                    &config,
                    &SettingsParity {
                        tab: SETTINGS_OPTIMIZER_TAB,
                        ..SettingsParity::default()
                    },
                    &SettingsParityExtras::default(),
                    &palette(),
                    w,
                    h,
                );
                let tui = hit(&hits, "opt:mirror:tui").rect;
                let refresh = hit(&hits, "opt:mirror:refresh").rect;
                assert_eq!(
                    (tui.width, tui.height, refresh.width, refresh.height),
                    (62.0, 32.0, 34.0, 32.0)
                );
                assert_eq!(tui.y, refresh.y);
                assert_eq!(tui.x + tui.width + 7.0, refresh.x);
                let ops = &scene
                    .paint_scene
                    .as_ref()
                    .expect("optimizer command panel")
                    .ops;
                assert!(ops.iter().any(|op| matches!(
                    op, PaintOp::Text{payload,rect,..}
                        if payload.text=="TUI" && rect.x>=tui.x && rect.x+rect.width<=tui.x+tui.width
                            && rect.y>=tui.y && rect.y+rect.height<=tui.y+tui.height
                )), "TUI label truncated at {w}x{h}, font={fs}, M3={m3}");
                assert!(ops.iter().any(|op| matches!(
                    op, PaintOp::Glyph{payload,rect,..}
                        if payload.name=="refresh" && rect.x>=refresh.x && rect.x+rect.width<=refresh.x+refresh.width
                            && rect.y>=refresh.y && rect.y+rect.height<=refresh.y+refresh.height
                )));
            }
        }
    }
}

fn lockbadge_short_fixture(width: u32, height: u32) -> LockscreenParity<'static> {
    LockscreenParity {
        width,
        height,
        clock: "13:58",
        date: "Tuesday, December 15",
        keyboard_layout: Some("English (US, intl., with dead keys)"),
        keyboard_layout_switchable: true,
        password_chars: 4,
        caps_lock: true,
        pam_error: Some("Fixture status"),
        fingerprint_status: Some("Fixture fingerprint prompt"),
        media_title: Some("Fixture audio track"),
        theme: ControlTheme {
            corner_radius_scale: 1.45,
            font_scale: 2.0,
            card_borders: false,
            button_borders: false,
            popup_borders: false,
            ..ControlTheme::default()
        },
        ..LockscreenParity::default()
    }
}

#[test]
fn lockbadge_short_surface_keeps_clock_and_badge_separate_when_side_fits() {
    for (scale, width, height, time) in [
        (1.0, 1920, 426, "13:58"),
        (1.5, 1280, 426, "13:58"),
        (1.0, 1000, 426, "1:58 PM"),
    ] {
        let state = LockscreenParity {
            clock: time,
            ..lockbadge_short_fixture(width, height)
        };
        let (scene, hits) = render_lockscreen_parity(&state, &palette());
        let badge = hit(&hits, "keyboard-layout").rect;
        let overlap = lockbadge_overlap_mask(&scene, badge, time, scale);
        assert_eq!(
            overlap, 0,
            "layout badge overlaps clock ink at {width}x{height}"
        );
        assert!(
            badge.x >= 8.0
                && badge.y >= 8.0
                && badge.x + badge.width <= width as f32 - 8.0
                && badge.y + badge.height <= height as f32 - 8.0
        );
        let (_, without) = render_lockscreen_parity(
            &LockscreenParity {
                keyboard_layout: None,
                ..state
            },
            &palette(),
        );
        let controls = hits
            .iter()
            .filter(|h| h.id != "keyboard-layout")
            .map(|h| (&h.id, h.rect))
            .collect::<Vec<_>>();
        assert_eq!(
            controls,
            without.iter().map(|h| (&h.id, h.rect)).collect::<Vec<_>>()
        );
        assert!(!controls.iter().any(|(_, r)| r.x < badge.x + badge.width
            && r.x + r.width > badge.x
            && r.y < badge.y + badge.height
            && r.y + r.height > badge.y));
    }
}

#[test]
fn color_picker_opacity_ink_does_not_activate_the_slider() {
    use kaze_ui::{input::InputEvent, Point};
    let pal = palette();
    for m3 in [false, true] {
        let mut conf = Config::default();
        conf.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
        conf.shell.card_borders = !m3;
        conf.shell.button_borders = !m3;
        conf.shell.popup_borders = !m3;
        let mut picker = ColorPickerState::from_color(ColorF::rgba(0.20, 0.40, 0.80, 0.50));
        picker.theme = control_theme_from_config(&conf);
        let (_, control_hits) = render_color_picker_state(&picker, &pal);
        for font_scale in [1.0, 1.5, 2.0, 2.5] {
            picker.alpha = 0.50;
            picker.theme.font_scale = font_scale;
            let (scene, hits) = render_color_picker_state(&picker, &pal);
            assert_eq!(
                hits.iter()
                    .filter(|h| h.id != "opacity")
                    .collect::<Vec<_>>(),
                control_hits
                    .iter()
                    .filter(|h| h.id != "opacity")
                    .collect::<Vec<_>>(),
                "unrelated picker target changed"
            );
            let slider = hit(&hits, "opacity").rect;
            assert!(slider.width >= 160.0);
            if font_scale <= 1.5 {
                assert_eq!(slider, hit(&control_hits, "opacity").rect);
            }
            let mut ink_scene = scene.paint_scene.expect("picker paint");
            ink_scene
                .ops
                .retain(|op| matches!(op,PaintOp::Text{payload,..} if payload.text=="Opacity"));
            let raster = render_paint_scene(&ink_scene).expect("render Opacity label");
            let mut rightmost = Point::default();
            let mut ink = 0;
            for (i, _) in raster
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .filter(|(_, px)| px[3] > 0)
            {
                let p = Point {
                    x: (i % scene.width as usize) as f32 + 0.5,
                    y: (i / scene.width as usize) as f32 + 0.5,
                };
                ink += 1;
                assert!(
                    p.x < slider.x,
                    "label ink enters opacity slider for M3={m3}, fs={font_scale}"
                );
                if p.x > rightmost.x {
                    rightmost = p;
                }
                assert!(!slider.contains(p));
            }
            assert!(ink > 200 && rightmost.x > 0.0);
            assert_eq!(
                picker.handle_input(
                    &InputEvent::Press {
                        position: rightmost,
                        button: 1
                    },
                    &pal
                ),
                None
            );
            assert_eq!(picker.alpha, 0.5);
            assert!(picker.dragging.is_none());
            let point = |fraction: f32| Point {
                x: slider.x + slider.width * fraction,
                y: slider.y + slider.height * 0.5,
            };
            let (h, s, v) = (picker.hue, picker.saturation, picker.value);
            assert!(picker
                .handle_input(
                    &InputEvent::Press {
                        position: point(0.5),
                        button: 1
                    },
                    &pal
                )
                .is_some());
            assert_eq!(picker.dragging, Some(ColorPickerDrag::Opacity));
            for fraction in [-0.1, 0.5, 1.05] {
                assert!(picker
                    .handle_input(&InputEvent::Move(point(fraction)), &pal)
                    .is_some());
                assert!((picker.alpha - fraction.clamp(0.0, 1.0)).abs() < 0.001);
                assert_eq!((picker.hue, picker.saturation, picker.value), (h, s, v));
            }
            let _ = picker.handle_input(
                &InputEvent::Release {
                    position: point(1.05),
                    button: 1,
                },
                &pal,
            );
            assert!(picker.dragging.is_none());
        }
    }
}

#[test]
fn click_file_picker_search_ignores_long_preedit_scroll() {
    use kaze_ui::kit_controls::TextInput;
    use kaze_ui::Point;
    let pal = palette();
    let theme = ControlTheme::default();
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        width: 260.0,
        height: 38.0,
    };
    let click = Point { x: 24.0, y: 19.0 };
    let mut plain = TextInput::new("abcdef");
    plain.set_selection(2, 2);
    plain.focus(true, 0);
    let mut composing = plain.clone();
    composing.set_preedit(&"W".repeat(60));
    click_file_picker_search(&mut plain, bounds, click, &pal, theme, 1);
    click_file_picker_search(&mut composing, bounds, click, &pal, theme, 1);
    assert_eq!(composing.cursor(), plain.cursor());
    assert!(composing.cursor() < composing.value().len());
}
