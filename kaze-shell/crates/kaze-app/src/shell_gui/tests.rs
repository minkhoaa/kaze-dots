use super::*;

#[test]
fn workspace_switch_keeps_relative_targets() -> Result<(), String> {
    for target in ["prev", "next"] {
        let mut state = ShellGuiState::new();
        state.handle_action(&format!("workspace-switch {target}"))?;
        assert_eq!(state.pending_workspace_switch.as_deref(), Some(target));
    }
    Ok(())
}

#[test]
fn panel_close_cancels_active_dmenu() -> Result<(), String> {
    let mut state = ShellGuiState::new();
    state.dmenu_active = true;
    state.handle_action("panel-close")?;
    assert_eq!(state.dmenu_finished, Some(None));
    Ok(())
}

#[test]
fn power_cycle_queues_requested_direction() -> Result<(), String> {
    let mut state = ShellGuiState::new();
    state.handle_action("power-cycle prev")?;
    assert_eq!(
        state.pending_power_commands,
        [LivePowerCommand::CyclePowerProfile(-1)]
    );
    Ok(())
}

#[test]
fn caffeine_toggle_updates_live_state_and_command() -> Result<(), String> {
    let mut state = ShellGuiState::new();
    state.handle_action("caffeine-toggle")?;
    assert!(state.caffeine_active);
    assert_eq!(
        state.pending_power_commands,
        [LivePowerCommand::SetCaffeine(true)]
    );
    Ok(())
}

#[test]
fn theme_mode_toggle_updates_config_and_style() -> Result<(), String> {
    let mut state = ShellGuiState::new();
    state.dark_mode = false;
    state.handle_action("theme-mode-toggle")?;
    assert!(state.dark_mode);
    assert_eq!(
        state.settings.config.theme.mode,
        kaze_config::config_types::ThemeMode::Dark
    );
    assert!(state.dirty);
    Ok(())
}

#[test]
fn nightlight_toggle_updates_state() -> Result<(), String> {
    let mut state = ShellGuiState::new();
    state.handle_action("nightlight-toggle")?;
    assert!(state.nightlight_active);
    Ok(())
}

#[test]
fn dropdown_panels_use_on_demand_keyboard_mode() {
    assert_eq!(
        panel_keyboard_mode(&PanelId::ControlCenter),
        KeyboardMode::OnDemand
    );
    assert_eq!(
        panel_keyboard_mode(&PanelId::Calendar),
        KeyboardMode::OnDemand
    );
    assert_eq!(
        panel_keyboard_mode(&PanelId::Notifications),
        KeyboardMode::OnDemand
    );
    assert_eq!(
        panel_keyboard_mode(&PanelId::Launcher),
        KeyboardMode::Exclusive
    );
    assert_eq!(
        panel_keyboard_mode(&PanelId::Clipboard),
        KeyboardMode::Exclusive
    );
    assert_eq!(
        panel_keyboard_mode(&PanelId::Custom("polkit".to_owned())),
        KeyboardMode::Exclusive
    );
}

#[test]
fn shield_excludes_bar_strip_and_panel_bleed_uses_input_rect() {
    let mut state = ShellGuiState::new();
    for bar in &mut state.settings.config.bars {
        bar.position = "top".to_owned();
    }
    state.panel_manager.open(PanelId::ControlCenter);
    let surfaces = state.render_surface_specs(1920, 1080);
    let shield = surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-panel-shield")
        .map(|(spec, _)| spec)
        .expect("panel shield");
    let panel = surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .map(|(spec, _)| spec)
        .expect("panel");
    let strip = state.bar_margin_edge + state.bar_height as i32;
    assert_eq!(shield.input_rect, Some((0, strip, 1920, 1080 - strip)));
    let (_, bleed_top, _, _) = panel.input_rect.expect("panel body input_rect");
    assert!(panel.margins.0 + bleed_top >= strip);
}

#[test]
fn focus_grab_keyboard_plan_starts_exclusive_and_relaxes() {
    assert_eq!(
        resolve_panel_keyboard_mode(&PanelId::ControlCenter, true, false),
        KeyboardMode::Exclusive
    );
    assert_eq!(
        resolve_panel_keyboard_mode(&PanelId::ControlCenter, true, true),
        KeyboardMode::OnDemand
    );
    assert_eq!(
        resolve_panel_keyboard_mode(&PanelId::Calendar, true, false),
        KeyboardMode::Exclusive
    );
    assert_eq!(
        resolve_panel_keyboard_mode(&PanelId::Notifications, true, true),
        KeyboardMode::OnDemand
    );
    assert_eq!(
        resolve_panel_keyboard_mode(&PanelId::Custom("settings".to_owned()), true, false),
        KeyboardMode::OnDemand
    );
    let mut state = ShellGuiState::new();
    state.use_focus_grab = true;
    assert!(state.handle_action("panel-open control-center").is_ok());
    assert!(state.panel_keyboard_relax_at.is_some());
    assert!(!state.panel_keyboard_relaxed);
}

#[test]
fn wallpaper_span_fill_mode_resolves_across_outputs() {
    let mut state = ShellGuiState::new();
    state.wallpaper_panel.fill_mode = "span".to_owned();
    state.all_output_rects = vec![
        (
            "DP-1".to_owned(),
            OutputRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
        ),
        (
            "DP-2".to_owned(),
            OutputRect {
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
            },
        ),
    ];
    let span = state
        .wallpaper_span_for(Some("DP-2"), WallpaperFillMode::Span)
        .expect("span params");
    assert!((span.total_width - 3840.0).abs() < 1e-3);
    assert!((span.total_height - 1080.0).abs() < 1e-3);
    assert!((span.offset_x - 1920.0).abs() < 1e-3);
}

#[test]
fn bar_scroll_accumulates_sub_detents_and_resets_on_stop() {
    let mut state = ShellGuiState::new();
    let meta = Some(ScrollMeta {
        source: ScrollSource::Finger,
        stop: (false, false),
    });
    assert!(!state.handle_input_with_meta(
        "kaze-bar",
        InputEvent::Scroll {
            position: Point { x: 400.0, y: 16.0 },
            dx: 0.0,
            dy: 0.4,
        },
        meta,
    ));
    assert!(state
        .bar_scroll_accum
        .values()
        .any(|&v| (v - 0.4).abs() < 0.01));
    assert!(!state.handle_input_with_meta(
        "kaze-bar",
        InputEvent::Scroll {
            position: Point { x: 400.0, y: 16.0 },
            dx: 0.0,
            dy: 0.0,
        },
        Some(ScrollMeta {
            source: ScrollSource::Finger,
            stop: (false, true),
        }),
    ));
    assert!(state.bar_scroll_accum.is_empty());
}

#[test]
fn launcher_proportional_scroll_keeps_selection_unchanged() {
    let mut state = ShellGuiState::new();
    state.launcher.set_results(
        (0..30)
            .map(|i| LauncherResult {
                id: format!("app-{i}"),
                title: format!("App {i}"),
                ..LauncherResult::default()
            })
            .collect(),
    );
    state.panel_manager.open(PanelId::Launcher);
    let _ = state.render_surface_specs(1920, 1080);
    assert_eq!(state.launcher.selected(), 0);
    let handled = state.handle_input_with_meta(
        "kaze-panel",
        InputEvent::Scroll {
            position: Point { x: 200.0, y: 200.0 },
            dx: 0.0,
            dy: 1.5,
        },
        Some(ScrollMeta {
            source: ScrollSource::Finger,
            stop: (false, false),
        }),
    );
    assert!(handled);
    assert!(state.launcher.pixel_scroll > 0.0);
    assert_eq!(state.launcher.selected(), 0);
}

#[test]
fn click_on_release_requires_release_inside_hit_rect() {
    let mut state = ShellGuiState::new();
    state.click_on_release = true;
    state.panel_manager.open(PanelId::ControlCenter);
    let _ = state.render_surface_specs(1920, 1080);
    let hit = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "power")
        .cloned()
        .expect("power hit");
    let inside = Point {
        x: hit.rect.x + hit.rect.width * 0.5,
        y: hit.rect.y + hit.rect.height * 0.5,
    };
    let outside = Point {
        x: hit.rect.x + hit.rect.width + 80.0,
        y: hit.rect.y + hit.rect.height + 80.0,
    };
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: inside,
            button: 0x110,
        },
    ));
    assert_eq!(state.panel_manager.active(), Some(&PanelId::ControlCenter));
    let _ = state.handle_input(
        "kaze-panel",
        InputEvent::Release {
            position: outside,
            button: 0x110,
        },
    );
    assert_eq!(state.panel_manager.active(), Some(&PanelId::ControlCenter));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: inside,
            button: 0x110,
        },
    ));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Release {
            position: inside,
            button: 0x110,
        },
    ));
    assert_eq!(
        state.panel_manager.active(),
        Some(&PanelId::Custom("session".to_owned()))
    );
}

#[test]
fn scrollbar_thumb_drag_updates_panel_scroll_offset() {
    let mut state = ShellGuiState::new();
    state.launcher.set_results(
        (0..60)
            .map(|i| LauncherResult {
                id: format!("app-{i}"),
                title: format!("App {i}"),
                ..LauncherResult::default()
            })
            .collect(),
    );
    state.panel_manager.open(PanelId::Launcher);
    let _ = state.render_surface_specs(1920, 1080);
    let thumb = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "scrollbar")
        .cloned()
        .expect("launcher scrollbar hit");
    let start = Point {
        x: thumb.rect.x + thumb.rect.width * 0.5,
        y: thumb.rect.y + 4.0,
    };
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: start,
            button: 0x110,
        },
    ));
    assert!(state.active_scrollbar.is_some());
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Move(Point {
            x: start.x,
            y: start.y + 80.0,
        }),
    ));
    assert!(state.launcher.pixel_scroll > 0.0);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Release {
            position: Point {
                x: start.x,
                y: start.y + 80.0,
            },
            button: 0x110,
        },
    ));
    assert!(state.active_scrollbar.is_none());
}

#[test]
fn notifications_key_navigation_scrolls_history() {
    let mut state = ShellGuiState::new();
    state.panel_manager.open(PanelId::Notifications);
    let _ = state.render_surface_specs(1920, 1080);
    assert_eq!(state.cc_scroll, 0.0);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Down".to_owned(),
            modifiers: Default::default(),
        },
    ));
    assert!(state.cc_scroll > 0.0);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Home".to_owned(),
            modifiers: Default::default(),
        },
    ));
    assert_eq!(state.cc_scroll, 0.0);
}

#[test]
fn multi_output_toasts_key_hits_and_dismiss_by_primary_output() {
    let mut state = ShellGuiState::new();
    state
        .output_sizes
        .insert("HEADLESS-1".to_owned(), (1920, 1080));
    state
        .output_sizes
        .insert("HEADLESS-2".to_owned(), (1280, 720));
    state.focused_output = Some("HEADLESS-1".to_owned());
    state.push_notification(
        77,
        "ReplyGuard".to_owned(),
        "Guard".to_owned(),
        "Body".to_owned(),
    );
    let surfaces = state.render_surfaces(1920, 1080, false, Some("HEADLESS-1"));
    assert!(
        surfaces
            .iter()
            .any(|(spec, _)| spec.id == "kaze-toast:HEADLESS-1"),
        "expected suffixed toast surface id"
    );
    assert!(state.toast_hits.contains_key("kaze-toast:HEADLESS-1"));
    let (nid, close_rect) = state
        .toast_dismiss
        .get("kaze-toast:HEADLESS-1")
        .copied()
        .expect("toast_dismiss keyed by output");
    assert_eq!(nid, 77);
    assert!(state.handle_input(
        "kaze-toast:HEADLESS-1",
        InputEvent::Press {
            position: Point {
                x: close_rect.x + close_rect.width * 0.5,
                y: close_rect.y + close_rect.height * 0.5,
            },
            button: 1,
        },
    ));
    assert!(state.notifications.items.is_empty());
}

#[test]
fn initial_apply_config_in_light_mode_skips_theme_change_hooks() {
    let mut state = ShellGuiState::new();
    state.live_mode = true;
    let mut cfg = kaze_config::config_types::Config::default();
    cfg.theme.mode = kaze_config::config_types::ThemeMode::Light;
    state.apply_config(cfg.clone(), None);
    assert!(!state.dark_mode);
    assert!(state.pending_hooks.is_empty());
    cfg.theme.mode = kaze_config::config_types::ThemeMode::Dark;
    state.apply_config(cfg, None);
    assert!(state.dark_mode);
    assert!(state
        .pending_hooks
        .iter()
        .any(|(kind, _)| *kind == kaze_hooks::HookKind::ThemeModeChanged));
    assert!(state
        .pending_hooks
        .iter()
        .any(|(kind, _)| *kind == kaze_hooks::HookKind::ColorsChanged));
}

#[test]
fn dashboard_tab_is_visible_and_event_driven_on_demand() {
    let mut state = ShellGuiState::new();
    state.settings.config.system.monitor.enabled = false;
    state.settings.config.control_center.hidden_tabs = vec![
        "weather".into(),
        "calendar".into(),
        "monitor".into(),
        "screen-time".into(),
    ];
    assert!(!state.needs_system_monitor());
    let visible = state.control_center_visible_tabs();
    assert_eq!(visible.first().copied(), Some(ControlCenterTab::Home));
    assert_eq!(visible.get(1).copied(), Some(ControlCenterTab::System));

    assert!(state.handle_action("panel-open control-center").is_ok());
    assert_eq!(state.control_center.active_tab, ControlCenterTab::Home);
    assert!(!state.needs_system_monitor());

    assert!(state
        .handle_action("panel-open control-center dashboard")
        .is_ok());
    assert_eq!(state.control_center.active_tab, ControlCenterTab::System);
    assert!(state.needs_system_monitor());

    assert!(state.handle_action("panel-close").is_ok());
    assert!(!state.needs_system_monitor());

    state
        .settings
        .config
        .control_center
        .hidden_tabs
        .push("dashboard".into());
    assert!(!state
        .control_center_visible_tabs()
        .contains(&ControlCenterTab::System));
}

#[test]
fn proc_stat_and_keybind_list_parsers_handle_edge_cases() {
    let stat = "1234 (Web Content (1)) S 1 1234 1234 0 -1 4194304 100 0 0 0 250 50 0 0 20 0 4 0 1000 50000000 10240 18446744073709551615";
    let (name, ticks, rss) = parse_proc_stat_line(stat).expect("valid proc stat");
    assert_eq!(name, "Web Content (1)");
    assert_eq!(ticks, 300);
    assert_eq!(rss, 10240);

    let kb = parse_keybind_list_line("[Launchers]  Super + Alt + T   Open Theme Hub")
        .expect("valid keybind row");
    assert_eq!(kb.0, "Launchers");
    assert_eq!(kb.1, "Super + Alt + T");
    assert_eq!(kb.2, "Open Theme Hub");
    assert!(parse_keybind_list_line("invalid row").is_none());
}

#[test]
fn capture_tab_theme_hub_and_keybinds_panels_render_and_stay_event_driven() {
    let mut state = ShellGuiState::new();
    assert!(state
        .control_center_visible_tabs()
        .contains(&ControlCenterTab::Capture));
    assert!(state
        .handle_action("panel-open control-center capture")
        .is_ok());
    assert_eq!(state.control_center.active_tab, ControlCenterTab::Capture);
    assert!(!state.needs_system_monitor());

    assert!(state.handle_action("panel-open theme-hub palettes").is_ok());
    assert_eq!(state.theme_hub_tab, extras::ThemeHubTab::Palettes);
    assert!(!state.theme_hub_palettes.is_empty());
    let hub_panel = state
        .render_parity_panel(&PanelId::Custom("theme-hub".into()), 1920, 1080)
        .expect("theme-hub panel renders");
    assert!(hub_panel.hits.iter().any(|h| h.id == "hub-tab:styles"));
    assert!(hub_panel.hits.iter().any(|h| h.id == "hub-palette:Ayu"));
    state.theme_hub_scroll = state.theme_hub_max_scroll();
    let hub_bottom = state
        .render_parity_panel(&PanelId::Custom("theme-hub".into()), 1920, 1080)
        .expect("theme-hub bottom renders");
    assert!(hub_bottom
        .hits
        .iter()
        .any(|h| h.id == "hub-palette:wallpaper"));

    assert!(state.handle_action("panel-open keybinds").is_ok());
    state.keybinds_items = vec![
        (
            "Launchers".to_owned(),
            "Super + Space".to_owned(),
            "Toggle app launcher".to_owned(),
        ),
        (
            "System".to_owned(),
            "Super + L".to_owned(),
            "Lock screen".to_owned(),
        ),
    ];
    let kb_panel = state
        .render_parity_panel(&PanelId::Custom("keybinds".into()), 1920, 1080)
        .expect("keybinds panel renders");
    assert!(kb_panel.hits.iter().any(|h| h.id == "close"));
    assert!(kb_panel.hits.iter().any(|h| h.id == "filter"));

    assert!(state.handle_action("panel-close").is_ok());
    assert!(!state.needs_system_monitor());
}

