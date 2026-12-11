use super::*;
use kaze_render::SoftwareRenderer;
use kaze_ui::Palette;

#[test]
fn clipboard_and_wallpaper_match_oracle_surface_dimensions_and_rasterize() {
    let palette = Palette::dark_default();
    let style = ExtraStyle::default();
    let renderer = SoftwareRenderer::new(1.0);

    let (clip_scene, _) = render_clipboard_parity(&palette, &style, &ClipboardState::default());
    assert_eq!(clip_scene.width, 748);
    assert_eq!(clip_scene.height, 590);
    assert!(renderer.render(&clip_scene, None).is_ok());

    let (wp_scene, _) = render_wallpaper_parity(&palette, &style, &WallpaperState::default());
    assert_eq!(wp_scene.width, 1008);
    assert_eq!(wp_scene.height, 730);
    assert!(renderer.render(&wp_scene, None).is_ok());
}

#[test]
fn osd_toast_calendar_and_switcher_rasterize() {
    let palette = Palette::dark_default();
    let style = ExtraStyle::default();
    let renderer = SoftwareRenderer::new(1.0);

    let (osd_scene, _) = render_osd_parity(&palette, &style, &OsdState::default());
    assert!(renderer.render(&osd_scene, None).is_ok());

    let (toast_scene, _) = render_toast_parity(&palette, &style, &ToastState::default());
    assert!(renderer.render(&toast_scene, None).is_ok());

    let (cal_scene, _) = render_calendar_parity(&palette, &style, &CalendarState::default());
    assert!(renderer.render(&cal_scene, None).is_ok());

    let (sw_scene, _) = render_switcher_parity(&palette, &style, &SwitcherState::default());
    assert!(renderer.render(&sw_scene, None).is_ok());

    let windows = [OverviewWindowCard {
        id: "w1",
        title: "Editor",
        app_id: "nvim",
        focused: true,
    }];
    let workspaces = [OverviewWorkspaceCard {
        id: 1,
        name: "One",
        active: true,
        urgent: false,
        windows: &windows,
    }];
    let ov_state = OverviewState {
        workspaces: &workspaces,
        focused_window: Some(0),
        ..OverviewState::default()
    };
    let (ov_scene, ov_hits) = render_overview_parity(&palette, &style, &ov_state);
    assert!(ov_hits.iter().any(|h| h.id == "overview-ws:1"));
    assert!(ov_hits.iter().any(|h| h.id == "overview-win:w1"));
    assert!(renderer.render(&ov_scene, None).is_ok());

    let osd_cfg = OsdConfig {
        scale: 1.15,
        border: true,
        border_color: None,
        border_width: Some(2.0),
    };
    let osd_state = OsdState {
        kind: OsdKind::PowerProfile {
            label: "Performance",
            glyph: "flash",
        },
        ..OsdState::default()
    };
    let (osd_cfg_scene, _) = render_osd_parity_configured(&palette, &style, &osd_state, &osd_cfg);
    assert!(renderer.render(&osd_cfg_scene, None).is_ok());

    let mut toast_reply_input = TextInput::new("On my way");
    toast_reply_input.set_preedit("!");
    let toast_state = ToastState {
        width: 360.0,
        scale: 1.0,
        border: true,
        border_width: Some(2.0),
        group_count: Some(3),
        reply_active: true,
        reply_input: Some(&toast_reply_input),
        reply_text: "On my way",
        timeout_fraction: Some(0.6),
        ..ToastState::default()
    };
    let (toast_reply_scene, toast_hits) = render_toast_parity(&palette, &style, &toast_state);
    assert!(toast_hits.iter().any(|h| h.id == "close"));
    assert!(!toast_hits.iter().any(|h| h.id == "dismiss"));
    assert!(toast_hits.iter().any(|h| h.id == "reply-send"));
    assert!(toast_hits.iter().any(|h| h.id == "reply-cancel"));
    let has_preedit = toast_reply_scene.paint_scene.as_ref().is_some_and(|ps| {
        ps.ops.iter().any(|op| {
            matches!(op, kaze_render::PaintOp::Text { payload, .. } if payload.text == "On my way!")
        })
    });
    assert!(has_preedit);
    assert!(renderer.render(&toast_reply_scene, None).is_ok());

    let cal_events = (0..12)
        .map(|i| CalendarEvent {
            title: if i % 2 == 0 { "Meeting" } else { "Review" },
            detail: "Room 1",
            days: (1, 28),
            color: None,
            passed: false,
            link: false,
        })
        .collect::<Vec<_>>();
    let cal_state = CalendarState {
        show_week_numbers: true,
        show_today_button: true,
        events: &cal_events,
        ..CalendarState::default()
    };
    let (cal_wn_scene, cal_hits) = render_calendar_parity(&palette, &style, &cal_state);
    assert!(cal_hits.iter().any(|h| h.id == "today"));
    assert!(cal_hits.iter().any(|h| h.id == "agenda-scrollbar"));
    assert!(renderer.render(&cal_wn_scene, None).is_ok());

    let clip_entries = (0..20)
        .map(|_| ClipboardEntry {
            title: "Line",
            mime: "text/plain",
            text: "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\nm\nn\no\np\nq\nr\ns\nt\nu\nv\nw\nx\ny\nz",
            metadata: "text",
            pinned: false,
            image: None,
        })
        .collect::<Vec<_>>();
    let (_, clip_scroll_hits) = render_clipboard_parity(
        &palette,
        &style,
        &ClipboardState {
            entries: &clip_entries,
            ..ClipboardState::default()
        },
    );
    assert!(clip_scroll_hits.iter().any(|h| h.id == "history-scrollbar"));
    assert!(clip_scroll_hits.iter().any(|h| h.id == "preview-scrollbar"));

    let wp_scroll_items = (0..30)
        .map(|_| WallpaperTile {
            name: "Wall",
            path: "color:#1e3a5f",
            ..WallpaperTile::default()
        })
        .collect::<Vec<_>>();
    let (_, wp_scroll_hits) = render_wallpaper_parity(
        &palette,
        &style,
        &WallpaperState {
            tiles: &wp_scroll_items,
            ..WallpaperState::default()
        },
    );
    assert!(wp_scroll_hits.iter().any(|h| h.id == "wallpaper-scrollbar"));

    let clip_del_state = ClipboardState {
        confirming_delete: Some(0),
        now_ms: 1200,
        ..ClipboardState::default()
    };
    let (_, clip_del_hits) = render_clipboard_parity(&palette, &style, &clip_del_state);
    assert!(clip_del_hits.iter().any(|h| h.id == "delete-confirm:0"));

    let clip_clear_state = ClipboardState {
        confirming_clear: true,
        now_ms: 1200,
        ..ClipboardState::default()
    };
    let (_, clip_clear_hits) = render_clipboard_parity(&palette, &style, &clip_clear_state);
    assert!(clip_clear_hits.iter().any(|h| h.id == "clear-confirm"));

    let wp_items = [WallpaperTile {
        name: "Ocean",
        path: "color:#1e3a5f",
        thumbnail: None,
        active: true,
        ..WallpaperTile::default()
    }];
    let wp_state = WallpaperState {
        tiles: &wp_items,
        can_navigate_up: true,
        monitor_menu_open: true,
        monitor_options: &["DP-1"],
        ..WallpaperState::default()
    };
    let (_, wp_hits) = render_wallpaper_parity(&palette, &style, &wp_state);
    assert!(wp_hits.iter().any(|h| h.id == "navigate-up"));
    assert!(wp_hits.iter().any(|h| h.id == "monitor-select:DP-1"));

    let sw_items = [SwitcherItem {
        title: "Minimized App",
        minimized: true,
        ..SwitcherItem::default()
    }];
    let sw_min_state = SwitcherState {
        items: &sw_items,
        ..SwitcherState::default()
    };
    let (sw_min_scene, _) = render_switcher_parity(&palette, &style, &sw_min_state);
    assert!(renderer.render(&sw_min_scene, None).is_ok());

    let geom = vertical_scrollbar_geometry(
        Rect {
            x: 0.0,
            y: 0.0,
            width: 300.0,
            height: 200.0,
        },
        600.0,
        40.0,
        false,
        1.0,
        true,
        true,
    );
    assert!(geom.is_some());
}

