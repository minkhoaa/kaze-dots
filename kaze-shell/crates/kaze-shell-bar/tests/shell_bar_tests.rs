use image::ImageEncoder;
use kaze_render::{Color, SoftwareRenderer};
use kaze_shell_bar::bar::{Bar, BarPosition, BarState, Workspace};
use kaze_shell_bar::dock::{Dock, DockApp, DockState};
use kaze_shell_bar::tooltip::Tooltip;
use kaze_shell_bar::tray_menu::{TrayMenu, TrayMenuItem, TrayMenuView};
use kaze_shell_bar::wallpaper::{wallpaper_scene, WallpaperFillMode};
use kaze_theme::color::RgbaColor;
use kaze_ui::ThemeStyle;

fn style() -> ThemeStyle {
    ThemeStyle {
        surface: RgbaColor::rgb_hex(0x202020),
        surface_variant: RgbaColor::rgb_hex(0x303030),
        primary: RgbaColor::rgb_hex(0x6080ff),
        on_primary: RgbaColor::rgb_hex(0xffffff),
        text: RgbaColor::rgb_hex(0xffffff),
        muted: RgbaColor::rgb_hex(0xaaaaaa),
        outline: RgbaColor::rgb_hex(0x666666),
        danger: RgbaColor::rgb_hex(0xff0000),
        radius: 6.0,
        spacing: 6.0,
        elevation: 2.0,
        typography_scale: 1.0,
        resolved_palette: None,
    }
}

#[test]
fn bar_clicks_and_scene_render() {
    let state = BarState {
        workspaces: vec![Workspace {
            id: 1,
            name: "1".into(),
            active: true,
            ..Workspace::default()
        }],
        ..BarState::default()
    };
    let mut bar = Bar::new(1920, 44, BarPosition::Top, state, &style());
    assert!(bar.dispatch_click(15.0, 20.0).is_some());
    assert!(bar.dispatch_click(1900.0, 20.0).is_some());
    let scene = bar.scene(&style());
    assert_eq!((scene.width, scene.height), (1920, 44));
    if let Ok(pixmap) = SoftwareRenderer::new(1.0).render(&scene, None) {
        assert!(pixmap.data().iter().any(|pixel| *pixel != 0));
    } else {
        panic!("bar rasterization failed");
    }
}

#[test]
fn other_surfaces_are_valid() {
    let mut dock = Dock::new(
        400,
        56,
        DockState {
            apps: vec![DockApp {
                id: "app.test".into(),
                title: "App".into(),
                running: true,
                pinned: true,
            }],
            ..DockState::default()
        },
        &style(),
    );
    assert_eq!(
        (dock.scene(&style()).width, dock.scene(&style()).height),
        (400, 56)
    );
    assert_eq!(
        (
            wallpaper_scene(64, 48, None, WallpaperFillMode::Fill, Color::BLACK).width,
            wallpaper_scene(64, 48, None, WallpaperFillMode::Fill, Color::BLACK).height
        ),
        (64, 48)
    );
    let temp = std::env::temp_dir().join(format!("kaze-shell-bar-{}", std::process::id()));
    if std::fs::create_dir_all(&temp).is_ok() {
        let path = temp.join("pixel.png");
        let mut bytes = Vec::new();
        let encoded = image::codecs::png::PngEncoder::new(&mut bytes).write_image(
            &[255, 0, 0, 255],
            1,
            1,
            image::ExtendedColorType::Rgba8,
        );
        if encoded.is_ok() && std::fs::write(&path, bytes).is_ok() {
            let path = path.to_string_lossy().into_owned();
            let image_scene =
                wallpaper_scene(64, 48, Some(&path), WallpaperFillMode::Fill, Color::BLACK);
            assert_eq!((image_scene.width, image_scene.height), (64, 48));
            assert!(SoftwareRenderer::new(1.0)
                .render(&image_scene, None)
                .is_ok());
        } else {
            panic!("png fixture creation failed");
        }
        let _ = std::fs::remove_dir_all(temp);
    } else {
        panic!("temporary directory creation failed");
    }
    let view = TrayMenuView {
        items: vec![TrayMenuItem::Entry {
            id: 1,
            label: "Open".into(),
            enabled: true,
            checked: Some(true),
            children: vec![TrayMenuItem::Separator],
        }],
    };
    let mut menu = TrayMenu::new(&view, 180, &style());
    assert!(menu.scene(&style()).height > 0);
    let mut tooltip = Tooltip::new("Example", 0.0, 0.0, &style());
    assert!(tooltip.scene(&style()).width > 0);
}