#[test]
fn privacy_namespaces_bar_hide_per_output_relax_clear_and_ui_scroll_invariants() {
    let mut state = ShellGuiState::new();
    state.use_focus_grab = true;
    assert!(state.handle_action("panel-open control-center").is_ok());
    assert!(state.panel_keyboard_relax_at.is_some());
    state.close_panel_and_sync();
    assert!(state.panel_keyboard_relax_at.is_none());

    for (action, expected_ns) in [
        ("panel-open notifications", "kaze-notify"),
        ("panel-open clipboard", "kaze-clipboard"),
        ("panel-open polkit", "kaze-polkit"),
    ] {
        assert!(state.handle_action(action).is_ok());
        let surfaces = state.render_surface_specs(1920, 1080);
        let panel = surfaces
            .iter()
            .find(|(spec, _)| spec.id == "kaze-panel")
            .map(|(spec, _)| spec)
            .expect("panel surface");
        assert_eq!(panel.namespace, expected_ns);
    }
    assert!(state.handle_action("panel-close").is_ok());

    assert!(state.handle_action("bar-hide default Virtual-1").is_ok());
    let hidden = state.render_surfaces(1920, 1080, false, Some("Virtual-1"));
    assert!(!hidden.iter().any(|(spec, _)| spec.namespace == "kaze-bar"));
    let other = state.render_surfaces(1920, 1080, false, Some("eDP-1"));
    assert!(other.iter().any(|(spec, _)| spec.namespace == "kaze-bar"));
    assert!(state.handle_action("bar-show default Virtual-1").is_ok());
    let shown = state.render_surfaces(1920, 1080, false, Some("Virtual-1"));
    assert!(shown.iter().any(|(spec, _)| spec.namespace == "kaze-bar"));

    assert!(state
        .handle_action("brightness-set intel_backlight 42")
        .is_ok());
    assert_eq!(state.brightness_percent, Some(42));
    assert!(state
        .handle_action("brightness-set intel_backlight")
        .is_err());

    let plugin_err = state
        .handle_action("plugin demo/test:widget all ping")
        .expect_err("unregistered entry reports no match instead of invalid command");
    assert!(plugin_err.contains("no plugin entry matched"));

    state.push_notification(7, "App".to_owned(), "Sum".to_owned(), "Body".to_owned());
    assert_eq!(state.notifications.items.len(), 1);
    assert_eq!(state.notification_history.len(), 1);
    assert!(state.handle_action("notifications-clear-active").is_ok());
    assert!(state.notifications.items.is_empty());
    assert_eq!(state.notification_history.len(), 1);
    assert!(state.handle_action("notifications-clear-history").is_ok());
    assert!(state.notification_history.is_empty());

    state.push_notification(9, "App".to_owned(), "Sum".to_owned(), "Body".to_owned());
    assert!(state.handle_action("notification-dismiss 9").is_ok());
    assert!(state.notifications.items.is_empty());

    state.settings.config.accessibility.ui_scale = 1.0;
    let max_1x = state.theme_hub_max_scroll();
    state.settings.config.accessibility.ui_scale = 2.0;
    let max_2x = state.theme_hub_max_scroll();
    assert!(max_2x > max_1x * 2.0);
}

#[test]
fn vm_hub_panel_and_vm_status_ipc_stay_event_driven() {
    let mut state = ShellGuiState::new();
    assert!(state.handle_action("vm-status 2 alpine,debian").is_ok());
    assert_eq!(state.vm_running_count, 2);
    assert_eq!(state.vm_status_detail, "alpine,debian");
    let snap = state.build_bar_snapshot();
    assert_eq!(snap.vm_running_count, 2);
    assert_eq!(snap.vm_status_detail, "alpine,debian");

    assert!(state.handle_action("vm-status 0").is_ok());
    assert_eq!(state.vm_running_count, 0);
    assert!(state.vm_status_detail.is_empty());

    assert!(state.handle_action("panel-open vm").is_ok());
    assert_eq!(state.vm_hub_tab, extras::VmHubTab::Instances);
    assert!(!state.needs_system_monitor());
    let inst_panel = state
        .render_parity_panel(&PanelId::Custom("vm".into()), 1920, 1080)
        .expect("vm hub instances renders");
    assert!(inst_panel.hits.iter().any(|h| h.id == "vm-tab:create"));
    assert!(inst_panel.hits.iter().any(|h| h.id == "vm-doctor"));

    assert!(state.handle_action("panel-open vm create").is_ok());
    assert_eq!(state.vm_hub_tab, extras::VmHubTab::Create);
    let create_panel = state
        .render_parity_panel(&PanelId::Custom("vm".into()), 1920, 1080)
        .expect("vm hub create renders");
    assert!(create_panel.hits.iter().any(|h| h.id == "vm-launch:alpine"));
    assert!(create_panel.hits.iter().any(|h| h.id == "vm-preset:dev"));

    assert!(state.handle_action("panel-close").is_ok());
    let mut features = crate::live_features::LiveFeatures::new_headless();
    let vm_results = features.search_providers("/vm", &[], &[], &[]);
    assert!(vm_results.iter().any(|r| r.id == "vm:hub"));
    assert!(vm_results.iter().any(|r| r.id == "vm:new:alpine"));
    assert!(state.parity_control_action("sys-tool:vm").is_none());
    assert_eq!(
        state.panel_manager.active(),
        Some(&PanelId::Custom("vm".into()))
    );
    assert!(state.handle_action("panel-close").is_ok());
    assert!(is_valid_vm_name("alpine-1"));
    assert!(!is_valid_vm_name("-bad"));
    assert!(!is_valid_vm_name("BAD"));
}

#[test]
fn settings_redesign_context_subviews_escape_and_plugin_toggle() {
    assert_eq!(resolve_settings_context("appearance"), Some((0, 0)));
    assert_eq!(resolve_settings_context("motion"), Some((0, 2)));
    assert_eq!(resolve_settings_context("accessibility"), Some((0, 4)));
    assert_eq!(
        resolve_settings_context("bar"),
        Some((parity_session::SETTINGS_BAR_TAB, 0))
    );
    assert_eq!(
        resolve_settings_context("plugins:demo"),
        Some((parity_session::SETTINGS_PLUGINS_TAB, 0))
    );

    let mut state = ShellGuiState::new();
    assert!(state.handle_action("settings-open").is_ok());

    for (action_id, expected_subview) in [
        ("action:palette-inspector", 1u8),
        ("action:hooks", 2u8),
        ("action:plugins", 3u8),
    ] {
        let hit = HitRegion {
            id: action_id.to_owned(),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 34.0,
            },
        };
        assert!(state.parity_settings_press(hit, Point { x: 10.0, y: 10.0 }));
        assert_eq!(state.settings_subview, expected_subview);
        assert!(state.handle_input(
            "kaze-panel",
            InputEvent::KeyPress {
                key: "Escape".into(),
                modifiers: kaze_ui::input::Modifiers::default(),
            },
        ));
        assert_eq!(state.settings_subview, 0);
        assert_eq!(
            state.panel_manager.active(),
            Some(&PanelId::Custom("settings".into()))
        );
    }

    state.settings.config.plugins.enabled = vec!["local-demo".to_owned()];
    let toggle_hit = HitRegion {
        id: "plugin:local-demo:toggle".to_owned(),
        rect: Rect {
            x: 0.0,
            y: 0.0,
            width: 40.0,
            height: 24.0,
        },
    };
    assert!(state.parity_settings_press(toggle_hit, Point { x: 10.0, y: 10.0 }));
    assert!(state.settings.config.plugins.enabled.is_empty());
    assert!(state.pending_config_reload);
    assert!(state
        .pending_settings_patches
        .iter()
        .any(|p| p.path == "plugins.enabled"));
}

#[test]
fn left_bar_exec_dmenu_and_theme_hub_anchor_to_clicked_widget() {
    let mut state = ShellGuiState::new();
    state.monitor_w = 1920;
    state.monitor_h = 1080;
    state.bar_height = 42;
    state.bar_margin_edge = 0;
    state.bar_margin_ends = 0;
    state.settings.config.bars = vec![kaze_config::config_types::BarConfig {
        position: "left".to_owned(),
        thickness: 42,
        ..kaze_config::config_types::BarConfig::default()
    }];

    let bar_cfg = state.settings.config.bars[0].clone();
    let clicked_rect = Rect {
        x: 0.0,
        y: 826.0,
        width: 42.0,
        height: 28.0,
    };
    state.apply_bar_event_for(
        &bar_cfg,
        None,
        BarEvent::WidgetAction {
            widget_name: "display".to_owned(),
            action: WidgetAction::Exec("true".to_owned()),
            anchor_x: 21.0,
            anchor_y: 840.0,
        },
        Some(clicked_rect),
    );

    let anchor = state.fresh_bar_exec_anchor().expect("exec bar anchor");
    assert!((anchor.1 - 840.0).abs() < 0.5);

    state.dmenu_active = true;
    let dmenu_ctx = PanelContext {
        anchor_x: Some(anchor.0),
        anchor_y: Some(anchor.1),
        ..PanelContext::default()
    };
    state.open_panel_with_context_and_sync(PanelId::Launcher, dmenu_ctx);

    let surfaces = state.render_surface_specs(1920, 1080);
    let dmenu_panel = surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .map(|(spec, _)| spec)
        .expect("dmenu panel");
    assert_eq!(dmenu_panel.anchor, Anchor::TOP | Anchor::LEFT);
    assert!(dmenu_panel.margins.0 > 400);

    state.dmenu_active = false;
    state.last_bar_exec_anchor = Some((anchor.0, anchor.1, Instant::now()));
    assert!(state.handle_action("panel-toggle theme-hub").is_ok());
    let theme_surfaces = state.render_surface_specs(1920, 1080);
    let theme_panel = theme_surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .map(|(spec, _)| spec)
        .expect("theme-hub panel");
    assert_eq!(theme_panel.anchor, Anchor::TOP | Anchor::LEFT);
    assert!(theme_panel.margins.0 > 300);
}

#[test]
fn right_and_bottom_bar_clicks_anchor_panels_against_bar_edge() {
    let mut right_state = ShellGuiState::new();
    right_state.monitor_w = 1920;
    right_state.monitor_h = 1080;
    right_state.bar_height = 42;
    right_state.bar_margin_edge = 0;
    right_state.bar_margin_ends = 0;
    right_state
        .settings
        .config
        .shell
        .panel
        .open_near_click_launcher = true;
    right_state.settings.config.bars = vec![kaze_config::config_types::BarConfig {
        position: "right".to_owned(),
        thickness: 42,
        ..kaze_config::config_types::BarConfig::default()
    }];
    let right_cfg = right_state.settings.config.bars[0].clone();
    right_state.apply_bar_event_for(
        &right_cfg,
        None,
        BarEvent::WidgetAction {
            widget_name: "launcher".to_owned(),
            action: WidgetAction::Ipc {
                verb: "panel-toggle".to_owned(),
                args: "launcher".to_owned(),
            },
            anchor_x: 21.0,
            anchor_y: 860.0,
        },
        Some(Rect {
            x: 0.0,
            y: 846.0,
            width: 42.0,
            height: 28.0,
        }),
    );
    let right_surfaces = right_state.render_surface_specs(1920, 1080);
    let right_panel = right_surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .map(|(spec, _)| spec)
        .expect("right bar panel");
    assert_eq!(right_panel.anchor, Anchor::TOP | Anchor::RIGHT);
    assert!(right_panel.margins.0 > 350);

    let mut bottom_state = ShellGuiState::new();
    bottom_state.monitor_w = 1920;
    bottom_state.monitor_h = 1080;
    bottom_state.bar_height = 42;
    bottom_state.bar_margin_edge = 0;
    bottom_state.bar_margin_ends = 0;
    bottom_state
        .settings
        .config
        .shell
        .panel
        .open_near_click_launcher = true;
    bottom_state.settings.config.bars = vec![kaze_config::config_types::BarConfig {
        position: "bottom".to_owned(),
        thickness: 42,
        ..kaze_config::config_types::BarConfig::default()
    }];
    let bottom_cfg = bottom_state.settings.config.bars[0].clone();
    bottom_state.apply_bar_event_for(
        &bottom_cfg,
        None,
        BarEvent::WidgetAction {
            widget_name: "launcher".to_owned(),
            action: WidgetAction::Ipc {
                verb: "panel-toggle".to_owned(),
                args: "launcher".to_owned(),
            },
            anchor_x: 1520.0,
            anchor_y: 21.0,
        },
        Some(Rect {
            x: 1506.0,
            y: 0.0,
            width: 28.0,
            height: 42.0,
        }),
    );
    let bottom_surfaces = bottom_state.render_surface_specs(1920, 1080);
    let bottom_panel = bottom_surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .map(|(spec, _)| spec)
        .expect("bottom bar panel");
    assert_eq!(bottom_panel.anchor, Anchor::BOTTOM | Anchor::LEFT);
    assert!(bottom_panel.margins.3 > 900);
}

#[test]
fn left_bar_tray_drawer_anchors_at_clicked_icon_y() {
    let mut state = ShellGuiState::new();
    state.monitor_w = 1920;
    state.monitor_h = 1080;
    state.bar_height = 42;
    state.bar_margin_edge = 0;
    state.bar_margin_ends = 0;
    state.settings.config.bars = vec![kaze_config::config_types::BarConfig {
        position: "left".to_owned(),
        thickness: 42,
        ..kaze_config::config_types::BarConfig::default()
    }];
    state.tray_meta = vec![LiveTrayItem {
        id: "passive-app".to_owned(),
        title: "Passive App".to_owned(),
        icon_name: "application-x-executable".to_owned(),
        icon_theme_path: String::new(),
        icon_rgba: None,
        attention: false,
        attention_icon_rgba: None,
        overlay_icon_rgba: None,
        tooltip: String::new(),
        has_menu: true,
        item_is_menu: false,
    }];
    state.settings.config.widgets.insert(
        "tray".to_owned(),
        kaze_config::config_types::WidgetConfig::default(),
    );

    let bar_cfg = state.settings.config.bars[0].clone();
    state.apply_bar_event_for(
        &bar_cfg,
        None,
        BarEvent::TrayActivate("__tray_drawer__".to_owned()),
        Some(Rect {
            x: 0.0,
            y: 766.0,
            width: 42.0,
            height: 28.0,
        }),
    );

    let active_menu = state.active_tray_menu.as_ref().expect("tray drawer menu");
    assert_eq!(active_menu.anchor_y, 780);
    let anchor_rect = active_menu.local_anchor_rect.expect("local anchor rect");
    assert!((anchor_rect.y - 766.0).abs() < 0.5);
    assert!((anchor_rect.width - 42.0).abs() < 0.5);
}

#[test]
fn bar_exec_dmenu_buttons_retract_on_second_click_and_switch_cleanly() {
    let mut state = ShellGuiState::new();
    let bar_cfg = kaze_config::config_types::BarConfig::default();

    for (widget, cmd, prompt) in [
        ("record", "kaze-record --bar", "Record > "),
        ("display", "kaze-display --menu", "Display > "),
        ("mirror", "kaze-mirror --menu", "Mirror > "),
    ] {
        state.dmenu_active = true;
        state.dmenu_finished = None;
        state.pending_bar_exec_commands.clear();
        state.active_dmenu_source_command = Some(cmd.to_owned());
        state.last_bar_exec_command = Some((cmd.to_owned(), Instant::now()));
        state.last_bar_exec_anchor = Some((21.0, 720.0, Instant::now()));
        state.launcher.prompt_title = Some(prompt.to_owned());
        state.open_panel_with_context_and_sync(PanelId::Launcher, PanelContext::default());

        state.apply_bar_widget_action(
            &bar_cfg,
            None,
            widget,
            WidgetAction::Exec(cmd.to_owned()),
            (21.0, 720.0),
            Rect {
                x: 0.0,
                y: 706.0,
                width: 42.0,
                height: 28.0,
            },
        );

        assert_eq!(state.panel_manager.active(), None);
        assert_eq!(state.dmenu_finished, Some(None));
        assert!(state.active_dmenu_source_command.is_none());
        assert!(state.pending_bar_exec_commands.is_empty());
    }

    state.dmenu_active = true;
    state.dmenu_finished = None;
    state.active_dmenu_source_command = Some("kaze-display --menu".to_owned());
    state.launcher.prompt_title = Some("Display > ".to_owned());
    state.open_panel_with_context_and_sync(PanelId::Launcher, PanelContext::default());
    state.apply_bar_widget_action(
        &bar_cfg,
        None,
        "mirror",
        WidgetAction::Exec("kaze-mirror --menu".to_owned()),
        (21.0, 620.0),
        Rect {
            x: 0.0,
            y: 606.0,
            width: 42.0,
            height: 28.0,
        },
    );
    assert_eq!(state.panel_manager.active(), None);
    assert_eq!(state.dmenu_finished, Some(None));
    assert_eq!(
        state.pending_bar_exec_commands,
        vec!["kaze-mirror --menu".to_owned()]
    );
    assert_eq!(
        state
            .fresh_bar_exec_anchor()
            .map(|(x, y)| (x.round() as i32, y.round() as i32)),
        Some((21, 620))
    );

    state.dmenu_active = true;
    state.dmenu_finished = None;
    state.pending_bar_exec_commands.clear();
    state.open_panel_with_context_and_sync(PanelId::Launcher, PanelContext::default());
    let prev = state.panel_manager.active().cloned();
    state.panel_manager.open(PanelId::ControlCenter);
    state.sync_panel_lifecycle(prev.as_ref());
    assert_eq!(state.dmenu_finished, Some(None));

    state.dmenu_active = false;
    state.dmenu_finished = None;
    state.last_bar_exec_command = Some(("kaze-record --bar".to_owned(), Instant::now()));
    state.suppress_bar_exec_dmenu_until = None;
    state.apply_bar_widget_action(
        &bar_cfg,
        None,
        "record",
        WidgetAction::Exec("kaze-record --bar".to_owned()),
        (21.0, 520.0),
        Rect {
            x: 0.0,
            y: 506.0,
            width: 42.0,
            height: 28.0,
        },
    );
    assert!(state
        .suppress_bar_exec_dmenu_until
        .is_some_and(|until| until > Instant::now()));
}