fn caelestia_style() -> ExtraStyle {
    let mut runtime = RuntimeStyle::default();
    runtime.button_borders = false;
    runtime.card_borders = false;
    runtime.input_borders = false;
    runtime.popup_borders = false;
    runtime.popup_shadows = true;
    runtime.close_buttons = true;
    runtime.rtl = false;
    runtime.set_corner_radius_scale(1.45);
    ExtraStyle {
        runtime,
        panel_opacity: 1.0,
        card_opacity: 1.0,
        ..ExtraStyle::default()
    }
}

fn sharp_style() -> ExtraStyle {
    let mut runtime = RuntimeStyle::default();
    runtime.button_borders = true;
    runtime.card_borders = true;
    runtime.input_borders = true;
    runtime.popup_borders = true;
    runtime.popup_shadows = false;
    runtime.close_buttons = true;
    runtime.rtl = false;
    runtime.set_corner_radius_scale(0.0);
    ExtraStyle {
        runtime,
        panel_opacity: 1.0,
        card_opacity: 1.0,
        ..ExtraStyle::default()
    }
}

fn first_solid_rect(scene: &Scene) -> (kaze_render::Rect, kaze_render::core::styles::RectStyle) {
    let ops = &scene.paint_scene.as_ref().expect("paint scene").ops;
    ops.iter()
        .find_map(|op| match op {
            kaze_render::PaintOp::Rect { rect, style, .. }
                if style.cutout.is_none()
                    && matches!(style.fill, kaze_render::core::styles::FillStyle::Solid(_)) =>
            {
                Some((*rect, *style))
            }
            _ => None,
        })
        .expect("solid rect op")
}

fn has_any_border(scene: &Scene) -> bool {
    let ops = &scene.paint_scene.as_ref().expect("paint scene").ops;
    ops.iter().any(|op| match op {
        kaze_render::PaintOp::Rect { style, .. } => {
            style.border_width > 0.0 && style.border_color.a > 0.0
        }
        kaze_render::PaintOp::Image { style, .. } => {
            style.border_width > 0.0 && style.border_color.a > 0.0
        }
        _ => false,
    })
}

fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.width - 0.1
        && b.x < a.x + a.width - 0.1
        && a.y < b.y + b.height - 0.1
        && b.y < a.y + a.height - 0.1
}