#[test]
fn tooltip_and_tray_menu_anchor_rects_and_submenus() {
    use kaze_shell_bar::tooltip::{
        tooltip_placement_away_from_edge, AnchorRect, TooltipPlacement, XDG_ANCHOR_BOTTOM,
        XDG_ANCHOR_RIGHT, XDG_ANCHOR_TOP, XDG_GRAVITY_BOTTOM, XDG_GRAVITY_TOP,
    };
    use kaze_shell_bar::tray_menu::{
        MenuToggleKind, MenuToggleState, TrayMenuClickOutcome, TrayMenuKey, TrayMenuNavResult,
        TrayMenuNavigator,
    };

    assert_eq!(
        tooltip_placement_away_from_edge("top"),
        TooltipPlacement::Below
    );
    assert_eq!(
        tooltip_placement_away_from_edge("bottom"),
        TooltipPlacement::Above
    );
    assert_eq!(
        tooltip_placement_away_from_edge("left"),
        TooltipPlacement::Right
    );
    assert_eq!(
        tooltip_placement_away_from_edge("right"),
        TooltipPlacement::Left
    );

    let dock_origin = Tooltip::dock_surface_origin("top", (1920, 1080), (400, 60), 8, 0);
    assert_eq!(dock_origin, (760, 8));
    let item_rect = kaze_ui::Rect {
        x: 20.0,
        y: 8.0,
        width: 44.0,
        height: 44.0,
    };
    let screen_anchor = Tooltip::screen_anchor_rect(dock_origin, item_rect);
    let top_pos = Tooltip::layer_position("top", (1920, 1080), screen_anchor, (100, 28), 6);
    assert!(top_pos.1 >= dock_origin.1 + 52);

    let left_origin = Tooltip::dock_surface_origin("left", (1920, 1080), (60, 400), 8, 0);
    let left_anchor = Tooltip::screen_anchor_rect(left_origin, item_rect);
    let left_pos = Tooltip::layer_position("left", (1920, 1080), left_anchor, (100, 28), 6);
    assert!(left_pos.0 > left_anchor.x + left_anchor.width);

    let tip_popup =
        Tooltip::popup_positioning("bottom", AnchorRect::new(100, 4, 40, 40), (80, 28), 6);
    assert_eq!(tip_popup.anchor, XDG_ANCHOR_TOP);
    assert_eq!(tip_popup.gravity, XDG_GRAVITY_TOP);
    assert_eq!(tip_popup.offset, (0, -6));

    let root_popup =
        TrayMenu::root_popup_positioning("top", AnchorRect::new(500, 4, 24, 24), (220, 160), 6);
    assert_eq!(root_popup.anchor, XDG_ANCHOR_BOTTOM);
    assert_eq!(root_popup.gravity, XDG_GRAVITY_BOTTOM);

    let sub_popup = TrayMenu::submenu_popup_positioning((220, 160), 36, (200, 90));
    assert_eq!(sub_popup.anchor, XDG_ANCHOR_RIGHT);
    assert_eq!(sub_popup.anchor_rect, AnchorRect::new(0, 36, 220, 30));

    let flipped = TrayMenu::submenu_layer_rect((1750, 100, 220, 160), 30, (200, 90), (1920, 1080));
    assert_eq!(flipped.0, 1548);

    let items = vec![
        TrayMenuItem::toggle_entry(
            1,
            "Radio On",
            true,
            MenuToggleKind::Radio,
            MenuToggleState::On,
            None,
            Vec::new(),
        ),
        TrayMenuItem::toggle_entry(
            2,
            "Check Mixed",
            true,
            MenuToggleKind::Checkmark,
            MenuToggleState::Indeterminate,
            None,
            Vec::new(),
        ),
        TrayMenuItem::toggle_entry(
            3,
            "Disabled",
            false,
            MenuToggleKind::Checkmark,
            MenuToggleState::Off,
            None,
            Vec::new(),
        ),
        TrayMenuItem::toggle_entry(
            4,
            "Submenu",
            true,
            MenuToggleKind::None,
            MenuToggleState::Off,
            Some("settings".into()),
            vec![TrayMenuItem::Entry {
                id: 41,
                label: "Child".into(),
                enabled: true,
                checked: None,
                children: Vec::new(),
            }],
        ),
    ];
    let mut menu = TrayMenu::level_with_interaction(&items, 220, &style(), None, 0.0);
    let scene = menu.scene(&style());
    let paint = scene.paint_scene.as_ref().expect("tray paint scene");
    let glyphs: Vec<&str> = paint
        .ops
        .iter()
        .filter_map(|op| match op {
            kaze_render::PaintOp::Glyph { payload, .. } => Some(payload.name.as_str()),
            _ => None,
        })
        .collect();
    assert!(glyphs.contains(&"circle"));
    assert!(glyphs.contains(&"minus"));
    assert!(glyphs.contains(&"rectangle"));
    assert!(glyphs.contains(&"settings"));
    assert!(glyphs.contains(&"chevron-right"));

    let mut nav = TrayMenuNavigator::default();
    let disabled_y = menu.entry_visual_y(2).expect("disabled y") + 10.0;
    assert_eq!(
        nav.handle_click(&items, 0, 220, &style(), 40.0, disabled_y),
        TrayMenuClickOutcome::IgnoredDisabled
    );
    assert_eq!(
        nav.handle_key(&items, 0, 220, &style(), TrayMenuKey::Down),
        TrayMenuNavResult::Redraw
    );
    assert_eq!(nav.root_hovered, Some(0));
    assert_eq!(
        nav.handle_key(&items, 0, 220, &style(), TrayMenuKey::Down),
        TrayMenuNavResult::Redraw
    );
    assert_eq!(nav.root_hovered, Some(1));
    assert_eq!(
        nav.handle_key(&items, 0, 220, &style(), TrayMenuKey::Down),
        TrayMenuNavResult::Redraw
    );
    assert_eq!(nav.root_hovered, Some(3));
    assert_eq!(
        nav.handle_key(&items, 0, 220, &style(), TrayMenuKey::Right),
        TrayMenuNavResult::Redraw
    );
    assert_eq!(nav.submenu_path, vec![3]);
    assert_eq!(
        nav.handle_key(&items, 1, 220, &style(), TrayMenuKey::Enter),
        TrayMenuNavResult::Activated(41)
    );
    assert_eq!(
        nav.handle_key(&items, 1, 220, &style(), TrayMenuKey::Left),
        TrayMenuNavResult::Redraw
    );
    assert!(nav.submenu_path.is_empty());
    assert_eq!(
        nav.handle_key(&items, 0, 220, &style(), TrayMenuKey::Escape),
        TrayMenuNavResult::Closed
    );

    let long_items: Vec<TrayMenuItem> = (0..25)
        .map(|i| TrayMenuItem::Entry {
            id: i + 1,
            label: format!("Item {i}"),
            enabled: true,
            checked: None,
            children: Vec::new(),
        })
        .collect();
    let long_menu = TrayMenu::level_with_interaction(&long_items, 220, &style(), None, 0.0);
    assert!(long_menu.max_scroll() > 0.0);
    assert!(nav.handle_scroll(&long_items, 0, 220, &style(), 60.0));
    assert_eq!(nav.root_scroll, 60.0);
}