#[test]
fn async_keybinds_job_applies_matching_generation_and_drops_stale() {
    let mut state = ShellGuiState::new();
    state.open_panel_and_sync(PanelId::Custom("keybinds".into()));
    state.keybinds_load_gen = 7;
    state.keybinds_items.clear();

    state.apply_background_job(CaptureJobResult::KeybindsLoaded {
        generation: 6,
        items: vec![("Stale".into(), "Super+X".into(), "Old".into())],
    });
    assert!(state.keybinds_items.is_empty());

    state.apply_background_job(CaptureJobResult::KeybindsLoaded {
        generation: 7,
        items: vec![("Launchers".into(), "Super+Space".into(), "Launcher".into())],
    });
    assert_eq!(state.keybinds_items.len(), 1);
    assert_eq!(state.keybinds_items[0].1, "Super+Space");

    state.close_panel_and_sync();
    assert_eq!(state.keybinds_load_gen, 8);
    state.apply_background_job(CaptureJobResult::KeybindsLoaded {
        generation: 8,
        items: vec![("Closed".into(), "Super+Y".into(), "Ignored".into())],
    });
    assert!(state.keybinds_items.is_empty());
}

#[test]
fn async_vm_hub_job_updates_items_and_bar_status_with_generation_guard() {
    let mut state = ShellGuiState::new();
    state.open_panel_and_sync(PanelId::Custom("vm".into()));
    state.vm_hub_load_gen = 4;
    state.vm_hub_status = "Refreshing...".to_owned();
    state.vm_hub_items.clear();

    let vm_entry = crate::live_features::VmLauncherEntry {
        name: "dev-alpine".into(),
        distro: "alpine".into(),
        state: "running".into(),
        ssh_port: Some(22300),
        cpus: 2,
        mem_mb: 1024,
        disk_size: "10G".into(),
        firmware: "bios-fast".into(),
        port_forwards: vec!["8080:80".into()],
        share_dir: Some("/home/user/work".into()),
    };

    state.apply_background_job(CaptureJobResult::VmHubLoaded {
        generation: 3,
        cli_available: true,
        kvm_ready: true,
        items: vec![vm_entry.clone()],
    });
    assert!(state.vm_hub_items.is_empty());
    assert_eq!(state.vm_hub_status, "Refreshing...");

    state.apply_background_job(CaptureJobResult::VmHubLoaded {
        generation: 4,
        cli_available: true,
        kvm_ready: true,
        items: vec![vm_entry],
    });
    assert_eq!(state.vm_hub_items.len(), 1);
    assert_eq!(state.vm_running_count, 1);
    assert_eq!(state.vm_status_detail, "dev-alpine");
    assert!(state.vm_hub_status.is_empty());
}

#[test]
fn clipboard_copy_and_clear_live_mode_enqueue_nonblocking_ops() {
    let mut state = ShellGuiState::new();
    state.live_mode = true;
    state.pending_clipboard_ops.clear();

    assert!(state.handle_action("clipboard-copy hello world").is_ok());
    assert!(state
        .pending_clipboard_ops
        .iter()
        .any(|op| matches!(op, PendingClipboardOp::CopyText(s) if s == "hello world")));
    assert_eq!(state.clipboard.entries[0].text, "hello world");

    state.clipboard.entries.push(ClipboardEntry {
        text: "pinned item".into(),
        pinned: true,
    });
    state.pending_clipboard_ops.clear();
    assert!(state.handle_action("clipboard-clear").is_ok());
    assert!(state
        .pending_clipboard_ops
        .iter()
        .any(|op| matches!(op, PendingClipboardOp::ClearUnpinned)));
    assert_eq!(state.clipboard.entries.len(), 1);
    assert_eq!(state.clipboard.entries[0].text, "pinned item");
}

#[test]
fn pin_toolbar_buttons_adapt_to_width_without_overlap() {
    for w in [64u32, 100, 150, 240] {
        let btns = ShellGuiState::pin_toolbar_buttons(w);
        assert!(btns.iter().any(|(k, _, _)| *k == PinButton::Close));
        for (i, (_, r, _)) in btns.iter().enumerate() {
            assert!(r.x >= 4.0, "width {w}: x={} out of bounds", r.x);
            assert!(r.x + r.width <= w as f32, "width {w}: right edge overflow");
            for (_, other, _) in btns.iter().skip(i + 1) {
                let separated = r.x + r.width <= other.x || other.x + other.width <= r.x;
                assert!(separated, "width {w}: overlapping toolbar buttons");
            }
        }
    }
    assert_eq!(ShellGuiState::pin_toolbar_buttons(240).len(), 4);
    assert!(ShellGuiState::pin_toolbar_buttons(64).len() < 4);
}

#[test]
fn pin_input_border_toggle_and_reset_one_to_one() {
    let mut state = ShellGuiState::new();
    let img = kaze_capture::ScreencopyImage::from_raw(160, 120, vec![0x80; 160 * 120 * 4])
        .expect("valid image");
    state.open_pin_overlay(
        img,
        kaze_capture::screenshot_geometry::LogicalRect {
            x: 100,
            y: 100,
            width: 160,
            height: 120,
        },
    );
    if let Some(pin) = state.pin_overlay.as_mut() {
        pin.scale = 1.8;
        pin.opacity = 0.6;
        pin.x = 5000;
        pin.y = 5000;
        pin.hovered = true;
    }

    assert!(state.handle_pin_input(&InputEvent::KeyPress {
        key: "b".to_owned(),
        modifiers: kaze_ui::input::Modifiers::default(),
    }));
    let pin_ref = state.pin_overlay.as_ref().expect("pin open");
    assert!(!pin_ref.show_border);
    let (_, scene) = state.render_pin_surface(1920, 1080).expect("pin renders");
    let paint = scene.paint_scene.as_ref().expect("paint scene");
    let img_radius = paint.ops.iter().find_map(|op| match op {
        kaze_render::PaintOp::Image { style, .. } => Some(style.radius),
        _ => None,
    });
    assert_eq!(img_radius, Some(0.0));

    assert!(state.handle_pin_input(&InputEvent::KeyPress {
        key: "0".to_owned(),
        modifiers: kaze_ui::input::Modifiers::default(),
    }));
    let pin_ref = state.pin_overlay.as_ref().expect("pin open");
    assert!((pin_ref.scale - 1.0).abs() < 1e-6);
    assert!((pin_ref.opacity - 1.0).abs() < 1e-6);
    assert!(pin_ref.x <= 1920 - 48);
    assert!(pin_ref.y <= 1080 - 48);
}

#[test]
fn pin_encode_and_save_png_writes_valid_unique_files_and_job_notifies() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pixels = vec![0x44u8; 32 * 24 * 4];
    let p1 = encode_and_save_pin_png(32, 24, &pixels, dir.path()).expect("save 1");
    let p2 = encode_and_save_pin_png(32, 24, &pixels, dir.path()).expect("save 2");
    assert_ne!(p1, p2);
    let b1 = fs::read(&p1).expect("read p1");
    let b2 = fs::read(&p2).expect("read p2");
    assert!(b1.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(b2.starts_with(b"\x89PNG\r\n\x1a\n"));

    let mut state = ShellGuiState::new();
    state.apply_background_job(CaptureJobResult::PinSaved(Ok(p1.clone())));
    assert!(state
        .notifications
        .items
        .iter()
        .any(|n| n.id == 9966 && n.data.body == p1));
}

#[test]
fn focus_timer_cc_presets_toggle_extend_and_dnd_restore() {
    let mut state = ShellGuiState::new();
    state.open_panel_and_sync(PanelId::ControlCenter);
    assert!(state.focus_timer_next_tick_ms(Instant::now()).is_none());

    let idle_panel = state
        .render_parity_panel(&PanelId::ControlCenter, 1920, 1080)
        .expect("cc home idle renders");
    for expected in [
        "timer-preset:5",
        "timer-preset:15",
        "timer-preset:25",
        "timer-preset:45",
        "timer-dnd-toggle",
    ] {
        assert!(
            idle_panel.hits.iter().any(|h| h.id == expected),
            "missing idle timer hit {expected}"
        );
    }

    assert!(!state.notifications.dnd);
    assert!(state.cc_timer_dnd);
    assert!(state.parity_control_action("timer-preset:25").is_none());
    assert!(state.notifications.dnd);
    assert!(state.focus_timer_next_tick_ms(Instant::now()).is_some());

    let running_panel = state
        .render_parity_panel(&PanelId::ControlCenter, 1920, 1080)
        .expect("cc home running renders");
    for expected in ["timer-toggle", "timer-stop", "timer-add:5"] {
        assert!(
            running_panel.hits.iter().any(|h| h.id == expected),
            "missing running timer hit {expected}"
        );
    }

    let before_ext = state.timer_status_snapshot(Instant::now()).total_secs;
    assert_eq!(before_ext, 1500);
    assert!(state.parity_control_action("timer-add:5").is_none());
    assert_eq!(state.timer_status_snapshot(Instant::now()).total_secs, 1800);

    assert!(state.handle_action("timer-toggle").is_ok());
    assert_eq!(state.timer_status_snapshot(Instant::now()).state, "paused");
    assert!(state.focus_timer_next_tick_ms(Instant::now()).is_none());

    assert!(state.handle_action("timer-toggle").is_ok());
    assert_eq!(state.timer_status_snapshot(Instant::now()).state, "running");

    assert!(state.parity_control_action("timer-stop").is_none());
    assert_eq!(state.timer_status_snapshot(Instant::now()).state, "idle");
    assert!(!state.notifications.dnd);
    assert!(state.focus_timer_next_tick_ms(Instant::now()).is_none());

    state.set_dnd_state(true, false);
    assert!(state.parity_control_action("timer-preset:5").is_none());
    assert!(state.parity_control_action("timer-stop").is_none());
    assert!(state.notifications.dnd);
}

#[test]
fn vm_hub_snapshots_async_generation_and_drawer_lifecycle() {
    assert!(is_valid_snapshot_name("clean-1.0_base"));
    assert!(!is_valid_snapshot_name(""));
    assert!(!is_valid_snapshot_name("-leading"));
    assert!(!is_valid_snapshot_name("has space"));

    let mut state = ShellGuiState::new();
    state.open_panel_and_sync(PanelId::Custom("vm".into()));
    state.vm_hub_cli_available = true;
    state.vm_hub_items = vec![crate::live_features::VmLauncherEntry {
        name: "deb".into(),
        distro: "debian".into(),
        state: "stopped".into(),
        ssh_port: Some(22222),
        cpus: 2,
        mem_mb: 2048,
        disk_size: "16G".into(),
        firmware: "uefi".into(),
        port_forwards: vec!["8080:80".into()],
        share_dir: Some("/tmp/share".into()),
    }];

    state.spawn_vm_snapshots_load("deb".into());
    let active_gen = state.vm_hub_snaps_gen;
    assert_eq!(state.vm_hub_snaps_vm.as_deref(), Some("deb"));
    assert!(state.vm_hub_snaps_loading);

    let snap = crate::live_features::VmSnapshotEntry {
        tag: "clean1".into(),
        date: "2026-12-08 02:10".into(),
        vm_size: "128 MiB".into(),
    };

    state.apply_background_job(CaptureJobResult::VmSnapshotsLoaded {
        generation: active_gen.wrapping_sub(1),
        vm_name: "deb".into(),
        result: Ok(vec![snap.clone()]),
    });
    assert!(state.vm_hub_snaps_loading);
    assert!(state.vm_hub_snaps.is_empty());

    state.apply_background_job(CaptureJobResult::VmSnapshotsLoaded {
        generation: active_gen,
        vm_name: "deb".into(),
        result: Ok(vec![snap]),
    });
    assert!(!state.vm_hub_snaps_loading);
    assert_eq!(state.vm_hub_snaps.len(), 1);
    assert!(state.vm_hub_status.is_empty());

    let panel = state
        .render_parity_panel(&PanelId::Custom("vm".into()), 1920, 1080)
        .expect("vm hub renders with expanded snapshot drawer");
    for expected in [
        "vm-snaps:deb",
        "vm-snaps-close",
        "vm-snap-save:deb",
        "vm-snap-restore:deb:clean1",
        "vm-snap-rm:deb:clean1",
    ] {
        assert!(
            panel.hits.iter().any(|h| h.id == expected),
            "missing vm snapshot hit {expected}"
        );
    }

    state.spawn_vm_snapshot_op("rm", "deb".into(), "clean1".into());
    let op_gen = state.vm_hub_snaps_gen;
    assert!(state.vm_hub_snaps_loading);

    state.apply_background_job(CaptureJobResult::VmSnapshotOpDone {
        generation: op_gen,
        vm_name: "deb".into(),
        action: "rm".into(),
        tag: "clean1".into(),
        result: Ok(Vec::new()),
    });
    assert!(!state.vm_hub_snaps_loading);
    assert!(state.vm_hub_snaps.is_empty());
    assert_eq!(state.vm_hub_status, "Deleted snapshot clean1");

    state.apply_vm_hub_snapshot(
        true,
        true,
        vec![crate::live_features::VmLauncherEntry {
            name: "deb".into(),
            distro: "debian".into(),
            state: "running".into(),
            ssh_port: Some(22222),
            cpus: 2,
            mem_mb: 2048,
            disk_size: "16G".into(),
            firmware: "uefi".into(),
            port_forwards: vec!["8080:80".into()],
            share_dir: Some("/tmp/share".into()),
        }],
    );
    assert!(state.vm_hub_snaps_vm.is_none());
    assert!(state.vm_hub_snaps.is_empty());
    assert!(!state.vm_hub_snaps_loading);

    state.open_panel_and_sync(PanelId::ControlCenter);
    assert!(state.vm_hub_snaps_vm.is_none());
    assert!(state.vm_hub_snaps.is_empty());
    assert!(!state.vm_hub_snaps_loading);
}

#[test]
fn notification_otp_quick_copy_renders_and_copies_without_dbus_action() {
    let mut state = ShellGuiState::new();
    state.push_notification(
        42,
        "AuthApp".to_owned(),
        "Sign-in verification".to_owned(),
        "Your one-time code is 482-910.".to_owned(),
    );
    state.push_notification(
        43,
        "AuthApp".to_owned(),
        "Security notice".to_owned(),
        "New login from Arch Linux.".to_owned(),
    );

    let mut toast_surfaces = Vec::new();
    state.render_toasts_for(None, "top", 32, 0, &mut toast_surfaces);
    assert_eq!(toast_surfaces.len(), 1);
    let (_, toast_hits) = state
        .toast_hits
        .values()
        .find(|(nid, _)| *nid == 42)
        .expect("toast hits recorded");
    assert!(
        toast_hits
            .iter()
            .any(|h| h.id == "action:kaze-copy-otp:482910"),
        "toast should expose OTP quick-copy action"
    );

    state.control_center.active_tab = ControlCenterTab::Notifications;
    state.open_panel_and_sync(PanelId::ControlCenter);
    let cc_panel = state
        .render_parity_panel(&PanelId::ControlCenter, 1920, 1080)
        .expect("cc notifications renders");
    assert!(
        cc_panel
            .hits
            .iter()
            .any(|h| h.id == "notification-action:42:kaze-copy-otp:482910"),
        "control center card should expose OTP quick-copy action"
    );
    assert!(
        cc_panel
            .hits
            .iter()
            .any(|h| h.id == "notification-group-mute:AuthApp"),
        "control center group header should expose per-app mute toggle"
    );

    state.pending_clipboard_ops.clear();
    state.pending_notif_actions.clear();
    let clip_before = state.clipboard.entries.len();
    assert!(state
        .parity_control_action("notification-action:42:kaze-copy-otp:482910")
        .is_none());
    assert_eq!(state.pending_clipboard_ops.len(), 1);
    assert!(matches!(
        state.pending_clipboard_ops.first(),
        Some(PendingClipboardOp::CopyText(code)) if code == "482910"
    ));
    assert!(state.pending_notif_actions.is_empty());
    assert_eq!(state.clipboard.entries.len(), clip_before);
}

