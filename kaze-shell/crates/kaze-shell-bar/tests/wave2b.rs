use kaze_config::{
    config_types::{BarConfig, WidgetConfig},
    widget_setting_value::WidgetSettingValue as V,
};
use kaze_shell_bar::{auto_hide::*, widget::*, widget_factory::*, widget_gesture::Gesture};

fn widget(kind: &str, pos: &str, settings: &[(&str, V)]) -> Box<dyn BarWidget> {
    let cfg = WidgetConfig {
        settings: settings
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
        ..Default::default()
    };
    create_widget(
        kind,
        &BarConfig {
            position: pos.into(),
            ..Default::default()
        },
        &[(kind.into(), cfg)].into(),
    )
    .expect("available widget")
}

#[test]
fn wave2b_reserved_zone_accounts_for_gutter_bleed_and_opposite_edge() {
    let mut bar = BarConfig {
        reserve_space: true,
        thickness: 10,
        margin_edge: 12,
        margin_opposite_edge: 7,
        ..Default::default()
    };
    assert_eq!(edge_distance(&bar), 29);
    assert_eq!(exclusive_zone(&bar, true, 9), 20);
    bar.auto_hide = true;
    bar.auto_hide_reserve_space = true;
    assert_eq!(exclusive_zone(&bar, false, 0), 0);
    assert_eq!(exclusive_zone(&bar, true, 0), 29);
    bar.auto_hide_reserve_space = false;
    assert_eq!(exclusive_zone(&bar, false, 0), 29);
    bar.reserve_space = false;
    assert_eq!(exclusive_zone(&bar, true, 0), 0);
}