#[test]
fn dock_magnification_vertical_layout_drag_reorder_and_multiwindow() {
    use kaze_config::config_types::{DockConfig, DockEdge, DockLauncherPosition};
    use kaze_shell_bar::dock::{
        dock_magnification_scale, DockAppMeta, DockClickOutcome, DockMenuEntryId, DockWindowInfo,
    };
    use kaze_ui::Point;

    let center_scale = dock_magnification_scale(100.0, 100.0, 50.0, 1.5);
    let neighbor_scale = dock_magnification_scale(100.0, 150.0, 50.0, 1.5);
    let far_scale = dock_magnification_scale(100.0, 250.0, 50.0, 1.5);
    assert!((center_scale - 1.5).abs() < 0.001);
    assert!(neighbor_scale > 1.0 && neighbor_scale < center_scale);
    assert_eq!(far_scale, 1.0);

    let cfg = DockConfig {
        position: DockEdge::Left,
        icon_size: 40,
        magnification: true,
        magnification_scale: 1.5,
        active_scale: 1.0,
        inactive_scale: 1.0,
        launcher_position: DockLauncherPosition::Start,
        show_instance_count: true,
        ..DockConfig::default()
    };
    let state = DockState {
        apps: vec![
            DockApp {
                id: "a.desktop".into(),
                title: "Alpha".into(),
                running: true,
                pinned: true,
            },
            DockApp {
                id: "b.desktop".into(),
                title: "Beta".into(),
                running: false,
                pinned: true,
            },
            DockApp {
                id: "c.desktop".into(),
                title: "Gamma".into(),
                running: true,
                pinned: false,
            },
        ],
        ..DockState::default()
    };
    let mut dock = Dock::new(120, 420, state, &style()).with_config(&cfg);
    dock.set_app_meta(
        "a.desktop",
        DockAppMeta {
            windows: vec![
                DockWindowInfo {
                    id: "w1".into(),
                    title: "Alpha 1".into(),
                    active: true,
                    minimized: false,
                },
                DockWindowInfo {
                    id: "w2".into(),
                    title: "Alpha 2".into(),
                    active: false,
                    minimized: false,
                },
            ],
            desktop_actions: Vec::new(),
        },
    );
    let rec = dock.recommended_size();
    assert!(rec.1 > rec.0);
    let _ = dock.draw_list(&style());
    let first_app_center = dock.hovered_hit_rect();
    assert!(first_app_center.is_none());

    assert_eq!(
        dock.resolve_primary_click("launcher"),
        Some(DockClickOutcome::ToggleLauncher)
    );
    assert_eq!(
        dock.resolve_primary_click("a.desktop"),
        Some(DockClickOutcome::FocusWindow("w2".into()))
    );
    assert_eq!(
        dock.resolve_primary_click("b.desktop"),
        Some(DockClickOutcome::Launch("b.desktop".into()))
    );

    let entries = dock.context_menu_entries(0);
    assert!(entries.iter().any(|e| e.id == DockMenuEntryId::NewWindow));
    assert!(entries.iter().any(|e| e.id == DockMenuEntryId::TogglePin));
    assert!(entries
        .iter()
        .any(|e| e.id == DockMenuEntryId::CloseAllWindows));

    assert!(dock.set_pointer_pos(Some(Point { x: 40.0, y: 210.0 })));
    let scales = dock.item_scales();
    assert_eq!(scales.len(), 4);
    assert!(scales.iter().any(|&s| s > 1.05));
    let _ = dock.draw_list(&style());

    let y0 = 150.0;
    let y1 = 230.0;
    assert!(dock.begin_drag(0, Point { x: 40.0, y: y0 }));
    assert!(!dock.begin_drag(2, Point { x: 40.0, y: y1 }));
    let target = dock
        .update_drag(Point { x: 40.0, y: y1 })
        .expect("drag target");
    assert_eq!(target, 1);
    let reordered = dock.commit_drag().expect("committed");
    assert_eq!(reordered, vec!["b.desktop", "a.desktop"]);
}