#[test]
fn caelestia_osd_renders_borderless_tonal_pill_vertical_horizontal_and_status() {
    let style = caelestia_style();
    let renderer = SoftwareRenderer::new(1.0);
    let osd_cfg = OsdConfig {
        scale: 1.0,
        border: false,
        border_color: None,
        border_width: Some(0.0),
    };
    for palette in [Palette::dark_default(), Palette::light_default()] {
        let surface_container =
            kaze_ui::kit_controls::ControlPalette::convert(palette.surface_container);
        let cases = [
            OsdState {
                kind: OsdKind::Audio {
                    level: 0.0,
                    muted: false,
                    input: false,
                    device: None,
                },
                vertical: true,
                opacity: 1.0,
            },
            OsdState {
                kind: OsdKind::Audio {
                    level: 0.04,
                    muted: false,
                    input: false,
                    device: None,
                },
                vertical: true,
                opacity: 1.0,
            },
            OsdState {
                kind: OsdKind::Audio {
                    level: 0.65,
                    muted: false,
                    input: false,
                    device: None,
                },
                vertical: true,
                opacity: 1.0,
            },
            OsdState {
                kind: OsdKind::Audio {
                    level: 1.25,
                    muted: false,
                    input: false,
                    device: None,
                },
                vertical: true,
                opacity: 1.0,
            },
            OsdState {
                kind: OsdKind::Audio {
                    level: 0.4,
                    muted: true,
                    input: true,
                    device: None,
                },
                vertical: true,
                opacity: 1.0,
            },
            OsdState {
                kind: OsdKind::Brightness(0.5),
                vertical: false,
                opacity: 1.0,
            },
            OsdState {
                kind: OsdKind::LockKeys {
                    key: LockKey::Caps,
                    enabled: true,
                },
                vertical: true,
                opacity: 1.0,
            },
            OsdState {
                kind: OsdKind::PowerProfile {
                    label: "Performance",
                    glyph: "flame",
                },
                vertical: false,
                opacity: 1.0,
            },
            OsdState {
                kind: OsdKind::Privacy {
                    device: PrivacyDevice::Camera,
                    active: true,
                },
                vertical: false,
                opacity: 1.0,
            },
            OsdState {
                kind: OsdKind::KeyboardLayout("US"),
                vertical: false,
                opacity: 1.0,
            },
        ];
        for (idx, state) in cases.iter().enumerate() {
            let (scene, _) = render_osd_parity_configured(&palette, &style, state, &osd_cfg);
            if idx <= 4 {
                assert!(scene.height > scene.width);
            } else {
                assert!(scene.width > scene.height);
            }
            let (rect, rect_style) = first_solid_rect(&scene);
            let pill_r = rect.width.min(rect.height) * 0.5;
            assert!(
                rect_style.radii.tl >= pill_r - 0.5,
                "expected full pill radius >= {pill_r}, got {}",
                rect_style.radii.tl
            );
            assert_eq!(
                rect_style.fill,
                kaze_render::core::styles::FillStyle::Solid(surface_container)
            );
            assert!(!has_any_border(&scene));
            assert!(renderer.render(&scene, None).is_ok());
        }
    }
}

#[test]
fn caelestia_toasts_render_borderless_tonal_cards_across_urgencies_and_reply() {
    let style = caelestia_style();
    let renderer = SoftwareRenderer::new(1.0);
    let actions = [
        ToastAction {
            key: "open",
            label: "Open",
        },
        ToastAction {
            key: "mute",
            label: "Mute",
        },
    ];
    for palette in [Palette::dark_default(), Palette::light_default()] {
        let surface_container =
            kaze_ui::kit_controls::ControlPalette::convert(palette.surface_container);
        let error_container =
            kaze_ui::kit_controls::ControlPalette::convert(palette.error_container);
        for (urgency, expected_fill) in [
            (ToastUrgency::Low, surface_container),
            (ToastUrgency::Normal, surface_container),
            (ToastUrgency::Critical, error_container),
        ] {
            let mut reply_input = TextInput::new("Checking");
            reply_input.set_preedit("...");
            let state = ToastState {
                app: "Mail",
                summary: "Build status",
                body: "All checks finished cleanly on branch reskin.",
                actions: &actions,
                urgency,
                timeout_fraction: Some(0.55),
                opacity: 1.0,
                width: 360.0,
                scale: 1.0,
                border: false,
                border_width: Some(0.0),
                reply_active: true,
                reply_input: Some(&reply_input),
                reply_text: "Checking",
                group_count: Some(4),
                ..ToastState::default()
            };
            let (scene, hits) = render_toast_parity(&palette, &style, &state);
            let (_, rect_style) = first_solid_rect(&scene);
            assert!(rect_style.radii.tl >= 20.0);
            assert_eq!(
                rect_style.fill,
                kaze_render::core::styles::FillStyle::Solid(expected_fill)
            );
            assert!(!has_any_border(&scene));
            for id in [
                "toast",
                "close",
                "action:open",
                "action:mute",
                "reply-input",
                "reply-send",
                "reply-cancel",
            ] {
                let hit = hits
                    .iter()
                    .find(|h| h.id == id)
                    .unwrap_or_else(|| panic!("missing toast hit {id}"));
                assert!(
                    hit.rect.x >= 0.0
                        && hit.rect.y >= 0.0
                        && hit.rect.x + hit.rect.width <= scene.width as f32 + 1.0
                        && hit.rect.y + hit.rect.height <= scene.height as f32 + 1.0
                );
            }
            let open = hits
                .iter()
                .find(|h| h.id == "action:open")
                .expect("open action");
            let mute = hits
                .iter()
                .find(|h| h.id == "action:mute")
                .expect("mute action");
            assert!(!rects_overlap(open.rect, mute.rect));
            assert!(renderer.render(&scene, None).is_ok());
        }
        let narrow = ToastState {
            width: 160.0,
            scale: 1.25,
            summary: "Short alert",
            body: "Compact check",
            border: false,
            ..ToastState::default()
        };
        let (narrow_scene, _) = render_toast_parity(&palette, &style, &narrow);
        assert!(!has_any_border(&narrow_scene));
        assert!(renderer.render(&narrow_scene, None).is_ok());
    }
}