#[test]
fn notification_per_app_mute_toggle_persists_filters_and_hides_active_toasts() {
    let mut state = ShellGuiState::new();
    state.push_notification(
        77,
        "Slack".to_owned(),
        "New message".to_owned(),
        "Hello team".to_owned(),
    );
    assert_eq!(state.notifications.items.len(), 1);
    assert_eq!(state.notification_history.len(), 1);

    state.pending_settings_patches.clear();
    state.pending_settings_clears.clear();
    assert!(state
        .parity_control_action("notification-group-mute:Slack")
        .is_none());
    assert!(state.is_notification_app_muted("Slack"));
    assert!(state.notifications.items.is_empty());
    assert_eq!(state.notification_history.len(), 1);
    assert!(state
        .pending_settings_patches
        .iter()
        .any(|p| p.path == "notification.filter.mute-slack.match"
            && p.value == serde_json::Value::String("slack".to_owned())));
    assert!(state
        .pending_settings_patches
        .iter()
        .any(|p| p.path == "notification.filter.mute-slack.show_toast"
            && p.value == serde_json::Value::Bool(false)));

    state.pending_settings_patches.clear();
    state.pending_settings_clears.clear();
    assert!(state
        .parity_control_action("notification-group-mute:Slack")
        .is_none());
    assert!(!state.is_notification_app_muted("Slack"));
    assert!(state
        .pending_settings_clears
        .iter()
        .any(|path| path == "notification.filter.mute-slack"));
}

#[test]
fn launcher_sort_toggle_queues_settings_patch() {
    let mut state = ShellGuiState::new();
    let initial = state.launcher_sort_by_usage;
    state.pending_settings_patches.clear();
    assert!(state.parity_launcher_action("sort").is_none());
    assert_eq!(state.launcher_sort_by_usage, !initial);
    assert_eq!(state.settings.config.shell.launcher.sort_by_usage, !initial);
    assert!(state.pending_settings_patches.iter().any(|p| {
        p.path == "shell.launcher.sort_by_usage" && p.value == serde_json::Value::Bool(!initial)
    }));
}

#[test]
fn launcher_ctrl_c_copies_selected_result_and_respects_clipboard_pause() {
    let mut state = ShellGuiState::new();
    state.open_panel_and_sync(PanelId::Launcher);
    state.launcher.set_results(vec![
        LauncherResult {
            id: "copy:hello-world".into(),
            title: "Hello".into(),
            ..LauncherResult::default()
        },
        LauncherResult {
            id: "ssh:devbox".into(),
            title: "devbox".into(),
            ..LauncherResult::default()
        },
    ]);

    state.clipboard_paused = false;
    state.pending_clipboard_ops.clear();
    let ctrl_c = InputEvent::KeyPress {
        key: "c".into(),
        modifiers: kaze_ui::input::Modifiers {
            control: true,
            ..kaze_ui::input::Modifiers::default()
        },
    };
    assert!(state.handle_input("kaze-panel", ctrl_c.clone()));
    assert!(matches!(
        state.pending_clipboard_ops.last(),
        Some(PendingClipboardOp::CopyText(txt)) if txt == "hello-world"
    ));
    assert_eq!(
        state.clipboard.entries.first().map(|e| e.text.as_str()),
        Some("hello-world")
    );
    assert!(state.panel_manager.active().is_none());

    state.open_panel_and_sync(PanelId::Launcher);
    state.launcher.set_results(vec![LauncherResult {
        id: "ssh:devbox".into(),
        title: "devbox".into(),
        ..LauncherResult::default()
    }]);
    state.clipboard_paused = true;
    state.dmenu_active = true;
    state.dmenu_finished = None;
    let hist_len = state.clipboard.entries.len();
    state.pending_clipboard_ops.clear();
    assert!(state.handle_input("kaze-panel", ctrl_c));
    assert!(matches!(
        state.pending_clipboard_ops.last(),
        Some(PendingClipboardOp::CopyText(txt)) if txt == "ssh devbox"
    ));
    assert_eq!(state.clipboard.entries.len(), hist_len);
    assert_eq!(state.dmenu_finished, Some(None));
}

#[test]
fn launcher_ctrl_digit_and_ctrl_return_dispatch_cleanly() {
    let mut state = ShellGuiState::new();
    state.open_panel_and_sync(PanelId::Launcher);
    state.launcher.set_results(vec![
        LauncherResult {
            id: "copy:first".into(),
            title: "First".into(),
            ..LauncherResult::default()
        },
        LauncherResult {
            id: "copy:second".into(),
            title: "Second".into(),
            ..LauncherResult::default()
        },
        LauncherResult {
            id: "vm:ssh:alpine".into(),
            title: "alpine".into(),
            ..LauncherResult::default()
        },
    ]);

    state.pending_clipboard_ops.clear();
    let ctrl_2 = InputEvent::KeyPress {
        key: "2".into(),
        modifiers: kaze_ui::input::Modifiers {
            control: true,
            ..kaze_ui::input::Modifiers::default()
        },
    };
    assert!(state.handle_input("kaze-panel", ctrl_2));
    assert!(matches!(
        state.pending_clipboard_ops.last(),
        Some(PendingClipboardOp::CopyText(txt)) if txt == "second"
    ));
    assert!(state.panel_manager.active().is_none());

    state.open_panel_and_sync(PanelId::Launcher);
    state.launcher.set_results(vec![LauncherResult {
        id: "copy:fallback".into(),
        title: "Fallback".into(),
        ..LauncherResult::default()
    }]);
    state.launcher_context_menu_index = None;
    let ctrl_return = InputEvent::KeyPress {
        key: "Return".into(),
        modifiers: kaze_ui::input::Modifiers {
            control: true,
            ..kaze_ui::input::Modifiers::default()
        },
    };
    assert!(state.handle_input("kaze-panel", ctrl_return.clone()));
    assert_eq!(state.launcher_context_menu_index, Some(0));
    assert_eq!(state.panel_manager.active(), Some(&PanelId::Launcher));

    state.launcher_context_menu_index = None;
    state.launcher.set_results(vec![LauncherResult {
        id: "vm:ssh:alpine".into(),
        title: "alpine".into(),
        ..LauncherResult::default()
    }]);
    assert!(state.handle_input("kaze-panel", ctrl_return));
    assert_eq!(
        state.panel_manager.active(),
        Some(&PanelId::Custom("vm".into()))
    );
}

fn make_test_annotation_state(w: u32, h: u32) -> ShellGuiState {
    use kaze_capture::annotation_document::AnnotationRect;
    use kaze_capture::annotation_overlay::{AnnotationMode, AnnotationOverlay};
    use kaze_capture::screenshot_image::ScreenshotImage;

    let mut state = ShellGuiState::new();
    let img = kaze_capture::ScreencopyImage::from_raw(w, h, vec![40u8; (w * h * 4) as usize])
        .expect("valid test image");
    let bg = ScreenshotImage {
        image: img,
        ..ScreenshotImage::default()
    };
    state.annotation_overlay = Some(AnnotationOverlay::new(
        AnnotationMode::Frozen,
        (f64::from(w), f64::from(h)),
        Some(bg),
        AnnotationRect {
            x: 0.0,
            y: 0.0,
            width: f64::from(w),
            height: f64::from(h),
        },
    ));
    state.open_panel_and_sync(PanelId::Custom("annotate".into()));
    state
}

#[test]
fn annotation_toolbar_renders_all_controls_without_overlap() {
    let mut state = make_test_annotation_state(1280, 720);
    let expected = [
        "annotate:tool:brush",
        "annotate:tool:arrow",
        "annotate:tool:rectangle",
        "annotate:tool:circle",
        "annotate:tool:line",
        "annotate:tool:highlighter",
        "annotate:tool:text",
        "annotate:tool:blur",
        "annotate:tool:eraser",
        "annotate:undo",
        "annotate:redo",
        "annotate:pin",
        "annotate:copy",
        "annotate:save",
        "annotate:close",
        "annotate:fill",
        "annotate:clear",
        "annotate:color:0",
        "annotate:color:1",
        "annotate:color:2",
        "annotate:color:3",
        "annotate:color:4",
        "annotate:color:5",
        "annotate:width:s",
        "annotate:width:m",
        "annotate:width:l",
    ];
    for (w, h) in [(1280u32, 720u32), (800u32, 600u32)] {
        let panel = state.render_annotation_panel(w, h);
        for id in expected {
            let hit = panel
                .hits
                .iter()
                .find(|h| h.id == id)
                .unwrap_or_else(|| panic!("missing hit {id} at {w}x{h}"));
            assert!(hit.rect.x >= 0.0 && hit.rect.y >= 0.0);
            assert!(hit.rect.x + hit.rect.width <= w as f32 + 0.5);
            assert!(hit.rect.y + hit.rect.height <= h as f32 + 0.5);
        }
        for i in 0..panel.hits.len() {
            for j in (i + 1)..panel.hits.len() {
                let a = panel.hits[i].rect;
                let b = panel.hits[j].rect;
                let overlap_x = a.x < b.x + b.width - 0.1 && a.x + a.width > b.x + 0.1;
                let overlap_y = a.y < b.y + b.height - 0.1 && a.y + a.height > b.y + 0.1;
                assert!(
                    !(overlap_x && overlap_y),
                    "overlap between {} and {} at {w}x{h}",
                    panel.hits[i].id,
                    panel.hits[j].id
                );
            }
        }
    }
}

#[test]
fn annotation_shortcuts_color_width_fill_and_text_guard() {
    use kaze_capture::annotation_document::AnnotationTool;
    use kaze_capture::annotation_overlay::AnnotationFillMode;
    use kaze_ui::input::Modifiers;

    let mut state = make_test_annotation_state(800, 600);
    let panel = state.render_annotation_panel(800, 600);
    state.last_panel_hits = panel.hits;

    let key = |k: &str| InputEvent::KeyPress {
        key: k.into(),
        modifiers: Modifiers::default(),
    };
    assert!(state.handle_input("kaze-panel", key("2")));
    assert_eq!(
        state
            .annotation_overlay
            .as_ref()
            .expect("overlay")
            .tools
            .tool,
        AnnotationTool::Arrow
    );
    let w_before = state
        .annotation_overlay
        .as_ref()
        .expect("overlay")
        .tools
        .width();
    assert!(state.handle_input("kaze-panel", key("]")));
    assert!(
        state
            .annotation_overlay
            .as_ref()
            .expect("overlay")
            .tools
            .width()
            > w_before
    );
    assert!(state.handle_input("kaze-panel", key("[")));
    assert!(state.handle_input("kaze-panel", key("f")));
    assert_eq!(
        state
            .annotation_overlay
            .as_ref()
            .expect("overlay")
            .tools
            .fill,
        AnnotationFillMode::Semi
    );

    let swatch_hit = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "annotate:color:3")
        .expect("swatch 3")
        .rect;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point {
                x: swatch_hit.x + swatch_hit.width * 0.5,
                y: swatch_hit.y + swatch_hit.height * 0.5,
            },
            button: 0x110,
        },
    ));
    assert_eq!(
        state
            .annotation_overlay
            .as_ref()
            .expect("overlay")
            .tools
            .colors
            .get(&AnnotationTool::Arrow)
            .map(|c| c.0),
        Some([56, 189, 248, 255])
    );

    assert!(state.handle_input("kaze-panel", key("7")));
    assert_eq!(
        state
            .annotation_overlay
            .as_ref()
            .expect("overlay")
            .tools
            .tool,
        AnnotationTool::Text
    );
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point { x: 100.0, y: 100.0 },
            button: 0x110,
        },
    ));
    assert!(state
        .annotation_overlay
        .as_ref()
        .expect("overlay")
        .is_editing_text());
    assert!(!state.handle_input("kaze-panel", key("1")));
    assert!(!state.handle_input("kaze-panel", key("p")));
    assert!(!state.handle_input("kaze-panel", key("f")));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(TextEvent::Commit("1[pf".into())),
    ));
    assert_eq!(
        state
            .annotation_overlay
            .as_ref()
            .expect("overlay")
            .tools
            .tool,
        AnnotationTool::Text
    );
    assert!(state.pin_overlay.is_none());

    assert!(state.handle_input("kaze-panel", key("Escape")));
    assert!(state.panel_manager.active().is_some());
    assert!(!state
        .annotation_overlay
        .as_ref()
        .expect("overlay")
        .has_active_gesture());

    assert!(state.handle_input("kaze-panel", key("Escape")));
    assert!(state.panel_manager.active().is_none());
    assert!(state.annotation_overlay.is_none());
}

#[test]
fn annotation_idle_hover_does_not_dirty_preview_and_pin_handoff_opens_pin() {
    use kaze_ui::input::Modifiers;

    let mut state = make_test_annotation_state(640, 480);
    let panel = state.render_annotation_panel(640, 480);
    state.last_panel_hits = panel.hits;
    assert!(!state.annotation_preview_dirty);

    let _ = state.handle_input("kaze-panel", InputEvent::Move(Point { x: 120.0, y: 120.0 }));
    assert!(!state.annotation_preview_dirty);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "p".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert!(state.panel_manager.active().is_none());
    assert!(state.annotation_overlay.is_none());
    let pin = state.pin_overlay.as_ref().expect("pin overlay opened");
    assert_eq!((pin.orig_w, pin.orig_h), (640, 480));
}

#[test]
fn save_png_atomic_unique_writes_distinct_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let png = [0x89u8, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let p1 =
        save_png_atomic_unique(&png, dir.path(), "screenshot", "-annotated.png").expect("save 1");
    let p2 =
        save_png_atomic_unique(&png, dir.path(), "screenshot", "-annotated.png").expect("save 2");
    assert_ne!(p1, p2);
    assert_eq!(std::fs::read(&p1).expect("read 1"), png);
    assert_eq!(std::fs::read(&p2).expect("read 2"), png);
}

fn make_test_keybinds_state() -> ShellGuiState {
    let mut state = ShellGuiState::new();
    state.open_panel_and_sync(PanelId::Custom("keybinds".into()));
    state.keybinds_items = vec![
        ("Shell".into(), "Super+Space".into(), "Open launcher".into()),
        (
            "Window".into(),
            "Super+Q".into(),
            "Close active window".into(),
        ),
        (
            "Shell".into(),
            "Super+Shift+S".into(),
            "Region screenshot".into(),
        ),
    ];
    state.sync_keybinds_selection();
    let panel = state
        .render_parity_panel(&PanelId::Custom("keybinds".into()), 1920, 1080)
        .expect("keybinds renders");
    state.rendered_panel = Some(PanelId::Custom("keybinds".into()));
    state.last_panel_hits = panel.hits;
    state
}

#[test]
fn keybinds_group_filter_tab_cycle_and_layered_escape() {
    use kaze_ui::input::Modifiers;

    let mut state = make_test_keybinds_state();
    state.click_on_release = false;

    let win_chip = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "kb-group:Window")
        .expect("window chip")
        .rect;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point {
                x: win_chip.x + win_chip.width * 0.5,
                y: win_chip.y + win_chip.height * 0.5,
            },
            button: 0x110,
        },
    ));
    assert_eq!(state.keybinds_group.as_deref(), Some("Window"));
    assert_eq!(state.keybinds_selected, Some(1));

    let tab = InputEvent::KeyPress {
        key: "Tab".into(),
        modifiers: Modifiers::default(),
    };
    let shift_tab = InputEvent::KeyPress {
        key: "Tab".into(),
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    };
    assert!(state.handle_input("kaze-panel", tab.clone()));
    assert_eq!(state.keybinds_group, None);
    assert!(state.handle_input("kaze-panel", tab));
    assert_eq!(state.keybinds_group.as_deref(), Some("Shell"));
    assert!(state.handle_input("kaze-panel", shift_tab));
    assert_eq!(state.keybinds_group, None);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Tab".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.keybinds_group.as_deref(), Some("Shell"));

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(TextEvent::Commit("shot".into())),
    ));
    assert_eq!(state.keybinds_input.value(), "shot");
    assert_eq!(state.keybinds_selected, Some(2));

    let esc = InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Modifiers::default(),
    };
    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.keybinds_input.value().is_empty());
    assert_eq!(state.keybinds_group.as_deref(), Some("Shell"));
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert_eq!(state.keybinds_group, None);
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc));
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn keybinds_row_click_enter_and_ctrl_c_copy_respecting_clipboard_pause() {
    use kaze_ui::input::Modifiers;

    let mut state = make_test_keybinds_state();
    state.click_on_release = false;
    assert_eq!(state.keybinds_selected, Some(0));

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Down".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.keybinds_selected, Some(2));

    state.clipboard_paused = false;
    state.pending_clipboard_ops.clear();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Return".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.keybinds_status, "Copied: Super+Shift+S");
    assert!(matches!(
        state.pending_clipboard_ops.last(),
        Some(PendingClipboardOp::CopyText(txt)) if txt == "Super+Shift+S"
    ));
    assert_eq!(
        state.clipboard.entries.first().map(|e| e.text.as_str()),
        Some("Super+Shift+S")
    );

    let row_hit = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "kb-item:1")
        .expect("kb-item:1 hit")
        .rect;
    state.clipboard_paused = true;
    let hist_len = state.clipboard.entries.len();
    state.pending_clipboard_ops.clear();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point {
                x: row_hit.x + row_hit.width * 0.5,
                y: row_hit.y + row_hit.height * 0.5,
            },
            button: 0x110,
        },
    ));
    assert_eq!(state.keybinds_selected, Some(1));
    assert_eq!(state.keybinds_status, "Copied: Super+Q");
    assert!(matches!(
        state.pending_clipboard_ops.last(),
        Some(PendingClipboardOp::CopyText(txt)) if txt == "Super+Q"
    ));
    assert_eq!(state.clipboard.entries.len(), hist_len);

    state.pending_clipboard_ops.clear();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "c".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    assert!(matches!(
        state.pending_clipboard_ops.last(),
        Some(PendingClipboardOp::CopyText(txt)) if txt == "Super+Q"
    ));
    assert_eq!(state.clipboard.entries.len(), hist_len);
}