#[test]
fn hover_pill_z_order_cached_bar_layout_and_vertical_widgets() {
    use kaze_config::config_types::{BarCapsuleGroupStyle, BarConfig, WidgetConfig};
    use kaze_config::widget_setting_value::WidgetSettingValue;
    use kaze_render::PaintOp;
    use kaze_shell_bar::auto_hide::{
        effective_auto_hide_delay_ms, resolve_bar_layer, wants_pinned_visible, AutoHideController,
    };
    use kaze_shell_bar::parity_bar::{paint_configured_bar_scene_with_motion, BarMotion};
    use kaze_shell_bar::widget::{BarSnapshot, WindowSnapshot, WorkspaceSnapshot};
    use kaze_shell_bar::widget_factory::build_configured_bar;
    use kaze_shell_bar::widgets_system::create_system_widget;

    let mut cfg = BarConfig {
        background_opacity: 0.0,
        hover_highlight: true,
        start_widgets: vec!["clock".into(), "active_window".into()],
        center_widgets: Vec::new(),
        end_widgets: vec!["notifications".into()],
        widget_capsule_groups: vec![BarCapsuleGroupStyle {
            id: "grp".into(),
            members: vec!["clock".into()],
            ..BarCapsuleGroupStyle::default()
        }],
        ..BarConfig::default()
    };
    let mut clock_cfg = WidgetConfig::default();
    clock_cfg.settings.insert(
        "vertical_format".into(),
        WidgetSettingValue::String("%H\n%M".into()),
    );
    let mut bar = build_configured_bar(
        &cfg,
        &std::collections::BTreeMap::from([("clock".into(), clock_cfg.clone())]),
        800,
        38,
    );
    let snapshot = BarSnapshot {
        clock: "09:45".into(),
        unix_seconds: 1_700_000_000,
        active_window_title: "Terminal".into(),
        active_window_class: "foot".into(),
        ..BarSnapshot::default()
    };
    let _ = bar.scene(&snapshot, &style());
    assert_eq!(bar.layout_rebuild_count(), 1);
    let hit_rect = bar.hits()[0].rect;
    assert!(bar.set_hover(hit_rect.x + 2.0, hit_rect.y + 2.0));
    bar.set_motion(BarMotion {
        hover_pill: Some((hit_rect, 1.0)),
        ..BarMotion::default()
    });
    let scene_animated = bar.scene(&snapshot, &style());
    assert_eq!(bar.layout_rebuild_count(), 1);

    let ops = &scene_animated
        .paint_scene
        .as_ref()
        .expect("paint scene")
        .ops;
    let first_text_idx = ops
        .iter()
        .position(|op| matches!(op, PaintOp::Text { .. }))
        .expect("text op");
    let hover_rect_idx = ops
        .iter()
        .position(|op| matches!(op, PaintOp::Rect { style, .. } if matches!(style.fill, kaze_render::core::styles::FillStyle::Solid(c) if (c.a - 0.1).abs() < 0.01)))
        .expect("hover pill rect");
    assert!(hover_rect_idx < first_text_idx);

    let (scene2, _) = paint_configured_bar_scene_with_motion(
        &cfg,
        (800, 38),
        &bar.start,
        &bar.center,
        &bar.end,
        &snapshot,
        &style(),
        Some(&(0, None)),
        &bar.widget_configs,
        BarMotion {
            hover_pill: Some((hit_rect, 1.0)),
            ..BarMotion::default()
        },
    );
    let ops2 = &scene2.paint_scene.as_ref().expect("paint scene 2").ops;
    let first_text_2 = ops2
        .iter()
        .position(|op| matches!(op, PaintOp::Text { .. }))
        .expect("text op 2");
    let hover_rect_2 = ops2
        .iter()
        .position(|op| matches!(op, PaintOp::Rect { style, .. } if matches!(style.fill, kaze_render::core::styles::FillStyle::Solid(c) if (c.a - 0.1).abs() < 0.01)))
        .expect("hover pill rect 2");
    assert!(hover_rect_2 < first_text_2);

    cfg.position = "left".into();
    let vbar = build_configured_bar(
        &cfg,
        &std::collections::BTreeMap::from([("clock".into(), clock_cfg)]),
        38,
        600,
    );
    let (vscene, _) = paint_configured_bar_scene_with_motion(
        &cfg,
        (38, 600),
        &vbar.start,
        &vbar.center,
        &vbar.end,
        &snapshot,
        &style(),
        None,
        &vbar.widget_configs,
        BarMotion::default(),
    );
    let texts: Vec<&str> = vscene
        .paint_scene
        .as_ref()
        .expect("vscene")
        .ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::Text { payload, .. } => Some(payload.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(!texts.contains(&"Terminal"));
    assert!(texts.len() >= 2);

    let clock_widget = create_system_widget("clock", "clock", &cfg, None).expect("clock");
    assert_eq!(clock_widget.view(&snapshot).label.as_deref(), Some("22:13"));

    assert_eq!(resolve_bar_layer("auto", false), "top");
    assert_eq!(resolve_bar_layer("auto", true), "overlay");
    assert_eq!(resolve_bar_layer("overlay", false), "overlay");
    let auto_cfg = BarConfig {
        auto_hide: true,
        auto_hide_delay_ms: 350,
        ..BarConfig::default()
    };
    assert_eq!(effective_auto_hide_delay_ms(&auto_cfg), 350);

    let mut hide_ctrl = AutoHideController::default();
    assert!(hide_ctrl.on_enter());
    assert!(!hide_ctrl.on_leave(1000, 350));
    assert!(!hide_ctrl.poll_deadline(1200));
    assert!(hide_ctrl.poll_deadline(1350));
    assert!(!hide_ctrl.revealed);

    let snap_empty_ws = BarSnapshot {
        workspaces: vec![WorkspaceSnapshot {
            id: 1,
            name: "dev".into(),
            active: true,
            ..WorkspaceSnapshot::default()
        }],
        windows: vec![WindowSnapshot {
            id: "w1".into(),
            workspace_id: 2,
            minimized: false,
            ..WindowSnapshot::default()
        }],
        ..BarSnapshot::default()
    };
    assert!(wants_pinned_visible(&snap_empty_ws, false, None));
}

#[test]
fn taskbar_active_window_wallpaper_span_and_backdrop() {
    use kaze_config::config_types::{
        BackdropConfig, WallpaperConfig, WallpaperFillMode as CfgFill,
    };
    use kaze_config::widget_setting_value::WidgetSettingValue;
    use kaze_shell_bar::backdrop::{BackdropSurfaceModel, BACKDROP_NAMESPACE};
    use kaze_shell_bar::wallpaper::{
        compute_wallpaper_span_params, is_solid_color_spec, parse_solid_color,
        sample_wallpaper_span, wallpaper_scene_with_span, wallpaper_transition_duration_ms,
        OutputRect, WallpaperFillMode,
    };
    use kaze_shell_bar::widget::{BarEvent, BarSnapshot, WindowSnapshot, WorkspaceSnapshot};
    use kaze_shell_bar::widget_action::WidgetAction;
    use kaze_shell_bar::widget_factory::create_widget;
    use kaze_shell_bar::widget_gesture::Gesture;
    use kaze_shell_bar::widgets_shell::{
        resolve_taskbar_click, taskbar_context_menu_entries, TaskbarClickAction,
    };

    let mut taskbar_cfg = kaze_config::config_types::WidgetConfig::default();
    taskbar_cfg.settings.insert(
        "only_current_workspace".into(),
        WidgetSettingValue::Bool(true),
    );
    let bar_cfg = kaze_config::config_types::BarConfig::default();
    let taskbar = create_widget(
        "taskbar",
        &bar_cfg,
        &std::collections::BTreeMap::from([("taskbar".into(), taskbar_cfg)]),
    )
    .expect("taskbar");

    let mut snap = BarSnapshot {
        workspaces: vec![
            WorkspaceSnapshot {
                id: 5,
                name: "code".into(),
                active: true,
                ..WorkspaceSnapshot::default()
            },
            WorkspaceSnapshot {
                id: 6,
                name: "web".into(),
                active: false,
                ..WorkspaceSnapshot::default()
            },
        ],
        windows: vec![
            WindowSnapshot {
                id: "win-code".into(),
                title: "Editor".into(),
                app_id: "foot".into(),
                workspace_id: 0,
                active: true,
                urgent: false,
                minimized: false,
            },
            WindowSnapshot {
                id: "win-web".into(),
                title: "Browser".into(),
                app_id: "firefox".into(),
                workspace_id: 0,
                active: false,
                urgent: false,
                minimized: false,
            },
        ],
        active_window_title: "Editor".into(),
        active_window_class: "foot".into(),
        ..BarSnapshot::default()
    };
    snap.window_workspaces
        .insert("win-code".into(), "code".into());
    snap.window_workspaces
        .insert("win-web".into(), "web".into());
    snap.app_icon_paths
        .insert("foot".into(), "/usr/share/icons/foot.png".into());

    let tview = taskbar.view(&snap);
    assert_eq!(tview.sub_items.len(), 1);
    assert_eq!(tview.sub_items[0].id, "win-code");
    assert_eq!(
        tview.sub_items[0].icon.as_deref(),
        Some("/usr/share/icons/foot.png")
    );
    assert_eq!(
        resolve_taskbar_click(&snap, "win-code"),
        Some(TaskbarClickAction::Minimize("win-code".into()))
    );
    assert_eq!(
        resolve_taskbar_click(&snap, "win-web"),
        Some(TaskbarClickAction::Focus("win-web".into()))
    );
    assert_eq!(
        taskbar.on_sub_item_gesture("win-code", Gesture::Right, 12.0, 14.0),
        Some(BarEvent::WidgetAction {
            widget_name: "taskbar".into(),
            action: WidgetAction::Ipc {
                verb: "taskbar-context-menu".into(),
                args: "win-code".into(),
            },
            anchor_x: 12.0,
            anchor_y: 14.0,
        })
    );
    assert!(!taskbar_context_menu_entries(&snap, "win-code", false).is_empty());

    let aw = create_widget(
        "active_window",
        &bar_cfg,
        &std::collections::BTreeMap::new(),
    )
    .expect("active_window");
    let aw_view = aw.view(&snap);
    assert_eq!(aw_view.icon.as_deref(), Some("/usr/share/icons/foot.png"));

    assert!(is_solid_color_spec("color:#112233"));
    assert_eq!(
        parse_solid_color("color:#112233"),
        Some(Color::rgba(0x11, 0x22, 0x33, 255))
    );
    let solid_scene = wallpaper_scene_with_span(
        100,
        50,
        Some("color:#ff00aa"),
        WallpaperFillMode::Span,
        Color::BLACK,
        None,
    );
    let solid_raster =
        kaze_render::render_paint_scene(solid_scene.paint_scene.as_ref().expect("solid scene"))
            .expect("raster");
    let px = solid_raster.pixel(10, 10).expect("px");
    assert_eq!([px.red(), px.green(), px.blue()], [0xff, 0x00, 0xaa]);

    let outputs = [
        OutputRect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        },
        OutputRect {
            x: 100,
            y: 0,
            width: 100,
            height: 100,
        },
    ];
    let left_span = compute_wallpaper_span_params(&outputs, 0).expect("left span");
    let right_span = compute_wallpaper_span_params(&outputs, 1).expect("right span");
    assert_eq!(left_span.total_width, 200.0);
    assert_eq!(left_span.offset_x, 0.0);
    assert_eq!(right_span.offset_x, 100.0);

    let span_img = image::RgbaImage::from_fn(200, 100, |x, _| {
        if x < 100 {
            image::Rgba([250, 0, 0, 255])
        } else {
            image::Rgba([0, 0, 250, 255])
        }
    });
    let left_tex =
        sample_wallpaper_span(&span_img, (100, 100), left_span, Color::BLACK).expect("left");
    let right_tex =
        sample_wallpaper_span(&span_img, (100, 100), right_span, Color::BLACK).expect("right");
    assert_eq!(left_tex.pixels[0..3], [250, 0, 0]);
    assert_eq!(right_tex.pixels[0..3], [0, 0, 250]);

    let wp_cfg = WallpaperConfig {
        fill_mode: CfgFill::Span,
        transition_duration_ms: 800.0,
        ..WallpaperConfig::default()
    };
    assert_eq!(wallpaper_transition_duration_ms(&wp_cfg), 800.0);

    let bd_cfg = BackdropConfig {
        enabled: true,
        blur_intensity: 0.5,
        tint_intensity: 0.3,
    };
    assert!(BackdropSurfaceModel::is_active(&bd_cfg, true));
    let model = BackdropSurfaceModel::from_config(
        "DP-1",
        (64, 48),
        &bd_cfg,
        &wp_cfg,
        Some("color:#204060".into()),
        Color::BLACK,
        Color::BLACK,
        None,
    );
    assert_eq!(model.namespace, BACKDROP_NAMESPACE);
    assert_eq!(model.surface_id(), "kaze-backdrop:DP-1");
    assert_eq!(model.scene().width, 64);
}