#[test]
fn caelestia_calendar_clipboard_wallpaper_overview_and_switcher_render_tonal_and_hit_safe() {
    let style = caelestia_style();
    let renderer = SoftwareRenderer::new(1.0);
    for palette in [Palette::dark_default(), Palette::light_default()] {
        let cal_events = (0..12)
            .map(|i| CalendarEvent {
                title: if i % 2 == 0 { "Standup" } else { "Review" },
                detail: "Room 2",
                days: (1, 28),
                color: None,
                passed: i == 0,
                link: i == 0,
            })
            .collect::<Vec<_>>();
        let (cal_scene, cal_hits) = render_calendar_parity(
            &palette,
            &style,
            &CalendarState {
                year: 2026,
                month: 5,
                today: Some(5),
                selected: Some(10),
                show_week_numbers: true,
                show_today_button: true,
                events: &cal_events,
                ..CalendarState::default()
            },
        );
        let (_, cal_outer) = first_solid_rect(&cal_scene);
        assert!(cal_outer.radii.tl >= 20.0);
        assert!(!has_any_border(&cal_scene));
        assert!(cal_hits.iter().filter(|h| h.id == "today").count() >= 2);
        assert!(cal_hits.iter().any(|h| h.id == "agenda-scrollbar"));
        assert!(cal_hits.iter().any(|h| h.id == "event-link:0"));
        assert!(renderer.render(&cal_scene, None).is_ok());

        let (cal_empty_scene, _) =
            render_calendar_parity(&palette, &style, &CalendarState::default());
        assert!(!has_any_border(&cal_empty_scene));
        assert!(renderer.render(&cal_empty_scene, None).is_ok());

        let long_clip_text = std::iter::once("https://example.com".to_owned())
            .chain((2..=64).map(|n| format!("line{n}")))
            .collect::<Vec<_>>()
            .join("\n");
        let clip_entries = (0..20)
            .map(|i| ClipboardEntry {
                title: if i == 0 { "Palette" } else { "Snippet" },
                mime: "text/plain",
                text: &long_clip_text,
                metadata: "text/plain",
                pinned: i == 0,
                image: None,
            })
            .collect::<Vec<_>>();
        let (clip_scene, clip_hits) = render_clipboard_parity(
            &palette,
            &style,
            &ClipboardState {
                entries: &clip_entries,
                selected: Some(0),
                paused: true,
                confirming_clear: true,
                selected_color_rgba: Some([0xd0, 0xbc, 0xff, 0xff]),
                selected_url: true,
                selected_path: true,
                selected_multiline: true,
                ..ClipboardState::default()
            },
        );
        let (_, clip_outer) = first_solid_rect(&clip_scene);
        assert!(clip_outer.radii.tl >= 20.0);
        assert!(!has_any_border(&clip_scene));
        assert!(clip_hits.iter().any(|h| h.id == "history-scrollbar"));
        assert!(clip_hits.iter().any(|h| h.id == "preview-scrollbar"));
        assert!(clip_hits.iter().any(|h| h.id == "clear-confirm"));
        let chip_rects: Vec<Rect> = [
            "clip-filter:all",
            "clip-filter:pinned",
            "clip-filter:images",
            "clip-filter:links",
        ]
        .into_iter()
        .map(|id| {
            clip_hits
                .iter()
                .find(|h| h.id == id)
                .unwrap_or_else(|| panic!("missing clip chip {id}"))
                .rect
        })
        .collect();
        for i in 0..chip_rects.len() {
            for j in (i + 1)..chip_rects.len() {
                assert!(!rects_overlap(chip_rects[i], chip_rects[j]));
            }
        }
        assert!(renderer.render(&clip_scene, None).is_ok());

        let wp_tiles = [
            WallpaperTile {
                path: "/walls/dir",
                name: "Nature",
                directory: true,
                ..WallpaperTile::default()
            },
            WallpaperTile {
                path: "color:#211f26",
                name: "Caelestia",
                active: false,
                favorite: true,
                ..WallpaperTile::default()
            },
            WallpaperTile {
                path: "color:#d0bcff",
                name: "Lavender",
                active: false,
                favorite: false,
                ..WallpaperTile::default()
            },
        ];
        let (wp_scene, wp_hits) = render_wallpaper_parity(
            &palette,
            &style,
            &WallpaperState {
                tiles: &wp_tiles,
                can_navigate_up: true,
                palette_name: "Kaze-Caelestia",
                monitor_menu_open: true,
                monitor_options: &["ALL", "DP-1"],
                ..WallpaperState::default()
            },
        );
        let (_, wp_outer) = first_solid_rect(&wp_scene);
        assert!(wp_outer.radii.tl >= 20.0);
        assert!(!has_any_border(&wp_scene));
        let wp_toolbar_ids = [
            "navigate-up",
            "random",
            "favorites-filter",
            "favorite-current",
            "crop",
            "monitor",
            "sort",
            "color",
            "refresh",
            "close",
            "flatten",
            "palette",
        ];
        let mut wp_toolbar_rects = Vec::new();
        for id in wp_toolbar_ids {
            let hit = wp_hits
                .iter()
                .find(|h| h.id == id)
                .unwrap_or_else(|| panic!("missing wp hit {id}"));
            wp_toolbar_rects.push((id, hit.rect));
        }
        for i in 0..wp_toolbar_rects.len() {
            for j in (i + 1)..wp_toolbar_rects.len() {
                assert!(
                    !rects_overlap(wp_toolbar_rects[i].1, wp_toolbar_rects[j].1),
                    "caelestia wp toolbar overlap: {} vs {}",
                    wp_toolbar_rects[i].0,
                    wp_toolbar_rects[j].0
                );
            }
        }
        for id in [
            "palette-source/0",
            "palette-source/1",
            "palette-source/2",
            "theme-mode/0",
            "theme-mode/1",
            "theme-mode/2",
            "monitor-select:DP-1",
        ] {
            assert!(wp_hits.iter().any(|h| h.id == id), "missing wp hit {id}");
        }
        assert!(renderer.render(&wp_scene, None).is_ok());

        let wp_active_tiles = [
            WallpaperTile {
                path: "color:#211f26",
                name: "Caelestia",
                active: true,
                favorite: true,
                ..WallpaperTile::default()
            },
            WallpaperTile {
                path: "color:#d0bcff",
                name: "Lavender",
                active: false,
                favorite: false,
                ..WallpaperTile::default()
            },
        ];
        let (wp_active_scene, wp_active_hits) = render_wallpaper_parity(
            &palette,
            &style,
            &WallpaperState {
                tiles: &wp_active_tiles,
                selected: Some(0),
                ..WallpaperState::default()
            },
        );
        assert!(has_any_border(&wp_active_scene));
        assert!(wp_active_hits.iter().any(|h| h.id == "favorite:0"));
        assert!(renderer.render(&wp_active_scene, None).is_ok());

        let (wp_color_scene, wp_color_hits) = render_wallpaper_parity(
            &palette,
            &style,
            &WallpaperState {
                tiles: &wp_tiles,
                color_picker_open: true,
                ..WallpaperState::default()
            },
        );
        assert!(!has_any_border(&wp_color_scene));
        assert!(wp_color_hits
            .iter()
            .any(|h| h.id.starts_with("color-preset:")));
        assert!(renderer.render(&wp_color_scene, None).is_ok());

        let wins = [
            OverviewWindowCard {
                id: "w1",
                title: "Editor",
                app_id: "nvim",
                focused: false,
            },
            OverviewWindowCard {
                id: "w2",
                title: "Browser",
                app_id: "firefox",
                focused: false,
            },
        ];
        let workspaces = [
            OverviewWorkspaceCard {
                id: 1,
                name: "1: Code",
                active: false,
                urgent: true,
                windows: &wins,
            },
            OverviewWorkspaceCard {
                id: 2,
                name: "2: Notes",
                active: false,
                urgent: false,
                windows: &[],
            },
        ];
        let (ov_scene, ov_hits) = render_overview_parity(
            &palette,
            &style,
            &OverviewState {
                workspaces: &workspaces,
                selected_workspace: 99,
                focused_window: None,
                search: "Ed",
                ..OverviewState::default()
            },
        );
        let (_, ov_outer) = first_solid_rect(&ov_scene);
        assert!(ov_outer.radii.tl >= 20.0);
        assert!(!has_any_border(&ov_scene));
        assert!(ov_hits.iter().any(|h| h.id == "overview-search"));
        assert!(ov_hits.iter().any(|h| h.id == "overview-search/clear"));
        assert!(ov_hits.iter().any(|h| h.id == "overview-ws:1"));
        assert!(ov_hits.iter().any(|h| h.id == "overview-win:w1"));
        assert!(renderer.render(&ov_scene, None).is_ok());

        let (ov_small_scene, _) = render_overview_parity(
            &palette,
            &style,
            &OverviewState {
                output_width: 320,
                output_height: 240,
                workspaces: &workspaces,
                selected_workspace: 0,
                focused_window: Some(0),
                ..OverviewState::default()
            },
        );
        assert!(renderer.render(&ov_small_scene, None).is_ok());

        let active_wins = [OverviewWindowCard {
            id: "w1",
            title: "Editor",
            app_id: "nvim",
            focused: true,
        }];
        let active_ws = [OverviewWorkspaceCard {
            id: 1,
            name: "1: Code",
            active: true,
            urgent: false,
            windows: &active_wins,
        }];
        let (ov_active_scene, ov_active_hits) = render_overview_parity(
            &palette,
            &style,
            &OverviewState {
                workspaces: &active_ws,
                selected_workspace: 0,
                focused_window: Some(0),
                ..OverviewState::default()
            },
        );
        let win_pos = ov_active_hits
            .iter()
            .position(|h| h.id == "overview-win:w1")
            .expect("active win hit");
        let close_pos = ov_active_hits
            .iter()
            .position(|h| h.id == "overview-win-close:w1")
            .expect("active win close hit");
        assert!(close_pos > win_pos);
        assert!(renderer.render(&ov_active_scene, None).is_ok());

        let sw_items = [
            SwitcherItem {
                title: "Terminal",
                subtitle: "foot",
                minimized: false,
                ..SwitcherItem::default()
            },
            SwitcherItem {
                title: "Docs",
                subtitle: "zathura",
                minimized: true,
                ..SwitcherItem::default()
            },
        ];
        for mode in [
            SwitcherMode::Carousel,
            SwitcherMode::Compact,
            SwitcherMode::Grid,
            SwitcherMode::Icons,
        ] {
            let (sw_scene, sw_hits) = render_switcher_parity(
                &palette,
                &style,
                &SwitcherState {
                    mode,
                    items: &sw_items,
                    selected: 0,
                    scope_label: Some("Workspace"),
                    ..SwitcherState::default()
                },
            );
            assert!(sw_hits.iter().any(|h| h.id == "scope"));
            assert!(sw_hits.iter().any(|h| h.id == "window:0"));
            assert!(renderer.render(&sw_scene, None).is_ok());
        }
    }
}

