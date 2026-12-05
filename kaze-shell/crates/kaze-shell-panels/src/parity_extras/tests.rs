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