#[test]
fn dock_magnification_edges_and_drag_reorder_boundaries() {
    use kaze_config::config_types::{DockConfig, DockEdge, DockLauncherPosition};
    use kaze_shell_bar::dock::dock_magnification_scale;
    use kaze_ui::Point;

    assert_eq!(dock_magnification_scale(10.0, 10.0, 0.0, 1.5), 1.0);
    assert_eq!(dock_magnification_scale(10.0, 10.0, 40.0, 1.0), 1.0);
    assert_eq!(dock_magnification_scale(10.0, 70.0, 40.0, 1.5), 1.0);
    assert!((dock_magnification_scale(10.0, 10.0, 40.0, 1.5) - 1.5).abs() < 1e-4);

    let mut empty_dock = Dock::new(120, 56, DockState::default(), &style());
    assert!(!empty_dock.begin_drag(0, Point { x: 20.0, y: 20.0 }));
    assert_eq!(empty_dock.update_drag(Point { x: 40.0, y: 20.0 }), None);
    assert_eq!(empty_dock.commit_drag(), None);

    let single_state = DockState {
        apps: vec![
            DockApp {
                id: "pinned.one".into(),
                title: "Pinned One".into(),
                running: true,
                pinned: true,
            },
            DockApp {
                id: "transient.two".into(),
                title: "Transient".into(),
                running: true,
                pinned: false,
            },
        ],
        ..DockState::default()
    };
    let mut single_dock = Dock::new(200, 56, single_state, &style()).with_config(&DockConfig {
        position: DockEdge::Bottom,
        magnification: true,
        magnification_scale: 1.45,
        ..DockConfig::default()
    });
    let (w, h) = single_dock.recommended_size();
    single_dock.size = (w, h);
    assert!(single_dock.set_pointer_pos(Some(Point {
        x: 0.0,
        y: h as f32 * 0.5
    })));
    let edge_scales = single_dock.item_scales();
    assert_eq!(edge_scales.len(), 2);
    assert!(edge_scales.iter().all(|&s| (1.0..=1.45).contains(&s)));
    assert!(single_dock.begin_drag(0, Point { x: 20.0, y: 20.0 }));
    assert_eq!(
        single_dock.update_drag(Point { x: 5000.0, y: 20.0 }),
        Some(0)
    );
    assert_eq!(
        single_dock.commit_drag(),
        Some(vec!["pinned.one".to_owned()])
    );

    for edge in [DockEdge::Left, DockEdge::Right] {
        let state = DockState {
            apps: vec![
                DockApp {
                    id: "first".into(),
                    title: "First".into(),
                    running: false,
                    pinned: true,
                },
                DockApp {
                    id: "second".into(),
                    title: "Second".into(),
                    running: false,
                    pinned: true,
                },
            ],
            ..DockState::default()
        };
        let mut vdock = Dock::new(72, 240, state, &style()).with_config(&DockConfig {
            position: edge,
            magnification: true,
            magnification_scale: 1.5,
            launcher_position: DockLauncherPosition::Start,
            ..DockConfig::default()
        });
        let (vw, vh) = vdock.recommended_size();
        vdock.size = (vw, vh);
        assert!(vdock.set_pointer_pos(Some(Point {
            x: vw as f32 * 0.5,
            y: vh as f32,
        })));
        let scales = vdock.item_scales();
        assert_eq!(scales.len(), 3);
        assert!(scales[2] > scales[0]);
        let _ = vdock.draw_list(&style());
        assert!(vdock.begin_drag(
            0,
            Point {
                x: vw as f32 * 0.5,
                y: 10.0
            }
        ));
        assert_eq!(
            vdock.update_drag(Point {
                x: vw as f32 * 0.5,
                y: 9000.0,
            }),
            Some(1)
        );
        assert_eq!(
            vdock.commit_drag(),
            Some(vec!["second".to_owned(), "first".to_owned()])
        );
    }
}