#[test]
fn clipboard_delete_confirm_under_filter_removes_exact_filtered_entry() {
    let mut state = ShellGuiState::new();
    state.clipboard.entries = vec![
        ClipboardEntry {
            text: "pinned-top".into(),
            pinned: true,
        },
        ClipboardEntry {
            text: "alpha".into(),
            pinned: false,
        },
        ClipboardEntry {
            text: "beta-match".into(),
            pinned: false,
        },
    ];
    state.clipboard_meta = vec![
        ClipboardItemMeta::default(),
        ClipboardItemMeta::default(),
        ClipboardItemMeta::default(),
    ];
    state.clipboard_query = "beta".to_owned();
    assert_eq!(state.clipboard_indices(), vec![2]);

    state.clipboard_confirm_delete = Some(2);
    assert!(matches!(
        state.parity_clipboard_action("delete-confirm:0"),
        Some(ClipboardAction::Delete(2))
    ));
    let remaining: Vec<&str> = state
        .clipboard
        .entries
        .iter()
        .map(|e| e.text.as_str())
        .collect();
    assert_eq!(remaining, vec!["pinned-top", "alpha"]);
    assert_eq!(state.clipboard_meta.len(), 2);
}

#[test]
fn clipboard_filter_chips_tab_cycle_and_layered_escape() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.clipboard.entries = vec![
        ClipboardEntry {
            text: "pinned note".into(),
            pinned: true,
        },
        ClipboardEntry {
            text: "image-bytes".into(),
            pinned: false,
        },
        ClipboardEntry {
            text: "https://kaze.dev/docs".into(),
            pinned: false,
        },
    ];
    state.clipboard_meta = vec![
        ClipboardItemMeta {
            mime: "text/plain".into(),
            ..ClipboardItemMeta::default()
        },
        ClipboardItemMeta {
            mime: "image/png".into(),
            ..ClipboardItemMeta::default()
        },
        ClipboardItemMeta {
            mime: "text/plain".into(),
            ..ClipboardItemMeta::default()
        },
    ];
    state.open_panel_and_sync(PanelId::Clipboard);
    let panel = state
        .render_parity_panel(&PanelId::Clipboard, 1920, 1080)
        .expect("clipboard renders");
    state.rendered_panel = Some(PanelId::Clipboard);
    state.last_panel_hits = panel.hits;

    assert_eq!(state.clipboard_indices(), vec![0, 1, 2]);
    assert!(state
        .parity_clipboard_action("clip-filter:pinned")
        .is_none());
    assert_eq!(state.clipboard_indices(), vec![0]);
    assert!(state
        .parity_clipboard_action("clip-filter:images")
        .is_none());
    assert_eq!(state.clipboard_indices(), vec![1]);
    assert!(state.parity_clipboard_action("clip-filter:links").is_none());
    assert_eq!(state.clipboard_indices(), vec![2]);

    let tab = InputEvent::KeyPress {
        key: "Tab".into(),
        modifiers: Modifiers::default(),
    };
    let shift_tab = InputEvent::KeyPress {
        key: "Tab".into(),
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    };
    assert!(state.handle_input("kaze-panel", tab.clone()));
    assert_eq!(state.clipboard_filter, extras::ClipboardFilter::All);
    assert!(state.handle_input("kaze-panel", tab));
    assert_eq!(state.clipboard_filter, extras::ClipboardFilter::Pinned);
    assert!(state.handle_input("kaze-panel", shift_tab));
    assert_eq!(state.clipboard_filter, extras::ClipboardFilter::All);

    state.clipboard_filter = extras::ClipboardFilter::Links;
    state.clipboard_query = "kaze".to_owned();
    state.clipboard_confirm_clear = true;

    let esc = InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Modifiers::default(),
    };
    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(!state.clipboard_confirm_clear);
    assert_eq!(state.clipboard_query, "kaze");
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.clipboard_query.is_empty());
    assert_eq!(state.clipboard_filter, extras::ClipboardFilter::Links);
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert_eq!(state.clipboard_filter, extras::ClipboardFilter::All);
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc));
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn clipboard_ctrl_digit_ctrl_p_and_pinned_delete_confirmation() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.clipboard.entries = vec![
        ClipboardEntry {
            text: "first".into(),
            pinned: false,
        },
        ClipboardEntry {
            text: "second".into(),
            pinned: false,
        },
    ];
    state.clipboard_meta = vec![
        ClipboardItemMeta {
            mime: "text/plain".into(),
            metadata: "m1".into(),
            ..ClipboardItemMeta::default()
        },
        ClipboardItemMeta {
            mime: "text/plain".into(),
            metadata: "m2".into(),
            ..ClipboardItemMeta::default()
        },
    ];
    state.open_panel_and_sync(PanelId::Clipboard);
    let panel = state
        .render_parity_panel(&PanelId::Clipboard, 1920, 1080)
        .expect("clipboard renders");
    state.rendered_panel = Some(PanelId::Clipboard);
    state.last_panel_hits = panel.hits;
    state.clipboard.selected = 1;

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "p".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    assert_eq!(state.clipboard.entries[0].text, "second");
    assert!(state.clipboard.entries[0].pinned);
    assert_eq!(state.clipboard_meta[0].metadata, "m2");

    state.clipboard_confirm_delete = None;
    assert!(state.parity_clipboard_action("delete:0").is_none());
    assert_eq!(state.clipboard_confirm_delete, Some(0));
    assert_eq!(state.clipboard.entries.len(), 2);

    state.clipboard_confirm_delete = None;
    state.clipboard.selected = 0;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Delete".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.clipboard_confirm_delete, Some(0));
    assert_eq!(state.clipboard.entries.len(), 2);

    state.pending_clipboard_ops.clear();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "2".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    assert!(matches!(
        state.pending_clipboard_ops.last(),
        Some(PendingClipboardOp::CopyIndex(1) | PendingClipboardOp::CopyIndexAndPaste(1))
    ));
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn wallpaper_favorites_filter_ctrl_f_ctrl_r_and_shuffle_index_mapping() {
    use kaze_ui::input::Modifiers;
    let mut state = ShellGuiState::new();
    state.settings.config.wallpaper.directory = "/tmp/kaze-wp-test-nonexistent".to_owned();
    state.wallpaper_dirs.clear();
    state
        .wallpaper_dirs
        .insert("/tmp/kaze-wp-test-nonexistent/sub".to_owned());
    state.wallpaper_favorites.clear();
    state
        .wallpaper_favorites
        .insert("/tmp/kaze-wp-test-nonexistent/fav1.png".to_owned());
    state
        .wallpaper_favorites
        .insert("/tmp/kaze-wp-test-nonexistent/fav2.png".to_owned());
    state.wallpaper_panel.set_items(vec![
        kaze_shell_panels::wallpaper_panel::WallpaperEntry {
            path: "/tmp/kaze-wp-test-nonexistent/sub".to_owned(),
            name: "sub".to_owned(),
            active: false,
        },
        kaze_shell_panels::wallpaper_panel::WallpaperEntry {
            path: "/tmp/kaze-wp-test-nonexistent/plain.png".to_owned(),
            name: "plain".to_owned(),
            active: false,
        },
        kaze_shell_panels::wallpaper_panel::WallpaperEntry {
            path: "/tmp/kaze-wp-test-nonexistent/fav1.png".to_owned(),
            name: "fav1".to_owned(),
            active: false,
        },
        kaze_shell_panels::wallpaper_panel::WallpaperEntry {
            path: "/tmp/kaze-wp-test-nonexistent/fav2.png".to_owned(),
            name: "fav2".to_owned(),
            active: false,
        },
    ]);
    state
        .panel_manager
        .open(PanelId::Custom("wallpaper".to_owned()));
    assert_eq!(state.wallpaper_filtered_indices(), vec![0, 1, 2, 3]);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "f".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    assert!(state.wallpaper_favorites_only);
    assert_eq!(state.wallpaper_filtered_indices(), vec![2, 3]);

    let _ = state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowRight".into(),
            modifiers: Modifiers::default(),
        },
    );
    assert_eq!(state.wallpaper_panel.selected, 1);
    let _ = state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowRight".into(),
            modifiers: Modifiers::default(),
        },
    );
    assert_eq!(state.wallpaper_panel.selected, 1);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "r".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    let picked = state.wallpaper_path.as_deref().unwrap_or("");
    assert!(
        picked == "/tmp/kaze-wp-test-nonexistent/fav1.png"
            || picked == "/tmp/kaze-wp-test-nonexistent/fav2.png",
        "unexpected shuffle pick: {picked}"
    );
    assert!(state.wallpaper_panel.selected < 2);

    assert!(state.parity_wallpaper_action("favorites-filter").is_none());
    assert!(!state.wallpaper_favorites_only);
    assert_eq!(state.wallpaper_filtered_indices(), vec![0, 1, 2, 3]);
}

#[test]
fn wallpaper_layered_escape_and_keyboard_folder_enter() {
    use kaze_ui::input::Modifiers;
    let mut state = ShellGuiState::new();
    state.settings.config.wallpaper.directory = "/tmp/kaze-wp-test-nonexistent".to_owned();
    state.wallpaper_path = Some("/tmp/kaze-wp-test-nonexistent/current.png".to_owned());
    let folder_path = "/tmp/kaze-wp-test-nonexistent/nature".to_owned();
    state.wallpaper_dirs.clear();
    state.wallpaper_dirs.insert(folder_path.clone());
    state.wallpaper_panel.set_items(vec![
        kaze_shell_panels::wallpaper_panel::WallpaperEntry {
            path: folder_path.clone(),
            name: "nature".to_owned(),
            active: false,
        },
        kaze_shell_panels::wallpaper_panel::WallpaperEntry {
            path: "/tmp/kaze-wp-test-nonexistent/current.png".to_owned(),
            name: "current".to_owned(),
            active: true,
        },
    ]);
    state
        .panel_manager
        .open(PanelId::Custom("wallpaper".to_owned()));
    state.wallpaper_panel.selected = 0;

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Enter".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.wallpaper_subdir, Some(PathBuf::from(&folder_path)));
    assert_eq!(
        state.wallpaper_path.as_deref(),
        Some("/tmp/kaze-wp-test-nonexistent/current.png")
    );

    state.wallpaper_monitor_menu_open = true;
    state.wallpaper_panel.query = "wave".to_owned();
    state.wallpaper_favorites_only = true;

    let esc = InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Modifiers::default(),
    };
    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(!state.wallpaper_monitor_menu_open);
    assert_eq!(state.wallpaper_panel.query, "wave");
    assert!(state.wallpaper_favorites_only);
    assert!(state.wallpaper_subdir.is_some());
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.wallpaper_panel.query.is_empty());
    assert!(state.wallpaper_favorites_only);
    assert!(state.wallpaper_subdir.is_some());
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(!state.wallpaper_favorites_only);
    assert!(state.wallpaper_subdir.is_some());
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.wallpaper_subdir.is_none());
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc));
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn settings_layered_escape_tabs_override_toggle_and_scroll() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    assert!(state.handle_action("settings-open").is_ok());
    let _ = state.render_surface_specs(1920, 1080);

    state.settings_menu_open = true;
    state.settings_text_input = Some(("bar.clock_format".to_owned(), TextInput::new("%H:%M")));
    state.settings_subview = 1;
    state.settings.set_query("bar");
    state.settings_focus = None;

    let esc = InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Modifiers::default(),
    };
    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(!state.settings_menu_open);
    assert!(state.settings_text_input.is_some());

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.settings_text_input.is_none());
    assert_eq!(state.settings_subview, 1);

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert_eq!(state.settings_subview, 0);
    assert_eq!(state.settings.query(), "bar");

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.settings.query().is_empty());
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc));
    assert!(state.panel_manager.active().is_none());

    assert!(state.handle_action("settings-open").is_ok());
    let _ = state.render_surface_specs(1920, 1080);
    let ctrl = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let ctrl_shift = Modifiers {
        control: true,
        shift: true,
        ..Modifiers::default()
    };
    assert_eq!(state.settings_page.map(|(_, p)| p).unwrap_or(0), 0);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Tab".into(),
            modifiers: ctrl,
        },
    ));
    assert_eq!(state.settings_page.map(|(_, p)| p), Some(1));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Tab".into(),
            modifiers: ctrl_shift,
        },
    ));
    assert_eq!(state.settings_page.map(|(_, p)| p), Some(0));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "3".into(),
            modifiers: ctrl,
        },
    ));
    assert_eq!(state.settings_page.map(|(_, p)| p), Some(2));

    assert!(!state.settings_overridden_only);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "o".into(),
            modifiers: ctrl,
        },
    ));
    assert!(state.settings_overridden_only);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "o".into(),
            modifiers: ctrl,
        },
    ));
    assert!(!state.settings_overridden_only);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "1".into(),
            modifiers: ctrl,
        },
    ));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Page_Down".into(),
            modifiers: Modifiers::default(),
        },
    ));
    let scrolled = state.settings_scroll;
    assert!(scrolled >= 0.0);
    if state.settings_content_max_scroll() > 0.0 {
        assert!(scrolled > 0.0);
    }
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Home".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.settings_scroll, 0.0);
}

#[test]
fn settings_export_config_does_not_write_host_home_in_tests() {
    let mut state = ShellGuiState::new();
    state.live_mode = true;
    state.settings_menu_open = true;
    let hit = HitRegion {
        id: "menu:export-config".to_owned(),
        rect: Rect {
            x: 0.0,
            y: 0.0,
            width: 140.0,
            height: 32.0,
        },
    };
    assert!(state.parity_settings_press(hit, Point { x: 10.0, y: 10.0 }));
    assert!(!state.settings_menu_open);
    assert!(state
        .notifications
        .items
        .iter()
        .all(|n| n.data.summary != "Config Exported"));
}