#[test]
fn sharp_angular_preset_keeps_zero_radius_and_visible_borders() {
    let palette = Palette::dark_default();
    let style = sharp_style();
    let renderer = SoftwareRenderer::new(1.0);

    let (osd_scene, _) = render_osd_parity(&palette, &style, &OsdState::default());
    let (_, osd_outer) = first_solid_rect(&osd_scene);
    assert_eq!(osd_outer.radii.tl, 0.0);
    assert!(osd_outer.border_width > 0.0);
    assert!(renderer.render(&osd_scene, None).is_ok());

    let (toast_scene, _) = render_toast_parity(&palette, &style, &ToastState::default());
    let (_, toast_outer) = first_solid_rect(&toast_scene);
    assert_eq!(toast_outer.radii.tl, 0.0);
    assert!(toast_outer.border_width > 0.0);
    assert!(renderer.render(&toast_scene, None).is_ok());

    let (cal_scene, _) = render_calendar_parity(&palette, &style, &CalendarState::default());
    let (_, cal_outer) = first_solid_rect(&cal_scene);
    assert_eq!(cal_outer.radii.tl, 0.0);
    assert!(cal_outer.border_width > 0.0);
    assert!(renderer.render(&cal_scene, None).is_ok());

    let (clip_scene, _) = render_clipboard_parity(&palette, &style, &ClipboardState::default());
    let (_, clip_outer) = first_solid_rect(&clip_scene);
    assert_eq!(clip_outer.radii.tl, 0.0);
    assert!(clip_outer.border_width > 0.0);
    assert!(renderer.render(&clip_scene, None).is_ok());

    let (wp_scene, _) = render_wallpaper_parity(&palette, &style, &WallpaperState::default());
    let (_, wp_outer) = first_solid_rect(&wp_scene);
    assert_eq!(wp_outer.radii.tl, 0.0);
    assert!(wp_outer.border_width > 0.0);
    assert!(renderer.render(&wp_scene, None).is_ok());

    let (ov_scene, _) = render_overview_parity(&palette, &style, &OverviewState::default());
    let (_, ov_outer) = first_solid_rect(&ov_scene);
    assert_eq!(ov_outer.radii.tl, 0.0);
    assert!(ov_outer.border_width > 0.0);
    assert!(renderer.render(&ov_scene, None).is_ok());
}