#[test]
fn wallpaper_solid_color_and_fractional_span_headless_outputs() {
    use kaze_shell_bar::wallpaper::{
        compute_wallpaper_span_params, sample_wallpaper_span, wallpaper_scene_status, OutputRect,
    };

    let outputs = [
        OutputRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        OutputRect {
            x: 1920,
            y: 0,
            width: 1024,
            height: 576,
        },
    ];
    let p1 = compute_wallpaper_span_params(&outputs, 0).expect("headless-1");
    let p2 = compute_wallpaper_span_params(&outputs, 1).expect("headless-2");
    assert_eq!(p1.total_width, 2944.0);
    assert_eq!(p1.total_height, 1080.0);
    assert_eq!(p2.offset_x, 1920.0);
    assert_eq!(p2.monitor_width, 1024.0);
    assert_eq!(p2.monitor_height, 576.0);

    let (solid_scene, pending) = wallpaper_scene_status(
        1280,
        720,
        Some("color:#336699"),
        WallpaperFillMode::Span,
        Color::BLACK,
        Some(p2),
    );
    assert!(!pending);
    let solid_px = kaze_render::render_paint_scene(
        solid_scene.paint_scene.as_ref().expect("solid paint scene"),
    )
    .expect("solid raster");
    let sample = solid_px.pixel(10, 10).expect("pixel");
    assert_eq!(
        [sample.red(), sample.green(), sample.blue()],
        [0x33, 0x66, 0x99]
    );

    let span_src = image::RgbaImage::from_fn(2944, 1080, |x, _| {
        if x < 1920 {
            image::Rgba([220, 20, 20, 255])
        } else {
            image::Rgba([20, 20, 220, 255])
        }
    });
    let tex1 = sample_wallpaper_span(&span_src, (1920, 1080), p1, Color::BLACK).expect("h1");
    let tex2 = sample_wallpaper_span(&span_src, (1280, 720), p2, Color::BLACK).expect("h2");
    assert_eq!(tex1.pixels[0..3], [220, 20, 20]);
    assert_eq!(tex2.pixels[0..3], [40, 20, 200]);
    assert_eq!(tex2.pixels[4..7], [20, 20, 220]);
}

