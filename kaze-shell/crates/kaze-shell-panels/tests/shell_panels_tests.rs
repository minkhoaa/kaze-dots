use kaze_calendar::calendar_types::CalendarEvent;
use kaze_launcher::launcher_provider::LauncherResult;
use kaze_notification::notification::{Notification, Urgency};
use kaze_shell_panels::{
    calendar_panel::CalendarPanel,
    clipboard_panel::{ClipboardEntry, ClipboardPanel},
    control_center::{ControlCenter, ControlCenterAction, QuickToggle},
    launcher_panel::{LauncherAction, LauncherPanel},
    notification_toast::{NotificationAction, NotificationToast},
    osd::{Osd, OsdKind},
    overview::{Overview, OverviewWindow},
    panel_manager::{PanelId, PanelManager},
    switcher::{Switcher, SwitcherAction},
};
use kaze_theme::color::RgbaColor;
use kaze_ui::{
    geometry::Rect,
    input::{InputEvent, Modifiers},
    style::ThemeStyle,
};
use std::time::Duration;

fn style() -> ThemeStyle {
    let neutral = RgbaColor::rgba(0.2, 0.2, 0.2, 1.0);
    ThemeStyle {
        surface: neutral,
        surface_variant: neutral,
        primary: neutral,
        on_primary: neutral,
        text: neutral,
        muted: neutral,
        outline: neutral,
        danger: neutral,
        radius: 8.0,
        spacing: 8.0,
        elevation: 4.0,
        typography_scale: 1.0,
        resolved_palette: None,
    }
}
fn bounds() -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 300.0,
    }
}

#[test]
fn panel_manager_excludes_and_escape_dismisses() {
    let mut manager = PanelManager::default();
    assert_eq!(manager.open(PanelId::Launcher), None);
    assert_eq!(manager.open(PanelId::Calendar), Some(PanelId::Launcher));
    assert!(manager.dispatch(&InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Modifiers::default()
    }));
    assert_eq!(manager.active(), None);
}

#[test]
fn launcher_search_navigation_and_activation() {
    let mut panel = LauncherPanel::default();
    panel.set_results(vec![
        LauncherResult {
            id: "a".into(),
            title: "Alpha".into(),
            ..LauncherResult::default()
        },
        LauncherResult {
            id: "b".into(),
            title: "Beta".into(),
            ..LauncherResult::default()
        },
    ]);
    panel.search("bet");
    assert_eq!(panel.results().len(), 1);
    panel.search("");
    let down = InputEvent::KeyPress {
        key: "ArrowDown".into(),
        modifiers: Modifiers::default(),
    };
    let _ = panel.handle_input(&down);
    assert_eq!(panel.selected(), 1);
    assert_eq!(
        panel.handle_input(&InputEvent::KeyPress {
            key: "Enter".into(),
            modifiers: Modifiers::default()
        }),
        Some(LauncherAction::Activate("b".into()))
    );
    assert!(!panel.render(&style(), bounds()).1.commands.is_empty());
}

#[test]
fn launcher_extra_math_and_emoji_results_precede_desktop_results() {
    let mut panel = LauncherPanel::default();
    panel.set_results(vec![LauncherResult {
        id: "desktop".into(),
        title: "2 Desktop".into(),
        ..LauncherResult::default()
    }]);
    panel.set_extra_results(vec![
        LauncherResult {
            id: "math".into(),
            title: "2 + 2".into(),
            category: "math".into(),
            ..LauncherResult::default()
        },
        LauncherResult {
            id: "emoji".into(),
            title: "2 smile".into(),
            category: "emoji".into(),
            ..LauncherResult::default()
        },
    ]);
    panel.search("2");
    assert_eq!(
        panel
            .results()
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        vec!["math", "emoji", "desktop"]
    );
    let (_, draw) = panel.render(&style(), bounds());
    assert!(draw.commands.iter().any(|command| matches!(command, kaze_ui::paint::DrawCommand::Icon { name, .. } if name == "calculator")));
    assert!(draw.commands.iter().any(|command| matches!(command, kaze_ui::paint::DrawCommand::Icon { name, .. } if name == "mood-smile")));
}