#[test]
fn caelestia_clamped_toast_keeps_reply_footer_and_progress_clear_without_overflow() {
    let style = caelestia_style();
    let renderer = SoftwareRenderer::new(1.0);
    let actions = [
        ToastAction {
            key: "a1",
            label: "Open Workspace Details",
        },
        ToastAction {
            key: "a2",
            label: "Approve Request",
        },
        ToastAction {
            key: "a3",
            label: "Snooze 30 Minutes",
        },
        ToastAction {
            key: "a4",
            label: "Mute Conversation",
        },
        ToastAction {
            key: "a5",
            label: "Archive Thread",
        },
        ToastAction {
            key: "a6",
            label: "Mark As Read",
        },
        ToastAction {
            key: "a7",
            label: "Copy Diagnostic Link",
        },
        ToastAction {
            key: "a8",
            label: "Escalate Incident",
        },
    ];
    for palette in [Palette::dark_default(), Palette::light_default()] {
        for urgency in [ToastUrgency::Normal, ToastUrgency::Critical] {
            let mut reply_input = TextInput::new("Looking into it");
            reply_input.set_preedit("...");
            let state = ToastState {
                app: "Slack",
                summary: "Very long wrapped notification summary that spans two lines cleanly",
                body: "First line of body detail.\nSecond line of body detail with extra words.\nThird line of body detail to push total height toward clamp.",
                actions: &actions,
                urgency,
                timeout_fraction: Some(0.62),
                opacity: 1.0,
                width: 340.0,
                scale: 1.0,
                border: false,
                border_width: Some(0.0),
                reply_active: true,
                reply_input: Some(&reply_input),
                reply_text: "Looking into it",
                group_count: Some(5),
                ..ToastState::default()
            };
            let (scene, hits) = render_toast_parity(&palette, &style, &state);
            let (outer_rect, _) = first_solid_rect(&scene);
            assert!(outer_rect.height <= 380.5);
            assert!(!has_any_border(&scene));
            let ops = &scene.paint_scene.as_ref().expect("paint scene").ops;
            let track_rect = ops
                .iter()
                .rev()
                .find_map(|op| match op {
                    kaze_render::PaintOp::Rect { rect, style, .. }
                        if style.cutout.is_none() && rect.height <= 5.0 && rect.width >= 200.0 =>
                    {
                        Some(Rect {
                            x: rect.x,
                            y: rect.y,
                            width: rect.width,
                            height: rect.height,
                        })
                    }
                    _ => None,
                })
                .expect("expressive toast progress track");
            for id in ["close", "reply-input", "reply-send", "reply-cancel"] {
                let hit = hits
                    .iter()
                    .find(|h| h.id == id)
                    .unwrap_or_else(|| panic!("missing toast hit {id}"));
                assert!(
                    hit.rect.y >= outer_rect.y
                        && hit.rect.y + hit.rect.height <= outer_rect.y + outer_rect.height + 0.5,
                    "hit {id} overflows toast bounds: {:?} vs {:?}",
                    hit.rect,
                    outer_rect
                );
                assert!(
                    hit.rect.y + hit.rect.height <= track_rect.y + 0.5,
                    "hit {id} collides with progress track: {:?} vs {:?}",
                    hit.rect,
                    track_rect
                );
            }
            for hit in hits.iter().filter(|h| h.id.starts_with("action:")) {
                assert!(
                    hit.rect.y + hit.rect.height <= track_rect.y + 0.5,
                    "action hit {} collides with progress track: {:?} vs {:?}",
                    hit.id,
                    hit.rect,
                    track_rect
                );
            }
            assert!(renderer.render(&scene, None).is_ok());
        }
    }
}