#[test]
fn iconless_vertical_active_window_and_media_render_rotated_text_and_marquee() {
    use kaze_config::config_types::{BarConfig, WidgetConfig};
    use kaze_config::widget_setting_value::WidgetSettingValue;
    use kaze_render::PaintOp;
    use kaze_shell_bar::parity_bar::{paint_configured_bar_scene_with_motion, BarMotion};
    use kaze_shell_bar::widget::BarSnapshot;
    use kaze_shell_bar::widget_factory::build_configured_bar;

    let mut aw_cfg = WidgetConfig::default();
    aw_cfg.settings.insert(
        "display".into(),
        WidgetSettingValue::String("text_only".into()),
    );
    aw_cfg.settings.insert(
        "title_scroll".into(),
        WidgetSettingValue::String("always".into()),
    );
    aw_cfg
        .settings
        .insert("max_length".into(), WidgetSettingValue::Integer(80));

    let mut media_cfg = WidgetConfig::default();
    media_cfg
        .settings
        .insert("show_icon".into(), WidgetSettingValue::Bool(false));

    let widget_configs = std::collections::BTreeMap::from([
        ("active_window".into(), aw_cfg),
        ("media".into(), media_cfg),
    ]);

    for pos in ["left", "right"] {
        let cfg = BarConfig {
            position: pos.into(),
            thickness: 38,
            background_opacity: 0.0,
            start_widgets: vec!["active_window".into()],
            center_widgets: Vec::new(),
            end_widgets: vec!["media".into()],
            ..BarConfig::default()
        };
        let bar = build_configured_bar(&cfg, &widget_configs, 38, 500);
        let snap = BarSnapshot {
            active_window_title: "Long Active Window Title".into(),
            active_window_class: "foot".into(),
            media_has_player: true,
            media_title: "Track Name".into(),
            marquee_time_ms: 1_500,
            ..BarSnapshot::default()
        };
        let (scene, _) = paint_configured_bar_scene_with_motion(
            &cfg,
            (38, 500),
            &bar.start,
            &bar.center,
            &bar.end,
            &snap,
            &style(),
            None,
            &bar.widget_configs,
            BarMotion::default(),
        );
        let paint = scene.paint_scene.as_ref().expect("vertical paint scene");
        assert!(!paint
            .ops
            .iter()
            .any(|op| matches!(op, PaintOp::Text { .. })));
        let rotated_images: Vec<_> = paint
            .ops
            .iter()
            .filter_map(|op| match op {
                PaintOp::Image { rect, texture, .. } => {
                    Some((*rect, texture.width, texture.height))
                }
                _ => None,
            })
            .collect();
        assert_eq!(rotated_images.len(), 2);
        for (rect, tex_w, tex_h) in rotated_images {
            assert!(rect.height > rect.width);
            assert!(rect.width <= 38.0);
            assert!(tex_h > tex_w);
        }
        let raster = kaze_render::render_paint_scene(paint).expect("vertical raster");
        assert!(raster.data().iter().any(|b| *b != 0));
    }
}