#[test]
fn lockscreen_escape_ctrl_u_clear_and_ctrl_r_reveal() {
    use kaze_shell_session::lockscreen::AuthState;
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.locked = true;
    state.lockscreen.reset_for_lock();
    state.set_password_verifier(|_| Ok(false));

    assert!(state.handle_input(
        "kaze-lockscreen",
        InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("badpass".into())),
    ));
    assert!(!state.lockscreen.password_text().is_empty());
    assert!(!state.lockscreen.password_revealed);

    assert!(state.handle_input(
        "kaze-lockscreen",
        InputEvent::KeyPress {
            key: "r".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    assert!(state.lockscreen.password_revealed);

    assert!(state.handle_input(
        "kaze-lockscreen",
        InputEvent::KeyPress {
            key: "Enter".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert!(state.locked);
    assert_eq!(state.lockscreen.auth_state, AuthState::Failed);

    assert!(state.handle_input(
        "kaze-lockscreen",
        InputEvent::KeyPress {
            key: "Escape".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert!(state.locked);
    assert_eq!(state.lockscreen.auth_state, AuthState::Idle);
    assert!(state.lockscreen.password_text().is_empty());

    assert!(state.handle_input(
        "kaze-lockscreen",
        InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("secret".into())),
    ));
    assert_eq!(state.lockscreen.password_text(), "secret");
    assert!(state.handle_input(
        "kaze-lockscreen",
        InputEvent::KeyPress {
            key: "u".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    assert!(state.locked);
    assert!(state.lockscreen.password_text().is_empty());
}

#[test]
fn region_capture_copy_queues_clipboard_png_without_host_spawn() {
    let mut state = ShellGuiState::new();
    state.live_mode = true;
    state.monitor_w = 100;
    state.monitor_h = 100;
    let pixels = vec![0x44u8; 100 * 100 * 4];
    let frozen = kaze_capture::ScreencopyImage::from_raw(100, 100, pixels);
    assert!(frozen.is_some());
    state.finish_region_outcome(
        kaze_capture::RegionOutcome::Selected(
            kaze_capture::screenshot_geometry::LogicalRect {
                x: 10,
                y: 10,
                width: 24,
                height: 24,
            },
            kaze_capture::ConfirmAction::ForceClipboard,
        ),
        frozen,
    );
    assert!(matches!(
        state.pending_clipboard_ops.last(),
        Some(PendingClipboardOp::CopyImagePng(bytes)) if !bytes.is_empty()
    ));
    assert!(state
        .notifications
        .items
        .iter()
        .any(|n| n.data.summary == "Screenshot copied"));
}

#[test]
fn overview_search_clear_layered_escape_and_ctrl_digit_jump() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.workspaces = vec![
        Workspace {
            id: 1,
            name: "1: Code".to_owned(),
            active: true,
        },
        Workspace {
            id: 2,
            name: "2: Web".to_owned(),
            active: false,
        },
    ];
    state.running_windows = vec![
        LiveWindow {
            id: "w1".to_owned(),
            app_id: "foot".to_owned(),
            title: "Terminal".to_owned(),
            workspace: "1".to_owned(),
            focused: true,
        },
        LiveWindow {
            id: "w2".to_owned(),
            app_id: "firefox".to_owned(),
            title: "Browser".to_owned(),
            workspace: "2".to_owned(),
            focused: false,
        },
    ];
    state.open_panel_and_sync(PanelId::Overview);
    let _ = state.render_surface_specs(1920, 1080);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("Web".into())),
    ));
    assert_eq!(state.overview_capture.query(), "Web");
    let _ = state.render_surface_specs(1920, 1080);
    let clear_rect = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "overview-search/clear")
        .map(|h| h.rect)
        .expect("overview-search/clear hit");
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point {
                x: clear_rect.x + clear_rect.width * 0.5,
                y: clear_rect.y + clear_rect.height * 0.5,
            },
            button: 1,
        },
    ));
    assert!(state.overview_capture.query().is_empty());
    assert_eq!(state.panel_manager.active(), Some(&PanelId::Overview));

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("Code".into())),
    ));
    assert_eq!(state.overview_capture.query(), "Code");
    let esc = InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Modifiers::default(),
    };
    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.overview_capture.query().is_empty());
    assert_eq!(state.panel_manager.active(), Some(&PanelId::Overview));

    assert!(state.handle_input("kaze-panel", esc));
    assert!(state.panel_manager.active().is_none());

    state.open_panel_and_sync(PanelId::Overview);
    let _ = state.render_surface_specs(1920, 1080);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "2".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    assert_eq!(state.active_workspace, 2);
    assert_eq!(state.pending_workspace_switch.as_deref(), Some("2"));
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn overview_window_close_via_button_middle_click_and_ctrl_w() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.workspaces = vec![Workspace {
        id: 1,
        name: "1: Code".to_owned(),
        active: true,
    }];
    state.running_windows = vec![
        LiveWindow {
            id: "win-alpha".to_owned(),
            app_id: "foot".to_owned(),
            title: "Alpha".to_owned(),
            workspace: "1".to_owned(),
            focused: true,
        },
        LiveWindow {
            id: "win-beta".to_owned(),
            app_id: "foot".to_owned(),
            title: "Beta".to_owned(),
            workspace: "1".to_owned(),
            focused: false,
        },
    ];
    state.open_panel_and_sync(PanelId::Overview);
    state.overview.selected = 0;
    state.overview_capture.focused_window = Some(0);
    let _ = state.render_surface_specs(1920, 1080);

    let close_rect = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "overview-win-close:win-alpha")
        .map(|h| h.rect)
        .expect("overview-win-close hit");
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point {
                x: close_rect.x + close_rect.width * 0.5,
                y: close_rect.y + close_rect.height * 0.5,
            },
            button: 1,
        },
    ));
    assert_eq!(state.pending_close_window.as_deref(), Some("win-alpha"));
    assert_eq!(state.panel_manager.active(), Some(&PanelId::Overview));

    state.pending_close_window = None;
    let win_rect = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "overview-win:win-beta")
        .map(|h| h.rect)
        .expect("overview-win hit");
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point {
                x: win_rect.x + win_rect.width * 0.5,
                y: win_rect.y + win_rect.height * 0.5,
            },
            button: 2,
        },
    ));
    assert_eq!(state.pending_close_window.as_deref(), Some("win-beta"));
    assert_eq!(state.panel_manager.active(), Some(&PanelId::Overview));

    state.pending_close_window = None;
    state.overview_capture.focused_window = Some(0);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "w".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    assert_eq!(state.pending_close_window.as_deref(), Some("win-alpha"));
    assert_eq!(state.panel_manager.active(), Some(&PanelId::Overview));
}

#[test]
fn theme_hub_filter_keyboard_nav_enter_apply_and_layered_escape() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.live_mode = true;
    assert!(state.handle_action("panel-open theme-hub styles").is_ok());
    let _ = state.render_surface_specs(1920, 1080);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("rail".into())),
    ));
    assert_eq!(state.theme_hub_input.value(), "rail");
    assert_eq!(state.theme_hub_filtered_count(), 2);
    assert_eq!(state.theme_hub_selected, Some(0));

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowRight".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.theme_hub_selected, Some(1));

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Enter".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.theme_hub_active_style, "floating-rail");

    let esc = InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Modifiers::default(),
    };
    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.theme_hub_input.value().is_empty());
    assert!(matches!(
        state.panel_manager.active(),
        Some(PanelId::Custom(name)) if name == "theme-hub"
    ));

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Tab".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.theme_hub_tab, extras::ThemeHubTab::Palettes);
    assert!(!state.theme_hub_palettes.is_empty());

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("Ayu".into())),
    ));
    assert_eq!(state.theme_hub_filtered_count(), 1);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Enter".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.settings.config.theme.builtin_palette, "Ayu");

    let before_mode = state.settings.config.theme.mode;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "d".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    assert_ne!(state.settings.config.theme.mode, before_mode);

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.theme_hub_input.value().is_empty());
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc));
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn switcher_scope_toggle_digit_jump_close_pruning_and_five_col_grid_nav() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.settings.config.shell.window_switcher.style =
        kaze_config::config_types::WindowSwitcherStyle::Grid;
    state.active_workspace = 1;
    state.workspaces = vec![
        Workspace {
            id: 1,
            name: "1".to_owned(),
            active: true,
        },
        Workspace {
            id: 2,
            name: "2".to_owned(),
            active: false,
        },
    ];
    state.running_windows = (1..=7)
        .map(|i| LiveWindow {
            id: format!("w{i}"),
            app_id: "foot".to_owned(),
            title: format!("Win {i}"),
            workspace: if i <= 2 { "1" } else { "2" }.to_owned(),
            focused: i == 1,
        })
        .collect();
    state.open_panel_and_sync(PanelId::Switcher);
    assert_eq!(state.switcher.windows.len(), 7);
    state.switcher.selected = 0;

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowDown".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.switcher.selected, 5);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "s".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.switcher_scope, "workspace");
    assert_eq!(state.switcher.windows.len(), 2);

    let _ = state.render_surface_specs(1920, 1080);
    let scope_rect = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "scope")
        .map(|h| h.rect)
        .expect("scope hit");
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point {
                x: scope_rect.x + scope_rect.width * 0.5,
                y: scope_rect.y + scope_rect.height * 0.5,
            },
            button: 1,
        },
    ));
    assert_eq!(state.switcher_scope, "all");
    assert_eq!(state.switcher.windows.len(), 7);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "3".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.pending_focus_window.as_deref(), Some("w3"));
    assert!(state.panel_manager.active().is_none());

    state.open_panel_and_sync(PanelId::Switcher);
    state.switcher_scope = "workspace".to_owned();
    state.rebuild_switcher_windows();
    assert_eq!(state.switcher.windows.len(), 2);
    state.switcher.selected = 0;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Delete".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.pending_close_window.as_deref(), Some("w1"));
    assert_eq!(state.switcher.windows.len(), 1);
    assert_eq!(state.panel_manager.active(), Some(&PanelId::Switcher));

    let _ = state.render_surface_specs(1920, 1080);
    let win_rect = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "window:0")
        .map(|h| h.rect)
        .expect("window:0 hit");
    state.pending_close_window = None;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point {
                x: win_rect.x + win_rect.width * 0.5,
                y: win_rect.y + win_rect.height * 0.5,
            },
            button: 2,
        },
    ));
    assert_eq!(state.pending_close_window.as_deref(), Some("w2"));
    assert!(state.switcher.windows.is_empty());
    assert!(state.panel_manager.active().is_none());

    state.open_panel_and_sync(PanelId::Switcher);
    state.switcher_scope = "workspace".to_owned();
    state.rebuild_switcher_windows();
    state.switcher.selected = 0;
    state.pending_close_window = None;
    state.pending_focus_window = None;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "w".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    assert_eq!(state.pending_close_window.as_deref(), Some("w1"));
    assert_eq!(state.panel_manager.active(), Some(&PanelId::Switcher));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyRelease {
            key: "Control_L".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.panel_manager.active(), Some(&PanelId::Switcher));
    assert!(state.pending_focus_window.is_none());

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyRelease {
            key: "Alt_L".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.pending_focus_window.as_deref(), Some("w2"));
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn calendar_keyboard_shortcuts_agenda_scroll_reset_and_event_link_copy() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.calendar.year = 2026;
    state.calendar.month = 6;
    state.calendar.selected_day = 15;
    state.calendar.events = vec![kaze_calendar::calendar_types::CalendarEvent {
        id: "ev-1".to_owned(),
        title: "Architecture Sync".to_owned(),
        location: "Meet".to_owned(),
        url: "https://meet.example.com/kaze".to_owned(),
        start: 1_781_520_000,
        end: 1_781_523_600,
        ..Default::default()
    }];
    state.open_panel_and_sync(PanelId::Calendar);
    state.calendar.year = 2026;
    state.calendar.month = 6;
    state.calendar.selected_day = 15;
    state.calendar_agenda_scroll = 120.0;

    let _ = state.render_surface_specs(1920, 1080);
    let link_rect = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "event-link:0")
        .map(|h| h.rect)
        .expect("event-link:0 hit");
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point {
                x: link_rect.x + link_rect.width * 0.5,
                y: link_rect.y + link_rect.height * 0.5,
            },
            button: 1,
        },
    ));
    assert!(matches!(
        state.pending_clipboard_ops.last(),
        Some(PendingClipboardOp::CopyText(u)) if u == "https://meet.example.com/kaze"
    ));

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "]".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!((state.calendar.year, state.calendar.month), (2026, 7));
    assert_eq!(state.calendar_agenda_scroll, 0.0);

    state.calendar_agenda_scroll = 80.0;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "[".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!((state.calendar.year, state.calendar.month), (2026, 6));
    assert_eq!(state.calendar_agenda_scroll, 0.0);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Page_Down".into(),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        },
    ));
    assert_eq!((state.calendar.year, state.calendar.month), (2027, 6));

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Page_Up".into(),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        },
    ));
    assert_eq!((state.calendar.year, state.calendar.month), (2026, 6));

    let (ty, tm, td) = current_local_ymd();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "t".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(
        (
            state.calendar.year,
            state.calendar.month,
            state.calendar.selected_day
        ),
        (ty, tm, td)
    );
}

#[test]
fn control_center_five_layer_escape_order_and_cleanup() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.open_panel_and_sync(PanelId::ControlCenter);
    let _ = state.render_surface_specs(1920, 1080);

    state.cc_reply_state = Some((42, TextInput::new("hi"), "inline-reply".to_owned()));
    state.cc_network_prompt = Some(CcNetworkPrompt {
        id: "net-1".to_owned(),
        title: "Office".to_owned(),
        subtitle: String::new(),
        ap_path: None,
        is_enterprise: false,
        username: TextInput::new(""),
        password: TextInput::new(""),
        revealed: false,
        error: String::new(),
        focus_identity: false,
    });
    state.cc_bluetooth_pairing = Some(CcBluetoothPairing {
        id: "bt-1".to_owned(),
        device_name: "Headset".to_owned(),
        kind: 1,
        pin: "123456".to_owned(),
        input: TextInput::new(""),
    });
    state.cc_audio_menu = Some(CcAudioMenu::Output);
    state.cc_keyboard_focused_hit = Some("slider:volume".to_owned());

    let esc = InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Modifiers::default(),
    };

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.cc_reply_state.is_none());
    assert!(state.cc_network_prompt.is_some());
    assert_eq!(state.panel_manager.active(), Some(&PanelId::ControlCenter));

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.cc_network_prompt.is_none());
    assert!(state.cc_bluetooth_pairing.is_some());
    assert!(state.pending_media_net.iter().any(|c| matches!(
        c,
        LiveMediaNetCommand::RespondNetworkSecret { id, password: None, .. } if id == "net-1"
    )));

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.cc_bluetooth_pairing.is_none());
    assert!(state.cc_audio_menu.is_some());
    assert!(state.pending_media_net.iter().any(|c| matches!(
        c,
        LiveMediaNetCommand::RespondBluetoothPairing { id, accepted: false, .. } if id == "bt-1"
    )));

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.cc_audio_menu.is_none());
    assert!(state.cc_keyboard_focused_hit.is_some());

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.cc_keyboard_focused_hit.is_none());
    assert_eq!(state.panel_manager.active(), Some(&PanelId::ControlCenter));

    assert!(state.handle_input("kaze-panel", esc));
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn control_center_keyboard_tabs_shift_page_scroll_sliders_mute_and_dirty_flags() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.audio_volume = 50;
    state.control_center.mic_volume = 0.4;
    state.brightness_percent = Some(60);
    state.monitor_displays = vec![BrightnessDisplay {
        id: "DP-1".to_owned(),
        label: "DP-1".to_owned(),
        brightness: 0.5,
        controllable: true,
        physical_size: (1920, 1080),
        logical_size: (1920, 1080),
        scale: 1,
    }];
    state.open_panel_and_sync(PanelId::ControlCenter);
    let _ = state.render_surface_specs(1920, 1080);

    let tabs = state.control_center_visible_tabs();
    assert!(tabs.len() >= 2);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "2".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    assert_eq!(state.control_center.active_tab, tabs[1]);

    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    state.cc_scroll = 0.0;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Page_Down".into(),
            modifiers: shift,
        },
    ));
    assert_eq!(state.control_center.active_tab, tabs[1]);
    assert!(state.cc_scroll > 0.0);

    let scrolled_down = state.cc_scroll;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Page_Up".into(),
            modifiers: shift,
        },
    ));
    assert_eq!(state.control_center.active_tab, tabs[1]);
    assert!(state.cc_scroll < scrolled_down);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "End".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.cc_scroll, 2000.0);

    state.cc_keyboard_focused_hit = Some("slider:volume".to_owned());
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowRight".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.audio_volume, 55);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowRight".into(),
            modifiers: shift,
        },
    ));
    assert_eq!(state.audio_volume, 56);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowLeft".into(),
            modifiers: shift,
        },
    ));
    assert_eq!(state.audio_volume, 55);

    let muted_before = state.audio_muted;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "m".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_ne!(state.audio_muted, muted_before);

    state.cc_keyboard_focused_hit = Some("slider:mic".to_owned());
    let mic_muted_before = state.control_center.mic_muted;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "m".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_ne!(state.control_center.mic_muted, mic_muted_before);

    state.cc_keyboard_focused_hit = Some("slider:brightness".to_owned());
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowRight".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.brightness_percent, Some(65));

    state.cc_keyboard_focused_hit = Some("slider:monitor:0".to_owned());
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowRight".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert!((state.monitor_displays[0].brightness - 0.55).abs() < 0.01);

    state.control_center.active_tab = ControlCenterTab::Home;
    let _ = state.render_surface_specs(1920, 1080);
    if let Some(vol_rect) = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "slider:volume")
        .map(|h| h.rect)
    {
        state.dirty_surfaces.clear();
        assert!(state.handle_input(
            "kaze-panel",
            InputEvent::Scroll {
                position: Point {
                    x: vol_rect.x + vol_rect.width * 0.5,
                    y: vol_rect.y + vol_rect.height * 0.5,
                },
                dx: 0.0,
                dy: -1.0,
            },
        ));
        assert!(state.dirty_surfaces.contains("kaze-panel"));
    }
}