#[test]
fn wave2b_smart_hide_distinguishes_known_empty_from_unavailable() {
    let mut s = BarSnapshot {
        workspaces: vec![WorkspaceSnapshot {
            active: true,
            occupied: true,
            id: 3,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(!wants_pinned_visible(&s, false, None));
    s.windows_known = true;
    assert!(wants_pinned_visible(&s, false, None));
    s.windows.push(WindowSnapshot {
        workspace_id: 3,
        ..Default::default()
    });
    assert!(!wants_pinned_visible(&s, false, None));
    s.windows[0].minimized = true;
    assert!(wants_pinned_visible(&s, false, None));
}

#[test]
fn wave2b_passive_factory_gates_apply_to_aliases() {
    let ctx = WidgetFactoryContext {
        clipboard_enabled: false,
        lock_keys_available: false,
        screenshots_available: false,
        ..Default::default()
    };
    for kind in [
        "color_picker",
        "screenshot",
        "clipboard",
        "lock_keys",
        "clock",
    ] {
        let cfg = WidgetConfig {
            r#type: kind.into(),
            ..Default::default()
        };
        assert_eq!(
            create_widget_with_context(
                "alias",
                &BarConfig::default(),
                &[("alias".into(), cfg)].into(),
                &ctx
            )
            .is_some(),
            kind == "clock"
        );
    }
}

#[test]
fn wave2b_visualizer_uses_all_bands_and_hides_silence() {
    let w = widget("audio_visualizer", "top", &[]);
    let mut s = BarSnapshot {
        audio_spectrum: vec![0.; 32],
        ..Default::default()
    };
    assert!(!w.view(&s).visible);
    s.audio_spectrum[31] = 0.9;
    let view = w.view(&s);
    assert!(view.visible);
    assert_eq!(view.sub_items.len(), 12);
    assert!(matches!(view.sub_items[11].kind,WidgetSubItemKind::SpectrumBar{level} if level==0.9));
}

#[test]
fn wave2b_clock_seconds_follow_rendered_format_and_timezone() {
    let settings = [
        ("format", V::String("%H:%M".into())),
        ("vertical_format", V::String("%S".into())),
        ("tooltip_format", V::String("%T".into())),
        ("timezone", V::String("UTC".into())),
        ("show_tooltip", V::Bool(true)),
    ];
    let s = BarSnapshot {
        unix_seconds: 3662,
        clock_utc_offset_secs: 3600,
        clock: "fallback".into(),
        ..Default::default()
    };
    let h = widget("clock", "top", &settings).view(&s);
    assert_eq!(h.label.as_deref(), Some("01:01"));
    assert_eq!(h.tooltip, "01:01:02");
    assert!(!h.wants_second_ticks && h.tooltip_second_ticks);
    let v = widget("clock", "right", &settings).view(&s);
    assert!(v.wants_second_ticks);
    assert_eq!(v.label.as_deref(), Some("02"));
}

#[test]
fn wave2b_privacy_tooltip_attributes_each_device() {
    let v = widget("privacy", "top", &[]).view(&BarSnapshot {
        privacy_mic_apps: vec!["MicApp".into()],
        privacy_camera_apps: vec!["CamApp".into()],
        privacy_screen_apps: vec!["ShareApp".into()],
        ..Default::default()
    });
    for (kind, app) in [
        ("Microphone", "MicApp"),
        ("Camera", "CamApp"),
        ("Screen", "ShareApp"),
    ] {
        assert!(
            v.tooltip
                .lines()
                .any(|line| line.contains(kind) && line.contains(app)),
            "{}",
            v.tooltip
        );
    }
}

#[test]
fn wave2b_lock_keys_respect_independent_visibility_and_style() {
    let s = BarSnapshot {
        caps_lock: true,
        num_lock: true,
        ..Default::default()
    };
    let w = widget(
        "lock_keys",
        "top",
        &[
            ("show_num_lock", V::Bool(false)),
            ("hide_when_off", V::Bool(false)),
        ],
    );
    let v = w.view(&s);
    assert_eq!(v.sub_items.len(), 2);
    assert_eq!(v.sub_items[0].id, "caps");
    assert_eq!(
        v.sub_items[0].kind,
        WidgetSubItemKind::LockKey { active: true }
    );
    assert_eq!(v.sub_items[1].id, "scroll");
    assert_eq!(
        v.sub_items[1].kind,
        WidgetSubItemKind::LockKey { active: false }
    );
}

#[test]
fn wave2b_layout_hides_single_and_prefers_input_method() {
    let settings = [
        ("hide_when_single_layout", V::Bool(true)),
        ("display_mode", V::String("full".into())),
    ];
    let w = widget("keyboard_layout", "left", &settings);
    let mut s = BarSnapshot {
        keyboard_layout_count: 1,
        keyboard_layout: "English (US)".into(),
        ..Default::default()
    };
    assert!(!w.view(&s).visible);
    s.keyboard_input_method = Some("Pinyin".into());
    let v = w.view(&s);
    assert!(v.visible);
    assert_eq!(v.tooltip, "Pinyin");
    assert_eq!(v.label.as_deref(), Some("Pin"));
    assert_eq!(
        widget("keyboard_layout", "top", &settings)
            .view(&s)
            .label
            .as_deref(),
        Some("Pinyin")
    );
}

#[test]
fn wave2b_notifications_latch_uses_unread_only() {
    let w = widget(
        "notifications",
        "top",
        &[("hide_when_no_unread", V::Bool(true))],
    );
    let mut s = BarSnapshot {
        notification_count: 12,
        ..Default::default()
    };
    assert!(!w.view(&s).visible);
    s.notifications_panel_open = true;
    assert!(w.view(&s).visible && w.view(&s).badge.is_none());
    s.notifications_panel_open = false;
    s.notification_unread_count = 2;
    assert_eq!(w.view(&s).badge.as_deref(), Some("2"));
}

#[test]
fn wave2b_media_identity_art_order_progress_and_idle_policy() {
    let w = widget(
        "media",
        "top",
        &[
            ("artist_first", V::Bool(false)),
            ("show_progress", V::Bool(true)),
            ("hide_when_idle", V::Bool(true)),
        ],
    );
    let mut s = BarSnapshot {
        media_player: "Player".into(),
        media_length_us: 400,
        media_position_us: 100,
        media_art_path: "cover.png".into(),
        ..Default::default()
    };
    assert!(!w.view(&s).visible);
    s.media_has_player = true;
    assert!(!w.view(&s).visible);
    s.media_playing = true;
    assert_eq!(w.view(&s).label.as_deref(), Some("Player"));
    s.media_artist = "Artist".into();
    s.media_title = "Title".into();
    let v = w.view(&s);
    assert_eq!(v.label.as_deref(), Some("Title - Artist"));
    assert_eq!(v.icon.as_deref(), Some("cover.png"));
    assert_eq!(
        v.sub_items[0].kind,
        WidgetSubItemKind::ProgressBar {
            fraction: 0.25,
            muted: false
        }
    );
}

#[test]
fn wave2b_battery_uses_warning_color_and_graphic() {
    let w = widget(
        "battery",
        "top",
        &[
            ("display_mode", V::String("graphic".into())),
            ("warning_threshold", V::Integer(37)),
            ("warning_color", V::String("primary".into())),
        ],
    );
    let mut s = BarSnapshot {
        battery_percent: Some(37),
        ..Default::default()
    };
    let v = w.view(&s);
    assert!(v.icon.is_none());
    assert_eq!(v.sub_items[0].id, "battery-graphic");
    assert_eq!(
        v.accent_override,
        Some(kaze_config::color_spec::ColorSpec::Role(
            kaze_config::color_spec::ColorRole::Primary
        ))
    );
    s.battery_plugged = true;
    assert!(w.view(&s).accent_override.is_none());
}

#[test]
fn wave2b_plugin_resolves_manifest_defaults_and_instance_overrides() {
    let spec = PluginWidgetSpec {
        full_id: "demo:status".into(),
        short_id: "status".into(),
        hover_highlight: false,
        default_actions: vec![(Gesture::Left.key().into(), "panel-open settings".into())],
        seeded_settings: [("show_tooltip".into(), V::Bool(false))].into(),
    };
    let ctx = WidgetFactoryContext {
        plugin_widgets: [("status".into(), spec)].into(),
        ..Default::default()
    };
    let cfg = WidgetConfig {
        r#type: "status".into(),
        settings: [("label".into(), V::String("instance".into()))].into(),
        ..Default::default()
    };
    let widget = create_widget_with_context(
        "clock_alias",
        &BarConfig::default(),
        &[("clock_alias".into(), cfg)].into(),
        &ctx,
    )
    .expect("plugin");
    let snapshot = BarSnapshot {
        plugin_outputs: [(
            "demo:status".into(),
            PluginWidgetSnapshot {
                visible: true,
                label: "seed".into(),
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    };
    assert_eq!(widget.view(&snapshot).label.as_deref(), Some("instance"));
    assert!(!widget.options().show_tooltip && !widget.view(&snapshot).wants_hover_highlight);
    assert_eq!(
        widget
            .bindings()
            .find(Gesture::Left)
            .and_then(|a| a.command_line())
            .as_deref(),
        Some("panel-open settings")
    );
}