#[test]
fn parity_bar_cache_hits_with_icon_lookup_and_invalidates_on_hover() {
    use kaze_config::config_types::BarConfig;
    use kaze_render::core::Texture;
    use kaze_render::PaintOp;
    use kaze_shell_bar::parity_bar::{
        paint_configured_bar_scene_cached, BarMotion, BarPaintResources, ParityBarCache,
    };
    use kaze_shell_bar::widget::{BarSnapshot, WorkspaceSnapshot};
    use kaze_shell_bar::widget_factory::build_configured_bar;
    use kaze_ui::kit_layout::Palette;

    let cfg = BarConfig {
        background_opacity: 0.0,
        hover_highlight: true,
        start_widgets: vec!["workspaces".into(), "clock".into()],
        center_widgets: Vec::new(),
        end_widgets: Vec::new(),
        ..BarConfig::default()
    };
    let bar = build_configured_bar(&cfg, &std::collections::BTreeMap::new(), 600, 38);
    let snap = BarSnapshot {
        workspaces: vec![
            WorkspaceSnapshot {
                id: 1,
                name: "1".into(),
                active: true,
                ..WorkspaceSnapshot::default()
            },
            WorkspaceSnapshot {
                id: 2,
                name: "2".into(),
                occupied: true,
                ..WorkspaceSnapshot::default()
            },
        ],
        clock: "12:00".into(),
        ..BarSnapshot::default()
    };
    let theme = style();
    let palette = Palette::from_theme_style(&theme);
    let icon_lookup = |_name: &str, size: u32| -> Option<Texture> {
        let px = size.max(1);
        Texture::new(px, px, vec![255; px as usize * px as usize * 4])
    };
    let resources = BarPaintResources {
        palette: &palette,
        font_family: "",
        icon: Some(&icon_lookup),
    };
    let mut cache: Option<ParityBarCache> = None;

    let (_, hits1, hit1) = paint_configured_bar_scene_cached(
        &mut cache,
        &cfg,
        (600, 38),
        &bar.start,
        &bar.center,
        &bar.end,
        &snap,
        &theme,
        None,
        &bar.widget_configs,
        &resources,
        BarMotion::default(),
    );
    assert!(!hit1);

    let (_, _, hit2) = paint_configured_bar_scene_cached(
        &mut cache,
        &cfg,
        (600, 38),
        &bar.start,
        &bar.center,
        &bar.end,
        &snap,
        &theme,
        None,
        &bar.widget_configs,
        &resources,
        BarMotion::default(),
    );
    assert!(hit2);

    let clock_hit = hits1
        .iter()
        .find(|h| h.widget == 1 && h.sub_item.is_none())
        .expect("clock hit");
    let clock_hover = (clock_hit.widget, None);
    let (scene3, _, hit3) = paint_configured_bar_scene_cached(
        &mut cache,
        &cfg,
        (600, 38),
        &bar.start,
        &bar.center,
        &bar.end,
        &snap,
        &theme,
        Some(&clock_hover),
        &bar.widget_configs,
        &resources,
        BarMotion::default(),
    );
    assert!(!hit3);
    let has_hover_rect = scene3
        .paint_scene
        .as_ref()
        .expect("scene3")
        .ops
        .iter()
        .any(|op| {
            matches!(
                op,
                PaintOp::Rect { style, .. }
                    if matches!(style.fill, kaze_render::core::styles::FillStyle::Solid(c) if (c.a - 0.1).abs() < 0.02)
            )
        });
    assert!(has_hover_rect);

    let (_, _, hit4) = paint_configured_bar_scene_cached(
        &mut cache,
        &cfg,
        (600, 38),
        &bar.start,
        &bar.center,
        &bar.end,
        &snap,
        &theme,
        Some(&clock_hover),
        &bar.widget_configs,
        &resources,
        BarMotion::default(),
    );
    assert!(hit4);

    let ws_hover = (0, Some("ws:2".to_owned()));
    let (_, _, hit5) = paint_configured_bar_scene_cached(
        &mut cache,
        &cfg,
        (600, 38),
        &bar.start,
        &bar.center,
        &bar.end,
        &snap,
        &theme,
        Some(&ws_hover),
        &bar.widget_configs,
        &resources,
        BarMotion::default(),
    );
    assert!(!hit5);
}