#[test]
fn expressive_search_field_deduplicates_hits_and_mirrors_rtl_without_overlap() {
    let palette = Palette::dark_default();
    let mut style = caelestia_style();
    style.runtime.rtl = true;
    let renderer = SoftwareRenderer::new(1.0);
    let workspaces = [OverviewWorkspaceCard {
        id: 1,
        name: "1: Code",
        active: true,
        urgent: false,
        windows: &[],
    }];
    let (scene, hits) = render_overview_parity(
        &palette,
        &style,
        &OverviewState {
            workspaces: &workspaces,
            search: "Code",
            ..OverviewState::default()
        },
    );
    let search_hits: Vec<_> = hits.iter().filter(|h| h.id == "overview-search").collect();
    assert_eq!(search_hits.len(), 1);
    let clear_hit = hits
        .iter()
        .find(|h| h.id == "overview-search/clear")
        .expect("rtl clear button hit");
    let ops = &scene.paint_scene.as_ref().expect("paint scene").ops;
    let search_glyph = ops
        .iter()
        .find_map(|op| match op {
            kaze_render::PaintOp::Glyph { rect, payload, .. } if payload.name == "search" => {
                Some(Rect {
                    x: rect.x,
                    y: rect.y,
                    width: rect.width,
                    height: rect.height,
                })
            }
            _ => None,
        })
        .expect("search glyph");
    assert!(
        search_glyph.x > clear_hit.rect.x + clear_hit.rect.width,
        "RTL search glyph {:?} must stay right of clear button {:?}",
        search_glyph,
        clear_hit.rect
    );
    assert!(renderer.render(&scene, None).is_ok());
}

#[test]
fn expressive_wallpaper_high_scale_long_palette_never_overlaps_and_osd_no_double_scale() {
    let palette = Palette::dark_default();
    let renderer = SoftwareRenderer::new(1.0);
    for ui_scale in [1.0, 1.25, 1.5] {
        let style = ExtraStyle {
            ui_scale,
            ..caelestia_style()
        };
        let tiles = [WallpaperTile {
            path: "color:#211f26",
            name: "Caelestia",
            active: false,
            favorite: true,
            ..WallpaperTile::default()
        }];
        let (wp_scene, wp_hits) = render_wallpaper_parity(
            &palette,
            &style,
            &WallpaperState {
                tiles: &tiles,
                filter: "cael",
                can_navigate_up: true,
                favorites_only: true,
                palette_name: "Kaze-Caelestia Material Expressive Palette",
                palette_menu_open: true,
                palette_options: &["Kaze-Caelestia", "Kanagawa", "Catppuccin"],
                ..WallpaperState::default()
            },
        );
        assert!(!has_any_border(&wp_scene));
        assert_eq!(wp_hits.iter().filter(|h| h.id == "filter").count(), 1);
        let ids = [
            "navigate-up",
            "filter",
            "flatten",
            "monitor",
            "random",
            "color",
            "sort",
            "refresh",
            "close",
            "palette-source/0",
            "palette-source/2",
            "palette",
            "favorite-current",
            "favorites-filter",
            "crop",
            "theme-mode/0",
            "theme-mode/2",
        ];
        let rects: Vec<(&str, Rect)> = ids
            .into_iter()
            .map(|id| {
                let hit = wp_hits
                    .iter()
                    .find(|h| h.id == id)
                    .unwrap_or_else(|| panic!("missing hit {id} at scale {ui_scale}"));
                (id, hit.rect)
            })
            .collect();
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                assert!(
                    !rects_overlap(rects[i].1, rects[j].1),
                    "wallpaper toolbar overlap at scale {ui_scale}: {} ({:?}) vs {} ({:?})",
                    rects[i].0,
                    rects[i].1,
                    rects[j].0,
                    rects[j].1
                );
            }
        }
        assert!(renderer.render(&wp_scene, None).is_ok());
    }

    let non_expressive = ExtraStyle {
        ui_scale: 1.5,
        ..ExtraStyle::default()
    };
    let (osd_scaled, _) = render_osd_parity_configured(
        &palette,
        &non_expressive,
        &OsdState::default(),
        &OsdConfig {
            scale: 1.0,
            border: true,
            border_color: Some(ColorF::rgba(1.0, 1.0, 1.0, 1.0)),
            border_width: Some(1.0),
        },
    );
    let (_, osd_rect) = first_solid_rect(&osd_scaled);
    assert!(
        (osd_rect.radii.tl - Style::RADIUS_XL * 1.5).abs() < 1.0,
        "OSD radius must not double-scale: got {}",
        osd_rect.radii.tl
    );

    let cael_style = caelestia_style();
    let (short_osd, _) = render_osd_parity_configured(
        &palette,
        &cael_style,
        &OsdState {
            kind: OsdKind::KeyboardLayout("US"),
            vertical: false,
            opacity: 1.0,
        },
        &OsdConfig {
            border: true,
            border_color: Some(ColorF::rgba(1.0, 1.0, 1.0, 1.0)),
            border_width: Some(1.5),
            ..OsdConfig::default()
        },
    );
    let (long_osd, _) = render_osd_parity_configured(
        &palette,
        &cael_style,
        &OsdState {
            kind: OsdKind::Audio {
                level: 0.5,
                muted: false,
                input: false,
                device: Some("Studio Reference Headphones"),
            },
            vertical: false,
            opacity: 1.0,
        },
        &OsdConfig::default(),
    );
    assert!(!has_any_border(&short_osd));
    assert!(long_osd.width > short_osd.width);
    assert!(renderer.render(&short_osd, None).is_ok());
    assert!(renderer.render(&long_osd, None).is_ok());
}