#[test]
fn control_center_emits_values_and_draws() {
    let mut panel = ControlCenter::default();
    assert_eq!(
        panel.toggle(QuickToggle::Wifi),
        ControlCenterAction::Toggle(QuickToggle::Wifi, true)
    );
    assert_eq!(panel.set_volume(0.75), ControlCenterAction::Volume(0.75));
    assert_eq!(
        panel.set_brightness(1.5),
        ControlCenterAction::Brightness(1.0)
    );
    assert!(!panel.render(&style(), bounds()).1.commands.is_empty());
}

#[test]
fn notifications_osd_and_calendar_render_and_act() {
    let mut notifications = NotificationToast::default();
    let notification = Notification {
        id: 7,
        data: kaze_notification::notification::NotificationRequest {
            urgency: Urgency::Critical,
            summary: "Alert".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    notifications.push(notification);
    assert_eq!(
        NotificationToast::urgency_color(Urgency::Critical, &style()),
        style().danger
    );
    assert!(!notifications
        .render_center(&style(), bounds())
        .1
        .commands
        .is_empty());
    assert_eq!(notifications.dismiss(7), NotificationAction::Dismiss(7));
    let osd = Osd::new(OsdKind::Volume, 0.5, Duration::from_secs(1));
    assert_eq!(osd.progress(), 0.5);
    assert!(!osd.render(&style(), bounds()).1.commands.is_empty());
    let mut calendar = CalendarPanel {
        year: 2025,
        month: 1,
        selected_day: 1,
        events: vec![CalendarEvent {
            title: "Event".into(),
            ..Default::default()
        }],
    };
    assert!(calendar.navigate("ArrowRight").is_some());
    assert!(!calendar.render(&style(), bounds()).1.commands.is_empty());
}

#[test]
fn clipboard_switcher_and_overview_navigate_and_render() {
    let mut clipboard = ClipboardPanel {
        entries: vec![
            ClipboardEntry {
                text: "one".into(),
                pinned: false,
            },
            ClipboardEntry {
                text: "two".into(),
                pinned: false,
            },
        ],
        selected: 0,
    };
    assert!(clipboard.navigate("ArrowDown").is_some());
    assert!(!clipboard.render(&style(), bounds()).1.commands.is_empty());
    let mut switcher = Switcher {
        windows: vec![("1".into(), "One".into()), ("2".into(), "Two".into())],
        selected: 0,
    };
    switcher.cycle(true);
    assert_eq!(
        switcher.handle_key("Enter"),
        Some(SwitcherAction::Focus("2".into()))
    );
    assert!(!switcher.render(&style(), bounds()).1.commands.is_empty());
    let overview = Overview {
        windows: vec![OverviewWindow {
            id: "1".into(),
            title: "One".into(),
            workspace: 1,
        }],
        selected: 0,
        columns: 2,
    };
    assert_eq!(overview.grid_position(0), (0, 0));
    assert!(!overview.render(&style(), bounds()).1.commands.is_empty());
}

#[test]
fn launcher_context_menu_shift_enter_right_click_and_emoji_mode() {
    let mut panel = LauncherPanel::default();
    assert_eq!(
        panel.handle_input(&InputEvent::KeyPress {
            key: "Return".into(),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        }),
        None
    );
    assert_eq!(panel.take_context_menu(), None);

    panel.set_results(vec![
        LauncherResult {
            id: "a".into(),
            title: "Alpha".into(),
            ..LauncherResult::default()
        },
        LauncherResult {
            id: "b".into(),
            title: "Beta".into(),
            ..LauncherResult::default()
        },
    ]);
    let _ = panel.handle_input(&InputEvent::KeyPress {
        key: "ArrowDown".into(),
        modifiers: Modifiers::default(),
    });
    assert_eq!(
        panel.handle_input(&InputEvent::KeyPress {
            key: "Return".into(),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        }),
        None
    );
    assert_eq!(panel.take_context_menu(), Some(1));

    let _ = panel.handle_pointer(
        InputEvent::Press {
            position: kaze_ui::geometry::Point { x: 50.0, y: 70.0 },
            button: 3,
        },
        bounds(),
    );
    assert_eq!(panel.selected(), 0);
    assert_eq!(panel.take_context_menu(), Some(0));

    let _ = panel.handle_pointer(
        InputEvent::Press {
            position: kaze_ui::geometry::Point { x: 50.0, y: 20.0 },
            button: 3,
        },
        bounds(),
    );
    assert_eq!(panel.take_context_menu(), None);

    panel.search("/emoji fire");
    assert_eq!(panel.mode_indicator(), "Providers");
}

#[test]
fn overview_search_arrow_navigation_and_tab_focus_boundaries() {
    use kaze_shell_panels::overview::{
        OverviewAction, OverviewCaptureOutcome, OverviewLauncherCapture, OverviewWorkspace,
    };
    use kaze_ui::input::TextEvent;

    let workspaces = vec![
        OverviewWorkspace {
            id: 1,
            name: "One".into(),
            active: true,
            urgent: false,
            windows: vec![
                OverviewWindow {
                    id: "w1".into(),
                    title: "Terminal".into(),
                    workspace: 1,
                },
                OverviewWindow {
                    id: "w2".into(),
                    title: "Browser".into(),
                    workspace: 1,
                },
            ],
        },
        OverviewWorkspace {
            id: 2,
            name: "Two".into(),
            active: false,
            urgent: false,
            windows: Vec::new(),
        },
        OverviewWorkspace {
            id: 3,
            name: "Three".into(),
            active: false,
            urgent: false,
            windows: Vec::new(),
        },
    ];
    let mut overview = Overview {
        windows: Vec::new(),
        selected: 0,
        columns: 2,
    };
    let mut capture = OverviewLauncherCapture {
        enabled: false,
        ..OverviewLauncherCapture::default()
    };
    let _ = capture.handle_input(
        &mut overview,
        &InputEvent::KeyPress {
            key: "Down".into(),
            modifiers: Modifiers::default(),
        },
        &workspaces,
    );
    assert_eq!(overview.selected, 2);
    let _ = capture.handle_input(
        &mut overview,
        &InputEvent::KeyPress {
            key: "Right".into(),
            modifiers: Modifiers::default(),
        },
        &workspaces,
    );
    assert_eq!(overview.selected, 2);
    let _ = capture.handle_input(
        &mut overview,
        &InputEvent::KeyPress {
            key: "Up".into(),
            modifiers: Modifiers::default(),
        },
        &workspaces,
    );
    assert_eq!(overview.selected, 0);
    let _ = capture.handle_input(
        &mut overview,
        &InputEvent::KeyPress {
            key: "Tab".into(),
            modifiers: Modifiers::default(),
        },
        &workspaces,
    );
    assert_eq!(capture.focused_window, Some(0));
    let _ = capture.handle_input(
        &mut overview,
        &InputEvent::KeyPress {
            key: "ISO_Left_Tab".into(),
            modifiers: Modifiers::default(),
        },
        &workspaces,
    );
    assert_eq!(capture.focused_window, Some(1));
    assert_eq!(
        capture.handle_input(
            &mut overview,
            &InputEvent::TextInput(TextEvent::Commit("term".into())),
            &workspaces,
        ),
        OverviewCaptureOutcome::Filtered
    );
    assert_eq!(
        overview
            .filtered_workspaces(&workspaces, capture.query())
            .len(),
        1
    );
    assert_eq!(
        capture.handle_input(
            &mut overview,
            &InputEvent::KeyPress {
                key: "Escape".into(),
                modifiers: Modifiers::default(),
            },
            &workspaces,
        ),
        OverviewCaptureOutcome::Filtered
    );
    assert_eq!(capture.query(), "");
    assert_eq!(
        capture.handle_input(
            &mut overview,
            &InputEvent::KeyPress {
                key: "Escape".into(),
                modifiers: Modifiers::default(),
            },
            &workspaces,
        ),
        OverviewCaptureOutcome::Action(OverviewAction::Close)
    );
}

#[test]
fn notification_inline_reply_and_cc_collapsible_groups() {
    use kaze_notification::notification::NotificationRequest;
    use kaze_notification::notification_manager::NotificationManager;
    use kaze_shell_panels::control_center::ControlCenterTab;
    use kaze_shell_panels::parity_panels::{
        render_control_center, ControlCenterRenderConfig, ControlCenterRenderState,
        NotificationEntry, NotificationMeta, NotificationPeriod,
    };
    use kaze_ui::Palette;
    use std::time::Instant;

    let mut mgr = NotificationManager::default();
    let id = mgr.adopt_external(
        0,
        NotificationRequest {
            app_name: "Chat".into(),
            summary: "Msg".into(),
            sender: ":1.9".into(),
            timeout: 5000,
            actions: vec!["inline-reply".into(), "Reply".into()],
            ..NotificationRequest::default()
        },
        Instant::now(),
        1000,
    );
    let mut toast = NotificationToast::from_manager(&mgr);
    assert!(!toast.apply_reply(&mut mgr, id, "", "", true));
    assert!(!toast.apply_reply(&mut mgr, id, "   \t ", "", true));
    assert_eq!(toast.items.len(), 1);
    assert!(toast.apply_reply(&mut mgr, id, "ok", "tok", true));
    assert!(toast.items.is_empty());

    let palette = Palette::dark_default();
    let config = ControlCenterRenderConfig::default();
    let notifs = [
        NotificationEntry {
            id: "g1",
            title: "One",
            body: "A",
            glyph: "bell",
            period: NotificationPeriod::Today,
        },
        NotificationEntry {
            id: "g2",
            title: "Two",
            body: "B",
            glyph: "bell",
            period: NotificationPeriod::Today,
        },
        NotificationEntry {
            id: "s1",
            title: "Solo",
            body: "C",
            glyph: "bell",
            period: NotificationPeriod::Today,
        },
    ];
    let meta = [
        NotificationMeta {
            id: "g1",
            app_name: "MultiApp",
            timestamp_text: "1m",
            icon: None,
            actions: &[],
            expanded: false,
        },
        NotificationMeta {
            id: "g2",
            app_name: "MultiApp",
            timestamp_text: "2m",
            icon: None,
            actions: &[],
            expanded: false,
        },
        NotificationMeta {
            id: "s1",
            app_name: "SingleApp",
            timestamp_text: "3m",
            icon: None,
            actions: &[],
            expanded: false,
        },
    ];
    let collapsed = ["MultiApp", "SingleApp"];
    let state = ControlCenterRenderState {
        model: ControlCenter {
            active_tab: ControlCenterTab::Notifications,
            ..ControlCenter::default()
        },
        notifications: &notifs,
        notification_meta: &meta,
        notifications_grouped: true,
        collapsed_notification_apps: &collapsed,
        ..ControlCenterRenderState::default()
    };
    let (_, hits) = render_control_center(&config, &state, &palette);
    assert!(hits.iter().any(|h| h.id == "notification-group:MultiApp"));
    assert!(!hits.iter().any(|h| h.id == "notification-group:SingleApp"));
    assert!(!hits.iter().any(|h| h.id == "notification:g1"));
    assert!(!hits.iter().any(|h| h.id == "notification:g2"));
    assert!(hits.iter().any(|h| h.id == "notification:s1"));
}

#[test]
fn scrollbar_hover_expands_when_reduced_motion_disabled() {
    use kaze_render::PaintOp;
    use kaze_shell_panels::parity_extras;
    use kaze_shell_panels::parity_panels::{
        self, render_launcher, LauncherRenderConfig, LauncherRenderState, PanelInteraction,
        PanelRenderStyle,
    };
    use kaze_ui::kit_layout::Style;
    use kaze_ui::Palette;

    let viewport = Rect {
        x: 0.0,
        y: 0.0,
        width: 300.0,
        height: 200.0,
    };
    let panel_rest =
        parity_panels::vertical_scrollbar_geometry(viewport, 600.0, 0.0, false, 1.0, false, false);
    let panel_hover =
        parity_panels::vertical_scrollbar_geometry(viewport, 600.0, 0.0, false, 1.0, true, false);
    assert_eq!(
        panel_rest.map(|g| g.track.width),
        Some(Style::SCROLLBAR_WIDTH)
    );
    assert_eq!(
        panel_hover.map(|g| g.track.width),
        Some(Style::SCROLLBAR_HOVER_WIDTH)
    );

    let extra_hover =
        parity_extras::vertical_scrollbar_geometry(viewport, 600.0, 0.0, false, 1.0, true, false);
    assert_eq!(
        extra_hover.map(|g| g.track.width),
        Some(Style::SCROLLBAR_HOVER_WIDTH)
    );

    let items: Vec<_> = (0..24)
        .map(|i| LauncherResult {
            title: format!("App {i}"),
            ..LauncherResult::default()
        })
        .collect();
    let config = LauncherRenderConfig {
        style: PanelRenderStyle {
            reduced_motion: false,
            ..PanelRenderStyle::default()
        },
        ..LauncherRenderConfig::default()
    };
    let palette = Palette::dark_default();
    let (hovered_scene, hovered_hits) = render_launcher(
        &config,
        &LauncherRenderState {
            results: &items,
            interaction: PanelInteraction {
                hovered: Some("scrollbar"),
                ..PanelInteraction::default()
            },
            ..LauncherRenderState::default()
        },
        &palette,
    );
    let sb_hit = hovered_hits.iter().find(|h| h.id == "scrollbar");
    assert!(sb_hit.is_some());
    let paint = hovered_scene.paint_scene.as_ref();
    assert!(paint.is_some());
    if let Some(paint) = paint {
        let has_expanded_track = paint.ops.iter().any(|op| {
            matches!(
                op,
                PaintOp::Rect { rect, .. }
                    if (rect.width - Style::SCROLLBAR_HOVER_WIDTH).abs() < 0.01
                        && rect.height > 100.0
            )
        });
        assert!(has_expanded_track);
    }
}

#[test]
fn parity_contracts_cover_audio_enterprise_reply_and_pinned_drag() {
    use kaze_render::PaintOp;
    use kaze_shell_panels::control_center::ControlCenterTab;
    use kaze_shell_panels::parity_panels::{
        render_control_center, render_launcher, AudioDevice, AudioStream,
        ControlCenterRenderConfig, ControlCenterRenderState, LauncherLayout, LauncherRenderConfig,
        LauncherRenderState, NetworkPasswordPrompt, NotificationEntry, NotificationMeta,
        NotificationPeriod,
    };
    use kaze_shell_panels::wallpaper_panel::{WallpaperPanel, WallpaperPanelAction};
    use kaze_ui::kit_controls::TextInput;
    use kaze_ui::Palette;

    let palette = Palette::dark_default();
    let cc_cfg = ControlCenterRenderConfig {
        height: 620.0,
        ..ControlCenterRenderConfig::default()
    };

    let streams = [AudioStream {
        id: "42",
        title: "Player",
        volume: 0.5,
        muted: false,
    }];
    let out_devs = [AudioDevice {
        id: "0",
        name: "Speakers",
        is_default: true,
    }];
    let (_, audio_hits) = render_control_center(
        &cc_cfg,
        &ControlCenterRenderState {
            model: ControlCenter {
                active_tab: ControlCenterTab::Audio,
                ..ControlCenter::default()
            },
            output_devices: &out_devs,
            audio_streams: &streams,
            ..ControlCenterRenderState::default()
        },
        &palette,
    );
    assert!(audio_hits.iter().any(|h| h.id == "audio-device:app:42"));

    let mut id_input = TextInput::new("alice@corp");
    id_input.set_preedit("x");
    let mut pw_input = TextInput::new("hunter2");
    pw_input.set_password(true);
    let (net_scene, net_hits) = render_control_center(
        &cc_cfg,
        &ControlCenterRenderState {
            model: ControlCenter {
                active_tab: ControlCenterTab::Network,
                ..ControlCenter::default()
            },
            network_available: true,
            network_password_prompt: Some(NetworkPasswordPrompt {
                id: "ap-1",
                title: "CorpWiFi",
                subtitle: "802.1X",
                identity_input: Some(&id_input),
                input: Some(&pw_input),
                password: pw_input.value(),
                revealed: false,
                error: "",
                is_enterprise: true,
                username: id_input.value(),
            }),
            ..ControlCenterRenderState::default()
        },
        &palette,
    );
    assert!(net_hits.iter().any(|h| h.id == "network-identity-input"));
    assert!(net_hits.iter().any(|h| h.id == "network-password-input"));
    let has_identity_text = net_scene.paint_scene.as_ref().is_some_and(|ps| {
        ps.ops
            .iter()
            .any(|op| matches!(op, PaintOp::Text { payload, .. } if payload.text == "alice@corpx"))
    });
    assert!(has_identity_text);

    let mut reply_input = TextInput::new("hello");
    reply_input.set_preedit("!");
    let notifs = [NotificationEntry {
        id: "77",
        title: "Chat",
        body: "Ping",
        glyph: "bell",
        period: NotificationPeriod::Today,
    }];
    let metas = [NotificationMeta {
        id: "77",
        app_name: "Chat",
        timestamp_text: "now",
        icon: None,
        actions: &[("inline-reply", "Reply")],
        expanded: false,
    }];
    let (notif_scene, notif_hits) = render_control_center(
        &cc_cfg,
        &ControlCenterRenderState {
            model: ControlCenter {
                active_tab: ControlCenterTab::Notifications,
                ..ControlCenter::default()
            },
            notifications: &notifs,
            notification_meta: &metas,
            replying_notification_id: Some(77),
            reply_input: Some(&reply_input),
            ..ControlCenterRenderState::default()
        },
        &palette,
    );
    for expected in [
        "notification-action:77:inline-reply",
        "notification-reply-input",
        "notification-reply-send:77",
        "notification-reply-cancel:77",
    ] {
        assert!(
            notif_hits.iter().any(|h| h.id == expected),
            "missing {expected}"
        );
    }
    let has_reply_text = notif_scene.paint_scene.as_ref().is_some_and(|ps| {
        ps.ops
            .iter()
            .any(|op| matches!(op, PaintOp::Text { payload, .. } if payload.text == "hello!"))
    });
    assert!(has_reply_text);

    let launcher_cfg = LauncherRenderConfig {
        compact: false,
        layout: LauncherLayout::Grid,
        ..LauncherRenderConfig::default()
    };
    let pinned_items = [
        LauncherResult {
            id: "p0".into(),
            title: "PinZero".into(),
            pinned: true,
            ..LauncherResult::default()
        },
        LauncherResult {
            id: "p1".into(),
            title: "PinOne".into(),
            pinned: true,
            ..LauncherResult::default()
        },
    ];
    let (_, idle_hits) = render_launcher(
        &launcher_cfg,
        &LauncherRenderState {
            results: &pinned_items,
            ..LauncherRenderState::default()
        },
        &palette,
    );
    assert!(idle_hits.iter().any(|h| h.id == "pinned-drag:0"));
    assert!(idle_hits.iter().any(|h| h.id == "pinned-drag:1"));

    let (_, drag_hits) = render_launcher(
        &launcher_cfg,
        &LauncherRenderState {
            results: &pinned_items,
            drag_source_index: Some(0),
            reorder_target: Some(1),
            ..LauncherRenderState::default()
        },
        &palette,
    );
    assert!(drag_hits.iter().any(|h| h.id == "pinned-drop:1"));

    let mut wp = WallpaperPanel::new();
    wp.fill_mode = "tile".into();
    assert_eq!(
        wp.handle_input(InputEvent::Press {
            position: kaze_ui::geometry::Point { x: 20.0, y: 60.0 },
            button: 1,
        }),
        Some(WallpaperPanelAction::CycleFillMode("span".into()))
    );
    assert_eq!(
        wp.handle_input(InputEvent::Press {
            position: kaze_ui::geometry::Point { x: 20.0, y: 60.0 },
            button: 1,
        }),
        Some(WallpaperPanelAction::CycleFillMode("crop".into()))
    );
}