#[test]
fn vm_hub_four_layer_escape_unwinds_before_closing() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.panel_manager.open(PanelId::Custom("vm".to_owned()));
    state.vm_hub_armed_snap_delete = Some("snap1".to_owned());
    state.vm_hub_armed_delete = Some("dev".to_owned());
    state.vm_hub_snaps_vm = Some("dev".to_owned());
    state.vm_hub_tab = extras::VmHubTab::Create;
    state.vm_hub_name_input.set_value("arch-lab");

    let esc = InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Modifiers::default(),
    };
    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.vm_hub_armed_snap_delete.is_none());
    assert!(state.vm_hub_armed_delete.is_some());
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.vm_hub_armed_delete.is_none());
    assert!(state.vm_hub_snaps_vm.is_some());
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.vm_hub_snaps_vm.is_none());
    assert_eq!(state.vm_hub_name_input.value(), "arch-lab");
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.vm_hub_name_input.value().is_empty());
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input("kaze-panel", esc));
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn color_picker_apply_and_shortcuts_keep_clipboard_meta_aligned() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.clipboard.entries.push(ClipboardEntry {
        text: "existing-img".to_owned(),
        pinned: false,
    });
    state.clipboard_meta.push(ClipboardItemMeta {
        mime: "image/png".to_owned(),
        metadata: "42 bytes".to_owned(),
        image_bytes: Some(Arc::from(vec![1u8, 2, 3, 4])),
    });
    state
        .panel_manager
        .open(PanelId::Custom("color-picker".to_owned()));
    state.color_picker_state.focused_field = None;

    let ctrl = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "c".into(),
            modifiers: ctrl,
        },
    ));
    assert_eq!(state.clipboard.entries.len(), 2);
    assert_eq!(state.clipboard_meta.len(), 2);
    assert_eq!(state.clipboard_meta[0].mime, "text/plain");
    assert_eq!(state.clipboard_meta[1].mime, "image/png");
    assert!(state.clipboard_meta[1].image_bytes.is_some());
    assert!(state
        .notifications
        .items
        .iter()
        .any(|n| n.data.summary == "Color copied"));
    assert!(state.panel_manager.active().is_some());

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "e".into(),
            modifiers: ctrl,
        },
    ));
    assert!(state.pending_eyedropper_capture);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Return".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.clipboard.entries.len(), state.clipboard_meta.len());
    assert_eq!(
        state.clipboard_meta.last().map(|m| m.mime.as_str()),
        Some("image/png")
    );
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn setup_wizard_escape_session_home_end_and_polkit_keyboard_polish() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state
        .panel_manager
        .open(PanelId::Custom("setup-wizard".to_owned()));
    state.setup_file_dialog_open = true;
    let esc = InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Modifiers::default(),
    };
    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(!state.setup_file_dialog_open);
    assert!(state.panel_manager.active().is_some());
    assert!(state.handle_input("kaze-panel", esc));
    assert!(state.panel_manager.active().is_none());

    state
        .panel_manager
        .open(PanelId::Custom("session".to_owned()));
    state.dirty_surfaces.clear();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "End".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert!(state.session_selected_idx > 0);
    assert!(state.dirty_surfaces.contains("kaze-panel"));
    state.dirty_surfaces.clear();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Home".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.session_selected_idx, 0);
    assert!(state.dirty_surfaces.contains("kaze-panel"));

    state
        .panel_manager
        .open(PanelId::Custom("polkit".to_owned()));
    state.polkit.identities = vec!["alice".to_owned(), "root".to_owned()];
    state.polkit.select_identity(0);
    state.polkit.set_password("secret");
    state.polkit.error_message = "Wrong password".to_owned();
    state.dirty_surfaces.clear();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "u".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
    ));
    assert!(state.polkit.password_mask().is_empty());
    assert!(state.polkit.error_message.is_empty());
    assert!(state.dirty_surfaces.contains("kaze-panel"));

    state.dirty_surfaces.clear();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Tab".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.polkit.selected_identity(), Some("root"));
    assert!(state.dirty_surfaces.contains("kaze-panel"));
}

#[test]
fn tray_drawer_hide_passive_activates_exact_item() {
    use kaze_config::widget_setting_value::WidgetSettingValue;

    let mut state = ShellGuiState::new();
    let make_tray = |id: &str, title: &str| LiveTrayItem {
        id: id.to_owned(),
        title: title.to_owned(),
        icon_name: "application-x-executable".to_owned(),
        icon_theme_path: String::new(),
        attention: false,
        icon_rgba: None,
        attention_icon_rgba: None,
        overlay_icon_rgba: None,
        tooltip: String::new(),
        has_menu: false,
        item_is_menu: false,
    };
    state.tray_meta = vec![
        make_tray("passive-app", "Passive App"),
        make_tray("real-app", "Real App"),
    ];
    let mut tray_cfg = kaze_config::config_types::WidgetConfig::default();
    tray_cfg
        .settings
        .insert("hide_passive".into(), WidgetSettingValue::Bool(true));
    tray_cfg.settings.insert(
        "passive".into(),
        WidgetSettingValue::Strings(vec!["passive-app".into()]),
    );
    state
        .settings
        .config
        .widgets
        .insert("tray".to_owned(), tray_cfg);

    let bar_cfg = state.settings.config.bars[0].clone();
    state.apply_bar_event_for(
        &bar_cfg,
        None,
        BarEvent::TrayActivate("__tray_drawer__".to_owned()),
        Some(Rect {
            x: 0.0,
            y: 10.0,
            width: 32.0,
            height: 24.0,
        }),
    );
    let active_menu = state.active_tray_menu.clone().expect("tray drawer open");
    assert_eq!(active_menu.view.items.len(), 1);
    state.dispatch_tray_menu_item(&active_menu, 1);
    assert!(matches!(
        state.pending_tray_commands.last(),
        Some(LiveTrayCommand::Activate { id, .. }) if id == "real-app"
    ));
}

#[test]
fn dock_close_all_windows_queues_every_matching_window_including_wm_class() {
    use kaze_shell_bar::dock::{DockContextMenuEntry, DockMenuEntryId};

    let mut state = ShellGuiState::new();
    state.desktop_entries = vec![DesktopEntry {
        id: "org.mozilla.firefox".to_owned(),
        name: "Firefox".to_owned(),
        exec: "firefox".to_owned(),
        icon: "firefox".to_owned(),
        startup_wm_class: "firefox-nightly".to_owned(),
        path: std::path::PathBuf::from("/usr/share/applications/firefox.desktop"),
        ..DesktopEntry::default()
    }];
    let mk_win = |id: &str, app_id: &str, title: &str| LiveWindow {
        id: id.to_owned(),
        title: title.to_owned(),
        app_id: app_id.to_owned(),
        workspace: "1".to_owned(),
        focused: false,
    };
    state.running_windows = vec![
        mk_win("w1", "org.mozilla.firefox", "Tab 1"),
        mk_win("w2", "firefox-nightly", "Tab 2"),
        mk_win("w3", "foot", "Shell"),
        mk_win("w4", "firefox", "Tab 3"),
    ];
    state.dock_context_menu = Some((
        "org.mozilla.firefox".to_owned(),
        vec![DockContextMenuEntry {
            id: DockMenuEntryId::CloseAllWindows,
            label: "Close All Windows".to_owned(),
            icon: None,
            enabled: true,
        }],
    ));
    let active_menu = ActiveTrayMenu {
        item_id: "__dock_menu__:org.mozilla.firefox".to_owned(),
        menu_path: String::new(),
        anchor_x: 100,
        anchor_y: 100,
        local_anchor_rect: None,
        output: None,
        serial: None,
        from_dock: true,
        view: TrayMenuView { items: Vec::new() },
    };
    state.dispatch_tray_menu_item(&active_menu, 1);
    assert_eq!(state.pending_close_windows, vec!["w1", "w2", "w4"]);
}

#[test]
fn tray_menu_keyboard_navigation_submenus_home_end_and_layered_escape() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    let sub_children = vec![
        TrayMenuItem::Separator,
        TrayMenuItem::Entry {
            id: 20,
            label: "Disabled Child".to_owned(),
            enabled: false,
            checked: None,
            children: Vec::new(),
        },
        TrayMenuItem::Entry {
            id: 21,
            label: "Child First Enabled".to_owned(),
            enabled: true,
            checked: None,
            children: Vec::new(),
        },
        TrayMenuItem::Entry {
            id: 22,
            label: "Child Second Enabled".to_owned(),
            enabled: true,
            checked: None,
            children: Vec::new(),
        },
    ];
    state.active_tray_menu = Some(ActiveTrayMenu {
        item_id: "__screenshot__".to_owned(),
        menu_path: String::new(),
        anchor_x: 50,
        anchor_y: 50,
        local_anchor_rect: None,
        output: None,
        serial: None,
        from_dock: false,
        view: TrayMenuView {
            items: vec![
                TrayMenuItem::Separator,
                TrayMenuItem::Entry {
                    id: 1,
                    label: "Region".to_owned(),
                    enabled: true,
                    checked: None,
                    children: Vec::new(),
                },
                TrayMenuItem::Entry {
                    id: 99,
                    label: "Disabled".to_owned(),
                    enabled: false,
                    checked: None,
                    children: Vec::new(),
                },
                TrayMenuItem::Entry {
                    id: 2,
                    label: "Submenu".to_owned(),
                    enabled: true,
                    checked: None,
                    children: sub_children,
                },
                TrayMenuItem::Entry {
                    id: 3,
                    label: "Window".to_owned(),
                    enabled: true,
                    checked: None,
                    children: Vec::new(),
                },
            ],
        },
    });

    let press = |k: &str| InputEvent::KeyPress {
        key: k.to_owned(),
        modifiers: Modifiers::default(),
    };

    assert!(!state.handle_input("kaze-tray-menu", press("ArrowLeft")));
    assert!(state.active_tray_menu.is_some());

    assert!(state.handle_input("kaze-tray-menu", press("ArrowDown")));
    assert_eq!(state.tray_menu_hovered, Some(0));

    assert!(state.handle_input("kaze-tray-menu", press("End")));
    assert_eq!(state.tray_menu_hovered, Some(3));

    assert!(state.handle_input("kaze-tray-menu", press("Home")));
    assert_eq!(state.tray_menu_hovered, Some(0));

    assert!(state.handle_input("kaze-tray-menu", press("ArrowDown")));
    assert_eq!(state.tray_menu_hovered, Some(2));

    assert!(state.handle_input("kaze-tray-menu", press("ArrowRight")));
    assert_eq!(state.tray_submenu_path, vec![2]);
    assert_eq!(state.tray_submenu_hovered, vec![Some(1)]);

    assert!(state.handle_input("kaze-tray-menu", press("ArrowDown")));
    assert_eq!(state.tray_submenu_hovered, vec![Some(2)]);

    assert!(state.handle_input("kaze-tray-menu", press("ArrowLeft")));
    assert!(state.tray_submenu_path.is_empty());
    assert!(state.active_tray_menu.is_some());

    assert!(state.handle_input("kaze-tray-menu", press("space")));
    assert_eq!(state.tray_submenu_path, vec![2]);
    assert_eq!(state.tray_submenu_hovered, vec![Some(1)]);

    assert!(state.handle_input("kaze-tray-menu", press("Escape")));
    assert!(state.tray_submenu_path.is_empty());
    assert!(state.active_tray_menu.is_some());

    assert!(state.handle_input("kaze-tray-menu", press("Home")));
    assert_eq!(state.tray_menu_hovered, Some(0));
    assert!(state.handle_input("kaze-tray-menu", press("Return")));
    assert!(state.active_tray_menu.is_none());
    assert_eq!(state.pending_screenshot.as_deref(), Some("region"));
}

#[test]
fn actions_mark_exact_bar_dock_and_panel_dirty_flags() {
    let mut state = ShellGuiState::new();

    state.dirty_surfaces.clear();
    assert!(state.handle_action("dock-toggle").is_ok());
    assert!(state.dirty_surfaces.contains("kaze-dock"));

    state.dirty_surfaces.clear();
    assert!(state.handle_action("dock-hide").is_ok());
    assert!(state.dirty_surfaces.contains("kaze-dock"));

    state.dirty_surfaces.clear();
    assert!(state.handle_action("dock-show").is_ok());
    assert!(state.dirty_surfaces.contains("kaze-dock"));

    state.dirty_surfaces.clear();
    assert!(state.handle_action("bar-layer-set overlay").is_ok());
    assert!(state.dirty_surfaces.contains("kaze-bar"));

    state.dirty_surfaces.clear();
    assert!(state.handle_action("bar-auto-hide-set smart").is_ok());
    assert!(state.dirty_surfaces.contains("kaze-bar"));

    state.dirty_surfaces.clear();
    assert!(state.handle_action("bar-reserve-toggle").is_ok());
    assert!(state.dirty_surfaces.contains("kaze-bar"));

    state.panel_manager.open(PanelId::Launcher);
    state.dirty_surfaces.clear();
    assert!(state.handle_action("panel-close").is_ok());
    assert!(state.panel_manager.active().is_none());
    assert!(state.dirty_surfaces.contains("kaze-panel"));
}

#[test]
fn panel_close_cleanup_cancels_dbus_prompts_countdowns_annotations_and_dialogs() {
    use kaze_capture::annotation_document::AnnotationRect;
    use kaze_capture::annotation_overlay::{AnnotationMode, AnnotationOverlay};

    let seed_dirty_state = |state: &mut ShellGuiState| {
        state.panel_manager.open(PanelId::ControlCenter);
        state.cc_network_prompt = Some(CcNetworkPrompt {
            id: "net-cleanup".to_owned(),
            title: "Corp".to_owned(),
            subtitle: String::new(),
            ap_path: None,
            is_enterprise: false,
            username: TextInput::new(""),
            password: TextInput::new("pw"),
            revealed: false,
            error: String::new(),
            focus_identity: false,
        });
        state.cc_bluetooth_pairing = Some(CcBluetoothPairing {
            id: "bt-cleanup".to_owned(),
            device_name: "Buds".to_owned(),
            kind: 1,
            pin: "654321".to_owned(),
            input: TextInput::new(""),
        });
        state.session_countdown = Some((0, Instant::now(), 5.0));
        state.session_menu.pending_confirm = Some(SessionAction::Reboot);
        state.polkit_cookie = Some("cookie-cleanup".to_owned());
        state.setup_file_dialog_open = true;
        state.annotation_overlay = Some(AnnotationOverlay::new(
            AnnotationMode::Frozen,
            (16.0, 16.0),
            None,
            AnnotationRect {
                x: 0.0,
                y: 0.0,
                width: 16.0,
                height: 16.0,
            },
        ));
        state.pending_media_net.clear();
    };

    let assert_cleaned = |state: &ShellGuiState| {
        assert!(state.panel_manager.active().is_none());
        assert!(state.cc_network_prompt.is_none());
        assert!(state.cc_bluetooth_pairing.is_none());
        assert!(state.session_countdown.is_none());
        assert!(!state.session_menu.confirming());
        assert!(state.polkit_cookie.is_none());
        assert!(!state.setup_file_dialog_open);
        assert!(state.annotation_overlay.is_none());
        assert!(state.pending_media_net.iter().any(|c| matches!(
            c,
            LiveMediaNetCommand::RespondNetworkSecret { id, password: None, .. } if id == "net-cleanup"
        )));
        assert!(state.pending_media_net.iter().any(|c| matches!(
            c,
            LiveMediaNetCommand::RespondBluetoothPairing { id, accepted: false, .. } if id == "bt-cleanup"
        )));
        assert!(state.pending_media_net.iter().any(|c| matches!(
            c,
            LiveMediaNetCommand::CancelPolkit { cookie } if cookie == "cookie-cleanup"
        )));
    };

    let mut state = ShellGuiState::new();
    seed_dirty_state(&mut state);
    assert!(state.handle_input(
        "kaze-panel-shield",
        InputEvent::Press {
            position: Point { x: 10.0, y: 10.0 },
            button: 1,
        },
    ));
    assert_cleaned(&state);

    seed_dirty_state(&mut state);
    assert!(state.handle_action("panel-close").is_ok());
    assert_cleaned(&state);
}

#[test]
fn wallpaper_scrollbar_clamps_to_favorites_only_visible_indices() {
    let mut state = ShellGuiState::new();
    state
        .panel_manager
        .open(PanelId::Custom("wallpaper".to_owned()));
    state.wallpaper_panel.items = (0..16)
        .map(|i| kaze_shell_panels::wallpaper_panel::WallpaperEntry {
            path: format!("/tmp/kaze-wp-scroll/{i}.png"),
            name: format!("{i}.png"),
            active: i == 0,
        })
        .collect();
    state.wallpaper_favorites = [
        "/tmp/kaze-wp-scroll/0.png".to_owned(),
        "/tmp/kaze-wp-scroll/1.png".to_owned(),
    ]
    .into_iter()
    .collect();

    let track = Rect {
        x: 800.0,
        y: 80.0,
        width: 8.0,
        height: 400.0,
    };

    state.wallpaper_favorites_only = false;
    let (_, extent_all, _) = state
        .scrollbar_params_for("scrollbar", track)
        .expect("wallpaper scrollbar all");
    assert!((extent_all - (400.0 + 3.0 * 120.0)).abs() < 0.5);
    assert!(state.apply_scrollbar_offset("scrollbar", 0.0, 360.0));
    assert_eq!(state.wallpaper_panel.scroll_offset, 3);

    state.wallpaper_favorites_only = true;
    let (_, extent_fav, _) = state
        .scrollbar_params_for("scrollbar", track)
        .expect("wallpaper scrollbar favorites");
    assert!((extent_fav - 400.0).abs() < 0.5);
    assert!(state.apply_scrollbar_offset("scrollbar", 0.0, 360.0));
    assert_eq!(state.wallpaper_panel.scroll_offset, 0);
}