#[test]
fn expressive_overview_close_contrast_keybinds_vm_hub_and_trait_gate() {
    let style = caelestia_style();
    let renderer = SoftwareRenderer::new(1.0);
    for palette in [Palette::dark_default(), Palette::light_default()] {
        let on_primary_container =
            kaze_ui::kit_controls::ControlPalette::convert(palette.on_primary_container);
        let wins = [OverviewWindowCard {
            id: "w1",
            title: "Editor",
            app_id: "nvim",
            focused: true,
        }];
        let workspaces = [OverviewWorkspaceCard {
            id: 1,
            name: "1: Code",
            active: true,
            urgent: false,
            windows: &wins,
        }];
        let (ov_scene, _) = render_overview_parity(
            &palette,
            &style,
            &OverviewState {
                workspaces: &workspaces,
                selected_workspace: 0,
                focused_window: Some(0),
                ..OverviewState::default()
            },
        );
        let ops = &ov_scene.paint_scene.as_ref().expect("paint scene").ops;
        let close_x_color = ops
            .iter()
            .rev()
            .find_map(|op| match op {
                kaze_render::PaintOp::Glyph { payload, .. } if payload.name == "x" => {
                    Some(payload.color)
                }
                _ => None,
            })
            .expect("window close glyph");
        assert_eq!(close_x_color, on_primary_container);
        assert!(renderer.render(&ov_scene, None).is_ok());

        let kb_items = [
            KeybindItem {
                group: "Windows",
                chord: "Super + Q",
                desc: "Close window",
            },
            KeybindItem {
                group: "Shell",
                chord: "Super + Space",
                desc: "Open launcher",
            },
        ];
        let (kb_scene, _) = render_keybinds_parity(
            &palette,
            &style,
            &KeybindsState {
                items: &kb_items,
                selected_index: Some(0),
                ..KeybindsState::default()
            },
        );
        assert!(!has_any_border(&kb_scene));
        assert!(renderer.render(&kb_scene, None).is_ok());

        let vm_items = [VmHubItem {
            name: "arch-test",
            state: "stopped",
            cpus: 4,
            mem_mb: 4096,
            disk: "40G",
            ssh_port: Some(2222),
            distro: "Arch",
            ..VmHubItem::default()
        }];
        let vm_snaps = [VmHubSnapshotItem {
            tag: "clean",
            date: "2026-01-01",
            vm_size: "1.2 GiB",
        }];
        let (vm_scene, _) = render_vm_hub_parity(
            &palette,
            &style,
            &VmHubState {
                items: &vm_items,
                expanded_snapshots_vm: Some("arch-test"),
                snapshots: &vm_snaps,
                ..VmHubState::default()
            },
        );
        assert!(!has_any_border(&vm_scene));
        assert!(renderer.render(&vm_scene, None).is_ok());
    }

    let mut with_button_borders = caelestia_style();
    with_button_borders.runtime.button_borders = true;
    assert!(!is_expressive_tonal(&with_button_borders));
    let (cal_bordered, _) = render_calendar_parity(
        &Palette::dark_default(),
        &with_button_borders,
        &CalendarState::default(),
    );
    assert!(has_any_border(&cal_bordered));
}

#[test]
fn toast_exposes_interactive_group_expand_and_hover_mute_controls() {
    let palette = Palette::dark_default();
    let style = caelestia_style();
    let long_body = "Line one of a detailed notification payload that wraps cleanly across multiple lines so the toast offers an expand toggle for reading the full message without losing context or clipping important details in the body area.";
    let collapsed = ToastState {
        app: "ChatApp",
        summary: "Long alert",
        body: long_body,
        group_count: Some(3),
        expanded: false,
        can_mute_app: true,
        group_expanded: false,
        interaction: Interaction {
            hovered: Some("toast"),
            ..Interaction::default()
        },
        ..ToastState::default()
    };
    let (collapsed_scene, collapsed_hits) = render_toast_parity(&palette, &style, &collapsed);
    assert!(collapsed_hits.iter().any(|h| h.id == "group"));
    assert!(collapsed_hits.iter().any(|h| h.id == "expand"));
    assert!(collapsed_hits.iter().any(|h| h.id == "mute-app"));
    assert!(collapsed_hits.iter().any(|h| h.id == "close"));

    let expanded = ToastState {
        expanded: true,
        group_expanded: true,
        interaction: Interaction::default(),
        ..collapsed
    };
    let (expanded_scene, expanded_hits) = render_toast_parity(&palette, &style, &expanded);
    assert!(expanded_hits.iter().any(|h| h.id == "group"));
    assert!(expanded_hits.iter().any(|h| h.id == "expand"));
    assert!(!expanded_hits.iter().any(|h| h.id == "mute-app"));
    assert!(expanded_scene.height > collapsed_scene.height);
}

#[test]
fn toast_hover_mute_never_shifts_layout_or_app_label() {
    let palette = Palette::dark_default();
    let style = caelestia_style();
    let base = ToastState {
        app: "ChatApp",
        summary: "Ping",
        body: "Short notification body",
        group_count: None,
        expanded: false,
        can_mute_app: true,
        group_expanded: false,
        interaction: Interaction::default(),
        ..ToastState::default()
    };
    let hovered = ToastState {
        interaction: Interaction {
            hovered: Some("toast"),
            ..Interaction::default()
        },
        ..base
    };
    let (idle_scene, idle_hits) = render_toast_parity(&palette, &style, &base);
    let (hover_scene, hover_hits) = render_toast_parity(&palette, &style, &hovered);
    assert_eq!(idle_scene.width, hover_scene.width);
    assert_eq!(idle_scene.height, hover_scene.height);
    assert!(!idle_hits.iter().any(|h| h.id == "mute-app"));
    assert!(hover_hits.iter().any(|h| h.id == "mute-app"));
    let app_origin = |scene: &Scene| {
        scene
            .paint_scene
            .as_ref()
            .expect("paint scene")
            .ops
            .iter()
            .find_map(|op| match op {
                kaze_render::PaintOp::Text { rect, payload, .. } if payload.text == "ChatApp" => {
                    Some((rect.x, rect.y, rect.width, rect.height))
                }
                _ => None,
            })
            .expect("app label op")
    };
    assert_eq!(app_origin(&idle_scene), app_origin(&hover_scene));
}