#[test]
fn control_center_app_stream_and_media_seek_sliders_support_keyboard_and_scroll() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.panel_manager.open(PanelId::ControlCenter);
    state.rendered_panel = Some(PanelId::ControlCenter);
    state.control_center.active_tab = ControlCenterTab::Audio;
    state.settings.config.audio.enable_overdrive = false;
    state.audio_streams = vec![LiveAudioStream {
        id: 77,
        title: "Firefox".to_owned(),
        volume: 0.50,
        muted: false,
    }];
    state.media_length_us = 120_000_000;
    state.media_position_us = 30_000_000;

    state.cc_keyboard_focused_hit = Some("slider:app:77".to_owned());
    state.pending_audio_ops.clear();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowRight".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert!((state.audio_streams[0].volume - 0.55).abs() < 0.005);
    assert!(matches!(
        state.pending_audio_ops.last(),
        Some(PendingAudioOp::StreamVolume(77, v)) if (*v - 0.55).abs() < 0.005
    ));

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowLeft".into(),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        },
    ));
    assert!((state.audio_streams[0].volume - 0.54).abs() < 0.005);

    state.cc_keyboard_focused_hit = Some("slider:media-seek".to_owned());
    state.pending_media_net.clear();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowRight".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert_eq!(state.media_position_us, 35_000_000);
    assert!(matches!(
        state.pending_media_net.last(),
        Some(LiveMediaNetCommand::MediaSetPositionUs(35_000_000))
    ));

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowLeft".into(),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        },
    ));
    assert_eq!(state.media_position_us, 34_000_000);

    state.rendered_panel = Some(PanelId::ControlCenter);
    state.last_panel_hits = vec![
        HitRegion {
            id: "slider:app:77".to_owned(),
            rect: Rect {
                x: 20.0,
                y: 20.0,
                width: 200.0,
                height: 24.0,
            },
        },
        HitRegion {
            id: "slider:media-seek".to_owned(),
            rect: Rect {
                x: 20.0,
                y: 60.0,
                width: 200.0,
                height: 24.0,
            },
        },
    ];
    state.dirty_surfaces.clear();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Scroll {
            position: Point { x: 80.0, y: 30.0 },
            dx: 0.0,
            dy: -1.0,
        },
    ));
    assert!((state.audio_streams[0].volume - 0.59).abs() < 0.005);
    assert!(state.dirty_surfaces.contains("kaze-panel"));

    state.dirty_surfaces.clear();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Scroll {
            position: Point { x: 80.0, y: 70.0 },
            dx: 0.0,
            dy: 1.0,
        },
    ));
    assert_eq!(state.media_position_us, 29_000_000);
    assert!(state.dirty_surfaces.contains("kaze-panel"));
}

#[test]
fn region_capture_annotate_action_opens_annotation_studio_with_cropped_image() {
    use kaze_capture::screenshot_geometry::LogicalRect;
    use kaze_capture::{ConfirmAction, RegionOutcome, ScreencopyImage};

    let mut state = ShellGuiState::new();
    state.monitor_w = 200;
    state.monitor_h = 100;
    let frozen =
        ScreencopyImage::from_raw(200, 100, vec![80u8; 200 * 100 * 4]).expect("valid frozen image");
    let rect = LogicalRect {
        x: 20,
        y: 10,
        width: 80,
        height: 40,
    };
    state.finish_region_outcome(
        RegionOutcome::Selected(rect, ConfirmAction::Annotate),
        Some(frozen),
    );
    assert_eq!(
        state.panel_manager.active(),
        Some(&PanelId::Custom("annotate".to_owned()))
    );
    let overlay = state
        .annotation_overlay
        .as_ref()
        .expect("annotation overlay opened");
    assert_eq!(
        overlay.background().map(ScreencopyImage::dimensions),
        Some((80, 40))
    );
}

#[test]
fn wallpaper_panel_uses_exclusive_keyboard_mode_and_dock_scroll_cycles_windows() {
    assert_eq!(
        panel_keyboard_mode(&PanelId::Custom("wallpaper".to_owned())),
        KeyboardMode::Exclusive
    );

    let mut state = ShellGuiState::new();
    state.desktop_entries = vec![DesktopEntry {
        id: "foot".to_owned(),
        name: "Foot".to_owned(),
        exec: "foot".to_owned(),
        icon: "foot".to_owned(),
        path: std::path::PathBuf::from("/usr/share/applications/foot.desktop"),
        ..DesktopEntry::default()
    }];
    state.pinned_apps = vec!["foot".to_owned()];
    state.running_windows = vec![
        LiveWindow {
            id: "w1".to_owned(),
            title: "Foot 1".to_owned(),
            app_id: "foot".to_owned(),
            workspace: "1".to_owned(),
            focused: true,
        },
        LiveWindow {
            id: "w2".to_owned(),
            title: "Foot 2".to_owned(),
            app_id: "foot".to_owned(),
            workspace: "1".to_owned(),
            focused: false,
        },
        LiveWindow {
            id: "w3".to_owned(),
            title: "Foot 3".to_owned(),
            app_id: "foot".to_owned(),
            workspace: "1".to_owned(),
            focused: false,
        },
    ];

    let mut dock = state.build_dock_for_output(Some("__primary__"));
    let (dw, dh) = dock.recommended_size();
    let probe = (0..dw)
        .step_by(8)
        .find_map(|x| {
            let pt = Point {
                x: x as f32,
                y: (dh as f32) * 0.5,
            };
            dock.set_hover(pt);
            dock.hovered_hit_rect()
                .filter(|(id, _)| id.contains("foot"))
                .map(|(_, rect)| Point {
                    x: rect.x + rect.width * 0.5,
                    y: rect.y + rect.height * 0.5,
                })
        })
        .expect("foot dock icon hit rect");

    assert!(state.handle_input(
        "kaze-dock",
        InputEvent::Scroll {
            position: probe,
            dx: 0.0,
            dy: 1.0,
        },
    ));
    assert_eq!(state.pending_focus_window.as_deref(), Some("w2"));

    state.pending_focus_window = None;
    assert!(state.handle_input(
        "kaze-dock",
        InputEvent::Scroll {
            position: probe,
            dx: 0.0,
            dy: -1.0,
        },
    ));
    assert_eq!(state.pending_focus_window.as_deref(), Some("w3"));
}

#[test]
fn dock_middle_click_close_app_matches_wm_class_prefix_and_prefers_focused() {
    let mut state = ShellGuiState::new();
    state.click_on_release = false;
    state.desktop_entries = vec![DesktopEntry {
        id: "org.mozilla.firefox".to_owned(),
        name: "Firefox".to_owned(),
        exec: "firefox".to_owned(),
        icon: "firefox".to_owned(),
        startup_wm_class: "firefox-beta".to_owned(),
        path: std::path::PathBuf::from("/usr/share/applications/firefox.desktop"),
        ..DesktopEntry::default()
    }];
    state.pinned_apps = vec!["org.mozilla.firefox".to_owned()];
    state.running_windows = vec![
        LiveWindow {
            id: "ff-bg".to_owned(),
            title: "Background".to_owned(),
            app_id: "firefox-beta".to_owned(),
            workspace: "1".to_owned(),
            focused: false,
        },
        LiveWindow {
            id: "ff-focus".to_owned(),
            title: "Active".to_owned(),
            app_id: "firefox-beta".to_owned(),
            workspace: "1".to_owned(),
            focused: true,
        },
        LiveWindow {
            id: "unpinned-1".to_owned(),
            title: "Helper".to_owned(),
            app_id: "custom-tool".to_owned(),
            workspace: "1".to_owned(),
            focused: false,
        },
        LiveWindow {
            id: "unpinned-2".to_owned(),
            title: "Helper Active".to_owned(),
            app_id: "custom-tool".to_owned(),
            workspace: "1".to_owned(),
            focused: true,
        },
    ];

    let mut dock = state.build_dock_for_output(Some("__primary__"));
    let (dw, dh) = dock.recommended_size();
    let ff_probe = (0..dw)
        .step_by(8)
        .find_map(|x| {
            let pt = Point {
                x: x as f32,
                y: (dh as f32) * 0.5,
            };
            dock.set_hover(pt);
            dock.hovered_hit_rect()
                .filter(|(id, _)| id.contains("firefox"))
                .map(|(_, rect)| Point {
                    x: rect.x + rect.width * 0.5,
                    y: rect.y + rect.height * 0.5,
                })
        })
        .expect("firefox dock hit rect");
    assert!(state.handle_input(
        "kaze-dock",
        InputEvent::Press {
            position: ff_probe,
            button: 2,
        },
    ));
    assert_eq!(state.pending_close_window.as_deref(), Some("ff-focus"));

    assert_eq!(
        state.find_dock_window_for_app("app:custom-tool").as_deref(),
        Some("unpinned-2")
    );
}

#[test]
fn toast_middle_and_right_click_dismiss_clears_reply_pause_and_hover_state() {
    let mut state = ShellGuiState::new();
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 320.0,
        height: 80.0,
    };

    for (notif_id, button) in [(55u32, 2u32), (56u32, 3u32)] {
        let surface_id = format!("kaze-toast:{notif_id}");
        state.push_transient_notification(
            notif_id,
            "App".to_owned(),
            "Alert".to_owned(),
            "Body".to_owned(),
            Duration::from_secs(10),
        );
        state
            .toast_dismiss
            .insert(surface_id.clone(), (notif_id, rect));
        state.toast_reply_state = Some((notif_id, TextInput::new("draft"), "reply".to_owned()));
        state
            .toast_paused_remaining
            .insert(notif_id, Duration::from_secs(5));
        state.hovered_toast_id = Some(notif_id);

        assert!(state.handle_input(
            &surface_id,
            InputEvent::Press {
                position: Point { x: 40.0, y: 20.0 },
                button,
            },
        ));
        assert!(state.toast_reply_state.is_none());
        assert!(!state.toast_paused_remaining.contains_key(&notif_id));
        assert_eq!(state.hovered_toast_id, None);
        assert!(state.notifications.items.iter().all(|n| n.id != notif_id));
    }
}

#[test]
fn multi_monitor_bar_snapshot_filters_workspaces_per_output_when_only_monitor_enabled() {
    use kaze_config::widget_setting_value::WidgetSettingValue;

    let mut state = ShellGuiState::new();
    state.workspaces = vec![
        Workspace {
            id: 1,
            name: "1".to_owned(),
            active: true,
        },
        Workspace {
            id: 2,
            name: "2".to_owned(),
            active: false,
        },
        Workspace {
            id: 3,
            name: "3".to_owned(),
            active: false,
        },
        Workspace {
            id: 4,
            name: "4".to_owned(),
            active: false,
        },
    ];
    state.workspace_outputs.insert(1, "DP-1".to_owned());
    state.workspace_outputs.insert(2, "DP-1".to_owned());
    state.workspace_outputs.insert(3, "HDMI-A-1".to_owned());
    state.workspace_outputs.insert(4, "HDMI-A-1".to_owned());

    let mut ws_cfg = kaze_config::config_types::WidgetConfig::default();
    ws_cfg
        .settings
        .insert("only_monitor".into(), WidgetSettingValue::Bool(true));
    let widget = kaze_shell_bar::widgets_shell::create_shell_widget(
        "workspaces",
        "workspaces",
        &kaze_config::config_types::BarConfig::default(),
        Some(&ws_cfg),
    )
    .expect("workspaces widget");

    let dp_snap = state.build_bar_snapshot_for_output(Some("DP-1"));
    assert_eq!(dp_snap.monitor_name, "DP-1");
    let dp_ids: Vec<String> = widget
        .view(&dp_snap)
        .sub_items
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(dp_ids, vec!["ws:1", "ws:2"]);

    let hdmi_snap = state.build_bar_snapshot_for_output(Some("HDMI-A-1"));
    assert_eq!(hdmi_snap.monitor_name, "HDMI-A-1");
    let hdmi_ids: Vec<String> = widget
        .view(&hdmi_snap)
        .sub_items
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(hdmi_ids, vec!["ws:3", "ws:4"]);
}

#[test]
fn wifi_password_input_never_double_types_and_saved_ap_auto_connects() {
    let mut state = ShellGuiState::new();
    state.access_points = vec![
        LiveAccessPoint {
            id: "/org/freedesktop/NetworkManager/AccessPoint/saved".to_owned(),
            ssid: "HomeSaved".to_owned(),
            signal: 88,
            secure: true,
            saved: true,
            enterprise: false,
            connected: false,
            device_path: "/org/freedesktop/NetworkManager/Devices/1".to_owned(),
        },
        LiveAccessPoint {
            id: "/org/freedesktop/NetworkManager/AccessPoint/new".to_owned(),
            ssid: "CafeGuest".to_owned(),
            signal: 72,
            secure: true,
            saved: false,
            enterprise: false,
            connected: false,
            device_path: "/org/freedesktop/NetworkManager/Devices/1".to_owned(),
        },
        LiveAccessPoint {
            id: "/org/freedesktop/NetworkManager/AccessPoint/corp".to_owned(),
            ssid: "Corp8021X".to_owned(),
            signal: 65,
            secure: true,
            saved: false,
            enterprise: true,
            connected: false,
            device_path: "/org/freedesktop/NetworkManager/Devices/1".to_owned(),
        },
    ];
    state.panel_manager.open(PanelId::ControlCenter);
    state.control_center.active_tab = ControlCenterTab::Network;
    state.rendered_panel = Some(PanelId::ControlCenter);

    let _ = state.parity_control_action("ap:/org/freedesktop/NetworkManager/AccessPoint/saved");
    assert!(state.cc_network_prompt.is_none());
    assert!(state.pending_media_net.iter().any(|cmd| matches!(
        cmd,
        LiveMediaNetCommand::WifiConnect {
            ap_path,
            username: None,
            password: None,
        } if ap_path == "/org/freedesktop/NetworkManager/AccessPoint/saved"
    )));
    state.pending_media_net.clear();

    let _ = state.parity_control_action("ap:/org/freedesktop/NetworkManager/AccessPoint/new");
    assert!(state.cc_network_prompt.is_some());
    assert!(state.ime_state().0);
    assert!(state.ime_state().1);

    for (ch, key_name) in [("p", "p"), ("a", "a"), (" ", "space"), ("m", "m")] {
        assert!(state.handle_input(
            "kaze-panel",
            InputEvent::TextInput(TextEvent::Commit(ch.to_owned()))
        ));
        assert!(state.handle_input(
            "kaze-panel",
            InputEvent::KeyPress {
                key: key_name.to_owned(),
                modifiers: kaze_ui::input::Modifiers::default(),
            }
        ));
    }
    assert_eq!(
        state
            .cc_network_prompt
            .as_ref()
            .expect("wifi prompt")
            .password
            .value(),
        "pa m"
    );
    assert_eq!(state.control_center.active_tab, ControlCenterTab::Network);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Tab".to_owned(),
            modifiers: kaze_ui::input::Modifiers::default(),
        }
    ));
    assert_eq!(state.control_center.active_tab, ControlCenterTab::Network);

    let _ = state.parity_control_action("network-password-cancel");
    assert!(state.cc_network_prompt.is_none());

    let _ = state.parity_control_action("ap:/org/freedesktop/NetworkManager/AccessPoint/corp");
    let corp = state.cc_network_prompt.as_ref().expect("enterprise prompt");
    assert!(corp.is_enterprise);
    assert!(corp.focus_identity);
    assert!(state.ime_state().0);
    assert!(!state.ime_state().1);
}

#[test]
fn control_center_screenshot_buttons_use_native_region_overlay_and_close_panel() {
    let mut state = ShellGuiState::new();
    state.live_mode = true;
    state.panel_manager.open(PanelId::ControlCenter);
    state.rendered_panel = Some(PanelId::ControlCenter);

    let _ = state.parity_control_action("cap-shot:region");
    assert!(state.panel_manager.active().is_none());
    assert!(state.pending_region_capture);
    assert!(state.pending_screenshot.is_none());

    state.pending_region_capture = false;
    state.panel_manager.open(PanelId::ControlCenter);
    let _ = state.parity_control_action("shortcut:screenshot");
    assert!(state.panel_manager.active().is_none());
    assert!(state.pending_region_capture);
    assert!(state.pending_screenshot.is_none());

    state.panel_manager.open(PanelId::ControlCenter);
    let _ = state.parity_control_action("cap-shot:full");
    assert!(state.panel_manager.active().is_none());
    assert_eq!(state.pending_screenshot.as_deref(), Some("fullscreen"));
    assert!(state.pending_screenshot_delay_ms >= 100);
}
