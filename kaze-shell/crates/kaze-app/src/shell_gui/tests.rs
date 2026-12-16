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
fn confirm_tab_repaints_focus_without_running_the_action() {
    let mut state = ShellGuiState::new();
    state.motion.sync_config(false, 1.0, true);
    let panel = PanelId::Custom("confirm".into());
    state.panel_manager.open(panel.clone());
    state.confirm_dialog = Some((ConfirmDialog::new("Confirm", "Proceed?"), String::new()));
    let _ = state.render_surface_specs(1920, 1080);
    assert_eq!(state.rendered_panel.as_ref(), Some(&panel));
    let key = |key: &str| InputEvent::KeyPress {
        key: key.to_owned(),
        modifiers: Default::default(),
    };
    for expected in [ConfirmAction::Cancel, ConfirmAction::Confirm] {
        state.dirty = false;
        state.dirty_all = false;
        state.dirty_surfaces.clear();
        assert!(!state.handle_input("kaze-panel", key("F12")));
        assert!(!state.dirty);
        let handled = state.handle_input("kaze-panel", key("Tab"));
        let (dialog, _) = state.confirm_dialog.as_ref().expect("dialog stays open");
        assert_eq!(dialog.selected, expected);
        assert!(handled && state.dirty);
        assert_eq!(state.panel_manager.active(), Some(&panel));
        let _ = state.render_surface_specs(1920, 1080);
    }
    assert!(state.handle_input("kaze-panel", key("Escape")));
    assert!(state.panel_manager.active().is_none());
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
    let bar = state.primary_bar_config_for_output(None, 1920, 1080);
    let strip = kaze_shell_bar::auto_hide::edge_distance(&bar) - bar.panel_overlap;
    assert_eq!(shield.input_rect, None);
    assert_eq!(
        wayland_loop::surface_input_bounds(panel, 1920, 1080).2,
        panel.input_rect.expect("body").2
    );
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
fn wallpaper_resize_mid_fade_preserves_both_layers_and_finishes_at_new_size() {
    use kaze_config::config_types::WallpaperTransition;
    use kaze_render::SoftwareRenderer;

    for gpu in [false, true] {
        let mut state = ShellGuiState::new();
        state.motion.enable_live(1.0);
        state.motion.set_gpu_transitions(gpu);
        let config = &mut state.settings.config.wallpaper;
        config.enabled = true;
        config.transition_on_startup = false;
        config.transitions = vec![WallpaperTransition::Fade];
        config.transition_duration_ms = 100_000.0;
        let surface = |state: &mut ShellGuiState, w, h| {
            state
                .motion
                .reset_wallpaper_batch(&[("DP".into(), 0, 0, w, h)]);
            state
                .render_surfaces(w, h, true, Some("DP"))
                .into_iter()
                .find(|(spec, _)| spec.id == "kaze-wallpaper")
                .expect("wallpaper")
                .1
        };
        state.wallpaper_path = Some("color:#ff0000".into());
        assert!(surface(&mut state, 640, 480).transition.is_none());
        state.wallpaper_path = Some("color:#0000ff".into());
        assert!(surface(&mut state, 640, 480).transition.is_some());
        let mut frame = surface(&mut state, 800, 500);
        let tr = frame.transition.as_mut().expect("ongoing fade");
        tr.opacity = 0.5;
        let renderer = SoftwareRenderer::new(1.0);
        let image = renderer.render(&frame, None).expect("resized frame");
        assert_eq!((image.width(), image.height()), (800, 500));
        assert!(image.data().as_chunks::<4>().0.iter().all(|p| p[3] != 0));
        for p in [801, 800 * 250 + 400, 800 * 499 - 2] {
            let pixel = &image.data()[p * 4..p * 4 + 4];
            assert_eq!(pixel[3], 255, "transparent at {p} in gpu mode {gpu}");
            assert!(pixel[0].abs_diff(128) <= 1 && pixel[2].abs_diff(128) <= 1);
        }
        state.motion.tick(Instant::now() + Duration::from_secs(101));
        let settled = surface(&mut state, 800, 500);
        assert!(settled.transition.is_none());
        assert_eq!((settled.width, settled.height), (800, 500));
    }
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

fn bar_button_owner_fixture(edge: &str, click_on_release: bool) -> (ShellGuiState, Point) {
    let mut state = ShellGuiState::new();
    state.motion.sync_config(false, 1.0, true);
    state.settings.config.bars = vec![kaze_config::config_types::BarConfig {
        enabled: true,
        position: edge.into(),
        thickness: 36,
        start_widgets: Vec::new(),
        center_widgets: vec!["clock".into()],
        end_widgets: Vec::new(),
        show_tooltip: false,
        ..Default::default()
    }];
    state.settings.config.widgets.clear();
    state
        .settings
        .config
        .widgets
        .entry("clock".into())
        .or_default()
        .tables
        .insert(
            "actions".into(),
            [("middle".into(), "panel-toggle control-center home".into())].into(),
        );
    state.click_on_release = click_on_release;
    state.clock_unix_seconds = 1_781_524_800;
    let _ = state.render_surface_specs(1920, 1080);
    let position = center_point(
        state.bar_caches["__primary__"]
            .hits
            .iter()
            .find(|h| h.widget == 0 && h.sub_item.is_none())
            .expect("painted clock widget")
            .rect,
    );
    (state, position)
}

fn bar_button_owner_press(position: Point, button: u32) -> InputEvent {
    InputEvent::Press { position, button }
}

fn bar_button_owner_release(position: Point, button: u32) -> InputEvent {
    InputEvent::Release { position, button }
}

#[test]
fn bar_activates_only_the_button_that_owns_the_press() {
    const BAR: &str = "kaze-bar";
    for (edge, primary, other) in [
        ("top", 0x110, 0x111),
        ("bottom", 0x110, 0x112),
        ("left", 1, 2),
        ("right", 1, 3),
    ] {
        let (mut state, position) = bar_button_owner_fixture(edge, true);
        assert!(state.handle_input(BAR, bar_button_owner_press(position, primary)));
        let _ = state.handle_input(BAR, bar_button_owner_press(position, other));
        let _ = state.handle_input(BAR, bar_button_owner_release(position, other));
        assert!(state.panel_manager.active().is_none());
        assert!(state
            .pressed_target
            .as_ref()
            .is_some_and(|target| target.button == primary));
        assert!(state.handle_input(BAR, bar_button_owner_release(position, primary)));
        assert!(state.pressed_target.is_none());
        assert_eq!(state.panel_manager.active(), Some(&PanelId::ControlCenter));
        assert_eq!(state.control_center.active_tab, ControlCenterTab::Calendar);
        assert!(!state.handle_input(BAR, bar_button_owner_release(position, primary)));
    }

    for release_mode in [false, true] {
        let (mut state, position) = bar_button_owner_fixture("top", release_mode);
        let _ = state.handle_input(BAR, bar_button_owner_press(position, 0x112));
        let _ = state.handle_input(BAR, bar_button_owner_release(position, 0x112));
        assert_eq!(state.panel_manager.active(), Some(&PanelId::ControlCenter));
        assert_eq!(state.control_center.active_tab, ControlCenterTab::Home);
    }
}

#[test]
fn bar_partial_wheel_detents_stay_on_the_same_widget_and_pointer_visit() {
    let mut state = ShellGuiState::new();
    state.settings.config.bars = vec![kaze_config::config_types::BarConfig {
        start_widgets: Vec::new(),
        center_widgets: vec!["brightness".into(), "volume".into()],
        end_widgets: Vec::new(),
        show_tooltip: true,
        ..Default::default()
    }];
    state.settings.config.widgets.clear();
    state.audio_volume = 24;
    state.audio_muted = false;
    state.brightness_percent = Some(42);
    let _ = state.render_surfaces(1920, 1080, false, None);
    let at = |tip: &str| {
        let hit = state.bar_caches["__primary__"]
            .hits
            .iter()
            .find(|h| h.tooltip.as_deref() == Some(tip))
            .expect("widget");
        center_point(hit.rect)
    };
    let brightness = at("42%");
    let volume = at("Output 24%");
    let half_step = |state: &mut ShellGuiState, position| {
        state.handle_input("kaze-bar", InputEvent::Move(position));
        state.handle_input_with_meta(
            "kaze-bar",
            InputEvent::Scroll {
                position,
                dx: 0.,
                dy: kaze_shell_wayland::presenter::normalize_scroll_delta(-60, 0, -5.),
            },
            Some(ScrollMeta::default()),
        )
    };
    assert!(!half_step(&mut state, brightness));
    assert!(!half_step(&mut state, volume));
    state.handle_input("kaze-bar", InputEvent::Leave);
    assert!(!half_step(&mut state, volume));
    assert!(state.pending_volume.is_none());
    assert!(half_step(&mut state, volume));
    assert!(state.audio_volume > 24);
    assert_eq!(state.brightness_percent, Some(42));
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
        .any(|v| (v.delta - 0.4).abs() < 0.01));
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
fn launcher_pin_drag_previews_only_valid_rows_and_cancels_without_reordering() {
    let mut state = ShellGuiState::new();
    state.settings.config.shell.launcher.layout = kaze_config::config_types::LauncherLayout::Simple;
    let pins = vec!["alpha".to_owned(), "bravo".to_owned()];
    state.settings.config.shell.launcher.pinned = pins.clone();
    state.launcher.set_results(
        pins.iter()
            .map(|id| LauncherResult {
                id: id.clone(),
                title: id.clone(),
                pinned: true,
                ..Default::default()
            })
            .collect(),
    );
    state.panel_manager.open(PanelId::Launcher);
    let at = |state: &ShellGuiState, id: &str| {
        center_point(
            state
                .last_panel_hits
                .iter()
                .find(|h| h.id == id)
                .expect("pin hit")
                .rect,
        )
    };
    let _ = state.render_surface_specs(1920, 1080);
    let next = at(&state, "result:1");
    let outside = Point { x: 1.0, y: 1.0 };
    let release = |position| InputEvent::Release {
        position,
        button: 0x110,
    };
    for end in [
        InputEvent::TouchCancel,
        InputEvent::Leave,
        release(outside),
        release(next),
    ] {
        let _ = state.render_surface_specs(1920, 1080);
        let origin = matches!(end, InputEvent::TouchCancel).then_some(InputMeta::Touch);
        let send =
            |s: &mut ShellGuiState, event| s.handle_input_with_origin("kaze-panel", event, origin);
        let position = at(&state, "pinned-drag:0");
        send(&mut state, InputEvent::Move(position));
        send(
            &mut state,
            InputEvent::Press {
                position,
                button: 0x110,
            },
        );
        let _ = state.render_surface_specs(1920, 1080);
        assert_eq!(state.panel_hit(next).expect("drop").id, "pinned-drop:1");
        send(&mut state, InputEvent::Move(next));
        assert_eq!(state.launcher_reorder_target, Some(1));
        send(&mut state, InputEvent::Move(outside));
        assert!(state.launcher_reorder_target.is_none());
        send(&mut state, InputEvent::Move(next));
        let reorder = matches!(&end, InputEvent::Release {position, ..} if *position == next);
        send(&mut state, end);
        assert!(state.launcher_drag_source.is_none());
        assert!(state.launcher_reorder_target.is_none());
        if reorder {
            assert_eq!(
                state.settings.config.shell.launcher.pinned,
                ["bravo", "alpha"]
            );
            assert_eq!(state.pending_settings_patches.len(), 1);
        } else {
            assert_eq!(state.settings.config.shell.launcher.pinned, pins);
            assert!(state.pending_settings_patches.is_empty());
        }
    }
}

#[test]
fn launcher_end_before_first_render_reveals_last_result() {
    let mut state = animated_cc_state();
    state.settings.config.shell.launcher.app_grid = false;
    state.open_or_toggle_panel(false, "launcher", None, None);
    state.launcher.set_results(
        (0..61)
            .map(|i| LauncherResult {
                id: format!("app-{i}"),
                title: format!("App {i}"),
                ..Default::default()
            })
            .collect(),
    );
    assert!(state.rendered_panel.is_none());
    assert!(state.handle_input("kaze-panel", panel_key("End", false)));
    assert_eq!(state.launcher.selected(), 60);
    state.render_surfaces(1280, 720, false, None);
    assert!(state.launcher.pixel_scroll > 0.0);
    let last = wizard_hit(&state, "result:60");
    let full_row_height = state.launcher_list_metrics().row_height;
    assert!((last.height - full_row_height).abs() < 0.05);
    assert!(!state.last_panel_hits.iter().any(|hit| hit.id == "result:0"));
}

#[test]
fn launcher_keyboard_reveals_full_rows_after_wheel_scroll() {
    use kaze_config::config_types::LauncherLayout;
    for (layout, grid, scale) in [
        (LauncherLayout::Simple, false, 1.25),
        (LauncherLayout::Full, true, 2.0),
    ] {
        let mut state = ShellGuiState::new();
        state.motion.sync_config(false, 1.0, true);
        state.settings.config.shell.launcher.layout = layout;
        state.settings.config.shell.launcher.app_grid = grid;
        state.settings.config.accessibility.ui_scale = scale;
        state.launcher.columns = launcher_grid_columns(&state.settings.config);
        state.launcher.set_results(
            (0..61)
                .map(|i| LauncherResult {
                    id: format!("app-{i}"),
                    title: format!("App {i}"),
                    ..Default::default()
                })
                .collect(),
        );
        state.panel_manager.open(PanelId::Launcher);
        let _ = state.render_surface_specs(1920, 1080);
        let first = state
            .last_panel_hits
            .iter()
            .find(|hit| hit.id == "result:0")
            .expect("first result")
            .rect;
        let columns = state.launcher.columns;
        for (dy, key, expected) in [
            (160.0, "Home", 0),
            (160.0, "Down", columns),
            (-160.0, "End", 60),
            (-160.0, "Up", 60 - columns),
        ] {
            let previous = state.launcher.selected();
            state.handle_input(
                "kaze-panel",
                InputEvent::Scroll {
                    position: center_point(first),
                    dx: 0.0,
                    dy,
                },
            );
            let _ = state.render_surface_specs(1920, 1080);
            assert_eq!(state.launcher.selected(), previous);
            assert!(state.handle_input("kaze-panel", panel_key(key, false)));
            let _ = state.render_surface_specs(1920, 1080);
            assert_eq!(state.launcher.selected(), expected);
            let id = format!("result:{expected}");
            let actual = state
                .last_panel_hits
                .iter()
                .find(|hit| hit.id == id)
                .expect("selected result visible")
                .rect;
            assert!(
                (actual.height - first.height).abs() < 0.05,
                "{key} {actual:?}"
            );
        }
    }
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
fn scrolling_lists_follow_stationary_pointer_without_selecting() {
    for wallpaper in [false, true] {
        for shadow in [false, true] {
            let mut state = ShellGuiState::new();
            state.settings.config.shell.panel.shadow = shadow;
            let (panel, from, to) = if wallpaper {
                state.wallpaper_panel.items = (0..40)
                    .map(|i| kaze_shell_panels::wallpaper_panel::WallpaperEntry {
                        path: format!("color:#{i:06x}"),
                        name: format!("Sample {i}"),
                        active: false,
                    })
                    .collect();
                (
                    PanelId::Custom("wallpaper".into()),
                    "wallpaper:6",
                    "wallpaper:11",
                )
            } else {
                state.clipboard.entries = (0..40)
                    .map(|i| ClipboardEntry {
                        text: format!("Sample {i}"),
                        pinned: false,
                    })
                    .collect();
                (PanelId::Clipboard, "entry:2", "entry:3")
            };
            state.panel_manager.open(panel);
            let _ = state.render_surface_specs(1920, 1080);
            let position = center_point(
                state
                    .last_panel_hits
                    .iter()
                    .find(|hit| hit.id == from)
                    .expect("initial item")
                    .rect,
            );
            let pointer = InputEvent::Move(position);
            state.handle_input("kaze-panel", pointer.clone());
            assert_eq!(state.panel_hover.as_deref(), Some(from));
            state.handle_input(
                "kaze-panel",
                InputEvent::Scroll {
                    position,
                    dx: 0.0,
                    dy: 1.0,
                },
            );
            let _ = state.render_surface_specs(1920, 1080);
            assert_eq!(state.panel_hit(position).expect("scrolled item").id, to);
            assert_eq!(state.panel_hover.as_deref(), Some(to));
            assert!(!state.handle_input("kaze-panel", pointer));
            assert_eq!(state.clipboard.selected, 0);
            assert_eq!(state.wallpaper_panel.selected, 0);
            assert!(state.pending_clipboard_ops.is_empty());
            assert!(state.pending_wallpaper_favorite_ops.is_empty());
            state.handle_input("kaze-panel", InputEvent::Leave);
            let _ = state.render_surface_specs(1920, 1080);
            assert!(state.panel_hover.is_none());
        }
    }
}

#[test]
fn scrolling_panel_release_tracks_the_original_item() {
    let surface = "kaze-panel";
    for case in [
        "scroll",
        "filter",
        "replace",
        "reorder",
        "reenter",
        "cancel",
        "close",
        "switch",
        "missing",
        "untracked",
        "saturated",
        "query",
    ] {
        for wallpaper in [false, true] {
            if wallpaper && matches!(case, "untracked" | "saturated" | "query") {
                continue;
            }
            let mut state = ShellGuiState::new();
            state.click_on_release = true;
            let panel = if wallpaper {
                PanelId::Custom("wallpaper".into())
            } else {
                PanelId::Clipboard
            };
            for index in 0..40 {
                let group = if index % 3 == 1 { "Team" } else { "Demo" };
                if wallpaper {
                    state.wallpaper_panel.items.push(
                        kaze_shell_panels::wallpaper_panel::WallpaperEntry {
                            path: format!("color:#{index:06x}"),
                            name: group.into(),
                            active: false,
                        },
                    );
                } else {
                    let text = format!("{group} {index}");
                    if case != "untracked" {
                        state.clipboard_meta.push(ClipboardItemMeta {
                            id: ClipboardId(Arc::from(text.as_bytes())),
                            mime: "text/plain".into(),
                            ..Default::default()
                        });
                    }
                    state.clipboard.entries.push(ClipboardEntry {
                        text,
                        pinned: false,
                    });
                }
            }
            if case == "saturated" {
                state.clipboard_generation = u64::MAX;
            }
            state.panel_manager.open(panel.clone());
            let _ = state.render_surface_specs(1920, 1080);
            if case == "query" {
                state.clipboard_scroll = state.clipboard_metrics.stride;
                let _ = state.render_surface_specs(1920, 1080);
            }
            let id = if wallpaper { "wallpaper:6" } else { "entry:2" };
            let position = center_point(
                state
                    .last_panel_hits
                    .iter()
                    .find(|hit| hit.id == id)
                    .expect("initial item")
                    .rect,
            );
            assert!(state.handle_input(
                surface,
                InputEvent::Press {
                    position,
                    button: 0x110
                }
            ));
            let mut expected = 0;
            match case {
                "scroll" | "reorder" => {
                    state.handle_input(
                        surface,
                        InputEvent::Scroll {
                            position,
                            dx: 0.0,
                            dy: 1.0,
                        },
                    );
                    if case == "reorder" {
                        if wallpaper {
                            state.wallpaper_panel.items.swap(6, 11);
                            expected = 11;
                        } else {
                            state.clipboard.entries.swap(2, 3);
                            state.clipboard_meta.swap(2, 3);
                            state.clipboard_history_changed();
                        }
                    }
                }
                "filter" => {
                    state.handle_input(
                        surface,
                        InputEvent::TextInput(TextEvent::Commit("Team".into())),
                    );
                }
                "replace" if wallpaper => {
                    state.wallpaper_panel.items[6].path = "color:#123456".into();
                }
                "replace" => {
                    state.clipboard_meta[2].id =
                        ClipboardId(Arc::from(state.clipboard.entries[2].text.as_bytes()));
                    state.clipboard_history_changed();
                }
                "untracked" | "saturated" => {
                    state.clipboard.entries.swap(2, 3);
                    state.clipboard_history_changed();
                }
                "query" => {
                    state.handle_input(
                        surface,
                        InputEvent::TextInput(TextEvent::Commit("Demo".into())),
                    );
                    expected = 2;
                }
                "reenter" => {
                    state.handle_input(surface, InputEvent::Leave);
                    state.handle_input(surface, InputEvent::Move(position));
                    expected = if wallpaper { 6 } else { 2 };
                }
                "cancel" => {
                    state.handle_input(surface, InputEvent::TouchCancel);
                }
                "close" | "switch" => {
                    if case == "close" {
                        state.close_panel_and_sync();
                    } else {
                        state.open_panel_and_sync(PanelId::Calendar);
                    }
                    assert!(state.pressed_target.is_none());
                    state.panel_manager.open(panel);
                }
                "missing" if wallpaper => {
                    state.wallpaper_panel.items.clear();
                }
                "missing" => {
                    state.clear_clipboard_mirror();
                }
                _ => unreachable!(),
            }
            let _ = state.render_surface_specs(1920, 1080);
            if case == "query" {
                assert!(state
                    .last_panel_hits
                    .iter()
                    .any(|hit| hit.id == "entry:1" && hit.rect.contains(position)));
            }
            state.handle_input(
                surface,
                InputEvent::Release {
                    position,
                    button: 0x110,
                },
            );
            let selected = if wallpaper {
                state.wallpaper_panel.selected
            } else {
                state.clipboard.selected
            };
            assert_eq!(selected, expected, "{case} wallpaper={wallpaper}");
            assert!(state.pending_clipboard_ops.is_empty());
            assert!(state.pending_wallpaper_favorite_ops.is_empty());
            assert!(state.pressed_target.is_none());
        }
    }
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
fn panel_scrollbar_keeps_primary_drag_across_secondary_clicks() {
    let surface = "kaze-panel";
    for (click_on_release, primary, secondary, secondary_first) in [
        (false, 0x110, 0x111, false),
        (true, 0x110, 0x112, false),
        (true, 1, 3, false),
        (true, 0x110, 0x111, true),
    ] {
        let mut state = ShellGuiState::new();
        state.click_on_release = click_on_release;
        state.motion.sync_config(false, 1.0, true);
        for id in 1..=20 {
            state.push_notification(id, format!("App {id}"), "Update".into(), "Body".into());
        }
        state.panel_manager.open(PanelId::Notifications);
        let _ = state.render_surface_specs(1920, 1080);
        let hit = |id: &str| {
            state
                .last_panel_hits
                .iter()
                .find(|hit| hit.id == id)
                .expect("rendered notification scrollbar")
                .rect
        };
        let position = center_point(hit("notifications-scrollbar"));
        let track = hit("notifications-scrollbar:track");
        let end = Point {
            x: position.x,
            y: track.y + track.height - 1.0,
        };
        let press = |button| InputEvent::Press { position, button };
        if secondary_first {
            state.handle_input(surface, press(secondary));
            assert!(state.pressed_target.is_some());
        }
        assert!(state.handle_input(surface, press(primary)));
        assert!(state.active_scrollbar.is_some());
        if !secondary_first {
            state.handle_input(surface, press(secondary));
        }
        state.handle_input(
            surface,
            InputEvent::Release {
                position,
                button: secondary,
            },
        );
        assert!(state.active_scrollbar.is_some() && state.pressed_target.is_none());
        assert!(state.handle_input(surface, InputEvent::Move(end)));
        assert!(state.cc_scroll > 0.0);
        assert!(state.handle_input(
            surface,
            InputEvent::Release {
                position: end,
                button: primary,
            },
        ));
        assert!(state.active_scrollbar.is_none());
        let settled = state.cc_scroll;
        state.handle_input(surface, InputEvent::Move(position));
        assert_eq!(state.cc_scroll, settled);
    }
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
fn launcher_context_follows_right_click_for_keyboard_activation() {
    for on_release in [false, true] {
        let mut state = ShellGuiState::new();
        state.click_on_release = on_release;
        state.dmenu_active = true;
        state.settings.config.shell.launcher.layout =
            kaze_config::config_types::LauncherLayout::Simple;
        state.launcher.set_results(
            ["alpha", "beta"]
                .map(|id| LauncherResult {
                    id: id.into(),
                    title: id.into(),
                    ..Default::default()
                })
                .to_vec(),
        );
        state.panel_manager.open(PanelId::Launcher);
        let _ = state.render_surface_specs(1920, 1080);
        let position = center_point(
            state
                .last_panel_hits
                .iter()
                .find(|h| h.id == "result:1")
                .expect("second launcher row")
                .rect,
        );
        assert!(state.handle_input(
            "kaze-panel",
            InputEvent::Press {
                position,
                button: 0x111
            }
        ));
        if on_release {
            assert!(state.handle_input(
                "kaze-panel",
                InputEvent::Release {
                    position,
                    button: 0x111
                }
            ));
        }
        assert_eq!(state.launcher_context_menu_index, Some(1));
        assert_eq!(state.launcher.selected(), 1);
        assert!(state.handle_input("kaze-panel", panel_key("Return", false)));
        assert_eq!(state.dmenu_finished, Some(Some("beta".into())));
    }
}

#[test]
fn launcher_context_dismisses_on_selection_and_filter_changes() {
    let mut state = ShellGuiState::new();
    state.settings.config.shell.readline_shortcuts = true;
    state.launcher.set_results(
        ["alpha", "beta"]
            .map(|id| LauncherResult {
                id: id.into(),
                title: id.into(),
                ..Default::default()
            })
            .to_vec(),
    );
    state.panel_manager.open(PanelId::Launcher);
    let menu = InputEvent::KeyPress {
        key: "Return".into(),
        modifiers: kaze_ui::input::Modifiers {
            shift: true,
            ..Default::default()
        },
    };
    for event in [
        panel_key("Down", false),
        InputEvent::TextInput(TextEvent::Commit("beta".into())),
        panel_key("u", true),
        InputEvent::TextInput(TextEvent::Commit("zzzz".into())),
    ] {
        assert!(state.handle_input("kaze-panel", menu.clone()));
        assert_eq!(
            state.launcher_context_menu_index,
            Some(state.launcher.selected())
        );
        assert!(state.handle_input("kaze-panel", event));
        assert!(state.launcher_context_menu_index.is_none());
    }
    assert!(state.launcher.results().is_empty());
    assert!(state.handle_input("kaze-panel", panel_key("Escape", false)));
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn launcher_context_menu_scroll_is_modal_and_resets_on_escape() {
    let mut state = ShellGuiState::new();
    state.settings.config.shell.launcher.layout = kaze_config::config_types::LauncherLayout::Simple;
    state.settings.config.shell.launcher.pinned =
        vec!["left".into(), "app-0".into(), "right".into()];
    state.desktop_entries = vec![DesktopEntry {
        id: "app-0".into(),
        path: "app-0".into(),
        actions: (0..10)
            .map(|i| kaze_system::desktop_entry::DesktopAction {
                id: format!("item-{i}"),
                name: format!("Action {i}"),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }];
    state.launcher.set_results(
        (0..50)
            .map(|i| LauncherResult {
                id: format!("app-{i}"),
                title: format!("App {i}"),
                ..Default::default()
            })
            .collect(),
    );
    state.panel_manager.open(PanelId::Launcher);
    let _ = state.render_surface_specs(1920, 1080);
    let open = InputEvent::KeyPress {
        key: "Return".into(),
        modifiers: kaze_ui::input::Modifiers {
            shift: true,
            ..Default::default()
        },
    };
    assert!(state.handle_input("kaze-panel", open.clone()));
    let _ = state.render_surface_specs(1920, 1080);
    let hit = |id: &str| {
        center_point(
            state
                .last_panel_hits
                .iter()
                .find(|h| h.id == id)
                .expect("menu hit")
                .rect,
        )
    };
    let start = hit(LauncherContextMenu::SCROLLBAR);
    let wheel = InputEvent::Scroll {
        position: hit("ctx:launch"),
        dx: 0.0,
        dy: 1.0,
    };
    let max = state.launcher_context_scroll.max_offset();
    assert!(max > 0.0);
    assert!(state.handle_input("kaze-panel", panel_key("Next", false)));
    assert_eq!(state.launcher.selected(), 0);
    assert_eq!(
        state.launcher_context_scroll.offset(),
        max.min(state.launcher_context_scroll.viewport_extent())
    );
    assert!(state.handle_input("kaze-panel", panel_key("Prior", false)));
    assert_eq!(state.launcher_context_scroll.offset(), 0.0);
    assert!(state.handle_input("kaze-panel", wheel.clone()));
    assert!(state.launcher_context_scroll.offset() > 0.0);
    assert!(state.handle_input("kaze-panel", panel_key("Page_Down", false)));
    assert_eq!(state.launcher_context_scroll.offset(), max);
    assert!(state.handle_input("kaze-panel", wheel.clone()));
    assert!(state.handle_input("kaze-panel", panel_key("Page_Up", false)));
    assert_eq!(state.launcher_context_scroll.offset(), 0.0);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: start,
            button: 0x110
        }
    ));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Move(Point {
            y: start.y + 500.0,
            ..start
        })
    ));
    assert_eq!(state.launcher_context_scroll.offset(), max);
    state.handle_input("kaze-panel", InputEvent::TouchCancel);
    assert!(state.active_scrollbar.is_none());
    let _ = state.render_surface_specs(1920, 1080);
    assert!(state
        .last_panel_hits
        .iter()
        .any(|h| h.id == "ctx:move-down"));
    assert_eq!(state.launcher.pixel_scroll, 0.0);
    assert_eq!(state.launcher.selected(), 0);
    assert!(state.handle_input("kaze-panel", panel_key("Escape", false)));
    assert_eq!(state.launcher_context_scroll.offset(), 0.0);
    state.desktop_entries[0].actions.clear();
    assert!(state.handle_input("kaze-panel", open));
    let _ = state.render_surface_specs(1920, 1080);
    assert!(!state
        .last_panel_hits
        .iter()
        .any(|h| h.id == LauncherContextMenu::SCROLLBAR));
    assert!(state.handle_input("kaze-panel", wheel));
    assert!(state.handle_input("kaze-panel", panel_key("Next", false)));
    assert_eq!(state.launcher.selected(), 0);
    assert_eq!(state.launcher.pixel_scroll, 0.0);
    assert!(state.handle_input("kaze-panel", panel_key("Escape", false)));
    assert!(state.handle_input("kaze-panel", panel_key("Next", false)));
    assert!(state.launcher.selected() > 0);
}

const CLIPBOARD_PREVIEW_FIRST: &str = "BRONZE REPORT: first line";
const CLIPBOARD_PREVIEW_SECOND: &str = "ROSEQUARTZ NOTES: first line";

fn clipboard_preview_selection_fixture(m3: bool, scale: f32) -> ShellGuiState {
    let mut state = ShellGuiState::new();
    state.motion.sync_config(false, 1.0, true);
    state.settings.config.accessibility.ui_scale = scale;
    state.settings.config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
    state.settings.config.shell.button_borders = !m3;
    state.settings.config.shell.card_borders = !m3;
    state.settings.config.shell.popup_borders = !m3;
    state.settings.config.shell.readline_shortcuts = false;
    state.clipboard.entries = [CLIPBOARD_PREVIEW_FIRST, CLIPBOARD_PREVIEW_SECOND]
        .into_iter()
        .enumerate()
        .map(|(kind, header)| ClipboardEntry {
            text: format!(
                "{header}\n{}",
                (1..=100)
                    .map(|n| format!("Fixture {} row number {n:03}", kind + 1))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
            pinned: false,
        })
        .collect();
    state.open_panel_and_sync(PanelId::Clipboard);
    let _ = clipboard_preview_selection_frame(&mut state);
    state
}

fn clipboard_preview_selection_frame(state: &mut ShellGuiState) -> (SurfaceSpec, Scene) {
    state
        .render_surface_specs(1920, 1080)
        .into_iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .expect("painted fake clipboard")
}

fn clipboard_preview_selection_page(state: &mut ShellGuiState) {
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "PageDown".into(),
            modifiers: kaze_ui::input::Modifiers {
                shift: true,
                ..Default::default()
            },
        },
    ));
    let _ = clipboard_preview_selection_frame(state);
    assert!(state.clipboard_metrics.preview.offset > 100.0);
}

fn clipboard_preview_selection_query(state: &mut ShellGuiState, text: &str) {
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(TextEvent::Commit(text.into())),
    ));
}

fn clipboard_preview_selection_text_top(scene: &Scene, header: &str) -> f32 {
    scene
        .paint_scene
        .as_ref()
        .expect("clipboard paint")
        .ops
        .iter()
        .find_map(|op| match op {
            kaze_render::PaintOp::Text { rect, payload, .. }
                if payload.text.starts_with(header) && payload.text.contains('\n') =>
            {
                Some(rect.y)
            }
            _ => None,
        })
        .expect("rendered multiline preview")
}

#[test]
fn clipboard_preview_deep_scroll_is_scoped_to_the_selected_snippet() {
    for (m3, scale) in [(false, 1.0), (true, 1.25)] {
        let mut state = clipboard_preview_selection_fixture(m3, scale);
        clipboard_preview_selection_page(&mut state);
        let prior = state.clipboard_metrics.preview.offset;
        clipboard_preview_selection_query(&mut state, "bronze");
        let (_, scene) = clipboard_preview_selection_frame(&mut state);
        let _ = clipboard_preview_selection_text_top(&scene, CLIPBOARD_PREVIEW_FIRST);
        assert_eq!(state.clipboard_metrics.preview.offset, prior);

        assert!(state.handle_input("kaze-panel", panel_key("Escape", false)));
        let _ = clipboard_preview_selection_frame(&mut state);
        clipboard_preview_selection_query(&mut state, "rosequartz");
        let (_, scene) = clipboard_preview_selection_frame(&mut state);
        let _ = clipboard_preview_selection_text_top(&scene, CLIPBOARD_PREVIEW_SECOND);
        assert_eq!(state.clipboard_metrics.preview.offset, 0.0);
        assert_eq!(state.clipboard_metrics.history.offset, 0.0);

        clipboard_preview_selection_page(&mut state);
        assert!(state.handle_input("kaze-panel", panel_key("z", true)));
        let (_, scene) = clipboard_preview_selection_frame(&mut state);
        let _ = clipboard_preview_selection_text_top(&scene, CLIPBOARD_PREVIEW_FIRST);
        assert_eq!(state.clipboard_metrics.preview.offset, 0.0);
        assert!(state.pending_clipboard_ops.is_empty());
    }
}

#[test]
fn clipboard_preview_scroll_survives_pin_reorder_but_not_same_index_delete() {
    let mut state = clipboard_preview_selection_fixture(false, 1.0);
    state.settings.config = Default::default();
    state.settings.config.shell.clipboard_confirm_clear_history = false;
    state.clipboard.selected = 1;
    let _ = clipboard_preview_selection_frame(&mut state);
    clipboard_preview_selection_page(&mut state);
    let prior = state.clipboard_metrics.preview.offset;
    assert!(prior > 0.0);

    assert!(state.toggle_pin_clipboard_entry(1).is_some());
    assert_eq!(state.clipboard.selected, 0);
    let (_, scene) = clipboard_preview_selection_frame(&mut state);
    clipboard_preview_selection_text_top(&scene, CLIPBOARD_PREVIEW_SECOND);
    assert_eq!(state.clipboard_metrics.preview.offset, prior);
    assert!(state.toggle_pin_clipboard_entry(0).is_some());
    let _ = clipboard_preview_selection_frame(&mut state);
    assert_eq!(state.clipboard_metrics.preview.offset, prior);

    assert!(state.request_clipboard_delete(0, false).is_some());
    assert_eq!(state.clipboard.selected, 0);
    let (_, scene) = clipboard_preview_selection_frame(&mut state);
    clipboard_preview_selection_text_top(&scene, CLIPBOARD_PREVIEW_FIRST);
    assert_eq!(state.clipboard_metrics.preview.offset, 0.0);
}

#[test]
fn clipboard_page_keys_repaint_the_preview_without_moving_history() {
    let mut state = ShellGuiState::new();
    state.motion.sync_config(false, 1.0, true);
    state.panel_manager.open(PanelId::Clipboard);
    state.clipboard.entries = (0..40)
        .map(|i| ClipboardEntry {
            text: format!("{i} {}", "preview line\n".repeat(150)),
            pinned: false,
        })
        .collect();
    let _ = state.render_surface_specs(1920, 1080);
    let pane = state.clipboard_metrics.preview;
    let page = pane.viewport.height.min(pane.max_offset());
    assert!(page > 0.0);
    let press = |state: &mut ShellGuiState, key: &str| {
        state.dirty = false;
        state.dirty_all = false;
        state.dirty_surfaces.clear();
        let event = InputEvent::KeyPress {
            key: key.into(),
            modifiers: kaze_ui::input::Modifiers {
                shift: true,
                ..Default::default()
            },
        };
        state.handle_input("kaze-panel", event)
    };
    for (down, up) in [
        ("PageDown", "PageUp"),
        ("Next", "Prior"),
        ("Page_Down", "Page_Up"),
    ] {
        assert!(press(&mut state, down));
        assert!(state.dirty_surfaces.contains("kaze-panel"));
        let _ = state.render_surface_specs(1920, 1080);
        assert_eq!(state.clipboard_metrics.preview.offset, page);
        assert!(press(&mut state, up));
        assert_eq!(state.clipboard_preview_scroll, 0.0);
        assert!(!press(&mut state, up));
        assert!(!state.dirty);
        assert_eq!(state.clipboard.selected, 0);
        assert_eq!(state.clipboard_scroll, 0.0);
    }
    assert!(state.handle_input("kaze-panel", panel_key("Next", false)));
    let metrics = state.clipboard_metrics;
    assert_eq!(
        state.clipboard.selected,
        (metrics.history.viewport.height / metrics.stride).floor() as usize
    );
    assert!(state.handle_input("kaze-panel", panel_key("Prior", false)));
    assert_eq!(state.clipboard.selected, 0);
    state.clipboard.entries.clear();
    state.mark_panel_dirty();
    let _ = state.render_surface_specs(1920, 1080);
    assert!(!press(&mut state, "Next"));
    assert!(!state.dirty);
    assert!(state.pending_clipboard_ops.is_empty());
}

#[test]
fn control_center_wheel_uses_the_rendered_section_rail() {
    use kaze_config::config_types::ControlCenterSidebarMode::{Compact, Full, None as Hidden};

    for (home, section, scale, shadow) in [
        (Full, Compact, 1.0, true),
        (Full, Hidden, 1.0, false),
        (Compact, Full, 2.0, true),
        (Compact, Compact, 2.0, false),
    ] {
        let mut state = ShellGuiState::new();
        state.settings.config.control_center.sidebar_mode = home;
        state.settings.config.control_center.sidebar_section_mode = section;
        state.settings.config.accessibility.ui_scale = scale;
        state.settings.config.shell.panel.shadow = shadow;
        state.settings.config.notification.group_by_app = false;
        for id in 1..=12 {
            state.push_notification(id, "Demo".into(), format!("Mail {id}"), "Meeting".into());
        }
        state.panel_manager.open(PanelId::ControlCenter);
        state.control_center.active_tab = ControlCenterTab::Notifications;
        let _ = state.render_surface_specs(1280, 720);
        let card = state
            .last_panel_hits
            .iter()
            .find(|hit| hit.id.starts_with("notification:"))
            .expect("notification")
            .rect;
        let wheel = |position, dy| InputEvent::Scroll {
            position,
            dx: 0.0,
            dy,
        };
        let point = Point {
            x: card.x + 20.0,
            y: center_point(card).y,
        };
        assert!(state.handle_input("kaze-panel", wheel(point, 1.0)));
        assert_eq!((state.cc_scroll, state.cc_sidebar_scroll), (48.0, 0.0));
        if section == Hidden {
            assert!(state.cc_sidebar_rect.is_none());
            continue;
        }
        let rail = state.cc_sidebar_rect.expect("rendered rail");
        let tab = state
            .last_panel_hits
            .iter()
            .find(|hit| hit.id == "tab:home")
            .expect("home tab")
            .rect;
        let center = center_point(tab);
        assert!(rail.contains(center));
        assert!(state.handle_input_with_meta(
            "kaze-panel",
            wheel(center, 1.0),
            Some(ScrollMeta {
                source: ScrollSource::Finger,
                ..Default::default()
            })
        ));
        assert_eq!((state.cc_scroll, state.cc_sidebar_scroll), (48.0, 15.0));
        assert!(state.handle_input(
            "kaze-panel",
            wheel(
                Point {
                    x: rail.x + rail.width,
                    y: center.y
                },
                -1.0
            )
        ));
        assert_eq!((state.cc_scroll, state.cc_sidebar_scroll), (0.0, 15.0));
        state.settings.config.control_center.sidebar_section_mode = Hidden;
        let _ = state.render_surface_specs(1280, 720);
        assert!(state.cc_sidebar_rect.is_none());
        state.settings.config.control_center.sidebar_section_mode = section;
        let _ = state.render_surface_specs(1280, 720);
        assert_eq!(state.cc_sidebar_rect, Some(rail));
        state.panel_manager.close();
        let _ = state.render_surface_specs(1280, 720);
        assert!(state.cc_sidebar_rect.is_none());
    }
}

#[test]
fn opening_panel_pointer_follows_the_rendered_clip_and_position() {
    for (panel, id) in [
        (PanelId::ControlCenter, "toggle:0"),
        (PanelId::Launcher, "result:0"),
        (PanelId::Calendar, "day:14"),
    ] {
        let mut state = ShellGuiState::new();
        state.click_on_release = true;
        state.launcher.set_results(vec![LauncherResult {
            id: "fixture".into(),
            title: "Fixture".into(),
            ..Default::default()
        }]);
        state.motion.enable_live(1.0);
        state.motion.sync_config(true, 1.0, false);
        state.motion.set_gpu_transitions(true);
        state.panel_manager.open(panel.clone());
        let surface = "kaze-panel";
        let press = |position| InputEvent::Press {
            position,
            button: 0x110,
        };
        let release = |position| InputEvent::Release {
            position,
            button: 0x110,
        };
        let wifi = state.control_center.wifi;
        let day = state.calendar.selected_day;
        let mut scene = state
            .render_surface_specs(1920, 1080)
            .into_iter()
            .find(|(spec, _)| spec.id == surface)
            .expect("opening panel")
            .1;
        let hit = state
            .last_panel_hits
            .iter()
            .find(|h| h.id == id)
            .expect("panel hit")
            .rect;
        let center = center_point(hit);
        for _ in 0..2 {
            assert!(scene.transition.is_some());
            state.handle_input(surface, InputEvent::Move(center));
            state.handle_input(surface, press(center));
            assert!(state.panel_hover.is_none() && state.pressed_target.is_none());
            state.handle_input(surface, release(center));
            assert_eq!(state.panel_manager.active(), Some(&panel));
            assert_eq!(state.control_center.wifi, wifi);
            assert_eq!(state.calendar.selected_day, day);
            scene = state
                .render_surface_specs(1920, 1080)
                .into_iter()
                .find(|(spec, _)| spec.id == surface)
                .expect("cached panel")
                .1;
        }
        let hidden = scene.clone();
        scene.transition = Some(kaze_render::scene::SurfaceTransition {
            translate_y: -8.0,
            ..Default::default()
        });
        state.motion.record_panel_pose(&scene);
        let shown = Point {
            x: center.x,
            y: hit.y - 4.0,
        };
        assert!(!hit.contains(shown));
        state.handle_input(surface, InputEvent::Move(shown));
        assert_eq!(state.panel_hover.as_deref(), Some(id));
        assert!(state.handle_input(surface, press(shown)));
        assert_eq!(
            state.pressed_target.as_ref().map(|t| t.hit_id.as_str()),
            Some(id)
        );
        state.motion.record_panel_pose(&hidden);
        state.handle_input(surface, release(shown));
        assert!(state.pressed_target.is_none());
        assert_eq!(state.panel_manager.active(), Some(&panel));
        assert_eq!(state.control_center.wifi, wifi);
        assert_eq!(state.calendar.selected_day, day);
        state.motion.sync_config(true, 1.0, true);
        assert!(state.handle_input(surface, press(center)));
        assert!(state.pressed_target.is_some());
        state.handle_input(surface, InputEvent::TouchCancel);
        assert!(state.pressed_target.is_none());
    }
}

#[test]
fn color_picker_numeric_click_edits_at_the_painted_caret() {
    let mut state = ShellGuiState::new();
    state.motion.sync_config(false, 1.0, true);
    state.color_picker_state = parity_session::ColorPickerState::from_color(
        kaze_render::core::styles::ColorF::rgba(24.0 / 255.0, 83.0 / 255.0, 120.0 / 255.0, 1.0),
    );
    state
        .panel_manager
        .open(PanelId::Custom("color-picker".into()));
    let _ = state.render_surface_specs(1920, 1080);
    let red = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "rgb-r")
        .expect("red field")
        .rect;
    for x in [red.x + red.width - 2.0, red.x + 2.0] {
        let position = Point {
            x,
            y: center_point(red).y,
        };
        assert!(state.handle_input(
            "kaze-panel",
            InputEvent::Press {
                position,
                button: 0x110
            }
        ));
        assert!(state.handle_input(
            "kaze-panel",
            InputEvent::Release {
                position,
                button: 0x110
            }
        ));
    }
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(TextEvent::Commit("1".into()))
    ));
    let color = state.color_picker_state.current_color();
    assert_eq!((color.r * 255.0).round(), 124.0);
    assert_eq!((color.g * 255.0).round(), 83.0);
    assert_eq!((color.b * 255.0).round(), 120.0);
    assert_eq!(color.a, 1.0);
    assert!(state.pending_clipboard_ops.is_empty());
    assert!(!state.pending_eyedropper_capture);
}

#[test]
fn opening_color_picker_buttons_and_drag_follow_the_painted_panel() {
    use parity_session::ColorPickerFormat;

    let mut state = ShellGuiState::new();
    let panel = PanelId::Custom("color-picker".into());
    state.motion.enable_live(1.25);
    state.motion.sync_config(true, 1.0, false);
    state.motion.set_gpu_transitions(true);
    state.panel_manager.open(panel.clone());
    let surface = "kaze-panel";
    let press = |position| InputEvent::Press {
        position,
        button: 0x110,
    };
    let release = |position| InputEvent::Release {
        position,
        button: 0x110,
    };
    let hidden = state
        .render_surface_specs(1536, 864)
        .into_iter()
        .find(|(spec, _)| spec.id == surface)
        .expect("opening picker")
        .1;
    let rect = |state: &ShellGuiState, id: &str| {
        state
            .last_panel_hits
            .iter()
            .find(|h| h.id == id)
            .expect("picker hit")
            .rect
    };
    let format = rect(&state, "format-toggle");
    let center = center_point(format);
    assert!(hidden.transition.is_some());
    state.handle_input(surface, press(center));
    state.handle_input(surface, release(center));
    assert_eq!(state.color_picker_state.format, ColorPickerFormat::Hex);
    let mut shifted = hidden.clone();
    shifted.transition = Some(kaze_render::scene::SurfaceTransition {
        translate_x: -24.0,
        ..Default::default()
    });
    let shown = Point {
        x: format.x - 4.0,
        y: center.y,
    };
    state.motion.record_panel_pose(&shifted);
    state.handle_input(surface, press(shown));
    assert_eq!(
        state.color_picker_state.pressed_hit.as_deref(),
        Some("format-toggle")
    );
    state.motion.record_panel_pose(&hidden);
    state.handle_input(surface, release(shown));
    assert!(state.color_picker_state.pressed_hit.is_none());
    state.motion.record_panel_pose(&shifted);
    state.handle_input(surface, release(shown));
    assert_eq!(state.color_picker_state.format, ColorPickerFormat::Hex);
    state.handle_input(surface, press(shown));
    state.handle_input(surface, release(shown));
    assert_eq!(state.color_picker_state.format, ColorPickerFormat::Rgb);
    for id in ["hue", "opacity", "saturation-value"] {
        let bar = rect(&state, id);
        let at = |fraction: f32| Point {
            x: bar.x + bar.width * fraction - 24.0,
            y: bar.y + bar.height * 0.5,
        };
        state.handle_input(surface, press(at(0.5)));
        assert!(state.color_picker_state.dragging.is_some());
        for x in [1.0, -0.05, 0.5, 1.02] {
            state.handle_input(surface, InputEvent::Move(at(x)));
            let picker = &state.color_picker_state;
            let current = match id {
                "hue" => picker.hue,
                "opacity" => picker.alpha,
                _ => picker.saturation,
            };
            assert!((current - x.clamp(0.0, 1.0)).abs() < 0.001);
        }
        state.motion.record_panel_pose(&hidden);
        state.handle_input(surface, release(at(1.0)));
        assert!(state.color_picker_state.dragging.is_none());
        state.motion.record_panel_pose(&shifted);
        state.handle_input(surface, press(at(0.5)));
        state.handle_input(surface, InputEvent::TouchCancel);
        assert!(state.color_picker_state.dragging.is_none());
    }
    state.motion.sync_config(true, 1.0, true);
    state.handle_input(surface, press(center));
    state.handle_input(surface, release(center));
    assert_eq!(state.color_picker_state.format, ColorPickerFormat::Hsl);
    state.handle_input(
        surface,
        InputEvent::KeyPress {
            key: "Escape".into(),
            modifiers: Default::default(),
        },
    );
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn opening_panel_buttons_preserve_stationary_hover() {
    for (panel, id) in [
        (PanelId::Clipboard, "entry:2"),
        (PanelId::Notifications, "notification-filter:0"),
        (PanelId::Overview, "overview-ws:5"),
        (PanelId::Custom("wallpaper".into()), "wallpaper:6"),
        (PanelId::Custom("theme-hub".into()), "hub-tab:palettes"),
        (PanelId::Custom("keybinds".into()), "kb-group:Windows"),
        (PanelId::Custom("setup-wizard".into()), "cancel"),
    ] {
        let mut state = ShellGuiState::new();
        state.click_on_release = true;
        state.clipboard.entries = (0..3)
            .map(|i| ClipboardEntry {
                text: format!("Sample {i}"),
                pinned: false,
            })
            .collect();
        state.wallpaper_panel.items = (0..7)
            .map(|i| kaze_shell_panels::wallpaper_panel::WallpaperEntry {
                path: format!("color:#{i:06x}"),
                name: format!("Sample {i}"),
                active: false,
            })
            .collect();
        state.workspaces = (1..=6)
            .map(|id| Workspace {
                selector: String::new(),
                coordinate: None,
                occupied: false,
                urgent: false,
                id,
                name: id.to_string(),
                active: id == 1,
            })
            .collect();
        state.keybinds_items = vec![
            ("Apps".into(), "Super + A".into(), "Apps".into()),
            ("Windows".into(), "Super + W".into(), "Windows".into()),
        ];
        state.motion.enable_live(1.0);
        state.motion.sync_config(true, 1.0, false);
        state.motion.set_gpu_transitions(true);
        state.panel_manager.open(panel.clone());
        let surface = "kaze-panel";
        let hidden = state
            .render_surface_specs(1920, 1080)
            .into_iter()
            .find(|(spec, _)| spec.id == surface)
            .expect("opening panel")
            .1;
        assert!(hidden.transition.is_some());
        let hit = state
            .last_panel_hits
            .iter()
            .find(|h| h.id == id)
            .expect("panel hit")
            .rect;
        let center = center_point(hit);
        let press = |position| InputEvent::Press {
            position,
            button: 0x110,
        };
        let release = |position| InputEvent::Release {
            position,
            button: 0x110,
        };
        state.handle_input(surface, InputEvent::Move(center));
        assert_eq!(state.panel_hover.as_deref(), Some(id));
        state.handle_input(surface, press(center));
        assert!(state.pressed_target.is_none(), "{id}");
        state.handle_input(surface, release(center));
        assert_eq!(state.panel_hover.as_deref(), Some(id));
        let mut scene = hidden.clone();
        scene.transition = Some(kaze_render::scene::SurfaceTransition {
            translate_y: -8.0,
            ..Default::default()
        });
        state.motion.record_panel_pose(&scene);
        let shifted = Point {
            x: center.x,
            y: hit.y - 4.0,
        };
        assert!(!hit.contains(shifted));
        state.handle_input(surface, InputEvent::Move(shifted));
        assert_ne!(state.panel_hover.as_deref(), Some(id));
        let hover = state.panel_hover.clone();
        assert!(state.handle_input(surface, press(shifted)));
        assert_eq!(
            state.pressed_target.as_ref().map(|t| t.hit_id.as_str()),
            Some(id)
        );
        state.motion.record_panel_pose(&hidden);
        state.handle_input(surface, release(shifted));
        assert!(state.pressed_target.is_none());
        assert_eq!(state.panel_hover, hover);
        assert_eq!(state.panel_manager.active(), Some(&panel));
        state.motion.sync_config(true, 1.0, true);
        assert!(state.handle_input(surface, press(center)));
        assert!(state.pressed_target.is_some());
        state.handle_input(surface, InputEvent::TouchCancel);
        assert!(state.pressed_target.is_none());
    }
}

#[test]
fn notification_release_ignores_nested_controls_but_allows_reentry() {
    for button in [0x110, 0x111] {
        let mut state = ShellGuiState::new();
        state.click_on_release = true;
        state.settings.config.notification.group_by_app = true;
        for id in [16, 17] {
            state.push_notification(id, "Mail".into(), "Reminder".into(), "Meeting".into());
        }
        state.panel_manager.open(PanelId::Notifications);
        let _ = state.render_surface_specs(1920, 1080);
        let center = |id: &str| {
            let hit = state
                .last_panel_hits
                .iter()
                .find(|h| h.id == id)
                .expect("notification hit");
            center_point(hit.rect)
        };
        let card = center("notification:17");
        let delete = center("notification-delete:17");
        let group = center("notification-group:Mail");
        let mute = center("notification-group-mute:Mail");
        let mut gesture = |start: Point, via: Point, end: Point, cancel: bool| {
            let panel = "kaze-panel";
            state.handle_input(panel, InputEvent::Move(start));
            assert!(state.handle_input(
                panel,
                InputEvent::Press {
                    position: start,
                    button
                }
            ));
            state.handle_input(panel, InputEvent::Move(via));
            if cancel {
                state.handle_input(panel, InputEvent::TouchCancel);
            }
            state.handle_input(panel, InputEvent::Move(end));
            state.handle_input(
                panel,
                InputEvent::Release {
                    position: end,
                    button,
                },
            );
            assert!(state.pressed_target.is_none());
            (
                state.notification_history.len(),
                state.cc_collapsed_notification_apps.contains("Mail"),
            )
        };
        assert_eq!(gesture(card, delete, delete, false), (2, false));
        assert_eq!(gesture(group, mute, mute, false), (2, false));
        if button == 0x110 {
            assert_eq!(gesture(group, mute, group, true), (2, false));
        }
        let expected = if button == 0x110 {
            (2, true)
        } else {
            (0, false)
        };
        assert_eq!(gesture(group, mute, group, false), expected);
    }
}

fn animated_cc_state() -> ShellGuiState {
    let mut state = ShellGuiState::new();
    state.settings.config = Default::default();
    state.settings.config.shell.panel.shadow = true;
    state.settings.config.osd.hide_delay_ms = 10_000;
    state.motion.enable_live(1.0);
    state.motion.sync_config(true, 1.0, false);
    state
}

#[test]
fn animated_cc_sidebar_tracks_the_same_tab_when_bluetooth_reflows() {
    for available in [true, false] {
        let mut state = animated_cc_state();
        state.settings.config.control_center.sidebar_order = vec![
            "audio".into(),
            "bluetooth".into(),
            "notifications".into(),
            "capture".into(),
        ];
        state.bluetooth_available = available;
        state.panel_manager.open(PanelId::ControlCenter);
        state.control_center.active_tab = ControlCenterTab::Audio;
        let _ = state.render_surface_specs(1920, 1080);
        let opened = Instant::now();
        for i in 1..=60 {
            state.motion.tick(opened + Duration::from_millis(i * 16));
        }
        state.control_center.active_tab = ControlCenterTab::Notifications;
        let _ = state.render_surface_specs(1920, 1080);
        let row = |s: &ShellGuiState| {
            s.last_panel_hits
                .iter()
                .find(|h| h.id == "tab:notifications")
                .expect("visible tab")
                .rect
        };
        let before = row(&state);
        let start = Instant::now();
        for i in 1..=6 {
            state.motion.tick(start + Duration::from_millis(i * 16));
        }
        state.bluetooth_available = !available;
        let _ = state.render_surface_specs(1920, 1080);
        let after = row(&state);
        assert_ne!(before.y, after.y);
        for i in 7..=15 {
            state.motion.tick(start + Duration::from_millis(i * 16));
        }
        let (_, scene) = state
            .render_surface_specs(1920, 1080)
            .into_iter()
            .find(|(s, _)| s.id == "kaze-panel")
            .expect("control center");
        let paint = scene.paint_scene.expect("control center paint");
        let indicator = paint
            .ops
            .iter()
            .find_map(|op| match op {
                kaze_render::PaintOp::Rect { rect, .. }
                    if rect.x == after.x
                        && rect.width == after.width
                        && rect.height == after.height =>
                {
                    Some(rect.y)
                }
                _ => None,
            })
            .expect("selection");
        assert!(
            (indicator - after.y).abs() < 1.0,
            "bluetooth={available}: indicator={indicator}, selected={}, previous={}",
            after.y,
            before.y
        );
    }
}

#[test]
fn animated_cc_output_and_primary_osd_preserve_overdrive() {
    let mut state = animated_cc_state();
    state.audio_output_device = Some("Speakers".into());
    state.panel_manager.open(PanelId::ControlCenter);
    state.control_center.active_tab = ControlCenterTab::Audio;
    let draw = |state: &mut ShellGuiState| {
        let surfaces = state.render_surfaces(1920, 1080, false, None);
        ["kaze-panel", "kaze-osd"].map(|id| {
            let (_, scene) = surfaces.iter().find(|(s, _)| s.id == id).expect("surface");
            let paint = scene.paint_scene.as_ref().expect("paint");
            paint
                .ops
                .iter()
                .find_map(|op| match op {
                    kaze_render::PaintOp::Text { payload, .. } => {
                        payload.text.strip_suffix('%')?.parse::<u32>().ok()
                    }
                    _ => None,
                })
                .expect("level")
        })
    };
    for (overdrive, volume, expected) in [(true, 125, 125), (true, 150, 150), (false, 125, 100)] {
        state.settings.config.audio.enable_overdrive = overdrive;
        state.set_volume_live(volume);
        state.handle_action("osd-show volume").expect("output OSD");
        assert!(state.osd.visible(Instant::now()));
        state.osd.show_for_ms(300_000);
        state.render_surfaces(1920, 1080, false, None);
        let start = Instant::now();
        for i in 1..=60 {
            state.motion.tick(start + Duration::from_millis(i * 16));
        }
        assert_eq!(draw(&mut state), [expected, expected]);
    }
}

#[test]
fn binary_osd_changes_label_immediately_while_visible() {
    use kaze_system::lock_keys_service::LockKeysState;
    let mut state = animated_cc_state();
    state.apply_lock_keys_state(LockKeysState {
        caps_lock: false,
        num_lock: true,
        scroll_lock: false,
    });
    for (num_lock, expected) in [
        (true, "Caps Lock On"),
        (false, "Num Lock Off"),
        (true, "Num Lock On"),
    ] {
        state.apply_lock_keys_state(LockKeysState {
            caps_lock: true,
            num_lock,
            scroll_lock: false,
        });
        let (_, scene) = state
            .render_surface_specs(1920, 1080)
            .into_iter()
            .find(|(spec, _)| spec.id == "kaze-osd")
            .expect("lock OSD");
        let paint = scene.paint_scene.expect("OSD paint");
        assert!(
            paint.ops.iter().any(|op| matches!(
                op,
                kaze_render::PaintOp::Text { payload, .. } if payload.text == expected
            )),
            "expected {expected} on the first frame"
        );
    }
}

#[test]
fn changing_osd_source_does_not_carry_speaker_overdrive_into_mic() {
    let mut state = animated_cc_state();
    state.settings.config.audio.enable_overdrive = true;
    state.set_volume_live(150);
    let _ = state.render_surface_specs(1920, 1080);
    state.handle_action("mic-volume-set 50").expect("input OSD");
    let (_, mic) = state
        .render_surface_specs(1920, 1080)
        .into_iter()
        .find(|(s, _)| s.id == "kaze-osd")
        .expect("mic OSD");
    let paint = mic.paint_scene.expect("mic paint");
    assert!(paint.ops.iter().any(
        |op| matches!(op, kaze_render::PaintOp::Text { payload, .. } if payload.text == "50%")
    ));
}

#[test]
fn control_center_page_keys_keep_shift_scrolling_separate_from_tab_wrap() {
    let mut state = ShellGuiState::new();
    state.settings.config.control_center = Default::default();
    state.panel_manager.open(PanelId::ControlCenter);
    let _ = state.render_surface_specs(1920, 1080);
    let tabs = state.control_center_visible_tabs();
    assert_eq!(tabs.last(), Some(&ControlCenterTab::ScreenTime));
    let shift_page = |key: &str| InputEvent::KeyPress {
        key: key.into(),
        modifiers: kaze_ui::input::Modifiers {
            shift: true,
            ..Default::default()
        },
    };
    for (up, down) in [("Page_Up", "Page_Down"), ("Prior", "Next")] {
        assert_eq!(state.control_center.active_tab, ControlCenterTab::Home);
        state.cc_keyboard_focused_hit = Some("tab:home".into());
        assert!(state.handle_input("kaze-panel", shift_page(down)));
        assert_eq!(state.cc_scroll, 180.0);
        assert_eq!(state.control_center.active_tab, ControlCenterTab::Home);
        assert_eq!(state.cc_keyboard_focused_hit.as_deref(), Some("tab:home"));
        assert!(state.handle_input("kaze-panel", shift_page(up)));
        assert_eq!(state.cc_scroll, 0.0);
        assert!(state.handle_input("kaze-panel", panel_key(up, false)));
        assert!(state.cc_keyboard_focused_hit.is_none());
        assert_eq!(
            state.control_center.active_tab,
            ControlCenterTab::ScreenTime
        );
        assert!(state.handle_input("kaze-panel", panel_key(down, false)));
        assert_eq!(state.control_center.active_tab, ControlCenterTab::Home);
    }
}

#[test]
fn notification_page_keys_move_the_rendered_history_and_clamp_at_top() {
    let mut state = ShellGuiState::new();
    state.motion.sync_config(false, 1.0, true);
    for id in 1..=16 {
        state.push_notification(id, format!("Demo {id}"), "Sample".into(), "Body".into());
    }
    state.panel_manager.open(PanelId::Notifications);
    let first = |state: &mut ShellGuiState| {
        let _ = state.render_surface_specs(1920, 1080);
        state
            .last_panel_hits
            .iter()
            .find(|h| h.id.starts_with("notification:"))
            .map(|h| (h.id.clone(), h.rect.y))
            .expect("visible notification")
    };
    let top = first(&mut state);
    for (down, up) in [("PageDown", "PageUp"), ("Next", "Prior")] {
        assert!(state.handle_input("kaze-panel", panel_key(down, false)));
        assert_eq!(state.cc_scroll, 180.0);
        assert_ne!(first(&mut state), top);
        assert!(state.handle_input("kaze-panel", panel_key(up, false)));
        assert!(state.handle_input("kaze-panel", panel_key(up, false)));
        assert_eq!(state.cc_scroll, 0.0);
        assert_eq!(first(&mut state), top);
    }
    assert!(state.pending_notification_ops.is_empty());
}

#[test]
fn notification_history_end_wheel_and_thumb_follow_the_rendered_range() {
    let surface = "kaze-panel";
    let hit = |state: &ShellGuiState, id: &str| {
        state
            .last_panel_hits
            .iter()
            .find(|h| h.id == id)
            .expect("notification hit")
            .rect
    };
    for (panel, scale) in [(PanelId::Notifications, 1.0), (PanelId::ControlCenter, 1.5)] {
        let mut state = ShellGuiState::new();
        state.motion.sync_config(false, 1.0, true);
        state.settings.config.accessibility.ui_scale = scale;
        for id in 1..=40 {
            state.push_notification(id, format!("Demo {id}"), "Update".into(), "Body".into());
        }
        state.panel_manager.open(panel);
        state.control_center.active_tab = ControlCenterTab::Notifications;
        let render = |state: &mut ShellGuiState| {
            let _ = state.render_surface_specs(1920, 1080);
        };
        render(&mut state);
        let position = center_point(hit(&state, "notifications-scrollbar"));
        let track = hit(&state, "notifications-scrollbar:track");
        assert!(state.handle_input(surface, panel_key("End", false)));
        render(&mut state);
        let bottom = hit(&state, "notification:1");
        let max = state.cc_scroll;
        assert!(max > 2000.0);
        assert!(state.handle_input(surface, panel_key("Home", false)));
        render(&mut state);
        assert!(state.handle_input(
            surface,
            InputEvent::Scroll {
                position,
                dx: 0.0,
                dy: 160.0
            }
        ));
        render(&mut state);
        assert_eq!(hit(&state, "notification:1"), bottom);
        assert!(state.handle_input(surface, panel_key("Home", false)));
        render(&mut state);
        assert!(state.handle_input(
            surface,
            InputEvent::Press {
                position,
                button: 0x110
            }
        ));
        assert!(state.active_scrollbar.is_some());
        let end = Point {
            x: position.x,
            y: track.y + track.height - 1.0,
        };
        assert!(state.handle_input(surface, InputEvent::Move(end)));
        state.handle_input(
            surface,
            InputEvent::Release {
                position: end,
                button: 0x110,
            },
        );
        render(&mut state);
        assert_eq!(hit(&state, "notification:1"), bottom);
        state.notification_history.retain(|item| item.id <= 10);
        render(&mut state);
        assert!(state.cc_scroll < max);
        let old = hit(&state, "notification:4");
        assert!(state.handle_input(
            surface,
            InputEvent::KeyPress {
                key: "PageUp".into(),
                modifiers: kaze_ui::input::Modifiers {
                    shift: true,
                    ..Default::default()
                }
            }
        ));
        render(&mut state);
        assert!(hit(&state, "notification:4").y > old.y);
        state.notification_history.clear();
        render(&mut state);
        assert_eq!(state.cc_scroll, 0.0);
        assert!(state.handle_input(surface, panel_key("End", false)));
        assert_eq!(state.cc_scroll, 0.0);
        assert!(state.pending_notification_ops.is_empty());
    }
}

#[test]
fn notifications_key_navigation_scrolls_history() {
    let mut state = ShellGuiState::new();
    for id in 1..=10 {
        state.push_notification(id, format!("Demo {id}"), "Update".into(), "Body".into());
    }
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

fn mirror_toast_frame(state: &mut ShellGuiState, outputs: &[&str]) -> Vec<(SurfaceSpec, Scene)> {
    state.toast_hits.clear();
    state.toast_dismiss.clear();
    let mut scenes = Vec::new();
    for &name in outputs {
        let edge = if name == "A" { "top" } else { "bottom" };
        let output = (outputs.len() > 1).then_some(name);
        state.render_toasts_for(output, edge, 38, 0, &mut scenes);
    }
    scenes.extend(state.collect_exiting_toasts());
    scenes
}

fn mirror_toast_fixture(order: &[&str]) -> ShellGuiState {
    let mut state = ShellGuiState::new();
    state.motion.enable_live(1.0);
    state.motion.sync_config(true, 1.0, false);
    state.motion.set_gpu_transitions(true);
    state.output_sizes = HashMap::from([("A".into(), (1920, 1080)), ("B".into(), (1280, 720))]);
    let cfg = &mut state.settings.config.notification;
    cfg.follow_focused_output = false;
    cfg.position = "top_right".into();
    cfg.offset_y = 12;
    cfg.show_progress_bar = false;
    state.push_transient_notification(
        101,
        "Demo".into(),
        "Notification".into(),
        "Body".into(),
        Duration::from_secs(60),
    );
    mirror_toast_frame(&mut state, order);
    let t = Instant::now();
    for i in 1..=100 {
        state.motion.tick(t + Duration::from_millis(i * 16));
    }
    mirror_toast_frame(&mut state, order);
    state
}

#[test]
fn mirrored_toasts_settle_on_each_output_and_expire_once() {
    for order in [["A", "B"], ["B", "A"]] {
        let mut state = mirror_toast_fixture(&order);
        let settled = mirror_toast_frame(&mut state, &order);
        assert_eq!(settled.len(), 2);
        for (spec, scene) in &settled {
            assert_eq!(
                spec.margins.0,
                if spec.id == "kaze-toast:A" { 50 } else { 12 }
            );
            assert!(scene.transition.is_none());
        }
        let deadline = state.notifications.items[0].expiry_time.expect("deadline");
        assert_eq!(state.expire_notifications(deadline), [101]);
        assert!(state.expire_notifications(deadline).is_empty());
        let exits = mirror_toast_frame(&mut state, &order);
        assert_eq!(exits.len(), 2);
        for (spec, _) in &settled {
            assert!(exits
                .iter()
                .any(|(exit, _)| exit.id == spec.id && exit.input_rect == Some((0, 0, 0, 0))));
        }
        assert_eq!(state.motion.exiting_toast_ids(), [101]);
    }
}

#[test]
fn mirrored_toast_close_rejects_stale_secondary_press_before_redraw() {
    let mut state = mirror_toast_fixture(&["A", "B"]);
    for (id, expected) in [("kaze-toast:A", true), ("kaze-toast:B", false)] {
        let rect = state.toast_dismiss[id].1;
        let position = Point {
            x: rect.x + rect.width * 0.5,
            y: rect.y + rect.height * 0.5,
        };
        let press = InputEvent::Press {
            position,
            button: 1,
        };
        assert_eq!(state.handle_input(id, press), expected);
    }
    assert!(matches!(
        state.pending_notification_ops.as_slice(),
        [NotificationSyncOp::Dismiss(101)]
    ));
}

#[test]
fn mirrored_toast_swipe_is_local_and_cancel_or_output_loss_releases_capture() {
    let order = ["A", "B"];
    for unplug in [false, true] {
        let mut state = mirror_toast_fixture(&order);
        let id = "kaze-toast:B";
        let position = Point { x: 110.0, y: 42.0 };
        state.handle_input(id, InputEvent::Move(position));
        let press = InputEvent::Press {
            position,
            button: 1,
        };
        assert!(state.handle_input(id, press));
        let moved = Point {
            x: 185.0,
            ..position
        };
        assert!(state.handle_input(id, InputEvent::Move(moved)));
        let dragged = mirror_toast_frame(&mut state, &order);
        assert!(dragged[0].1.transition.is_none());
        assert_eq!(
            dragged[1].1.transition.as_ref().expect("drag").translate_x,
            75.0
        );
        if unplug {
            state.output_sizes.remove("B");
            let remaining = mirror_toast_frame(&mut state, &["A"]);
            assert!(remaining[0].1.transition.is_none());
        } else {
            assert!(state.handle_input(id, InputEvent::TouchCancel));
        }
        assert!(state.toast_drag.is_none());
        assert!(!state.toast_paused_remaining.contains_key(&101));
        assert!(state.pending_notification_ops.is_empty());
        let deadline = state.notifications.items[0].expiry_time.expect("deadline");
        assert_eq!(state.expire_notifications(deadline), [101]);
    }
}

#[test]
fn mirrored_toast_scroll_does_not_merge_distances_across_outputs() {
    let mut state = mirror_toast_fixture(&["A", "B"]);
    let step = || InputEvent::Scroll {
        position: Point { x: 110.0, y: 42.0 },
        dx: 16.0,
        dy: 0.0,
    };
    assert!(state.handle_input("kaze-toast:A", step()));
    assert!(state.handle_input("kaze-toast:B", step()));
    assert_eq!(state.notifications.items.len(), 1);
    assert!(state.handle_input("kaze-toast:B", step()));
    assert!(state.notifications.items.is_empty());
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
        .is_err());
    assert!(state.pending_monitor_brightness.is_empty());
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
        .render_parity_panel(&PanelId::Custom("settings".into()), 1920, 1080)
        .expect("vm hub instances renders");
    assert!(inst_panel.hits.iter().any(|h| h.id == "vm-tab:create"));
    assert!(inst_panel.hits.iter().any(|h| h.id == "vm-doctor"));

    assert!(state.handle_action("panel-open vm create").is_ok());
    assert_eq!(state.vm_hub_tab, extras::VmHubTab::Create);
    let create_panel = state
        .render_parity_panel(&PanelId::Custom("settings".into()), 1920, 1080)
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
        Some(&PanelId::Custom("settings".into()))
    );
    assert!(state.vm_settings_visible());
    assert!(state.handle_action("panel-close").is_ok());
    assert!(is_valid_vm_name("alpine-1"));
    assert!(!is_valid_vm_name("-bad"));
    assert!(!is_valid_vm_name("BAD"));
}

#[test]
fn vm_settings_sidebar_keyboard_search_and_ipc_share_one_toplevel() -> Result<(), String> {
    fn click(state: &mut ShellGuiState, id: &str) {
        let surfaces = state.render_surface_specs(1920, 1080);
        let (spec, _) = surfaces
            .iter()
            .find(|(s, _)| s.id == "kaze-panel")
            .expect("panel");
        assert_eq!(spec.namespace, "kaze-settings");
        assert_eq!(spec.role, LayerRole::Toplevel);
        let hit = state
            .last_panel_hits
            .iter()
            .find(|h| h.id == id)
            .unwrap_or_else(|| panic!("missing {id}"));
        let position = center_point(hit.rect);
        assert_eq!(
            state.panel_hit(position).map(|hit| hit.id.as_str()),
            Some(id)
        );
        let button = 0x110;
        assert!(state.handle_input("kaze-panel", InputEvent::Press { position, button }));
        let _ = state.handle_input("kaze-panel", InputEvent::Release { position, button });
    }

    let mut state = ShellGuiState::new();
    state.click_on_release = true;
    state.handle_action("settings-open appearance")?;
    click(
        &mut state,
        &format!("tab:{}", parity_session::SETTINGS_VM_TAB),
    );
    assert!(state.vm_settings_visible());
    assert!(!state.needs_system_monitor());
    click(&mut state, "vm-tab:create");
    assert_eq!(state.vm_hub_tab, extras::VmHubTab::Create);
    click(&mut state, "vm-preset:dev");
    assert_eq!(state.vm_hub_preset, extras::VmSizePreset::Dev);
    click(&mut state, "filter");
    assert!(state.ime_state().0);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(TextEvent::Commit("dev-1".into()))
    ));
    assert_eq!(state.vm_hub_name_input.value(), "dev-1");
    assert!(state.handle_input("kaze-panel", panel_key("f", true)));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(TextEvent::Commit("dock".into()))
    ));
    assert_eq!(state.settings.query(), "dock");
    assert_eq!(state.vm_hub_name_input.value(), "dev-1");
    assert!(!state.vm_settings_visible());
    assert!(state.handle_input("kaze-panel", panel_key("Escape", false)));
    assert!(state.vm_settings_visible());
    click(&mut state, "filter");
    assert!(state.handle_input("kaze-panel", panel_key("Escape", false)));
    assert_eq!(state.vm_hub_name_input.value(), "");
    assert!(state.vm_settings_visible());
    assert!(state.handle_input("kaze-panel", panel_key("Tab", false)));
    assert_eq!(state.vm_hub_tab, extras::VmHubTab::Instances);
    let generation = state.vm_hub_load_gen;
    assert!(state.handle_input("kaze-panel", panel_key("Tab", true)));
    assert_eq!(state.active_settings_page_index(), 0);
    assert_ne!(state.vm_hub_load_gen, generation);
    state.handle_action("panel-close vm")?;
    assert!(state.panel_manager.active().is_some());
    state.handle_action("settings-open vm")?;
    assert!(state.vm_settings_visible());
    state.handle_action("panel-toggle vm")?;
    assert!(state.panel_manager.active().is_none());
    state.handle_action("panel-toggle vm")?;
    state.handle_action("panel-toggle vm create")?;
    assert!(state.vm_settings_visible());
    assert_eq!(state.vm_hub_tab, extras::VmHubTab::Create);
    state.handle_action("panel-close vm")?;
    assert!(state.panel_manager.active().is_none());
    state.handle_action("settings-open vm")?;
    state.vm_hub_armed_delete = Some("demo".into());
    state.vm_hub_snaps_vm = Some("sample".into());
    state.handle_action("settings-open appearance")?;
    assert!(state.vm_hub_armed_delete.is_none());
    assert!(state.vm_hub_snaps_vm.is_none());
    Ok(())
}

#[test]
fn reported_vm_settings_keeps_keyboard_focus_on_the_sidebar() -> Result<(), String> {
    for key in ["Tab", "Space"] {
        let mut state = ShellGuiState::new();
        state.handle_action("settings-open vm")?;
        state.render_surface_specs(1920, 1080);
        assert!(state.handle_input("kaze-panel", panel_key("f", true)));
        assert_eq!(state.settings_focus.as_deref(), Some("search"));
        assert!(state.handle_input("kaze-panel", panel_key("Tab", false)));
        assert_eq!(state.settings_focus.as_deref(), Some("tab:0"));
        let vm_tab = state.vm_hub_tab;
        assert!(state.handle_input("kaze-panel", panel_key(key, false)));
        if key == "Tab" {
            assert_eq!(state.settings_focus.as_deref(), Some("tab:1"));
            assert_eq!(
                state.active_settings_page_index(),
                parity_session::SETTINGS_VM_TAB
            );
            assert_eq!(state.vm_hub_tab, vm_tab);
        } else {
            assert_eq!(state.active_settings_page_index(), 0);
        }
    }
    Ok(())
}

#[test]
fn vm_name_blur_drops_only_the_uncommitted_composition() -> Result<(), String> {
    let mut state = ShellGuiState::new();
    state.handle_action("panel-open vm create")?;
    let _ = state.render_surface_specs(1920, 1080);
    let text = |value: &str| InputEvent::TextInput(TextEvent::Commit(value.into()));
    let preedit = || InputEvent::TextInput(TextEvent::Preedit("draft".into()));
    assert!(state.handle_input("kaze-panel", text("devz")));
    for (key, control) in [("Tab", false), ("f", true)] {
        assert!(state.handle_input("kaze-panel", preedit()));
        assert!(state.vm_hub_name_input.preedit_cursor_range().is_some());
        assert!(state.handle_input("kaze-panel", panel_key(key, control)));
        assert!(state.vm_hub_name_input.preedit_cursor_range().is_none());
        assert_eq!(state.vm_hub_name_input.value(), "devz");
        if control {
            assert!(state.handle_input("kaze-panel", preedit()));
            assert!(state.settings_search_input.preedit_cursor_range().is_some());
            assert!(state.handle_input("kaze-panel", panel_key("Escape", false)));
        } else {
            assert!(state.handle_input("kaze-panel", panel_key("Tab", false)));
        }
    }
    assert!(state.handle_input("kaze-panel", text("-1")));
    assert_eq!(state.vm_hub_name_input.value(), "devz-1");
    assert_eq!(state.settings.query(), "");
    Ok(())
}

#[test]
fn mirror_bar_click_opens_optimizer_settings() -> Result<(), String> {
    use kaze_shell_bar::widget_gesture::Gesture;

    let bar = kaze_config::config_types::BarConfig::default();
    let mut legacy = kaze_config::config_types::WidgetConfig::default();
    legacy.tables.insert(
        "actions".into(),
        [("left".into(), "exec kaze-mirror --menu".into())].into(),
    );
    legacy.settings.insert(
        "tooltip".into(),
        kaze_config::widget_setting_value::WidgetSettingValue::String(
            "Mirror Optimizer (Left: Menu, Right: TUI)".into(),
        ),
    );
    for config in [None, Some(&legacy)] {
        let mut state = ShellGuiState::new();
        state.optimizer.view.mirror.loaded = true;
        state.optimizer.view.tune.loaded = true;
        state.handle_action("settings-open appearance")?;
        state.settings.set_query("clipboard");
        state.settings_search_input.set_value("clipboard");
        state.settings_focus = Some("search".into());
        let widget = kaze_shell_bar::widgets_shell::create_shell_widget(
            "mirror",
            "custom_button",
            &bar,
            config,
        )
        .expect("Mirror bar widget");
        let action = widget.bindings().find(Gesture::Left).expect("Mirror click");
        assert_eq!(
            action.command_line().as_deref(),
            Some("settings-open mirror")
        );
        assert_eq!(
            widget
                .bindings()
                .find(Gesture::Right)
                .and_then(WidgetAction::command_line)
                .as_deref(),
            Some("exec kaze-mirror --tui-window")
        );
        assert_eq!(
            widget.view(&Default::default()).tooltip,
            "Mirror Optimizer (Left: Settings, Right: TUI)"
        );
        state.apply_bar_event_for(
            &bar,
            None,
            BarEvent::WidgetAction {
                widget_name: "mirror".into(),
                action: action.clone(),
                anchor_x: 21.0,
                anchor_y: 12.0,
            },
            Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 42.0,
                height: 24.0,
            }),
        );
        assert_eq!(
            state.active_settings_page_index(),
            parity_session::SETTINGS_OPTIMIZER_TAB
        );
        assert_eq!(state.settings_subtab, 0);
        assert_eq!(state.settings.query(), "");
        assert_eq!(state.settings_focus, None);
        assert!(state.pending_bar_exec_commands.is_empty());
        assert!(!state.dmenu_active);
        let surfaces = state.render_surface_specs(1920, 1080);
        let panel = surfaces
            .iter()
            .find(|(spec, _)| spec.id == "kaze-panel")
            .expect("Settings window");
        assert_eq!(panel.0.namespace, "kaze-settings");
        assert_eq!(panel.0.role, LayerRole::Toplevel);
    }
    legacy
        .tables
        .get_mut("actions")
        .expect("actions")
        .insert("left".into(), "exec custom-mirror".into());
    let widget = kaze_shell_bar::widgets_shell::create_shell_widget(
        "mirror",
        "custom_button",
        &bar,
        Some(&legacy),
    )
    .expect("custom Mirror");
    assert_eq!(
        widget
            .bindings()
            .find(Gesture::Left)
            .and_then(WidgetAction::command_line)
            .as_deref(),
        Some("exec custom-mirror")
    );
    Ok(())
}

#[test]
fn vm_settings_quick_tools_button_opens_the_same_page() {
    for click_on_release in [false, true] {
        let mut state = ShellGuiState::new();
        state.click_on_release = click_on_release;
        state.panel_manager.open(PanelId::ControlCenter);
        state.control_center.active_tab = ControlCenterTab::System;
        state.cc_scroll = 2000.0;
        let _ = state.render_surface_specs(1920, 1080);
        let hit = state
            .last_panel_hits
            .iter()
            .find(|h| h.id == "sys-tool:vm")
            .expect("VMs quick tool");
        let position = center_point(hit.rect);
        let button = 0x110;
        assert!(state.handle_input("kaze-panel", InputEvent::Press { position, button }));
        assert_eq!(state.vm_settings_visible(), !click_on_release);
        let released = state.handle_input("kaze-panel", InputEvent::Release { position, button });
        assert!(!click_on_release || released);
        assert!(state.vm_settings_visible());
        assert_eq!(state.vm_hub_tab, extras::VmHubTab::Instances);
    }
}

#[test]
fn vm_settings_resize_keeps_actions_in_bounds_and_scroll_separate() -> Result<(), String> {
    let mut state = ShellGuiState::new();
    state.handle_action("settings-open vm")?;
    for (w, h) in [(1080, 918), (980, 680), (640, 480)] {
        state.settings_window_size = Some((w, h));
        state.vm_hub_tab = extras::VmHubTab::Create;
        state.vm_hub_scroll = 0.0;
        let _ = state.render_surface_specs(1920, 1080);
        let body = parity_session::settings_body_rect(w, h);
        assert_eq!(
            state
                .last_panel_hits
                .iter()
                .filter(|hit| hit.id == "close")
                .count(),
            1
        );
        for id in [
            "vm-tab:instances",
            "vm-tab:create",
            "vm-launch:alpine",
            "vm-sandbox:alpine",
            "vm-bg:alpine",
        ] {
            let hit = state
                .last_panel_hits
                .iter()
                .find(|h| h.id == id)
                .unwrap_or_else(|| panic!("missing {id} at {w}x{h}"));
            assert!(body.contains(center_point(hit.rect)));
            assert_eq!(
                state
                    .panel_hit(center_point(hit.rect))
                    .map(|h| h.id.as_str()),
                Some(id)
            );
        }
        if w == 640 {
            assert!(state.vm_hub_max_scroll() > 0.0);
            let before = state.settings_sidebar_scroll;
            assert!(state.handle_input(
                "kaze-panel",
                InputEvent::Scroll {
                    position: center_point(body),
                    dx: 0.0,
                    dy: 1.0
                }
            ));
            assert!(state.vm_hub_scroll > 0.0);
            assert_eq!(state.settings_sidebar_scroll, before);
            assert!(state.apply_scrollbar_offset("vm-hub-scrollbar", body.x, f32::MAX));
            assert_eq!(state.vm_hub_scroll, state.vm_hub_max_scroll());
            let _ = state.render_surface_specs(1920, 1080);
            assert!(state
                .last_panel_hits
                .iter()
                .any(|h| h.id == "vm-launch:fedora"));
        }
    }
    Ok(())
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
        margin_ends: kaze_config::config_types::LengthSpec::from_pixels(0),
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
    right_state.settings.config.shell.panel.launcher_position = "auto".into();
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
    bottom_state.settings.config.shell.panel.launcher_position = "auto".into();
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
        margin_ends: kaze_config::config_types::LengthSpec::from_pixels(0),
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
        Some(&PanelId::Custom("settings".into()))
    );
    assert!(state.vm_settings_visible());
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
        let controls: Vec<_> = panel
            .hits
            .iter()
            .filter(|hit| hit.id != "annotate:toolbar")
            .collect();
        assert_eq!(controls.len(), expected.len());
        for i in 0..controls.len() {
            for j in (i + 1)..controls.len() {
                let a = controls[i].rect;
                let b = controls[j].rect;
                let overlap_x = a.x < b.x + b.width - 0.1 && a.x + a.width > b.x + 0.1;
                let overlap_y = a.y < b.y + b.height - 0.1 && a.y + a.height > b.y + 0.1;
                assert!(
                    !(overlap_x && overlap_y),
                    "overlap between {} and {} at {w}x{h}",
                    controls[i].id,
                    controls[j].id
                );
            }
        }
    }
}

#[test]
fn annotation_toolbar_blocks_new_marks_but_not_canvas_origin_drags() {
    use kaze_capture::annotation_raster::BitmapText;

    let surface = "kaze-panel";
    for touch in [false, true] {
        let mut state = annotate_gesture_test_state();
        let hit = |id| {
            state
                .last_panel_hits
                .iter()
                .find(|h| h.id == id)
                .expect("painted annotation control")
                .rect
        };
        let l = hit("annotate:width:l");
        let brush = hit("annotate:tool:brush");
        let arrow = hit("annotate:tool:arrow");
        let readout = Point {
            x: l.x + l.width + 25.0,
            y: l.y + l.height * 0.5,
        };
        let padding = Point {
            x: l.x + 10.0,
            y: l.y - 3.0,
        };
        let inter_button_gap = Point {
            x: (brush.x + brush.width + arrow.x) * 0.5,
            y: brush.y + brush.height * 0.5,
        };
        let meta = touch.then_some(InputMeta::Touch);
        let export = |state: &mut ShellGuiState| {
            state
                .annotation_overlay
                .as_mut()
                .expect("frozen annotation overlay")
                .export(&BitmapText)
                .expect("in-memory output")
                .into_raw()
        };
        let before = export(&mut state);
        for anchor in [readout, padding, inter_button_gap, center_point(l)] {
            let end = Point {
                x: anchor.x + 38.0,
                y: anchor.y - 170.0,
            };
            annotate_gesture_press(&mut state, anchor, touch);
            let _ = state.handle_input_with_origin(surface, InputEvent::Move(end), meta);
            let _ = state.handle_input_with_origin(
                surface,
                InputEvent::Release {
                    position: end,
                    button: 0x110,
                },
                meta,
            );
            assert!(
                annotate_gesture_contents(&state).is_empty(),
                "toolbar-origin stroke at {anchor:?}, touch={touch}"
            );
        }
        assert!(export(&mut state) == before, "toolbar changed the export");
        assert_eq!(
            state
                .annotation_overlay
                .as_ref()
                .expect("overlay")
                .tools
                .width(),
            14.0
        );

        let start = Point {
            x: readout.x,
            y: readout.y - 65.0,
        };
        let end = Point {
            x: readout.x,
            y: readout.y + 65.0,
        };
        annotate_gesture_press(&mut state, start, touch);
        assert!(state.handle_input_with_origin(surface, InputEvent::Move(end), meta));
        annotate_gesture_release(&mut state, end, touch);
        assert_eq!(annotate_gesture_contents(&state).len(), 1);
        assert!(export(&mut state) != before, "canvas-origin stroke missing");
        assert!(state.pending_clipboard_ops.is_empty());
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
fn keybinds_arrow_navigation_and_page_end_reveal_entire_row() {
    let mut state = make_test_keybinds_state();
    state.motion.sync_config(false, 1.0, true);
    let shell = &mut state.settings.config.shell;
    shell.button_borders = false;
    shell.card_borders = false;
    shell.popup_borders = false;
    shell.corner_radius_scale = 1.25;
    state.settings.config.accessibility.ui_scale = 1.25;
    state.keybinds_items = (0..24)
        .map(|i| {
            (
                "Windows".into(),
                format!("Super+{i}"),
                format!("Action {i}"),
            )
        })
        .collect();
    state
        .keybinds_items
        .push(("Shell".into(), "Super+A".into(), "Launcher".into()));
    let mut navigate = |key: &str, count, expected| {
        for _ in 0..count {
            assert!(state.handle_input(
                "kaze-panel",
                InputEvent::KeyPress {
                    key: key.into(),
                    modifiers: Default::default(),
                },
            ));
        }
        assert_eq!(state.keybinds_selected, Some(expected));
        let panel = state
            .render_parity_panel(&PanelId::Custom("keybinds".into()), 1920, 1080)
            .expect("keybinds renders");
        let row = panel
            .hits
            .iter()
            .find(|h| h.id == format!("kb-item:{expected}"))
            .expect("selected row is visible");
        assert_eq!(row.rect.height, 26.0 * 1.25);
    };
    navigate("Down", 23, 23);
    navigate("Page_Down", 3, 23);
    navigate("Down", 1, 24);
    navigate("Up", 1, 23);
}

#[test]
fn keybinds_escape_reveals_the_retained_match_or_resets_empty_results() {
    let panel = PanelId::Custom("keybinds".into());
    let esc = InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Default::default(),
    };
    for (query, selected, restored) in [("Action 23", Some(23), 23), ("Missing", None, 0)] {
        let mut state = make_test_keybinds_state();
        state.motion.sync_config(false, 1.0, true);
        state.keybinds_items = (0..24)
            .map(|i| {
                (
                    "Windows".into(),
                    format!("Super+{i}"),
                    format!("Action {i}"),
                )
            })
            .collect();
        assert!(state.handle_input(
            "kaze-panel",
            InputEvent::TextInput(TextEvent::Commit(query.into())),
        ));
        assert_eq!(state.keybinds_selected, selected);
        assert_eq!(state.keybinds_scroll, 0.0);
        assert!(state.handle_input("kaze-panel", esc.clone()));
        assert_eq!(state.panel_manager.active(), Some(&panel));
        assert!(state.keybinds_input.value().is_empty());
        assert_eq!(state.keybinds_selected, Some(restored));
        let view = state
            .render_parity_panel(&panel, 1920, 1080)
            .expect("keybinds");
        let id = format!("kb-item:{restored}");
        let hit = view.hits.iter().find(|h| h.id == id).expect("row visible");
        assert_eq!(hit.rect.height, 26.0);
        assert!(state.handle_input("kaze-panel", esc.clone()));
        assert!(state.panel_manager.active().is_none());
    }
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

    state.request_clipboard_delete(2, false);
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
fn clipboard_reopen_and_filter_reset_the_rendered_scroll() {
    for command in ["reopen", "pinned", "query"] {
        let mut state = ShellGuiState::new();
        state.clipboard.entries = (0..40)
            .map(|i| ClipboardEntry {
                text: format!("Sample {i}"),
                pinned: i < 18,
            })
            .collect();
        state.open_panel_and_sync(PanelId::Clipboard);
        state.rendered_panel = Some(PanelId::Clipboard);
        state.clipboard_scroll = 1200.0;
        assert_eq!(
            state.motion.sync_clipboard_scroll(state.clipboard_scroll),
            1200.0
        );
        state.motion.enable_live(1.0);
        state.motion.sync_config(true, 1.0, false);
        match command {
            "pinned" => {
                state.parity_clipboard_action("clip-filter:pinned");
            }
            "query" => {
                assert!(state.handle_input(
                    "kaze-panel",
                    InputEvent::TextInput(TextEvent::Commit("Sample".into())),
                ));
            }
            _ => {
                state.close_panel_and_sync();
                state.open_panel_and_sync(PanelId::Clipboard);
            }
        }
        assert_eq!(state.clipboard_scroll, 0.0);
        let panel = state
            .render_parity_panel(&PanelId::Clipboard, 1920, 1080)
            .expect("clipboard");
        assert_eq!(state.clipboard_metrics.history.offset, 0.0, "{command}");
        assert!(panel.hits.iter().any(|h| h.id == "entry:0"));
        assert_eq!(state.motion.sync_clipboard_scroll(120.0), 0.0);
    }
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
    state.clipboard_confirm_clear = Some(state.clipboard_generation);

    let esc = InputEvent::KeyPress {
        key: "Escape".into(),
        modifiers: Modifiers::default(),
    };
    assert!(state.handle_input("kaze-panel", esc.clone()));
    assert!(state.clipboard_confirm_clear.is_none());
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
    assert!(state.pending_delete_matches(0));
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
    assert!(state.pending_delete_matches(0));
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
        Some(PendingClipboardOp::Copy(_, _))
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

fn settings_rail_assert_visible(state: &mut ShellGuiState, id: &str) -> Rect {
    let _ = state.render_surface_specs(1920, 1080);
    let row = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == id)
        .unwrap_or_else(|| panic!("missing rail hit {id}"))
        .rect;
    assert_eq!(row.height, 38.0, "clipped rail hit {id}");
    assert_eq!(
        state.panel_hit(center_point(row)).map(|h| h.id.as_str()),
        Some(id)
    );
    row
}

#[test]
fn settings_resize_keeps_visible_content_focus_and_draft_without_undoing_wheel() {
    for page in [3, 9] {
        let mut state = ShellGuiState::new();
        state.motion.sync_config(false, 1.0, true);
        state.settings_window_size = Some((1080, 918));
        state.open_panel_and_sync(PanelId::Custom("settings".into()));
        state.select_settings_page(page);
        let _ = state.render_surface_specs(1920, 1080);
        assert!(state.handle_input("kaze-panel", panel_key("ISO_Left_Tab", false)));
        let id = state.settings_focus.clone().expect("last control");
        let row = |state: &mut ShellGuiState| {
            let _ = state.render_surface_specs(1920, 1080);
            state
                .last_panel_hits
                .iter()
                .find(|h| h.id == id)
                .map(|h| h.rect)
        };
        let initial = row(&mut state).expect("visible before shrinking");
        if page == 9 {
            let (path, input) = state.settings_text_input.as_mut().expect("keybind editor");
            assert_eq!(path, "keybinds.copy");
            input.set_value("Ctrl+test");
            input.set_selection(2, 5);
        }
        for size in [(640, 480), (1080, 918), (640, 918), (640, 480)] {
            state.settings_window_size = Some(size);
            let hit = row(&mut state).expect("still visible");
            let view = state.with_settings_layout(parity_session::settings_content_viewport);
            assert_eq!(state.settings_focus.as_ref(), Some(&id));
            assert_eq!(hit.height, initial.height);
            assert!(hit.y >= view.y && hit.y + hit.height <= view.y + view.height);
            assert!(state.settings_scroll <= state.settings_content_max_scroll());
            if page == 9 {
                let (path, input) = state.settings_text_input.as_ref().expect("editing");
                assert_eq!(path, "keybinds.copy");
                assert!(input.focused() && state.ime_state().0);
                assert_eq!(input.value(), "Ctrl+test");
                assert_eq!(input.selection(), Some(2..5));
            }
        }
        let position = center_point(row(&mut state).expect("visible after resize"));
        assert!(state.handle_input(
            "kaze-panel",
            InputEvent::Scroll {
                position,
                dx: 0.,
                dy: -60.
            }
        ));
        assert_eq!(state.settings_scroll, 0.0);
        assert!(row(&mut state).is_none());
        assert!(row(&mut state).is_none());
        state.settings_window_size = Some((700, 500));
        let _ = row(&mut state);
        assert_eq!(state.settings_scroll, 0.0);
    }
}

#[test]
fn settings_rail_reveals_keyboard_and_deep_link_after_resize() -> Result<(), String> {
    let mut state = ShellGuiState::new();
    state.settings_window_size = Some((640, 480));
    state.handle_action("settings-open appearance")?;
    settings_rail_assert_visible(&mut state, "tab:0");
    assert_eq!(state.settings_sidebar_scroll, 0.0);
    assert!(state.handle_input("kaze-panel", panel_key("9", true)));
    assert!(state.handle_input("kaze-panel", panel_key("Tab", true)));
    assert_eq!(state.active_settings_page_index(), 9);
    settings_rail_assert_visible(&mut state, "tab:9");
    assert!(state.handle_input("kaze-panel", panel_key("1", true)));
    settings_rail_assert_visible(&mut state, "tab:0");
    state.settings_window_size = Some((1080, 918));
    state.handle_action("settings-open system")?;
    settings_rail_assert_visible(&mut state, "tab:9");
    assert_eq!(state.settings_sidebar_scroll, 0.0);
    state.settings_window_size = Some((640, 480));
    settings_rail_assert_visible(&mut state, "tab:9");
    Ok(())
}

#[test]
fn settings_rail_preserves_wheel_and_search_then_reveals_on_reopen() -> Result<(), String> {
    let mut state = ShellGuiState::new();
    state.settings.config.accessibility.font_scale = 2.0;
    state.settings_window_size = Some((640, 480));
    state.handle_action("settings-open system")?;
    let row = settings_rail_assert_visible(&mut state, "tab:9");
    let wheel = InputEvent::Scroll {
        position: center_point(row),
        dx: 0.0,
        dy: -12.0,
    };
    assert!(state.handle_input("kaze-panel", wheel));
    state.settings.set_query("time");
    let _ = state.render_surface_specs(1920, 1080);
    assert_eq!(state.settings_sidebar_scroll, 0.0);
    state.settings.set_query("");
    let _ = state.render_surface_specs(1920, 1080);
    assert_eq!(state.settings_sidebar_scroll, 0.0);
    state.settings_menu_open = true;
    state.settings_window_size = Some((640, 512));
    let _ = state.render_surface_specs(1920, 1080);
    assert_eq!(state.settings_sidebar_scroll, 0.0);
    state.settings_menu_open = false;
    let row = settings_rail_assert_visible(&mut state, "tab:9");
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Scroll {
            position: center_point(row),
            dx: 0.0,
            dy: -12.0
        }
    ));
    assert_eq!(state.settings_sidebar_scroll, 0.0);
    state.handle_action("settings-close")?;
    state.handle_action("settings-open system")?;
    settings_rail_assert_visible(&mut state, "tab:9");
    let position = center_point(settings_rail_assert_visible(&mut state, "tab:8"));
    let button = 0x110;
    assert!(state.handle_input("kaze-panel", InputEvent::Press { position, button }));
    let _ = state.handle_input("kaze-panel", InputEvent::Release { position, button });
    assert_eq!(state.active_settings_page_index(), 8);
    settings_rail_assert_visible(&mut state, "tab:8");
    Ok(())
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
    let frozen = kaze_render::core::Texture::new(100, 100, pixels);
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
fn overview_keyboard_keeps_window_identity_after_compositor_changes() {
    let surface = "kaze-panel";
    for mode in ["prior", "reorder", "removed", "workspace", "filter"] {
        let mut state = ShellGuiState::new();
        state.motion.sync_config(false, 1.0, true);
        state.workspaces = [(1, "Code"), (2, "Web")]
            .into_iter()
            .map(|(id, name)| Workspace {
                id,
                name: name.into(),
                ..Default::default()
            })
            .collect();
        state.running_windows = ["Alpha", "Beta", "Gamma"]
            .into_iter()
            .map(|name| LiveWindow {
                id: name.into(),
                workspace: "1".into(),
                app_id: "demo".into(),
                title: name.into(),
                urgent: false,
                focused: false,
            })
            .collect();
        state.open_panel_and_sync(PanelId::Overview);
        if mode == "filter" {
            assert!(state.handle_input(
                surface,
                InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("Code".into()))
            ));
        }
        for _ in 0..2 {
            assert!(state.handle_input(surface, panel_key("Tab", false)));
        }
        let marker = |state: &mut ShellGuiState| {
            let _ = state.render_surface_specs(1920, 1080);
            state
                .last_panel_hits
                .iter()
                .find_map(|h| h.id.strip_prefix("overview-win-close:").map(str::to_owned))
        };
        assert_eq!(marker(&mut state).as_deref(), Some("Beta"));
        state.dirty_surfaces.clear();
        let mut windows = state.running_windows.clone();
        let mut workspaces = state.workspaces.clone();
        match mode {
            "reorder" => windows.swap(0, 1),
            "removed" => windows.retain(|w| w.id != "Beta"),
            "workspace" => workspaces.swap(0, 1),
            _ => windows.retain(|w| w.id != "Alpha"),
        }
        state.replace_workspace_snapshot(workspaces, windows);
        assert!(state.dirty_surfaces.contains("kaze-panel"));
        if mode == "removed" {
            state.handle_input(surface, panel_key("w", true));
            assert!(state.pending_close_window.is_none());
            assert!(state.handle_input(surface, panel_key("Enter", false)));
            assert!(
                state.pending_workspace_switch.is_none() && state.pending_focus_window.is_none()
            );
            assert_eq!(marker(&mut state), None);
            assert!(state.handle_input(surface, panel_key("Tab", false)));
            assert!(state.handle_input(surface, panel_key("Enter", false)));
            assert_eq!(state.pending_focus_window.as_deref(), Some("Alpha"));
        } else if mode == "prior" || mode == "filter" {
            assert!(state.handle_input(surface, panel_key("w", true)));
            assert_eq!(state.pending_close_window.as_deref(), Some("Beta"));
        } else {
            assert_eq!(marker(&mut state).as_deref(), Some("Beta"));
            assert!(state.handle_input(surface, panel_key("Enter", false)));
            assert_eq!(state.pending_focus_window.as_deref(), Some("Beta"));
        }
    }
}

#[test]
fn overview_keyboard_targets_the_visible_search_results() {
    let open = |query: &str| {
        let mut state = ShellGuiState::new();
        state.workspaces = [(1, "Draft"), (2, "Review")]
            .into_iter()
            .map(|(id, name)| Workspace {
                id,
                name: name.into(),
                ..Default::default()
            })
            .collect();
        state.running_windows = [
            ("101", "1", "org.kaze.Editor", "Plan"),
            ("202", "2", "org.kaze.Viewer", "Editor notes"),
        ]
        .into_iter()
        .map(|(id, workspace, app_id, title)| LiveWindow {
            id: id.into(),
            workspace: workspace.into(),
            app_id: app_id.into(),
            title: title.into(),
            urgent: false,
            focused: false,
        })
        .collect();
        state.open_panel_and_sync(PanelId::Overview);
        state.handle_input(
            "kaze-panel",
            InputEvent::TextInput(kaze_ui::input::TextEvent::Commit(query.into())),
        );
        state
    };
    for (query, expected) in [
        ("EDITOR", Some("101")),
        ("  org.kaze.Editor ", Some("101")),
        ("Draft", Some("101")),
        ("Editor notes", Some("202")),
        ("101", None),
        ("No match", None),
    ] {
        let mut state = open(query);
        state.handle_input("kaze-panel", panel_key("Tab", false));
        let _ = state.render_surface_specs(1920, 1080);
        let marker = state
            .last_panel_hits
            .iter()
            .find_map(|hit| hit.id.strip_prefix("overview-win-close:"));
        assert_eq!(marker, expected, "{query}");
        state.handle_input("kaze-panel", panel_key("Enter", false));
        assert_eq!(state.pending_focus_window.as_deref(), expected, "{query}");
        assert!(state.pending_workspace_switch.is_none());
        assert_eq!(state.panel_manager.active().is_some(), expected.is_none());
    }
    let mut state = open("EDITOR");
    state.handle_input("kaze-panel", panel_key("KP_2", true));
    assert_eq!(state.pending_workspace_switch.as_deref(), Some("2"));
}

#[test]
fn overview_search_clear_layered_escape_and_ctrl_digit_jump() {
    use kaze_ui::input::Modifiers;

    let mut state = ShellGuiState::new();
    state.workspaces = vec![
        Workspace {
            selector: String::new(),
            coordinate: None,
            occupied: false,
            urgent: false,
            id: 1,
            name: "1: Code".to_owned(),
            active: true,
        },
        Workspace {
            selector: String::new(),
            coordinate: None,
            occupied: false,
            urgent: false,
            id: 2,
            name: "2: Web".to_owned(),
            active: false,
        },
    ];
    state.running_windows = vec![
        LiveWindow {
            urgent: false,
            id: "w1".to_owned(),
            app_id: "foot".to_owned(),
            title: "Terminal".to_owned(),
            workspace: "1".to_owned(),
            focused: true,
        },
        LiveWindow {
            urgent: false,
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
        selector: String::new(),
        coordinate: None,
        occupied: false,
        urgent: false,
        id: 1,
        name: "1: Code".to_owned(),
        active: true,
    }];
    state.running_windows = vec![
        LiveWindow {
            urgent: false,
            id: "win-alpha".to_owned(),
            app_id: "foot".to_owned(),
            title: "Alpha".to_owned(),
            workspace: "1".to_owned(),
            focused: true,
        },
        LiveWindow {
            urgent: false,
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
fn theme_hub_release_requires_the_same_visible_card() {
    let surface = "kaze-panel";
    for (scale, width, height) in [(1.0, 1920, 1080), (1.25, 1536, 864), (1.5, 1280, 720)] {
        let mut state = ShellGuiState::new();
        state.live_mode = false;
        state.click_on_release = true;
        state.motion.set_scale(scale);
        state.motion.sync_config(false, 1.0, true);
        let panel = PanelId::Custom("theme-hub".into());
        state.panel_manager.open(panel);
        state.theme_hub_palettes = vec![
            ("stub-a".into(), "A".into(), "Test".into(), [[0.0; 3]; 6]),
            ("stub/b".into(), "B".into(), "Test".into(), [[0.0; 3]; 6]),
        ];
        for case in [
            "scroll",
            "tab",
            "tab-pending",
            "query-pending",
            "query-stable",
            "cancel",
            "right",
            "same",
            "stable",
            "palette-stable",
            "palette-tab-pending",
        ] {
            state.theme_hub_active_style = "dynamic-island".into();
            let palette = case.starts_with("palette-");
            state.theme_hub_tab = if palette {
                extras::ThemeHubTab::Palettes
            } else {
                extras::ThemeHubTab::Styles
            };
            state.theme_hub_scroll = 0.0;
            state.theme_hub_input.set_value("");
            state.mark_panel_dirty();
            let _ = state.render_surface_specs(width, height);
            let pressed_id = if palette {
                "hub-palette:stub/b"
            } else {
                "hub-style:swiss-grid"
            };
            let position = center_point(
                state
                    .last_panel_hits
                    .iter()
                    .find(|h| h.id == pressed_id)
                    .expect("theme card")
                    .rect,
            );
            let button = if case == "right" { 0x111 } else { 0x110 };
            assert!(state.handle_input(surface, InputEvent::Press { position, button }));
            match case {
                "scroll" | "same" => {
                    let dy = if case == "scroll" { 3.0 } else { 1.0 };
                    assert!(state.handle_input(
                        surface,
                        InputEvent::Scroll {
                            position,
                            dx: 0.0,
                            dy
                        }
                    ));
                }
                "tab" | "tab-pending" | "palette-tab-pending" => {
                    assert!(state.handle_input(
                        surface,
                        InputEvent::KeyPress {
                            key: "Tab".into(),
                            modifiers: Default::default()
                        }
                    ));
                    assert_eq!(
                        state.theme_hub_tab,
                        if palette {
                            extras::ThemeHubTab::Styles
                        } else {
                            extras::ThemeHubTab::Palettes
                        }
                    );
                }
                "query-stable" => {
                    assert!(state.handle_input(
                        surface,
                        InputEvent::TextInput(TextEvent::Commit("angular".into()))
                    ));
                    assert_eq!(state.theme_hub_filtered_count(), 4);
                }
                "query-pending" => {
                    assert!(state.handle_input(
                        surface,
                        InputEvent::TextInput(TextEvent::Commit("rail".into()))
                    ));
                    assert_eq!(state.theme_hub_filtered_count(), 2);
                }
                "cancel" => {
                    state.handle_input(surface, InputEvent::TouchCancel);
                }
                _ => {}
            }
            if !case.ends_with("-pending") {
                let _ = state.render_surface_specs(width, height);
                let expected_hit = match case {
                    "scroll" => "hub-style:ghost-zero",
                    "tab" => "hub-palette:stub/b",
                    _ => pressed_id,
                };
                assert_eq!(
                    state.panel_hit(position).expect("visible card").id,
                    expected_hit,
                    "{case} {scale}"
                );
            }
            let release = InputEvent::Release { position, button };
            let handled = state.handle_input(surface, release.clone());
            if palette {
                assert_eq!(handled, case == "palette-stable", "{case} {scale}");
            }
            let expected = if matches!(case, "stable" | "same" | "query-stable") {
                "swiss-grid"
            } else {
                "dynamic-island"
            };
            assert_eq!(state.theme_hub_active_style, expected, "{case} {scale}");
            assert!(state.pressed_target.is_none());
            state.theme_hub_active_style = "dynamic-island".into();
            state.handle_input(surface, release);
            assert_eq!(state.theme_hub_active_style, "dynamic-island");
        }
    }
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
fn switcher_wheel_tracks_stationary_close_hover_until_leave() {
    use kaze_config::config_types::WindowSwitcherStyle;
    for style in [WindowSwitcherStyle::Compact, WindowSwitcherStyle::Carousel] {
        let mut state = ShellGuiState::new();
        state.motion.sync_config(false, 1.0, true);
        state.settings.config.shell.window_switcher.style = style;
        state.switcher.set_windows(
            (0..5)
                .map(|n| (format!("w{n}"), format!("App {n}")))
                .collect(),
        );
        state.panel_manager.open(PanelId::Switcher);
        let surface = "kaze-panel";
        let hit = |state: &ShellGuiState, id: &str| {
            center_point(
                state
                    .last_panel_hits
                    .iter()
                    .find(|h| h.id == id)
                    .expect("switcher hit")
                    .rect,
            )
        };
        let _ = state.render_surface_specs(1920, 1080);
        for id in ["window:0", "close:0"] {
            let position = hit(&state, id);
            assert!(state.handle_input(surface, InputEvent::Move(position)));
            let _ = state.render_surface_specs(1920, 1080);
        }
        let position = hit(&state, "close:0");
        assert!(state.handle_input(
            surface,
            InputEvent::Scroll {
                position,
                dx: 0.0,
                dy: 1.0
            }
        ));
        let _ = state.render_surface_specs(1920, 1080);
        assert_eq!(state.switcher.selected, 1);
        assert_eq!(state.panel_hover.as_deref(), Some("close:1"));
        assert_eq!(
            state.panel_hit(position).map(|hit| hit.id.as_str()),
            Some("close:1")
        );
        assert!(!state.last_panel_hits.iter().any(|h| h.id == "close:0"));
        assert!(state.handle_input(surface, InputEvent::Leave));
        let _ = state.render_surface_specs(1920, 1080);
        assert!(state.panel_hover.is_none() && state.panel_scroll_hover.is_none());
        assert!(!state
            .last_panel_hits
            .iter()
            .any(|h| h.id.starts_with("close:")));
        assert!(state.pending_close_window.is_none() && state.pending_focus_window.is_none());
    }
}

#[test]
fn opening_switcher_routes_only_visible_windows_and_keeps_cancel() {
    use kaze_config::config_types::WindowSwitcherStyle;
    use kaze_ui::input::Modifiers;

    for style in [
        WindowSwitcherStyle::Carousel,
        WindowSwitcherStyle::Compact,
        WindowSwitcherStyle::Grid,
        WindowSwitcherStyle::Icons,
    ] {
        let mut state = ShellGuiState::new();
        state.click_on_release = true;
        state.settings.config.shell.window_switcher.style = style;
        state.switcher.windows = (0..5)
            .map(|i| (format!("demo-{i}"), format!("Demo {i}")))
            .collect();
        state.motion.enable_live(1.0);
        state.motion.sync_config(true, 1.0, false);
        state.motion.set_gpu_transitions(true);
        state.panel_manager.open(PanelId::Switcher);
        let surface = "kaze-panel";
        let hidden = state
            .render_surface_specs(1920, 1080)
            .into_iter()
            .find(|(spec, _)| spec.id == surface)
            .expect("switcher")
            .1;
        assert!(hidden.transition.is_some());
        let hit = |id: &str| {
            state
                .last_panel_hits
                .iter()
                .find(|hit| hit.id == id)
                .expect("switcher hit")
                .rect
        };
        let center = center_point(hit("window:1"));
        let background = Point { x: 4.0, y: 4.0 };
        let press = |position, button| InputEvent::Press { position, button };
        let release = |position, button| InputEvent::Release { position, button };
        let mut shown = hidden.clone();
        shown.transition = None;
        if style == WindowSwitcherStyle::Carousel {
            let overlap = Point {
                x: hit("window:0").x + 2.0,
                y: hit("window:4").y + 16.0,
            };
            assert!(hit("window:4").contains(overlap));
            let mut shifted = shown.clone();
            shifted.transition = Some(kaze_render::scene::SurfaceTransition {
                translate_x: 4.0,
                ..Default::default()
            });
            state.motion.record_panel_pose(&shifted);
            state.handle_input(surface, press(overlap, 1));
            assert_eq!(
                state
                    .pressed_target
                    .as_ref()
                    .map(|target| target.hit_id.as_str()),
                Some("window:4")
            );
            state.motion.record_panel_pose(&shown);
            state.handle_input(surface, release(overlap, 1));
            assert!(state.pending_focus_window.is_none());
            assert_eq!(state.panel_manager.active(), Some(&PanelId::Switcher));
        }
        state.motion.record_panel_pose(&shown);
        state.handle_input(surface, press(center, 1));
        state.motion.record_panel_pose(&hidden);
        state.handle_input(surface, release(center, 1));
        assert!(state.pressed_target.is_none());
        for button in [2, 3] {
            state.handle_input(surface, press(center, button));
            state.handle_input(surface, release(center, button));
        }
        assert_eq!(state.panel_manager.active(), Some(&PanelId::Switcher));
        assert!(state.pending_focus_window.is_none() && state.pending_close_window.is_none());
        let mut edge = shown.clone();
        edge.transition = Some(kaze_render::scene::SurfaceTransition {
            scale_x: 0.99964,
            pivot_x: 960.0,
            ..Default::default()
        });
        let left = Point { x: 0.0, y: 540.0 };
        let right = Point {
            x: 1919.99,
            y: 540.0,
        };
        for (scene, position) in [
            (&hidden, center),
            (&hidden, background),
            (&edge, left),
            (&edge, right),
            (&shown, background),
            (&shown, left),
            (&shown, right),
        ] {
            state.panel_manager.open(PanelId::Switcher);
            state.motion.record_panel_pose(scene);
            state.handle_input(surface, press(position, 1));
            assert_eq!(
                state
                    .pressed_target
                    .as_ref()
                    .map(|target| target.hit_id.as_str()),
                Some("cancel")
            );
            state.handle_input(surface, release(position, 1));
            assert!(state.panel_manager.active().is_none());
            assert!(state.pending_focus_window.is_none() && state.pending_close_window.is_none());
        }
        state.panel_manager.open(PanelId::Switcher);
        state.motion.record_panel_pose(&hidden);
        state.handle_input(
            surface,
            InputEvent::KeyPress {
                key: "Escape".into(),
                modifiers: Modifiers::default(),
            },
        );
        assert!(state.panel_manager.active().is_none());
        state.panel_manager.open(PanelId::Switcher);
        state.motion.record_panel_pose(&shown);
        state.handle_input(surface, press(center, 1));
        state.handle_input(surface, release(center, 1));
        assert_eq!(state.pending_focus_window.as_deref(), Some("demo-1"));
        assert!(state.panel_manager.active().is_none());
        state.panel_manager.open(PanelId::Switcher);
        state.motion.sync_config(true, 1.0, true);
        state.handle_input(surface, press(left, 1));
        state.handle_input(surface, release(left, 1));
        assert!(state.panel_manager.active().is_none());
        state.panel_manager.open(PanelId::Switcher);
        state.handle_input(surface, press(center, 2));
        assert_eq!(state.pending_close_window.as_deref(), Some("demo-1"));
    }
}

#[test]
fn opening_switcher_invalidates_stale_card_hits_only() {
    let mut state = ShellGuiState::new();
    state.click_on_release = true;
    state.settings.config.shell.window_switcher.style =
        kaze_config::config_types::WindowSwitcherStyle::Grid;
    state.settings.config.shell.window_switcher.mru = false;
    let window = |i: usize| LiveWindow {
        id: format!("demo-{i}"),
        title: format!("Demo {i}"),
        app_id: "fixture".into(),
        workspace: "1".into(),
        focused: false,
        urgent: false,
    };
    state.running_windows = (0..5).map(window).collect();
    state.switcher_scope = "all".into();
    state.open_panel_and_sync(PanelId::Switcher);
    let surface = "kaze-panel";
    let draw = |state: &mut ShellGuiState| {
        let _ = state.render_surface_specs(1920, 1080);
        center_point(
            state
                .last_panel_hits
                .iter()
                .find(|hit| hit.id == "window:1")
                .expect("second window")
                .rect,
        )
    };
    let press = |position, button| InputEvent::Press { position, button };
    let release = |position, button| InputEvent::Release { position, button };
    let pos = draw(&mut state);
    state.handle_input(surface, press(pos, 1));
    assert!(state.pressed_target.is_some());
    state.running_windows[1].title = "Updated".into();
    state.rebuild_switcher_windows();
    assert!(state.pressed_target.is_some());
    state.running_windows.swap(1, 2);
    state.rebuild_switcher_windows();
    state.handle_input(surface, release(pos, 1));
    assert!(state.pending_focus_window.is_none());
    let stale = |state: &mut ShellGuiState, p| {
        for button in [1, 2, 3] {
            state.handle_input(surface, press(p, button));
            assert!(state.pressed_target.is_none());
            state.handle_input(surface, release(p, button));
            assert!(state.pending_close_window.is_none() && state.pending_focus_window.is_none());
            assert_eq!(state.panel_manager.active(), Some(&PanelId::Switcher));
        }
    };
    stale(&mut state, pos);
    let pos = draw(&mut state);
    state.running_windows.push(window(5));
    state.rebuild_switcher_windows();
    stale(&mut state, pos);
    let pos = draw(&mut state);
    assert!(state.close_switcher_window_at(0));
    assert_eq!(state.pending_close_window.take().as_deref(), Some("demo-0"));
    stale(&mut state, pos);
    let bg = Point { x: 4.0, y: 4.0 };
    state.handle_input(surface, press(bg, 1));
    state.running_windows.clear();
    state.rebuild_switcher_windows();
    state.handle_input(surface, release(bg, 1));
    assert!(state.panel_manager.active().is_none());
    assert!(state.switcher.windows.is_empty());
    state.panel_manager.open(PanelId::Switcher);
    let _ = state.render_surface_specs(1920, 1080);
    state.running_windows = (6..11).map(window).collect();
    state.switcher_scope = "all".into();
    state.rebuild_switcher_windows();
    let pos = draw(&mut state);
    state.handle_input(surface, press(pos, 1));
    state.handle_input(surface, release(pos, 1));
    assert_eq!(state.pending_focus_window.as_deref(), Some("demo-7"));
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
            selector: String::new(),
            coordinate: None,
            occupied: false,
            urgent: false,
            id: 1,
            name: "1".to_owned(),
            active: true,
        },
        Workspace {
            selector: String::new(),
            coordinate: None,
            occupied: false,
            urgent: false,
            id: 2,
            name: "2".to_owned(),
            active: false,
        },
    ];
    state.running_windows = (1..=7)
        .map(|i| LiveWindow {
            urgent: false,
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
fn calendar_link_release_requires_same_date_and_event() {
    let surface = "kaze-panel";
    let start = 1_781_520_000;
    let event = |name: &str, days: i64| CalendarEvent {
        id: name.into(),
        title: name.into(),
        web_url: format!("https://example.invalid/{name}"),
        start: start + days * 86400,
        end: start + days * 86400 + 3600,
        ..Default::default()
    };
    for case in [
        "pre-press",
        "close",
        "month",
        "before-redraw",
        "day",
        "changed-url",
        "refresh",
        "return",
        "reenter",
    ] {
        let mut state = ShellGuiState::new();
        state.click_on_release = true;
        state
            .settings
            .config
            .control_center
            .calendar_tab
            .hide_past_events = false;
        state.calendar.year = 2026;
        state.calendar.month = 6;
        state.calendar.selected_day = format_local_unix_time(start, "%d")
            .parse()
            .expect("fixture day");
        state.calendar.events = vec![event("Alpha", 0), event("Tomorrow", 1), event("Beta", 30)];
        state.panel_manager.open(PanelId::Calendar);
        let _ = state.render_surface_specs(1920, 1080);
        let position = center_point(
            state
                .last_panel_hits
                .iter()
                .find(|h| h.id == "event-link:0")
                .expect("event link")
                .rect,
        );
        if case == "pre-press" {
            state.calendar.events[0] = event("Gamma", 0);
        }
        assert!(state.handle_input(
            surface,
            InputEvent::Press {
                position,
                button: 0x110
            }
        ));
        match case {
            "pre-press" => {}
            "close" => {
                assert!(state.handle_input(surface, panel_key("Escape", false)));
                assert!(state.rendered_calendar_links.is_empty());
            }
            "day" => {
                assert!(state.handle_input(surface, panel_key("Right", false)));
            }
            "changed-url" => state.calendar.events[0].web_url.push_str("/updated"),
            "refresh" => state.calendar.events[0] = event("Gamma", 0),
            "reenter" => {
                state.handle_input(surface, InputEvent::Move(Point { x: 4.0, y: 4.0 }));
                state.handle_input(surface, InputEvent::Move(position));
            }
            _ => {
                assert!(state.handle_input(surface, panel_key("PageDown", false)));
                if case == "return" {
                    let _ = state.render_surface_specs(1920, 1080);
                    assert!(state.handle_input(surface, panel_key("PageUp", false)));
                }
            }
        }
        if !matches!(case, "before-redraw" | "pre-press") {
            let _ = state.render_surface_specs(1920, 1080);
        }
        assert!(state.pending_clipboard_ops.is_empty());
        state.handle_input(
            surface,
            InputEvent::Release {
                position,
                button: 0x110,
            },
        );
        assert!(state.pressed_target.is_none());
        if matches!(case, "return" | "reenter") {
            assert!(
                matches!(state.pending_clipboard_ops.as_slice(),[PendingClipboardOp::CopyText(url)] if url=="https://example.invalid/Alpha")
            );
        } else {
            assert!(state.pending_clipboard_ops.is_empty(), "{case}");
            assert!(!state
                .notifications
                .items
                .iter()
                .any(|n| n.data.summary == "Event link copied"));
        }
    }
}

#[test]
fn calendar_release_requires_the_same_rendered_month_and_day() {
    let surface = "kaze-panel";
    let key = |key: &str| InputEvent::KeyPress {
        key: key.to_owned(),
        modifiers: Default::default(),
    };
    for (month, day, redraw, return_to_month) in [
        (1, 31, false, false),
        (1, 31, true, false),
        (2, 14, true, false),
        (1, 31, true, true),
    ] {
        let mut state = ShellGuiState::new();
        state.click_on_release = true;
        state.motion.enable_live(1.0);
        state.motion.sync_config(false, 1.0, true);
        state.calendar.year = 2030;
        state.calendar.month = month;
        state.calendar.selected_day = 10;
        state.panel_manager.open(PanelId::Calendar);
        let _ = state.render_surface_specs(1920, 1080);
        let id = format!("day:{day}");
        let position = center_point(
            state
                .last_panel_hits
                .iter()
                .find(|h| h.id == id)
                .expect("day")
                .rect,
        );
        assert!(state.handle_input(
            surface,
            InputEvent::Press {
                position,
                button: 0x110
            }
        ));
        assert!(state.handle_input(surface, key("PageDown")));
        assert_eq!(state.calendar.month, month + 1);
        if redraw {
            let _ = state.render_surface_specs(1920, 1080);
        }
        if return_to_month {
            assert!(state.handle_input(surface, key("PageUp")));
            let _ = state.render_surface_specs(1920, 1080);
        }
        state.handle_input(
            surface,
            InputEvent::Release {
                position,
                button: 0x110,
            },
        );
        assert!(state.pressed_target.is_none());
        assert_eq!(
            state.calendar.selected_day,
            if return_to_month { day } else { 10 }
        );
    }
}

#[test]
fn calendar_agenda_wheel_and_thumb_reach_last_event_and_clamp_on_shrink() {
    let mut state = ShellGuiState::new();
    state.open_panel_and_sync(PanelId::Calendar);
    state
        .settings
        .config
        .control_center
        .calendar_tab
        .hide_past_events = false;
    let start = 1_781_520_000;
    state.calendar.year = 2026;
    state.calendar.month = 6;
    state.calendar.selected_day = format_local_unix_time(start, "%d")
        .parse()
        .expect("event day");
    state.calendar.events = (0..40)
        .map(|i| kaze_calendar::calendar_types::CalendarEvent {
            id: format!("ev-{i}"),
            title: format!("Event {}", i + 1),
            location: "Calendar fixture".to_owned(),
            url: "https://example.com/event".to_owned(),
            start,
            end: start + 3600,
            ..Default::default()
        })
        .collect();
    let _ = state.render_surface_specs(1920, 1080);
    let hit = |state: &ShellGuiState, id: &str| {
        state
            .last_panel_hits
            .iter()
            .find(|h| h.id == id)
            .expect("agenda hit")
            .rect
    };
    let thumb = hit(&state, "agenda-scrollbar");
    let track = hit(&state, "agenda-scrollbar:track");
    let position = Point {
        x: thumb.x + thumb.width * 0.5,
        y: thumb.y + thumb.height * 0.5,
    };
    let wheel = |dy| InputEvent::Scroll {
        position,
        dx: 0.0,
        dy,
    };
    for _ in 0..100 {
        assert!(state.handle_input("kaze-panel", wheel(1.0)));
    }
    let _ = state.render_surface_specs(1920, 1080);
    let _ = hit(&state, "event-link:39");
    let limit = state.calendar_agenda_scroll;
    assert!(limit > 1200.0);
    assert!(state.handle_input("kaze-panel", wheel(-1.0)));
    assert_eq!(state.calendar_agenda_scroll, limit - 36.0);
    state.calendar_agenda_scroll = 0.0;
    let _ = state.render_surface_specs(1920, 1080);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position,
            button: 0x110
        }
    ));
    let end = Point {
        x: position.x,
        y: track.y + track.height - 1.0,
    };
    assert!(state.handle_input("kaze-panel", InputEvent::Move(end)));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Release {
            position: end,
            button: 0x110
        }
    ));
    let _ = state.render_surface_specs(1920, 1080);
    assert!((state.calendar_agenda_scroll - limit).abs() < 0.01);
    let _ = hit(&state, "event-link:39");
    state.calendar.events.truncate(1);
    let _ = state.render_surface_specs(1920, 1080);
    assert_eq!(state.calendar_agenda_scroll, 0.0);
    let _ = hit(&state, "event-link:0");
}

fn calendar_agenda_date_switch_fixture(
    scale: f32,
    expressive: bool,
    animate: bool,
) -> ShellGuiState {
    let mut state = ShellGuiState::new();
    state.motion.enable_live(scale);
    state.motion.sync_config(true, 1.0, !animate);
    state.motion.set_gpu_transitions(false);
    state.settings.config.accessibility.ui_scale = scale;
    state.settings.config.shell.corner_radius_scale = if expressive { 1.45 } else { 1.0 };
    state
        .settings
        .config
        .control_center
        .calendar_tab
        .hide_past_events = false;
    state.open_panel_and_sync(PanelId::Calendar);
    let start = 1_781_524_800;
    let part = |label: &'static str, start| {
        (1..=14).map(move |i| kaze_calendar::calendar_types::CalendarEvent {
            id: format!("{label}-{i}"),
            title: format!("{label} meeting {i:02}"),
            location: "Calendar fixture".to_owned(),
            url: format!("https://event.example.invalid/{i}"),
            start,
            end: start + 3_600,
            ..Default::default()
        })
    };
    state.calendar.events = part("Monday", start)
        .chain(part("Tuesday", start + 86_400))
        .chain(part("July", start + 30 * 86_400))
        .collect();
    let local = format_local_unix_time(start, "%Y-%m-%d");
    state.calendar.year = local[..4].parse().expect("fixture year");
    state.calendar.month = local[5..7].parse().expect("fixture month");
    state.calendar.selected_day = local[8..].parse().expect("fixture day");
    state.click_on_release = true;
    let _ = calendar_agenda_date_switch_frame(&mut state);
    state.motion.snap_all();
    let _ = calendar_agenda_date_switch_frame(&mut state);
    state
}

fn calendar_agenda_date_switch_frame(state: &mut ShellGuiState) -> (SurfaceSpec, Scene) {
    state
        .render_surface_specs(1920, 1080)
        .into_iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .expect("painted Calendar")
}

fn calendar_agenda_date_switch_hit(state: &ShellGuiState, id: &str) -> Rect {
    state
        .last_panel_hits
        .iter()
        .find(|hit| hit.id == id)
        .expect("visible Calendar hit")
        .rect
}

fn calendar_agenda_date_switch_scroll(state: &mut ShellGuiState, dy: f32) {
    let position = center_point(calendar_agenda_date_switch_hit(state, "agenda"));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Scroll {
            position,
            dx: 0.0,
            dy,
        },
    ));
}

#[test]
fn calendar_agenda_starts_at_first_event_when_date_changes() {
    for (scale, expressive, animate, change) in [
        (1.0, false, true, "Right"),
        (1.25, true, true, "pointer"),
        (1.5, true, true, "PageDown"),
        (1.0, false, false, "Right"),
    ] {
        let mut state = calendar_agenda_date_switch_fixture(scale, expressive, animate);
        let first = calendar_agenda_date_switch_hit(&state, "event-link:0");
        calendar_agenda_date_switch_scroll(&mut state, 100.0);
        assert!(state.calendar_agenda_scroll > 200.0);
        let _ = calendar_agenda_date_switch_frame(&mut state);
        if animate {
            assert_eq!(
                calendar_agenda_date_switch_hit(&state, "event-link:0"),
                first,
                "wheel is still animated within the same date"
            );
        }
        state.motion.snap_all();
        let _ = calendar_agenda_date_switch_frame(&mut state);
        assert!(state
            .last_panel_hits
            .iter()
            .any(|h| h.id == "event-link:13"));
        assert!(!state.last_panel_hits.iter().any(|h| h.id == "event-link:0"));
        let day_before = state.calendar.selected_day;
        let month_before = state.calendar.month;
        if change == "pointer" {
            let position = center_point(calendar_agenda_date_switch_hit(
                &state,
                &format!("day:{}", day_before + 1),
            ));
            avatar_scroll_click(&mut state, position);
        } else {
            assert!(state.handle_input("kaze-panel", panel_key(change, false)));
        }
        let first_id = if change == "PageDown" {
            assert_eq!(state.calendar.month, month_before + 1);
            "event-link:0"
        } else {
            assert_eq!(state.calendar.selected_day, day_before + 1);
            "event-link:14"
        };
        assert_eq!(state.calendar_agenda_scroll, 0.0);
        let _ = calendar_agenda_date_switch_frame(&mut state);
        let new_first = calendar_agenda_date_switch_hit(&state, first_id);
        assert!(
            (new_first.y - first.y).abs() < 0.02,
            "{change}: first new event {new_first:?} starts at the agenda top {first:?}"
        );
        assert!(state.pending_clipboard_ops.is_empty());
    }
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
    state
        .handle_action("settings-open vm")
        .expect("open VM settings");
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
        id: ClipboardId::default(),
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

fn wizard_scrollbar_fixture(grid: bool) -> ShellGuiState {
    let mut state = ShellGuiState::new();
    state.settings.config.accessibility.ui_scale = 1.5;
    state.click_on_release = true;
    state
        .panel_manager
        .open(PanelId::Custom("setup-wizard".into()));
    state.setup_file_dialog_open = true;
    state.setup_file_dialog_grid = grid;
    state.setup_file_dialog_entries = (0..239).map(|n| format!("folder-{n}/")).collect();
    state.setup_file_dialog_entries.push("last.png".into());
    state.setup_file_dialog_selected = Some(239);
    state
}

fn wizard_hit(state: &ShellGuiState, id: &str) -> Rect {
    state
        .last_panel_hits
        .iter()
        .rev()
        .find(|hit| hit.id == id)
        .unwrap_or_else(|| panic!("missing wizard hit {id}"))
        .rect
}

#[test]
fn setup_wizard_file_scrollbar_track_centers_after_view_switch() {
    let mut state = wizard_scrollbar_fixture(true);
    state.motion.sync_config(false, 1.0, true);
    let surface = "kaze-panel";
    let click = |s: &mut ShellGuiState, position| {
        let button = 1;
        assert!(s.handle_input(surface, InputEvent::Press { position, button }));
        s.handle_input(surface, InputEvent::Release { position, button });
    };
    for (grid, fraction) in [(true, 0.25), (false, 0.75)] {
        let _ = state.render_surface_specs(1920, 1080);
        assert_eq!(state.setup_file_dialog_grid, grid);
        let track = wizard_hit(&state, "scroll");
        let target = Point {
            y: track.y + track.height * fraction,
            ..center_point(track)
        };
        assert_eq!(
            state.panel_hit(target).map(|h| h.id.as_str()),
            Some("scroll")
        );
        click(&mut state, target);
        let _ = state.render_surface_specs(1920, 1080);
        let center = center_point(wizard_hit(&state, "scrollbar"));
        assert!((center.y - target.y).abs() < 0.01);
        assert!(state.active_scrollbar.is_none() && state.pressed_target.is_none());
        if grid {
            let list = center_point(wizard_hit(&state, "file-dialog:list"));
            click(&mut state, list);
        }
    }
    assert_eq!(state.setup_file_dialog_selected, Some(239));
    assert!(state.pending_wallpaper_selections.is_empty());
}

#[test]
fn setup_wizard_file_scrollbar_drag_follows_paint_and_cancels() {
    let surface = "kaze-panel";
    let press = |position| InputEvent::Press {
        position,
        button: 0x110,
    };
    for grid in [true, false] {
        let mut state = wizard_scrollbar_fixture(grid);
        state.motion.enable_live(1.25);
        state.motion.sync_config(true, 1.0, false);
        state.motion.set_gpu_transitions(true);
        let mut opening = state
            .render_surface_specs(1536, 864)
            .into_iter()
            .find(|(spec, _)| spec.id == surface)
            .expect("opening wizard")
            .1;
        assert!(opening.transition.is_some());
        let top = center_point(wizard_hit(&state, "scrollbar"));
        state.handle_input(surface, press(top));
        assert!(state.active_scrollbar.is_none() && state.pressed_target.is_none());
        opening.transition = Some(kaze_render::scene::SurfaceTransition {
            translate_y: 24.0,
            ..Default::default()
        });
        state.motion.record_panel_pose(&opening);
        let start = Point {
            y: top.y + 24.0,
            ..top
        };
        assert!(state.handle_input(surface, press(start)));
        assert!(state.active_scrollbar.is_some() && state.pressed_target.is_none());
        assert!(state.handle_input(surface, InputEvent::Move(start)));
        assert_eq!(state.setup_file_dialog_scroll, 0.0);
        let track = wizard_hit(&state, "scroll");
        state
            .motion
            .tick(Instant::now() + Duration::from_millis(16));
        opening.transition = Some(kaze_render::scene::SurfaceTransition {
            translate_y: 8.0,
            ..Default::default()
        });
        state.motion.record_panel_pose(&opening);
        let mut middle = center_point(track);
        middle.y += 8.0;
        assert!(state.handle_input(surface, InputEvent::Move(middle)));
        let extent = if grid { 80.0 * 114.0 } else { 240.0 * 34.0 };
        let half = (extent - track.height) * 0.5;
        assert!((state.setup_file_dialog_scroll - half).abs() < 0.01);
        let end = Point {
            y: track.y + track.height + 8.0,
            ..start
        };
        assert!(state.handle_input(surface, InputEvent::Move(end)));
        let mut position = center_point(wizard_hit(&state, "file-dialog:apply"));
        position.y += 8.0;
        let button = 0x110;
        assert!(state.handle_input(surface, InputEvent::Release { position, button }));
        assert!(state.active_scrollbar.is_none() && state.setup_file_dialog_open);
        assert!(state.pending_wallpaper_selections.is_empty());
        state.motion.sync_config(true, 1.0, true);
        let _ = state.render_surface_specs(1536, 864);
        assert_eq!(
            wizard_hit(&state, "file:239").height,
            if grid { 108.0 } else { 32.0 }
        );
        let bottom = center_point(wizard_hit(&state, "scrollbar"));
        let offset = state.setup_file_dialog_scroll;
        let touch = Some(InputMeta::Touch);
        assert!(state.handle_input_with_origin(surface, press(bottom), touch));
        assert!(state.active_scrollbar.is_some());
        state.handle_input_with_origin(surface, InputEvent::TouchCancel, touch);
        assert!(state.active_scrollbar.is_none() && state.pressed_target.is_none());
        state.handle_input(surface, InputEvent::Move(top));
        assert_eq!(state.setup_file_dialog_scroll, offset);
        assert!(state.handle_input(surface, press(bottom)));
        assert!(state.active_scrollbar.is_some());
        assert!(state.handle_input(surface, panel_key("Escape", false)));
        assert!(state.active_scrollbar.is_none() && !state.setup_file_dialog_open);
        assert!(state.panel_manager.active().is_some());
        assert!(state.pending_wallpaper_selections.is_empty());
    }
}

#[test]
fn setup_wizard_file_wheel_reaches_last_entry_and_reverses_immediately() {
    for m3 in [false, true] {
        let mut state = ShellGuiState::new();
        let shell = &mut state.settings.config.shell;
        shell.corner_radius_scale = if m3 { 1.5 } else { 1.0 };
        shell.card_borders = false;
        shell.button_borders = false;
        shell.popup_borders = false;
        state.motion.sync_config(false, 1.0, true);
        state.click_on_release = false;
        state
            .panel_manager
            .open(PanelId::Custom("setup-wizard".into()));
        state.setup_file_dialog_open = true;
        state.setup_file_dialog_entries = (0..99).map(|n| format!("folder-{n}/")).collect();
        state.setup_file_dialog_entries.push("last.png".into());
        let hit = |state: &ShellGuiState, id: &str| {
            state
                .last_panel_hits
                .iter()
                .find(|h| h.id == id)
                .unwrap_or_else(|| panic!("missing wizard hit {id}"))
                .rect
        };
        let wheel = |dy| InputEvent::Scroll {
            position: Point { x: 150.0, y: 220.0 },
            dx: 0.0,
            dy,
        };
        let _ = state.render_surface_specs(1920, 1080);
        for (grid, height) in [(true, 108.0), (false, 32.0)] {
            assert_eq!(state.setup_file_dialog_grid, grid);
            for _ in 0..100 {
                assert!(state.handle_input("kaze-panel", wheel(1.0)));
            }
            let _ = state.render_surface_specs(1920, 1080);
            let last = hit(&state, "file:99");
            assert_eq!(last.height, height);
            assert!(state.handle_input(
                "kaze-panel",
                InputEvent::Press {
                    position: center_point(last),
                    button: 1,
                }
            ));
            assert_eq!(state.setup_file_dialog_selected, Some(99));
            let old_y = hit(&state, "file:96").y;
            assert!(state.handle_input("kaze-panel", wheel(-1.0)));
            let _ = state.render_surface_specs(1920, 1080);
            assert_eq!(hit(&state, "file:96").y, old_y + 40.0);
            if grid {
                let position = center_point(hit(&state, "file-dialog:list"));
                assert!(state.handle_input(
                    "kaze-panel",
                    InputEvent::Press {
                        position,
                        button: 1,
                    }
                ));
                let _ = state.render_surface_specs(1920, 1080);
                assert_eq!(hit(&state, "file:99").height, 32.0);
            }
        }
    }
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
        urgent: false,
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
fn expressive_wallpaper_keyboard_keeps_selected_caption_in_view() {
    let mut state = ShellGuiState::new();
    state.settings.config = Default::default();
    state.motion.sync_config(false, 1.0, true);
    let shell = &mut state.settings.config.shell;
    shell.corner_radius_scale = 1.45;
    shell.button_borders = false;
    shell.card_borders = false;
    shell.panel.borders = false;
    shell.panel.wallpaper_show_names = true;
    state.wallpaper_panel.set_items(
        (0..41)
            .map(|i| kaze_shell_panels::wallpaper_panel::WallpaperEntry {
                path: format!("color:#{i:06x}"),
                name: format!("Tile {i:03}"),
                active: false,
            })
            .collect(),
    );
    state
        .panel_manager
        .open(PanelId::Custom("wallpaper".into()));
    let _ = state.render_surface_specs(1920, 1080);
    let reveal = |state: &mut ShellGuiState, index| {
        let (_, scene) = state
            .render_surface_specs(1920, 1080)
            .into_iter()
            .find(|(spec, _)| spec.id == "kaze-panel")
            .expect("Wallpaper picker");
        assert_eq!(state.wallpaper_panel.selected, index);
        let viewport = state
            .last_panel_hits
            .iter()
            .find(|h| h.id == "wallpaper-grid")
            .expect("viewport")
            .rect;
        let title = format!("Tile {index:03}");
        let bottom = scene
            .paint_scene
            .expect("paint")
            .ops
            .iter()
            .find_map(|op| match op {
                kaze_render::PaintOp::Text {
                    rect,
                    payload,
                    transform,
                } if payload.text == title => Some(rect.y + rect.height + transform.m[7]),
                _ => None,
            })
            .expect("selected title");
        assert!(
            bottom <= viewport.y + viewport.height + 0.1,
            "caption: {bottom}; viewport: {viewport:?}"
        );
    };
    for _ in 0..3 {
        assert!(state.handle_input("kaze-panel", panel_key("Down", false)));
    }
    reveal(&mut state, 15);
    for _ in 0..5 {
        assert!(state.handle_input("kaze-panel", panel_key("Down", false)));
    }
    reveal(&mut state, 40);
    assert!(state.last_panel_hits.iter().any(|h| h.id == "wallpaper:40"));
    assert!(state.pending_wallpaper_selections.is_empty());
}

#[test]
fn wallpaper_keyboard_reveals_hidden_caption_rows_after_scrolling_down_and_back() {
    let mut state = ShellGuiState::new();
    state.motion.sync_config(false, 1.0, true);
    state.settings.config.shell.panel.wallpaper_show_names = false;
    state.wallpaper_panel.set_items(
        (0..151)
            .map(|i| kaze_shell_panels::wallpaper_panel::WallpaperEntry {
                path: format!("color:#{i:06x}"),
                name: format!("Tile {i}"),
                active: false,
            })
            .collect(),
    );
    state
        .panel_manager
        .open(PanelId::Custom("wallpaper".into()));
    let _ = state.render_surface_specs(1920, 1080);
    let rect = |s: &ShellGuiState, id: &str| {
        s.last_panel_hits
            .iter()
            .find(|h| h.id == id)
            .expect("visible tile or viewport")
            .rect
    };
    let first = rect(&state, "wallpaper:0");
    let grid = rect(&state, "wallpaper-grid");
    for _ in 0..18 {
        state.handle_input("kaze-panel", panel_key("Down", false));
    }
    let _ = state.render_surface_specs(1920, 1080);
    for _ in 0..2 {
        state.handle_input("kaze-panel", panel_key("Up", false));
    }
    let _ = state.render_surface_specs(1920, 1080);
    assert_eq!(state.wallpaper_panel.selected, 80);
    let selected = rect(&state, "wallpaper:80");
    assert!((selected.height - first.height).abs() < 0.1);
    assert!(selected.y >= grid.y && selected.y + selected.height <= grid.y + grid.height);
}

#[test]
fn wallpaper_scrollbar_clamps_to_favorites_only_visible_indices() {
    let mut state = ShellGuiState::new();
    state.settings.config = Default::default();
    state.settings.config.accessibility.ui_scale = 1.25;
    state.settings.config.shell.panel.wallpaper_show_names = true;
    state.motion.sync_config(false, 1.0, true);
    state
        .panel_manager
        .open(PanelId::Custom("wallpaper".to_owned()));
    state.wallpaper_panel.items = (0..26)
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

    state.wallpaper_favorites_only = false;
    state.render_surfaces(1920, 1080, false, None);
    let grid = wizard_hit(&state, "wallpaper-grid");
    let stride = wizard_hit(&state, "wallpaper:5").y - wizard_hit(&state, "wallpaper:0").y;
    let (viewport, extent, _) = state
        .scrollbar_params_for("wallpaper-scrollbar", Rect::default())
        .expect("wallpaper scrollbar all");
    assert_eq!(viewport, grid);
    assert!((stride - extras::WallpaperState::row_stride(1.25, true)).abs() < 0.01);
    assert!(state.apply_scrollbar_offset("wallpaper-scrollbar", 0.0, stride));
    assert_eq!(state.wallpaper_panel.scroll_offset, 1);
    let max = extent - viewport.height;
    assert!(state.apply_scrollbar_offset("wallpaper-scrollbar", 0.0, max));
    let last_row = extras::WallpaperState::last_wheel_row(26, 1.25, true, grid.height);
    assert!((1..5).contains(&last_row));
    assert_eq!(state.wallpaper_panel.scroll_offset, last_row);
    state.render_surfaces(1920, 1080, false, None);
    assert!(grid.contains(center_point(wizard_hit(&state, "wallpaper:25"))));
    let (_, _, offset) = state
        .scrollbar_params_for("wallpaper-scrollbar", Rect::default())
        .expect("wallpaper scrollbar at bottom");
    assert_eq!(offset, max);

    state.wallpaper_favorites_only = true;
    state.render_surfaces(1920, 1080, false, None);
    let (viewport, extent, offset) = state
        .scrollbar_params_for("wallpaper-scrollbar", Rect::default())
        .expect("wallpaper scrollbar favorites");
    assert!(extent <= viewport.height);
    assert_eq!(offset, 0.0);
    assert!(state.apply_scrollbar_offset("wallpaper-scrollbar", 0.0, max));
    assert_eq!(state.wallpaper_panel.scroll_offset, 0);
}

#[test]
fn touch_cancel_releases_only_its_panel_slider_without_changing_mouse_leave() {
    let mut state = ShellGuiState::new();
    state.panel_manager.open(PanelId::ControlCenter);
    state.rendered_panel = Some(PanelId::ControlCenter);
    state.control_center.active_tab = ControlCenterTab::Audio;
    state.audio_streams = vec![LiveAudioStream {
        id: 77,
        title: "Audio".to_owned(),
        volume: 0.5,
        muted: false,
    }];
    state.last_panel_hits = vec![HitRegion {
        id: "slider:app:77".to_owned(),
        rect: Rect {
            x: 100.0,
            y: 100.0,
            width: 104.0,
            height: 22.0,
        },
    }];
    let press = InputEvent::Press {
        position: Point { x: 127.0, y: 111.0 },
        button: 0x110,
    };
    let outside = InputEvent::Move(Point { x: 192.0, y: 300.0 });
    assert!(state.handle_input("kaze-panel", press.clone()));
    assert_eq!(state.audio_streams[0].volume, 0.25);
    state.pending_audio_ops.clear();
    state.handle_input("kaze-panel", InputEvent::TouchCancel);
    assert!(state.panel_slider.is_none());
    state.handle_input("kaze-panel", outside.clone());
    assert_eq!(state.audio_streams[0].volume, 0.25);
    assert!(state.pending_audio_ops.is_empty());

    assert!(state.handle_input("kaze-panel", press));
    state.handle_input("kaze-dock", InputEvent::TouchCancel);
    state.handle_input("kaze-panel", InputEvent::Leave);
    assert!(state.panel_slider.is_some());
    assert!(state.handle_input("kaze-panel", outside));
    assert_eq!(state.audio_streams[0].volume, 0.9);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Release {
            position: Point { x: 192.0, y: 300.0 },
            button: 0x110,
        },
    ));
    assert!(state.panel_slider.is_none());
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
    let frozen = kaze_render::core::Texture::new(200, 100, vec![80u8; 200 * 100 * 4])
        .expect("valid frozen image");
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
            urgent: false,
            id: "w1".to_owned(),
            title: "Foot 1".to_owned(),
            app_id: "foot".to_owned(),
            workspace: "1".to_owned(),
            focused: true,
        },
        LiveWindow {
            urgent: false,
            id: "w2".to_owned(),
            title: "Foot 2".to_owned(),
            app_id: "foot".to_owned(),
            workspace: "1".to_owned(),
            focused: false,
        },
        LiveWindow {
            urgent: false,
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
fn dock_release_does_not_retarget_when_magnification_moves_a_group() {
    use kaze_config::config_types::{DockEdge, DockLauncherPosition};
    let mut state = ShellGuiState::new();
    state.click_on_release = true;
    state.motion.enable_live(1.0);
    state.motion.sync_config(true, 1.0, false);
    let cfg = &mut state.settings.config.dock;
    cfg.position = DockEdge::Bottom;
    cfg.launcher_position = DockLauncherPosition::None;
    cfg.magnification = true;
    cfg.magnification_scale = 1.45;
    cfg.show_running = true;
    state.pinned_apps.clear();
    state.desktop_entries.clear();
    state.running_windows = ["alpha", "beta", "beta", "gamma", "delta", "epsilon"]
        .into_iter()
        .enumerate()
        .map(|(i, app)| LiveWindow {
            urgent: false,
            id: format!("{app}-{i}"),
            app_id: app.into(),
            title: app.into(),
            focused: false,
            workspace: "1".into(),
        })
        .collect();
    let surface = "kaze-dock";
    let center = Point { x: 123.0, y: 58.0 };
    let position = Point { x: 83.0, ..center };
    let settle = |state: &mut ShellGuiState| {
        let t = Instant::now();
        for i in 1..=90 {
            state.motion.tick(t + Duration::from_millis(i * 16));
        }
    };
    for button in [1, 2, 3] {
        state.handle_input(surface, InputEvent::Move(center));
        settle(&mut state);
        state.handle_input(surface, InputEvent::Move(position));
        let press = InputEvent::Press { position, button };
        assert!(state.handle_input(surface, press));
        let target = state.pressed_target.as_ref().expect("pressed dock group");
        assert_eq!(target.hit_id, "app:beta");
        settle(&mut state);
        let dock = state.build_dock_for_output(Some("__primary__"));
        assert_eq!(dock.hovered_title(), Some("alpha"));
        let release = InputEvent::Release { position, button };
        assert!(!state.handle_input(surface, release));
        assert!(state.pending_focus_window.is_none());
        assert!(state.pending_close_window.is_none());
        assert!(state.dock_context_menu.is_none());
        assert!(state.pressed_target.is_none());
    }
    state.handle_input(surface, InputEvent::Move(center));
    settle(&mut state);
    let press = InputEvent::Press {
        position: center,
        button: 1,
    };
    let release = InputEvent::Release {
        position: center,
        button: 1,
    };
    assert!(state.handle_input(surface, press));
    assert!(state.handle_input(surface, release));
    assert_eq!(state.pending_focus_window.as_deref(), Some("beta-1"));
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
            urgent: false,
            id: "ff-bg".to_owned(),
            title: "Background".to_owned(),
            app_id: "firefox-beta".to_owned(),
            workspace: "1".to_owned(),
            focused: false,
        },
        LiveWindow {
            urgent: false,
            id: "ff-focus".to_owned(),
            title: "Active".to_owned(),
            app_id: "firefox-beta".to_owned(),
            workspace: "1".to_owned(),
            focused: true,
        },
        LiveWindow {
            urgent: false,
            id: "unpinned-1".to_owned(),
            title: "Helper".to_owned(),
            app_id: "custom-tool".to_owned(),
            workspace: "1".to_owned(),
            focused: false,
        },
        LiveWindow {
            urgent: false,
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
            selector: String::new(),
            coordinate: None,
            occupied: false,
            urgent: false,
            id: 1,
            name: "1".to_owned(),
            active: true,
        },
        Workspace {
            selector: String::new(),
            coordinate: None,
            occupied: false,
            urgent: false,
            id: 2,
            name: "2".to_owned(),
            active: false,
        },
        Workspace {
            selector: String::new(),
            coordinate: None,
            occupied: false,
            urgent: false,
            id: 3,
            name: "3".to_owned(),
            active: false,
        },
        Workspace {
            selector: String::new(),
            coordinate: None,
            occupied: false,
            urgent: false,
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
fn network_keyboard_end_reaches_last_ap_and_wheel_reverses_after_list_shrinks() {
    let mut state = ShellGuiState::new();
    state.motion.sync_config(false, 1.0, true);
    state.settings.config.shell.panel.shadow = false;
    state.apply_media_net_snapshot(LiveMediaNetSnapshot {
        wifi_enabled: true,
        access_points: (0..64)
            .map(|i| LiveAccessPoint {
                id: format!("/fixture/ap/{i}"),
                ssid: format!("Test Wi-Fi {i:02}"),
                signal: 75,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    });
    state.panel_manager.open(PanelId::ControlCenter);
    state.control_center.active_tab = ControlCenterTab::Network;
    let _ = state.render_surface_specs(1920, 1080);
    assert!(state.handle_input("kaze-panel", panel_key("End", false)));
    let _ = state.render_surface_specs(1920, 1080);
    assert!(state
        .last_panel_hits
        .iter()
        .any(|hit| hit.id == "ap:/fixture/ap/63"));
    state.access_points.truncate(20);
    let _ = state.render_surface_specs(1920, 1080);
    let thumb = |s: &ShellGuiState| {
        s.last_panel_hits
            .iter()
            .find(|h| h.id == "network-scrollbar")
            .expect("network scrollbar")
            .rect
    };
    let before = thumb(&state);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Scroll {
            dx: 0.,
            dy: -1.,
            position: Point {
                x: before.x - 80.,
                y: center_point(before).y
            },
        }
    ));
    let _ = state.render_surface_specs(1920, 1080);
    assert!(thumb(&state).y < before.y);
    assert!(state.pending_media_net.is_empty());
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

#[test]
fn region_cancel_rolls_back_only_accepted_touch_and_preserves_mouse() {
    use kaze_capture::screenshot_geometry::LogicalRect;
    use kaze_capture::screenshot_region_gesture::DragMode;
    use kaze_capture::ScreenshotRegionOverlay;

    let desktop = LogicalRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let old = LogicalRect {
        x: 100,
        y: 80,
        width: 420,
        height: 330,
    };
    let a = Point { x: 240., y: 168. };
    let b = Point { x: 420., y: 300. };
    let c = Point { x: 552., y: 384. };
    let press = |position| InputEvent::Press {
        position,
        button: 0x110,
    };
    let release = |position| InputEvent::Release {
        position,
        button: 0x110,
    };
    let touch = Some(InputMeta::Touch);
    for surface in ["kaze-panel", "kaze-region-capture:DP-2"] {
        for remembered in [None, Some(old)] {
            for confirm in [true, false] {
                let mut state = ShellGuiState::new();
                state.monitor_w = 1920;
                state.monitor_h = 1080;
                state.region_overlay = Some(RegionOverlayState {
                    drag_owner: None,
                    overlay: ScreenshotRegionOverlay::new(desktop, remembered, confirm, false),
                    backdrop: None,
                    hovered_action: None,
                });
                state.open_panel_and_sync(PanelId::Custom("region-capture".into()));
                let selection = |s: &ShellGuiState| {
                    s.region_overlay
                        .as_ref()
                        .expect("region")
                        .overlay
                        .valid_selection()
                };
                let drag = |s: &ShellGuiState| {
                    s.region_overlay
                        .as_ref()
                        .expect("region")
                        .overlay
                        .drag_mode()
                };
                let send = |s: &mut ShellGuiState, event, meta| {
                    s.handle_input_with_origin(surface, event, meta)
                };
                send(&mut state, press(a), touch);
                send(&mut state, InputEvent::Move(b), touch);
                assert_ne!(selection(&state), remembered);
                state.dirty = false;
                send(&mut state, InputEvent::TouchCancel, touch);
                assert_eq!(drag(&state), DragMode::None);
                assert_eq!(selection(&state), remembered);
                assert!(state.dirty);
                state.dirty = false;
                send(&mut state, InputEvent::TouchCancel, touch);
                assert!(!state.dirty);
                send(&mut state, InputEvent::Move(c), None);
                assert_eq!(selection(&state), remembered);

                send(&mut state, press(a), touch);
                send(&mut state, InputEvent::Move(b), touch);
                let touched = selection(&state);
                assert_ne!(touched, remembered);
                send(&mut state, InputEvent::Move(c), None);
                send(&mut state, press(c), None);
                send(&mut state, release(c), None);
                assert_eq!(selection(&state), touched);
                assert_ne!(drag(&state), DragMode::None);
                send(&mut state, InputEvent::TouchCancel, touch);
                assert_eq!(selection(&state), remembered);
                assert!(state.pending_clipboard_ops.is_empty());
                assert!(state.last_region_rect.is_none());
                if !confirm {
                    continue;
                }

                send(&mut state, press(a), None);
                send(&mut state, InputEvent::Move(b), None);
                let from_mouse = selection(&state);
                assert_ne!(from_mouse, remembered);
                send(&mut state, InputEvent::Move(c), touch);
                send(&mut state, press(c), touch);
                send(&mut state, release(c), touch);
                assert_eq!(selection(&state), from_mouse);
                send(&mut state, press(c), touch);
                send(&mut state, InputEvent::TouchCancel, touch);
                send(&mut state, InputEvent::Leave, None);
                assert_eq!(selection(&state), from_mouse);
                assert_ne!(drag(&state), DragMode::None);
                send(&mut state, InputEvent::Move(c), None);
                assert_ne!(selection(&state), from_mouse);
                send(&mut state, release(c), None);
                assert_eq!(drag(&state), DragMode::None);
                assert!(state
                    .region_overlay
                    .as_ref()
                    .expect("region")
                    .overlay
                    .confirming());
                send(&mut state, press(a), touch);
                send(&mut state, InputEvent::Move(b), touch);
                let next = selection(&state);
                send(&mut state, release(b), touch);
                send(&mut state, InputEvent::TouchCancel, touch);
                assert_eq!(selection(&state), next);
                assert_eq!(drag(&state), DragMode::None);
                assert!(state.pending_clipboard_ops.is_empty());
            }
        }
    }
}

#[test]
fn region_moves_coalesce_only_within_the_same_input_source() {
    let movement = |x, meta| {
        (
            "kaze-panel".to_string(),
            InputEvent::Move(Point { x, y: 11. }),
            meta,
        )
    };
    let touch = Some(InputMeta::Touch);
    let events = super::wayland_loop::coalesce_pointer_moves(vec![
        movement(1., touch),
        movement(2., touch),
        movement(3., None),
        movement(4., touch),
    ]);
    assert_eq!(
        events,
        vec![movement(2., touch), movement(3., None), movement(4., touch)]
    );
}

#[test]
fn region_capture_pointer_drag_and_right_click_cancel_with_rendered_panel() {
    use kaze_capture::screenshot_geometry::LogicalRect;
    use kaze_capture::{ScreencopyImage, ScreenshotRegionOverlay};

    let mut state = ShellGuiState::new();
    state.monitor_w = 200;
    state.monitor_h = 100;
    state.click_on_release = true;
    let desktop = LogicalRect {
        x: 0,
        y: 0,
        width: 200,
        height: 100,
    };
    let frozen =
        ScreencopyImage::from_raw(200, 100, vec![90u8; 200 * 100 * 4]).expect("frozen image");
    let backdrop =
        kaze_render::core::Texture::new(frozen.width(), frozen.height(), frozen.into_raw());
    state.region_overlay = Some(RegionOverlayState {
        drag_owner: None,
        overlay: ScreenshotRegionOverlay::new(desktop, None, false, false),
        backdrop,
        hovered_action: None,
    });
    state.open_panel_and_sync(PanelId::Custom("region-capture".to_owned()));
    let surfaces = state.render_surface_specs(200, 100);
    assert_eq!(
        state.rendered_panel,
        Some(PanelId::Custom("region-capture".to_owned()))
    );
    assert!(!state.motion.has_panel_animations());
    assert!(!surfaces
        .iter()
        .any(|(spec, _)| spec.id == "kaze-panel-shield"));
    assert_eq!(
        state.desired_cursor_shape(Some("kaze-panel")),
        CursorShape::Crosshair
    );

    assert!(!state.handle_input("kaze-panel", InputEvent::Move(Point { x: 10.0, y: 10.0 })));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point { x: 20.0, y: 15.0 },
            button: 0x110,
        }
    ));
    assert!(state.handle_input("kaze-panel", InputEvent::Move(Point { x: 120.0, y: 75.0 })));
    let drag_sel = state
        .region_overlay
        .as_ref()
        .and_then(|region| region.overlay.valid_selection())
        .expect("selection updated during drag");
    assert_eq!(drag_sel.width, 100);
    assert_eq!(drag_sel.height, 60);

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Release {
            position: Point { x: 120.0, y: 75.0 },
            button: 0x110,
        }
    ));
    assert!(state.panel_manager.active().is_none());
    assert!(state.region_overlay.is_none());
    assert_eq!(state.last_region_rect, Some(drag_sel));
    assert!(state
        .pending_clipboard_ops
        .iter()
        .any(|op| matches!(op, PendingClipboardOp::CopyImagePng(bytes) if !bytes.is_empty())));

    state.region_overlay = Some(RegionOverlayState {
        drag_owner: None,
        overlay: ScreenshotRegionOverlay::new(desktop, None, false, false),
        backdrop: None,
        hovered_action: None,
    });
    state.open_panel_and_sync(PanelId::Custom("region-capture".to_owned()));
    let _ = state.render_surface_specs(200, 100);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point { x: 30.0, y: 30.0 },
            button: 0x111,
        }
    ));
    assert!(state.panel_manager.active().is_none());
    assert!(state.region_overlay.is_none());
}

#[test]
fn region_capture_gpu_scene_reuses_backdrop_arc_and_crops_exact_pixels() {
    use kaze_capture::screenshot_geometry::LogicalRect;
    use kaze_capture::{ScreencopyImage, ScreenshotRegionOverlay};

    let mut state = ShellGuiState::new();
    state.monitor_w = 160;
    state.monitor_h = 100;
    let mut raw = vec![0u8; 160 * 100 * 4];
    for y in 0..100usize {
        for x in 0..160usize {
            let off = (y * 160 + x) * 4;
            raw[off] = (x & 0xff) as u8;
            raw[off + 1] = (y & 0xff) as u8;
            raw[off + 2] = 42;
            raw[off + 3] = 255;
        }
    }
    let frozen = ScreencopyImage::from_raw(160, 100, raw).expect("frozen image");
    let backdrop =
        kaze_render::core::Texture::new(frozen.width(), frozen.height(), frozen.into_raw())
            .expect("backdrop texture");
    let desktop = LogicalRect {
        x: 0,
        y: 0,
        width: 160,
        height: 100,
    };
    state.region_overlay = Some(RegionOverlayState {
        drag_owner: None,
        overlay: ScreenshotRegionOverlay::new(desktop, None, false, false),
        backdrop: Some(backdrop.clone()),
        hovered_action: None,
    });
    state.open_panel_and_sync(PanelId::Custom("region-capture".to_owned()));

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point { x: 20.0, y: 10.0 },
            button: 0x110,
        }
    ));
    assert!(state.handle_input("kaze-panel", InputEvent::Move(Point { x: 80.0, y: 50.0 })));
    let scene_a = state.render_region_capture_scene(None, 160, 100);
    assert!(state.handle_input("kaze-panel", InputEvent::Move(Point { x: 100.0, y: 60.0 })));
    let scene_b = state.render_region_capture_scene(None, 160, 100);

    let tex_ptr = |scene: &kaze_render::Scene| {
        scene
            .paint_scene
            .as_ref()
            .and_then(|paint| {
                paint.ops.iter().find_map(|op| match op {
                    kaze_render::PaintOp::Image { texture, .. } => Some(texture.pixels.clone()),
                    _ => None,
                })
            })
            .expect("paint scene backdrop image op")
    };
    let ptr_a = tex_ptr(&scene_a);
    let ptr_b = tex_ptr(&scene_b);
    assert!(Arc::ptr_eq(&backdrop.pixels, &ptr_a));
    assert!(Arc::ptr_eq(&ptr_a, &ptr_b));

    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Release {
            position: Point { x: 100.0, y: 60.0 },
            button: 0x110,
        }
    ));
    let png = state
        .pending_clipboard_ops
        .iter()
        .find_map(|op| match op {
            PendingClipboardOp::CopyImagePng(bytes) => Some(bytes.as_slice()),
            _ => None,
        })
        .expect("cropped png in clipboard");
    let decoded = kaze_render::codecs::image_codec::decode_image(png).expect("decode cropped png");
    assert_eq!(decoded.width, 80);
    assert_eq!(decoded.height, 50);
    assert_eq!(&decoded.pixels[0..4], &[20, 10, 42, 255]);
    let last_off = (49 * 80 + 79) * 4;
    assert_eq!(&decoded.pixels[last_off..last_off + 4], &[99, 59, 42, 255]);
}

#[test]
fn coalesce_pointer_moves_collapses_motion_bursts_without_dropping_clicks() {
    let events = vec![
        (
            "kaze-panel".to_owned(),
            InputEvent::Press {
                position: Point { x: 10.0, y: 10.0 },
                button: 0x110,
            },
            (),
        ),
        (
            "kaze-panel".to_owned(),
            InputEvent::Move(Point { x: 20.0, y: 20.0 }),
            (),
        ),
        (
            "kaze-panel".to_owned(),
            InputEvent::Move(Point { x: 45.0, y: 35.0 }),
            (),
        ),
        (
            "kaze-panel".to_owned(),
            InputEvent::Move(Point { x: 90.0, y: 70.0 }),
            (),
        ),
        (
            "kaze-panel".to_owned(),
            InputEvent::Release {
                position: Point { x: 90.0, y: 70.0 },
                button: 0x110,
            },
            (),
        ),
    ];
    let coalesced = super::wayland_loop::coalesce_pointer_moves(events);
    assert_eq!(coalesced.len(), 3);
    assert!(matches!(coalesced[0].1, InputEvent::Press { .. }));
    assert!(matches!(
        coalesced[1].1,
        InputEvent::Move(Point { x, y }) if (x - 90.0).abs() < 0.01 && (y - 70.0).abs() < 0.01
    ));
    assert!(matches!(coalesced[2].1, InputEvent::Release { .. }));
}

#[test]
fn eyedropper_and_annotate_pointer_motion_reach_handlers_when_rendered() {
    use kaze_capture::screenshot_image::{CursorToggleStatus, FrozenScreenshot, ScreenshotImage};
    use kaze_capture::{ColorPickerOverlay, ScreencopyImage};
    use kaze_wayland::core_wl::wayland_connection::OutputId;

    let mut state = ShellGuiState::new();
    state.monitor_w = 200;
    state.monitor_h = 100;
    state.click_on_release = true;
    let img = ScreencopyImage::from_raw(200, 100, vec![120u8; 200 * 100 * 4]).expect("img");
    let frame = FrozenScreenshot {
        output: OutputId(1),
        image: ScreenshotImage {
            image: img.clone(),
            alternative: None,
            cursor_visible: false,
            cursor_status: CursorToggleStatus::NotCaptured,
        },
    };
    state.eyedropper_overlay = Some((
        ColorPickerOverlay::new(vec![frame], None),
        vec![("eDP-1".to_owned(), 1, 200, 100)],
        false,
    ));
    state.open_panel_and_sync(PanelId::Custom("eyedropper".to_owned()));
    let _ = state.render_surface_specs(200, 100);
    assert_eq!(
        state.desired_cursor_shape(Some("kaze-panel")),
        CursorShape::Crosshair
    );
    assert!(state.handle_input("kaze-panel", InputEvent::Move(Point { x: 50.0, y: 40.0 })));
    assert_eq!(
        state
            .eyedropper_overlay
            .as_ref()
            .and_then(|(ov, _, _)| ov.sample_pixel()),
        Some((OutputId(1), 50, 40))
    );

    state.open_annotation_overlay(Some(img));
    let _ = state.render_surface_specs(640, 480);
    assert_eq!(
        state.desired_cursor_shape(Some("kaze-panel")),
        CursorShape::Crosshair
    );
    let canvas_rect = state
        .annotation_overlay
        .as_ref()
        .expect("annotation overlay")
        .display_rect();
    let p0 = Point {
        x: (canvas_rect.x + canvas_rect.width * 0.25) as f32,
        y: (canvas_rect.y + canvas_rect.height * 0.25) as f32,
    };
    let p1 = Point {
        x: (canvas_rect.x + canvas_rect.width * 0.75) as f32,
        y: (canvas_rect.y + canvas_rect.height * 0.75) as f32,
    };
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: p0,
            button: 0x110,
        }
    ));
    assert!(state
        .annotation_overlay
        .as_ref()
        .is_some_and(|ov| ov.has_active_gesture()));
    assert!(state.handle_input("kaze-panel", InputEvent::Move(p1)));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Release {
            position: p1,
            button: 0x110,
        }
    ));
    let stroke_points = state
        .annotation_overlay
        .as_ref()
        .and_then(|ov| ov.document.annotations().first())
        .map(|item| item.points.len())
        .unwrap_or(0);
    assert!(stroke_points >= 2);
}

#[test]
fn sync_panel_lifecycle_cancels_network_bluetooth_and_polkit_prompts_on_close_or_switch() {
    let mut state = ShellGuiState::new();
    state.open_panel_and_sync(PanelId::ControlCenter);
    state.cc_network_prompt = Some(CcNetworkPrompt {
        id: "secret:42".to_owned(),
        title: "HomeWifi".to_owned(),
        subtitle: "802-11-wireless-security".to_owned(),
        error: String::new(),
        ap_path: None,
        is_enterprise: false,
        username: TextInput::new(""),
        password: TextInput::new("pass"),
        revealed: false,
        focus_identity: false,
    });
    state.cc_bluetooth_pairing = Some(CcBluetoothPairing {
        id: "btpair:7".to_owned(),
        device_name: "Headset".to_owned(),
        kind: 0,
        pin: "123456".to_owned(),
        input: TextInput::new(""),
    });

    state.open_panel_and_sync(PanelId::Launcher);
    assert!(state.cc_network_prompt.is_none());
    assert!(state.cc_bluetooth_pairing.is_none());
    assert!(state.pending_media_net.iter().any(|cmd| matches!(
        cmd,
        LiveMediaNetCommand::RespondNetworkSecret {
            id,
            password: None,
            ..
        } if id == "secret:42"
    )));
    assert!(state.pending_media_net.iter().any(|cmd| matches!(
        cmd,
        LiveMediaNetCommand::RespondBluetoothPairing {
            id,
            accepted: false,
            ..
        } if id == "btpair:7"
    )));

    state.pending_media_net.clear();
    state.open_panel_and_sync(PanelId::Custom("polkit".into()));
    state.polkit_cookie = Some("cookie-99".to_owned());
    state.polkit_authenticating = true;
    state.polkit.set_password("hunter2");

    state.close_panel_and_sync();
    assert!(state.polkit_cookie.is_none());
    assert!(!state.polkit_authenticating);
    assert!(state.polkit.password_mask().is_empty());
    assert!(state.pending_media_net.iter().any(|cmd| matches!(
        cmd,
        LiveMediaNetCommand::CancelPolkit { cookie } if cookie == "cookie-99"
    )));
}

#[test]
fn clipboard_thumbnail_id_hashes_content_and_compositor_kind_maps_all_known_names() {
    let a = wayland_loop::clipboard_thumbnail_id(&[1, 2, 3, 4]);
    let b = wayland_loop::clipboard_thumbnail_id(&[1, 2, 3, 5]);
    let a2 = wayland_loop::clipboard_thumbnail_id(&[1, 2, 3, 4]);
    assert_eq!(a, a2);
    assert_ne!(a, b);

    assert_eq!(
        wayland_loop::wayland_compositor_kind_from_name("hyprland"),
        CompositorKind::Hyprland
    );
    assert_eq!(
        wayland_loop::wayland_compositor_kind_from_name("niri"),
        CompositorKind::Niri
    );
    assert_eq!(
        wayland_loop::wayland_compositor_kind_from_name("sway"),
        CompositorKind::Sway
    );
    assert_eq!(
        wayland_loop::wayland_compositor_kind_from_name("labwc"),
        CompositorKind::Labwc
    );
    assert_eq!(
        wayland_loop::wayland_compositor_kind_from_name("mango"),
        CompositorKind::Mango
    );
    assert_eq!(
        wayland_loop::wayland_compositor_kind_from_name("dwl"),
        CompositorKind::Dwl
    );
    assert_eq!(
        wayland_loop::wayland_compositor_kind_from_name("kde"),
        CompositorKind::Kde
    );
    assert_eq!(
        wayland_loop::wayland_compositor_kind_from_name("unknown"),
        CompositorKind::Unknown
    );
}

#[test]
fn network_password_submit_uses_secure_buffer() {
    let mut state = ShellGuiState::new();
    state.open_panel_and_sync(PanelId::ControlCenter);
    state.cc_network_prompt = Some(CcNetworkPrompt {
        id: "secret:55".to_owned(),
        title: "Office".to_owned(),
        subtitle: "802-11-wireless-security".to_owned(),
        error: String::new(),
        ap_path: None,
        is_enterprise: false,
        username: TextInput::new(""),
        password: TextInput::new("top-secret"),
        revealed: false,
        focus_identity: false,
    });
    let _ = state.parity_control_action("network-password-submit");
    assert!(state.pending_media_net.iter().any(|cmd| matches!(
        cmd,
        LiveMediaNetCommand::RespondNetworkSecret {
            id,
            password: Some(buf),
            ..
        } if id == "secret:55" && buf.bytes() == b"top-secret"
    )));
}

#[test]
fn lock_auth_rejects_stale_generation_and_polkit_fails_closed_while_locked() {
    let mut state = ShellGuiState::new();
    state.begin_lock(false);
    assert!(state.locked);

    let (unlocked, restart) = wayland_loop::apply_lock_auth_events(
        &mut state,
        2,
        vec![
            live_session::LockAuthEvent::PamResult {
                generation: 1,
                ok: true,
                message: String::new(),
            },
            live_session::LockAuthEvent::FingerprintAuthenticated { generation: 1 },
        ],
    );
    assert!(!unlocked);
    assert!(!restart);
    assert!(state.locked);

    let cancel_dmenu = wayland_loop::apply_polkit_requested(
        &mut state,
        "cookie-locked".to_owned(),
        "Authenticate".to_owned(),
        "dialog-password".to_owned(),
        vec![1000],
    );
    assert!(!cancel_dmenu);
    assert!(state.polkit_cookie.is_none());
    assert!(state.panel_manager.active().is_none());
    assert!(state.pending_media_net.iter().any(|cmd| matches!(
        cmd,
        LiveMediaNetCommand::CancelPolkit { cookie } if cookie == "cookie-locked"
    )));

    let (unlocked, restart) = wayland_loop::apply_lock_auth_events(
        &mut state,
        2,
        vec![live_session::LockAuthEvent::PamResult {
            generation: 2,
            ok: true,
            message: String::new(),
        }],
    );
    assert!(unlocked);
    assert!(!restart);
    assert!(!state.locked);

    let (unlocked_again, _) = wayland_loop::apply_lock_auth_events(
        &mut state,
        2,
        vec![live_session::LockAuthEvent::FingerprintAuthenticated { generation: 2 }],
    );
    assert!(!unlocked_again);
}

#[test]
fn network_and_bluetooth_prompts_reject_while_locked_and_replace_cancels_previous() {
    let mut state = ShellGuiState::new();
    state.begin_lock(false);

    wayland_loop::apply_network_secret_requested(
        &mut state,
        "secret:locked".to_owned(),
        "Office".to_owned(),
        "Enter password".to_owned(),
        false,
    );
    assert!(state.cc_network_prompt.is_none());
    assert!(state.pending_media_net.iter().any(|cmd| matches!(
        cmd,
        LiveMediaNetCommand::RespondNetworkSecret {
            id,
            password: None,
            ..
        } if id == "secret:locked"
    )));

    wayland_loop::apply_bluetooth_pairing_requested(
        &mut state,
        "pair:locked".to_owned(),
        "Headset".to_owned(),
        0,
        "123456".to_owned(),
    );
    assert!(state.cc_bluetooth_pairing.is_none());
    assert!(state.pending_media_net.iter().any(|cmd| matches!(
        cmd,
        LiveMediaNetCommand::RespondBluetoothPairing {
            id,
            accepted: false,
            ..
        } if id == "pair:locked"
    )));

    state.locked = false;
    state.pending_media_net.clear();
    let _ = wayland_loop::apply_polkit_requested(
        &mut state,
        "cookie-1".to_owned(),
        "First".to_owned(),
        "dialog-password".to_owned(),
        vec![1000],
    );
    let _ = wayland_loop::apply_polkit_requested(
        &mut state,
        "cookie-2".to_owned(),
        "Second".to_owned(),
        "dialog-password".to_owned(),
        vec![1000],
    );
    assert_eq!(state.polkit_cookie.as_deref(), Some("cookie-2"));
    assert!(state.pending_media_net.iter().any(|cmd| matches!(
        cmd,
        LiveMediaNetCommand::CancelPolkit { cookie } if cookie == "cookie-1"
    )));

    state.pending_media_net.clear();
    state.close_panel_and_sync();
    wayland_loop::apply_network_secret_requested(
        &mut state,
        "secret:orphan".to_owned(),
        "Guest".to_owned(),
        "Enter password".to_owned(),
        false,
    );
    wayland_loop::apply_bluetooth_pairing_requested(
        &mut state,
        "pair:orphan".to_owned(),
        "Speaker".to_owned(),
        0,
        "654321".to_owned(),
    );
    assert!(state.panel_manager.active().is_none());
    assert!(state.begin_lock(false));
    assert!(state.cc_network_prompt.is_none());
    assert!(state.cc_bluetooth_pairing.is_none());
    assert!(state.pending_media_net.iter().any(|cmd| matches!(
        cmd,
        LiveMediaNetCommand::RespondNetworkSecret {
            id,
            password: None,
            ..
        } if id == "secret:orphan"
    )));
    assert!(state.pending_media_net.iter().any(|cmd| matches!(
        cmd,
        LiveMediaNetCommand::RespondBluetoothPairing {
            id,
            accepted: false,
            ..
        } if id == "pair:orphan"
    )));
}

#[test]
fn blocking_hook_runner_enforces_timeout_and_kills_process_group() {
    let mut cfg = kaze_config::config_types::Config::default();
    cfg.hooks.commands.insert(
        kaze_config::config_types::HookKind::LoggingOut,
        vec!["true".to_owned()],
    );
    let manager =
        wayland_loop::build_hook_manager_with_blocking_timeout(&cfg, Duration::from_millis(250));
    assert!(manager.fire_blocking(kaze_hooks::HookKind::LoggingOut));

    assert!(wayland_loop::run_blocking_hook_command(
        "test \"$HOOK_TEST_VAL\" = ok",
        &[kaze_hooks::EnvOverride::new("HOOK_TEST_VAL", "ok")],
        Duration::from_millis(500),
    ));
    assert!(!wayland_loop::run_blocking_hook_command(
        "exit 1",
        &[],
        Duration::from_millis(500),
    ));

    let tmp = tempfile::tempdir().expect("tempdir for blocking hook test");
    let pid_file = tmp.path().join("child.pid");
    let mut hang_cfg = kaze_config::config_types::Config::default();
    hang_cfg.hooks.commands.insert(
        kaze_config::config_types::HookKind::ShuttingDown,
        vec![format!(
            "sleep 30 & pid=$!; printf '%s' \"$pid\" > '{}'; wait",
            pid_file.display()
        )],
    );
    let hang_manager = wayland_loop::build_hook_manager_with_blocking_timeout(
        &hang_cfg,
        Duration::from_millis(250),
    );
    let start = Instant::now();
    let ok = hang_manager.fire_blocking(kaze_hooks::HookKind::ShuttingDown);
    let elapsed = start.elapsed();
    assert!(!ok);
    assert!(
        elapsed >= Duration::from_millis(200) && elapsed < Duration::from_secs(2),
        "blocking hook did not terminate near timeout: {elapsed:?}"
    );
    let raw = std::fs::read_to_string(&pid_file).expect("child pid file written before timeout");
    let child_pid: libc::pid_t = raw.trim().parse().expect("valid child pid");
    assert!(child_pid > 0);
    let mut dead = false;
    for _ in 0..25 {
        if unsafe { libc::kill(child_pid, 0) } != 0 {
            dead = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        dead,
        "child process {child_pid} survived process-group kill"
    );

    assert!(wayland_loop::run_blocking_hook_command_fallback(
        "true",
        &[],
        Duration::from_millis(500),
    ));
    let fallback_pid_file = tmp.path().join("fallback-child.pid");
    let fallback_cmd = format!(
        "sleep 30 & pid=$!; printf '%s' \"$pid\" > '{}'; wait",
        fallback_pid_file.display()
    );
    let fb_start = Instant::now();
    let fb_ok = wayland_loop::run_blocking_hook_command_fallback(
        &fallback_cmd,
        &[],
        Duration::from_millis(250),
    );
    let fb_elapsed = fb_start.elapsed();
    assert!(!fb_ok);
    assert!(
        fb_elapsed >= Duration::from_millis(200) && fb_elapsed < Duration::from_secs(2),
        "fallback hook did not terminate near timeout: {fb_elapsed:?}"
    );
    let fb_raw = std::fs::read_to_string(&fallback_pid_file)
        .expect("fallback child pid file written before timeout");
    let fb_child_pid: libc::pid_t = fb_raw.trim().parse().expect("valid fallback child pid");
    assert!(fb_child_pid > 0);
    let mut fb_dead = false;
    for _ in 0..25 {
        if unsafe { libc::kill(fb_child_pid, 0) } != 0 {
            fb_dead = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        fb_dead,
        "fallback child process {fb_child_pid} survived process-group kill"
    );
}

#[test]
fn switcher_thumbnail_capture_retries_transient_errors_and_respects_budget() {
    use kaze_capture::{
        pointer_cursor_capture::CapturedCursor, screenshot_capture::CaptureBackend,
        screenshot_geometry::LogicalRect, CaptureError, Result as CaptureResult, ScreencopyImage,
    };
    use kaze_wayland::core_wl::wayland_connection::OutputId;
    use std::collections::VecDeque;

    struct MockBackend {
        responses: VecDeque<CaptureResult<ScreencopyImage>>,
        calls: usize,
        deadlines: Vec<Instant>,
        delay: Duration,
    }

    impl CaptureBackend for MockBackend {
        fn available(&self) -> bool {
            true
        }
        fn cursor_available(&self) -> bool {
            false
        }
        fn output_frame(
            &mut self,
            _output: OutputId,
            _region: Option<LogicalRect>,
            _overlay_cursor: bool,
            _deadline: Instant,
        ) -> CaptureResult<ScreencopyImage> {
            Err(CaptureError::Unavailable)
        }
        fn cursor_frame(
            &mut self,
            _output: OutputId,
            _deadline: Instant,
        ) -> CaptureResult<CapturedCursor> {
            Err(CaptureError::Unavailable)
        }
        fn toplevel_frame(
            &mut self,
            _handle: &str,
            deadline: Instant,
        ) -> CaptureResult<ScreencopyImage> {
            self.calls += 1;
            self.deadlines.push(deadline);
            if !self.delay.is_zero() {
                std::thread::sleep(self.delay);
            }
            self.responses
                .pop_front()
                .unwrap_or(Err(CaptureError::Timeout))
        }
    }

    let ok_frame = || {
        ScreencopyImage::from_raw(2, 2, [0xee, 0x23, 0x9f, 0xff].repeat(4))
            .expect("valid screencopy frame")
    };

    let mut retry_timeout = MockBackend {
        responses: VecDeque::from([Err(CaptureError::Timeout), Ok(ok_frame())]),
        calls: 0,
        deadlines: Vec::new(),
        delay: Duration::ZERO,
    };
    let batch_budget = Instant::now() + Duration::from_secs(1);
    let captured = wayland_loop::capture_toplevel_frame_with_retry(
        &mut retry_timeout,
        "win-1",
        batch_budget,
        Duration::from_millis(250),
        2,
    );
    assert!(captured.is_some());
    assert_eq!(retry_timeout.calls, 2);
    assert!(retry_timeout.deadlines.iter().all(|&d| d <= batch_budget));

    let mut retry_protocol = MockBackend {
        responses: VecDeque::from([
            Err(CaptureError::Protocol("image copy frame failed (2)".into())),
            Ok(ok_frame()),
        ]),
        calls: 0,
        deadlines: Vec::new(),
        delay: Duration::ZERO,
    };
    let captured = wayland_loop::capture_toplevel_frame_with_retry(
        &mut retry_protocol,
        "win-2",
        Instant::now() + Duration::from_secs(1),
        Duration::from_millis(250),
        2,
    );
    assert!(captured.is_some());
    assert_eq!(retry_protocol.calls, 2);

    let mut unavailable = MockBackend {
        responses: VecDeque::from([Err(CaptureError::Unavailable), Ok(ok_frame())]),
        calls: 0,
        deadlines: Vec::new(),
        delay: Duration::ZERO,
    };
    let captured = wayland_loop::capture_toplevel_frame_with_retry(
        &mut unavailable,
        "win-3",
        Instant::now() + Duration::from_secs(1),
        Duration::from_millis(250),
        2,
    );
    assert!(captured.is_none());
    assert_eq!(unavailable.calls, 1);

    let mut expired = MockBackend {
        responses: VecDeque::from([Ok(ok_frame())]),
        calls: 0,
        deadlines: Vec::new(),
        delay: Duration::ZERO,
    };
    let captured = wayland_loop::capture_toplevel_frame_with_retry(
        &mut expired,
        "win-4",
        Instant::now(),
        Duration::from_millis(250),
        2,
    );
    assert!(captured.is_none());
    assert_eq!(expired.calls, 0);

    let mut slow_batch = MockBackend {
        responses: VecDeque::new(),
        calls: 0,
        deadlines: Vec::new(),
        delay: Duration::from_millis(30),
    };
    let tight_batch = Instant::now() + Duration::from_millis(75);
    for idx in 0..8 {
        let _ = wayland_loop::capture_toplevel_frame_with_retry(
            &mut slow_batch,
            &format!("win-slow-{idx}"),
            tight_batch,
            Duration::from_millis(250),
            2,
        );
    }
    assert!(slow_batch.calls <= 4);
    assert!(slow_batch.deadlines.iter().all(|&d| d <= tight_batch));
}

#[test]
fn network_prompt_initializes_password_input_as_secret() {
    let mut state = ShellGuiState::new();
    wayland_loop::apply_network_secret_requested(
        &mut state,
        "secret:wpa".to_owned(),
        "HomeWifi".to_owned(),
        "Enter Wi-Fi password".to_owned(),
        false,
    );
    let prompt = state.cc_network_prompt.as_mut().expect("network prompt");
    let _ = prompt.password.handle_key(
        kaze_ui::kit_controls::TextKey::Text("super-secret-wifi"),
        kaze_ui::kit_controls::TextModifiers::default(),
        1,
    );
    let _ = prompt.password.handle_key(
        kaze_ui::kit_controls::TextKey::Left,
        kaze_ui::kit_controls::TextModifiers::default(),
        2,
    );
    let cursor_before = prompt.password.cursor();
    assert_eq!(cursor_before, "super-secret-wifi".len() - 1);
    let dbg = format!("{:?}", prompt.password);
    assert!(!dbg.contains("super-secret-wifi"));
    assert!(dbg.contains("[REDACTED]"));

    let mut revealed_clone = prompt.password.clone();
    revealed_clone.set_password(false);
    assert_eq!(revealed_clone.cursor(), cursor_before);
    let revealed_dbg = format!("{revealed_clone:?}");
    assert!(!revealed_dbg.contains("super-secret-wifi"));
    assert!(revealed_dbg.contains("[REDACTED]"));
}

#[test]
fn screen_capture_coordinator_schedules_cancels_and_rejects_stale_results() {
    use kaze_capture::screenshot_geometry::LogicalRect;
    use kaze_capture::ScreencopyImage;

    let mut state = ShellGuiState::new();
    state.monitor_w = 640;
    state.monitor_h = 360;
    assert!(state.screen_capture.next_deadline().is_none());
    assert!(!state.screen_capture.is_active());

    let t0 = Instant::now();
    state.open_panel_and_sync(PanelId::Custom("color-picker".to_owned()));
    let gen_a = state
        .schedule_screen_capture(
            ScreenCaptureRequest::Eyedropper {
                reopen_color_picker: true,
                monitor_w: 640,
                monitor_h: 360,
            },
            SCREEN_CAPTURE_HIDE_DELAY,
            t0,
        )
        .expect("eyedropper scheduled");
    assert!(state.panel_manager.active().is_none());
    assert!(state.motion.closing_panel_surface().is_none());
    assert_eq!(
        state.screen_capture.next_deadline(),
        Some(t0 + SCREEN_CAPTURE_HIDE_DELAY)
    );
    assert!(state
        .screen_capture
        .take_due(t0 + Duration::from_millis(30))
        .is_none());

    let dispatch_a = state
        .screen_capture
        .take_due(t0 + SCREEN_CAPTURE_HIDE_DELAY)
        .expect("eyedropper ready after hide delay");
    let cancel_a = match dispatch_a {
        ScreenCaptureDispatch::SpawnWorker {
            generation, cancel, ..
        } => {
            assert_eq!(generation, gen_a);
            cancel
        }
        _ => panic!("expected SpawnWorker for eyedropper"),
    };
    assert!(!cancel_a.load(Ordering::Acquire));

    let desktop = LogicalRect {
        x: 0,
        y: 0,
        width: 640,
        height: 360,
    };
    let gen_b = state
        .schedule_screen_capture(
            ScreenCaptureRequest::Annotate {
                focused_output: None,
            },
            Duration::ZERO,
            t0 + Duration::from_millis(70),
        )
        .expect("annotate scheduled");
    assert_ne!(gen_a, gen_b);
    assert!(cancel_a.load(Ordering::Acquire));

    let dispatch_b = state
        .screen_capture
        .take_due(t0 + Duration::from_millis(70))
        .expect("annotate immediate dispatch");
    let cancel_b = match dispatch_b {
        ScreenCaptureDispatch::SpawnWorker {
            generation, cancel, ..
        } => {
            assert_eq!(generation, gen_b);
            cancel
        }
        _ => panic!("expected SpawnWorker for annotate"),
    };

    let stale_img = ScreencopyImage::from_raw(4, 4, vec![255u8; 4 * 4 * 4]).expect("img");
    state.apply_background_job(CaptureJobResult::ScreenCaptureReady {
        generation: gen_a,
        payload: ScreenCapturePayload::Annotate {
            captured: Some(stale_img),
        },
    });
    assert!(state.annotation_overlay.is_none());
    assert!(state.screen_capture.is_active());

    let fresh_img = ScreencopyImage::from_raw(8, 6, vec![128u8; 8 * 6 * 4]).expect("img");
    state.apply_background_job(CaptureJobResult::ScreenCaptureReady {
        generation: gen_b,
        payload: ScreenCapturePayload::Annotate {
            captured: Some(fresh_img),
        },
    });
    assert!(!cancel_b.load(Ordering::Acquire));
    assert!(!state.screen_capture.is_active());
    assert!(state.screen_capture.next_deadline().is_none());
    assert_eq!(
        state.panel_manager.active(),
        Some(&PanelId::Custom("annotate".to_owned()))
    );
    assert_eq!(
        state
            .annotation_overlay
            .as_ref()
            .and_then(|o| o.background())
            .map(ScreencopyImage::dimensions),
        Some((8, 6))
    );

    let (geom_tx, geom_rx) = std::sync::mpsc::channel();
    state.pending_region_geom_tx = Some(geom_tx);
    let gen_region = state
        .schedule_screen_capture(
            ScreenCaptureRequest::Region {
                freeze: true,
                confirm: false,
                remember: false,
                last_region: None,
                desktop,
                focused_output: None,
            },
            Duration::ZERO,
            t0 + Duration::from_millis(90),
        )
        .expect("region scheduled");
    let cancel_region = match state
        .screen_capture
        .take_due(t0 + Duration::from_millis(90))
        .expect("region dispatch")
    {
        ScreenCaptureDispatch::SpawnWorker {
            generation, cancel, ..
        } => {
            assert_eq!(generation, gen_region);
            cancel
        }
        _ => panic!("expected SpawnWorker for frozen region"),
    };
    state.open_panel_and_sync(PanelId::Launcher);
    assert!(cancel_region.load(Ordering::Acquire));
    assert!(!state.screen_capture.is_active());
    assert!(geom_rx.try_recv().is_err());
    state.apply_background_job(CaptureJobResult::ScreenCaptureReady {
        generation: gen_region,
        payload: ScreenCapturePayload::Region {
            frozen: None,
            desktop,
            confirm: false,
            remember: false,
            last_region: None,
        },
    });
    assert_eq!(state.panel_manager.active(), Some(&PanelId::Launcher));
    assert!(state.region_overlay.is_none());

    let (geom_tx2, geom_rx2) = std::sync::mpsc::channel();
    state.pending_region_geom_tx = Some(geom_tx2);
    let gen_lock = state
        .schedule_screen_capture(
            ScreenCaptureRequest::Region {
                freeze: true,
                confirm: false,
                remember: false,
                last_region: None,
                desktop,
                focused_output: None,
            },
            Duration::ZERO,
            t0 + Duration::from_millis(120),
        )
        .expect("region before lock");
    let cancel_lock = match state
        .screen_capture
        .take_due(t0 + Duration::from_millis(120))
        .expect("region dispatch before lock")
    {
        ScreenCaptureDispatch::SpawnWorker { cancel, .. } => cancel,
        _ => panic!("expected SpawnWorker"),
    };
    assert!(state.begin_lock(false));
    assert!(cancel_lock.load(Ordering::Acquire));
    assert!(!state.screen_capture.is_active());
    assert!(matches!(
        geom_rx2.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Disconnected)
    ));
    state.apply_background_job(CaptureJobResult::ScreenCaptureReady {
        generation: gen_lock,
        payload: ScreenCapturePayload::Region {
            frozen: None,
            desktop,
            confirm: false,
            remember: false,
            last_region: None,
        },
    });
    assert!(state.region_overlay.is_none());
    assert!(state
        .schedule_screen_capture(
            ScreenCaptureRequest::Annotate {
                focused_output: None,
            },
            Duration::ZERO,
            t0 + Duration::from_millis(130),
        )
        .is_none());

    state.locked = false;
    let _gen_unfrozen = state
        .schedule_screen_capture(
            ScreenCaptureRequest::Region {
                freeze: false,
                confirm: false,
                remember: false,
                last_region: None,
                desktop,
                focused_output: None,
            },
            SCREEN_CAPTURE_HIDE_DELAY,
            t0 + Duration::from_millis(150),
        )
        .expect("unfrozen region");
    state.dispatch_due_screen_capture(
        kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind::Hyprland,
        t0 + Duration::from_millis(150) + SCREEN_CAPTURE_HIDE_DELAY,
    );
    assert!(!state.screen_capture.is_active());
    assert_eq!(state.screen_capture.active_worker_count(), 0);
    assert_eq!(
        state.panel_manager.active(),
        Some(&PanelId::Custom("region-capture".to_owned()))
    );
    assert!(state.region_overlay.is_some());

    let _gen_timeout = state
        .schedule_screen_capture(
            ScreenCaptureRequest::Eyedropper {
                reopen_color_picker: true,
                monitor_w: 640,
                monitor_h: 360,
            },
            Duration::ZERO,
            t0 + Duration::from_millis(300),
        )
        .expect("timeout test capture");
    let cancel_timeout = match state
        .screen_capture
        .take_due(t0 + Duration::from_millis(300))
        .expect("spawn worker")
    {
        ScreenCaptureDispatch::SpawnWorker { cancel, .. } => cancel,
        _ => panic!("expected SpawnWorker"),
    };
    state.dispatch_due_screen_capture(
        kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind::Hyprland,
        t0 + Duration::from_millis(300) + SCREEN_CAPTURE_WORKER_HARD_TIMEOUT,
    );
    assert!(cancel_timeout.load(Ordering::Acquire));
    assert!(!state.screen_capture.is_active());
    assert_eq!(
        state.panel_manager.active(),
        Some(&PanelId::Custom("color-picker".to_owned()))
    );

    let slot1 = state.screen_capture.try_acquire_worker_slot();
    let slot2 = state.screen_capture.try_acquire_worker_slot();
    let slot3 = state.screen_capture.try_acquire_worker_slot();
    assert!(slot1.is_some());
    assert!(slot2.is_some());
    assert!(slot3.is_none());
    assert_eq!(state.screen_capture.active_worker_count(), 2);
    drop(slot1);
    drop(slot2);
    assert_eq!(state.screen_capture.active_worker_count(), 0);
}

#[test]
fn bounded_capture_command_enforces_timeout_and_precancel_and_reaper_fallback_kills_group() {
    use std::os::unix::process::CommandExt;

    let cancel = std::sync::atomic::AtomicBool::new(false);
    let started = Instant::now();
    let timed_out = capture_image_via_command_bounded(
        "sh",
        &["-c", "sleep 10"],
        Duration::from_millis(90),
        &cancel,
    );
    assert!(timed_out.is_none());
    assert!(started.elapsed() < Duration::from_secs(2));

    cancel.store(true, Ordering::Release);
    let precancel_start = Instant::now();
    let precancelled = capture_image_via_command_bounded(
        "sh",
        &["-c", "sleep 10"],
        Duration::from_secs(5),
        &cancel,
    );
    assert!(precancelled.is_none());
    assert!(precancel_start.elapsed() < Duration::from_millis(50));

    let pid_file =
        std::env::temp_dir().join(format!("kaze-reaper-fallback-{}.pid", std::process::id()));
    let _ = std::fs::remove_file(&pid_file);
    let script = format!(
        "sleep 30 & pid=$!; printf '%s' \"$pid\" > '{}'; wait",
        pid_file.display()
    );
    let mut cmd = std::process::Command::new("sh");
    cmd.args(["-c", &script])
        .process_group(0)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let child = cmd.spawn().expect("spawn test hook child");
    let wait_until = Instant::now() + Duration::from_secs(2);
    let mut grandchild_pid: Option<libc::pid_t> = None;
    while Instant::now() < wait_until {
        if let Ok(raw) = std::fs::read_to_string(&pid_file) {
            if let Ok(parsed) = raw.trim().parse::<libc::pid_t>() {
                if parsed > 0 {
                    grandchild_pid = Some(parsed);
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let grandchild = grandchild_pid.expect("grandchild pid recorded");
    let spawned_ok =
        wayland_loop::reap_hook_child_with_spawner(child, Duration::from_millis(250), |_job| {
            Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "eagain",
            ))
        });
    assert!(!spawned_ok);
    let _ = std::fs::remove_file(&pid_file);
    let mut gone = false;
    for _ in 0..40 {
        let rc = unsafe { libc::kill(grandchild, 0) };
        if rc != 0 {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(gone, "reaper fallback must kill child process group");
}

#[test]
fn capture_hidden_surfaces_midflight_cancel_and_post_select_fallback_are_enforced() {
    use kaze_capture::screenshot_geometry::LogicalRect;
    use kaze_capture::ConfirmAction;

    assert!(wayland_loop::is_capture_hidden_surface_id("kaze-panel"));
    assert!(wayland_loop::is_capture_hidden_surface_id(
        "kaze-panel-shield"
    ));
    assert!(wayland_loop::is_capture_hidden_surface_id(
        "kaze-panel-closing"
    ));
    assert!(wayland_loop::is_capture_hidden_surface_id(
        "kaze-panel-shield:DP-1"
    ));
    assert!(wayland_loop::is_capture_hidden_surface_id(
        "kaze-region-capture:DP-1"
    ));
    assert!(wayland_loop::is_capture_hidden_surface_id(
        "kaze-eyedropper:HDMI-A-1"
    ));
    assert!(!wayland_loop::is_capture_hidden_surface_id("kaze-bar:DP-1"));
    assert!(!wayland_loop::is_capture_hidden_surface_id(
        "kaze-wallpaper:DP-1"
    ));
    assert!(!wayland_loop::is_capture_hidden_surface_id(
        "kaze-lockscreen:DP-1"
    ));

    let pid_file =
        std::env::temp_dir().join(format!("kaze-capture-midcancel-{}.pid", std::process::id()));
    let _ = std::fs::remove_file(&pid_file);
    let script = format!(
        "sleep 30 & pid=$!; printf '%s' \"$pid\" > '{}'; wait",
        pid_file.display()
    );
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cancel_trigger = Arc::clone(&cancel);
    let pid_file_watcher = pid_file.clone();
    let trigger = std::thread::spawn(move || {
        let wait_until = Instant::now() + Duration::from_secs(2);
        let mut grandchild: Option<libc::pid_t> = None;
        while Instant::now() < wait_until {
            if let Ok(raw) = std::fs::read_to_string(&pid_file_watcher) {
                if let Ok(parsed) = raw.trim().parse::<libc::pid_t>() {
                    if parsed > 0 {
                        grandchild = Some(parsed);
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        cancel_trigger.store(true, Ordering::Release);
        grandchild
    });
    let started = Instant::now();
    let result =
        capture_image_via_command_bounded("sh", &["-c", &script], Duration::from_secs(5), &cancel);
    let elapsed = started.elapsed();
    let grandchild = trigger
        .join()
        .expect("trigger thread joined")
        .expect("grandchild pid recorded");
    let _ = std::fs::remove_file(&pid_file);
    assert!(result.is_none());
    assert!(
        elapsed < Duration::from_secs(2),
        "mid-flight cancel should abort promptly, took {elapsed:?}"
    );
    let mut gone = false;
    for _ in 0..40 {
        let rc = unsafe { libc::kill(grandchild, 0) };
        if rc != 0 {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(gone, "mid-flight cancel must kill capture process group");

    let mut state = ShellGuiState::new();
    let slot1 = state
        .screen_capture
        .try_acquire_worker_slot()
        .expect("slot 1");
    let slot2 = state
        .screen_capture
        .try_acquire_worker_slot()
        .expect("slot 2");
    let t0 = Instant::now();
    let rect = LogicalRect {
        x: 10,
        y: 20,
        width: 120,
        height: 80,
    };
    let _gen = state
        .schedule_screen_capture(
            ScreenCaptureRequest::RegionPostSelect {
                rect,
                confirm: ConfirmAction::Default,
                focused_output: None,
                show_cursor: false,
            },
            Duration::ZERO,
            t0,
        )
        .expect("scheduled post-select");
    state.dispatch_due_screen_capture(
        kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind::Hyprland,
        t0,
    );
    assert!(!state.screen_capture.is_active());
    assert_eq!(
        state.pending_screenshot.as_deref(),
        Some("region 10,20 120x80")
    );
    drop(slot1);
    drop(slot2);

    let host = wayland_loop::SharedGuiHost {
        gui: Arc::new(Mutex::new(ShellGuiState::new())),
    };
    assert!(host.request_region_geom().is_err());
    {
        let mut guard = host.gui.lock().expect("lock gui");
        guard.live_mode = true;
        guard.locked = true;
    }
    let locked_err = host.request_region_geom().expect_err("locked must refuse");
    assert!(locked_err.contains("locked"));
    {
        let guard = host.gui.lock().expect("lock gui");
        assert!(guard.pending_region_geom_tx.is_none());
        assert!(!guard.pending_region_capture);
    }
}

#[test]
fn screen_capture_suppresses_closing_panel_and_tray_surfaces_and_recovers_all_timeouts() {
    use kaze_capture::screenshot_geometry::LogicalRect;
    use kaze_capture::ConfirmAction;
    use kaze_shell_bar::tray_menu::{TrayMenuItem, TrayMenuView};

    assert!(wayland_loop::is_capture_hidden_surface_id("kaze-tray-menu"));
    assert!(wayland_loop::is_capture_hidden_surface_id(
        "kaze-tray-menu-closing"
    ));
    assert!(wayland_loop::is_capture_hidden_surface_id(
        "kaze-tray-shield"
    ));
    assert!(wayland_loop::is_capture_hidden_surface_id(
        "kaze-tray-shield:DP-1"
    ));
    assert!(wayland_loop::is_capture_hidden_surface_id(
        "kaze-tray-submenu-1"
    ));
    assert!(wayland_loop::is_capture_hidden_surface_id("kaze-tooltip"));

    let mut state = ShellGuiState::new();
    state.monitor_w = 1280;
    state.monitor_h = 720;
    state.motion.enable_live(1.0);
    state.motion.set_gpu_transitions(true);
    assert!(state.motion.is_active_mode());

    state.open_panel_and_sync(PanelId::ControlCenter);
    let open_surfaces = state.render_surface_specs(1280, 720);
    assert!(open_surfaces
        .iter()
        .any(|(spec, _)| spec.id == "kaze-panel"));
    let mut anim_now = Instant::now();
    for _ in 0..20 {
        anim_now += Duration::from_millis(16);
        let _ = state.motion.tick(anim_now);
    }
    let _ = state.render_surface_specs(1280, 720);
    assert!(state.last_panel_spec.is_some());
    assert!(state.last_panel_scene.is_some());

    state.close_panel_and_sync();
    let normal_closing = state.render_surface_specs(1280, 720);
    assert!(
        normal_closing
            .iter()
            .any(|(spec, _)| spec.id == "kaze-panel"),
        "normal animated panel close should produce closing panel surface"
    );

    state.open_panel_and_sync(PanelId::ControlCenter);
    let _ = state.render_surface_specs(1280, 720);
    for _ in 0..20 {
        anim_now += Duration::from_millis(16);
        let _ = state.motion.tick(anim_now);
    }
    let _ = state.render_surface_specs(1280, 720);

    let t0 = Instant::now();
    let desktop = LogicalRect {
        x: 0,
        y: 0,
        width: 1280,
        height: 720,
    };
    let _gen = state
        .schedule_screen_capture(
            ScreenCaptureRequest::Region {
                freeze: true,
                confirm: false,
                remember: false,
                last_region: None,
                desktop,
                focused_output: None,
            },
            SCREEN_CAPTURE_HIDE_DELAY,
            t0,
        )
        .expect("region capture scheduled");
    let hidden_surfaces = state.render_surface_specs(1280, 720);
    assert!(
        !hidden_surfaces
            .iter()
            .any(|(spec, _)| wayland_loop::is_capture_hidden_surface_id(&spec.id)),
        "closing panel animation must not re-map during 60ms capture hide window"
    );

    let make_tray_menu = || ActiveTrayMenu {
        item_id: ":1.42/StatusNotifierItem".to_owned(),
        menu_path: "/MenuBar".to_owned(),
        anchor_x: 100,
        anchor_y: 40,
        local_anchor_rect: None,
        serial: None,
        from_dock: false,
        output: None,
        view: TrayMenuView {
            items: vec![TrayMenuItem::Entry {
                id: 1,
                label: "Quit".to_owned(),
                enabled: true,
                checked: None,
                children: Vec::new(),
            }],
        },
    };
    state.active_tray_menu = Some(make_tray_menu());
    let tray_open_surfaces = state.render_surface_specs(1280, 720);
    assert!(tray_open_surfaces
        .iter()
        .any(|(spec, _)| spec.id == "kaze-tray-menu"));
    for _ in 0..20 {
        anim_now += Duration::from_millis(16);
        let _ = state.motion.tick(anim_now);
    }
    let _ = state.render_surface_specs(1280, 720);
    state.close_tray_menu();
    let normal_tray_closing = state.render_surface_specs(1280, 720);
    assert!(
        normal_tray_closing
            .iter()
            .any(|(spec, _)| spec.id == "kaze-tray-menu-closing"),
        "normal animated tray close should produce closing tray surface"
    );

    state.active_tray_menu = Some(make_tray_menu());
    let _ = state.render_surface_specs(1280, 720);
    for _ in 0..20 {
        anim_now += Duration::from_millis(16);
        let _ = state.motion.tick(anim_now);
    }
    let _ = state.render_surface_specs(1280, 720);
    let _gen2 = state
        .schedule_screen_capture(
            ScreenCaptureRequest::Annotate {
                focused_output: None,
            },
            SCREEN_CAPTURE_HIDE_DELAY,
            t0 + Duration::from_millis(10),
        )
        .expect("annotate capture scheduled");
    assert!(state.active_tray_menu.is_none());
    let tray_hidden_surfaces = state.render_surface_specs(1280, 720);
    assert!(
        !tray_hidden_surfaces
            .iter()
            .any(|(spec, _)| wayland_loop::is_capture_hidden_surface_id(&spec.id)),
        "closing tray menu animation must not re-map during 60ms capture hide window"
    );

    let (geom_tx, geom_rx) = std::sync::mpsc::channel();
    state.pending_region_geom_tx = Some(geom_tx);
    let _gen_reg = state
        .schedule_screen_capture(
            ScreenCaptureRequest::Region {
                freeze: true,
                confirm: false,
                remember: false,
                last_region: None,
                desktop,
                focused_output: None,
            },
            Duration::ZERO,
            t0 + Duration::from_millis(20),
        )
        .expect("region timeout schedule");
    assert!(matches!(
        state
            .screen_capture
            .take_due(t0 + Duration::from_millis(20)),
        Some(ScreenCaptureDispatch::SpawnWorker { .. })
    ));
    state.dispatch_due_screen_capture(
        kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind::Hyprland,
        t0 + Duration::from_millis(20) + SCREEN_CAPTURE_WORKER_HARD_TIMEOUT,
    );
    assert_eq!(
        state.panel_manager.active(),
        Some(&PanelId::Custom("region-capture".to_owned()))
    );
    assert!(state.region_overlay.is_some());
    assert!(state.pending_region_geom_tx.is_some());
    assert!(matches!(
        geom_rx.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));

    let _gen_ann = state
        .schedule_screen_capture(
            ScreenCaptureRequest::Annotate {
                focused_output: None,
            },
            Duration::ZERO,
            t0 + Duration::from_millis(30),
        )
        .expect("annotate timeout schedule");
    assert!(matches!(
        state
            .screen_capture
            .take_due(t0 + Duration::from_millis(30)),
        Some(ScreenCaptureDispatch::SpawnWorker { .. })
    ));
    state.dispatch_due_screen_capture(
        kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind::Hyprland,
        t0 + Duration::from_millis(30) + SCREEN_CAPTURE_WORKER_HARD_TIMEOUT,
    );
    assert_eq!(
        state.panel_manager.active(),
        Some(&PanelId::Custom("annotate".to_owned()))
    );
    assert!(state.annotation_overlay.is_some());

    let post_rect = LogicalRect {
        x: 40,
        y: 50,
        width: 320,
        height: 180,
    };
    let _gen_post = state
        .schedule_screen_capture(
            ScreenCaptureRequest::RegionPostSelect {
                rect: post_rect,
                confirm: ConfirmAction::Default,
                focused_output: None,
                show_cursor: true,
            },
            Duration::ZERO,
            t0 + Duration::from_millis(40),
        )
        .expect("post-select timeout schedule");
    assert!(matches!(
        state
            .screen_capture
            .take_due(t0 + Duration::from_millis(40)),
        Some(ScreenCaptureDispatch::SpawnWorker { .. })
    ));
    state.dispatch_due_screen_capture(
        kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind::Hyprland,
        t0 + Duration::from_millis(40) + SCREEN_CAPTURE_WORKER_HARD_TIMEOUT,
    );
    assert_eq!(
        state.pending_screenshot.as_deref(),
        Some("region 40,50 320x180")
    );

    assert_eq!(
        grim_region_args(post_rect, false),
        vec!["-g", "40,50 320x180", "-t", "png", "-"]
    );
    assert_eq!(
        grim_region_args(
            LogicalRect {
                x: -10,
                y: 5,
                width: 0,
                height: -4,
            },
            true
        ),
        vec!["-c", "-g", "-10,5 1x1", "-t", "png", "-"]
    );
}

#[test]
fn tray_item_disappearance_closes_external_tray_menu_but_preserves_internal_menu() {
    use kaze_shell_bar::tray_menu::{TrayMenuItem, TrayMenuView};

    let mut state = ShellGuiState::new();
    let sample_view = || TrayMenuView {
        items: vec![TrayMenuItem::Entry {
            id: 1,
            label: "Open".to_owned(),
            enabled: true,
            checked: None,
            children: Vec::new(),
        }],
    };
    state.tray_items = vec![":1.77/StatusNotifierItem".to_owned()];
    state.active_tray_menu = Some(ActiveTrayMenu {
        item_id: ":1.77/StatusNotifierItem".to_owned(),
        menu_path: "/MenuBar".to_owned(),
        anchor_x: 100,
        anchor_y: 40,
        local_anchor_rect: None,
        serial: None,
        from_dock: false,
        output: None,
        view: sample_view(),
    });
    state.reconcile_tray_menu_with_items();
    assert!(state.active_tray_menu.is_some());

    state.tray_items.clear();
    state.reconcile_tray_menu_with_items();
    assert!(state.active_tray_menu.is_none());
    assert!(state.pending_tray_commands.iter().any(|cmd| matches!(
        cmd,
        LiveTrayCommand::CloseMenu { item_id, menu_path }
            if item_id == ":1.77/StatusNotifierItem" && menu_path == "/MenuBar"
    )));

    state.active_tray_menu = Some(ActiveTrayMenu {
        item_id: "__tray_drawer__".to_owned(),
        menu_path: String::new(),
        anchor_x: 100,
        anchor_y: 40,
        local_anchor_rect: None,
        serial: None,
        from_dock: false,
        output: None,
        view: sample_view(),
    });
    state.reconcile_tray_menu_with_items();
    assert!(state.active_tray_menu.is_some());
}

#[test]
fn sustained_clipboard_png_and_notification_churn_stays_bounded_after_idle_trim() {
    use kaze_render::core::async_cache::TextureKey;

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut state = ShellGuiState::new();
    let mut services = BackendServices::new_headless(tmp.path()).expect("headless services");
    let mut dbus_to_mgr: HashMap<u32, u32> = HashMap::new();

    for idx in 1u32..=2250 {
        state.cc_expanded_notifications.insert(idx);
        let events = vec![LiveBackendEvent::NotificationAdded {
            id: idx,
            reply: None,
            app_name: "SoakApp".to_owned(),
            summary: format!("Soak {idx}"),
            body: format!("Notification churn payload {idx}"),
            icon: String::new(),
            icon_is_app_icon: false,
            image: None,
            image_bytes: None,
            actions: Vec::new(),
            urgency: 1,
            transient: false,
            resident: false,
            category: String::new(),
            desktop_entry: String::new(),
            sender: format!(":1.{}", idx % 64),
            timeout_ms: 1000,
        }];
        state.apply_live_events(events, Some(&mut services), &mut dbus_to_mgr);
        if idx % 20 == 0 {
            let expired_ids: Vec<u32> = services.notifications.all().iter().map(|n| n.id).collect();
            for mgr_id in expired_ids {
                let _ = services.notifications.close(mgr_id, CloseReason::Expired);
            }
            let _ = services.notifications.take_events();
            dbus_to_mgr.clear();
        }
    }

    for idx in 0u64..1050 {
        let key = TextureKey {
            source: format!("clip:{idx}"),
            revision: idx,
            target_w: 128,
            target_h: 128,
        };
        let tex = kaze_render::core::Texture::new(128, 128, vec![0xff; 128 * 128 * 4])
            .expect("128x128 thumbnail");
        state.async_tex_cache.insert_prepared(key, tex.clone());
        state.clipboard_tex_cache.insert(idx, tex);
        state.clipboard_tex_order.push_back(idx);
    }

    let remaining_ids: Vec<u32> = services.notifications.all().iter().map(|n| n.id).collect();
    for mgr_id in remaining_ids {
        let _ = services.notifications.close(mgr_id, CloseReason::Expired);
    }
    state.sync_notifications_from_backend(&services);
    let _ = services.notifications.take_events();
    state.trim_idle_state();
    services.notifications.trim_idle();

    assert!(state.notification_history.len() <= 100);
    assert!(state.cc_expanded_notifications.len() <= 100);
    assert!(state.notifications.items.is_empty());
    assert!(state.clipboard_tex_cache.is_empty());
    assert!(state.clipboard_tex_order.is_empty());
    assert_eq!(state.async_tex_cache.resident_bytes(), 0);
    assert!(services.notifications.all().is_empty());
    assert!(services.notifications.take_events().is_empty());
    assert!(services.notifications.history().entries.len() <= 100);
}

#[test]
fn theme_mode_toggle_and_launcher_mode_persist_across_restart() {
    let tmp = tempfile::tempdir().expect("tempdir");
    fs::write(
        tmp.path().join("config.toml"),
        "[theme]\nmode = \"light\"\n",
    )
    .expect("write config.toml");
    let mut services = BackendServices::new_headless(tmp.path()).expect("headless services");
    assert_eq!(
        services.config.config().theme.mode,
        kaze_config::config_types::ThemeMode::Light
    );

    let mut state = ShellGuiState::new();
    state.live_mode = true;
    state.apply_config(services.config.config().clone(), None);
    assert!(!state.dark_mode);
    assert!(state.pending_theme_templates.is_none());

    state
        .handle_action("theme-mode-toggle")
        .expect("theme-mode-toggle");
    assert!(state.dark_mode);
    assert_eq!(
        state.settings.config.theme.mode,
        kaze_config::config_types::ThemeMode::Dark
    );
    assert!(matches!(state.pending_theme_templates, Some((_, true))));
    assert!(state.has_pending_backend_work());
    state.flush_backend_services(&mut services, None, None);
    assert_eq!(
        services.config.config().theme.mode,
        kaze_config::config_types::ThemeMode::Dark
    );

    let restarted = BackendServices::new_headless(tmp.path()).expect("restarted services");
    assert_eq!(
        restarted.config.config().theme.mode,
        kaze_config::config_types::ThemeMode::Dark
    );

    state.pending_theme_templates = None;
    state
        .handle_action("theme-mode light")
        .expect("theme-mode light");
    assert!(!state.dark_mode);
    assert!(matches!(state.pending_theme_templates, Some((_, false))));
    state.flush_backend_services(&mut services, None, None);
    let restarted_light =
        BackendServices::new_headless(tmp.path()).expect("restarted light services");
    assert_eq!(
        restarted_light.config.config().theme.mode,
        kaze_config::config_types::ThemeMode::Light
    );

    state.pending_theme_templates = None;
    state
        .handle_action("theme-mode auto")
        .expect("theme-mode auto");
    assert!(state.pending_theme_templates.is_some());
    state.flush_backend_services(&mut services, None, None);
    let restarted_auto =
        BackendServices::new_headless(tmp.path()).expect("restarted auto services");
    assert_eq!(
        restarted_auto.config.config().theme.mode,
        kaze_config::config_types::ThemeMode::Auto
    );
}

#[test]
fn theme_mode_toggle_works_with_pinned_shell_mode() {
    let tmp = tempfile::tempdir().expect("tempdir");
    fs::write(
        tmp.path().join("config.toml"),
        "[theme]\nmode = \"light\"\nshell_mode = \"dark\"\n",
    )
    .expect("write config.toml");
    let mut services = BackendServices::new_headless(tmp.path()).expect("headless services");
    let mut state = ShellGuiState::new();
    state.live_mode = true;
    state.apply_config(services.config.config().clone(), None);
    assert!(state.dark_mode);
    assert!(!state.effective_theme_mode_dark());
    assert!(!state.build_bar_snapshot().dark_mode);
    state.populate_theme_hub();
    let light_swatches = state.theme_hub_palettes[0].3;
    assert!(!LiveFeatures::resolve_app_theme_dark(
        &state.settings.config
    ));

    state.dirty_all = false;
    state
        .handle_action("theme-mode-toggle")
        .expect("toggle light to dark");
    assert_eq!(
        state.settings.config.theme.mode,
        kaze_config::config_types::ThemeMode::Dark
    );
    assert!(state.dark_mode);
    assert!(state.effective_theme_mode_dark());
    assert!(state.build_bar_snapshot().dark_mode);
    assert!(state.dirty_all);
    assert_ne!(state.theme_hub_palettes[0].3, light_swatches);
    assert!(matches!(state.pending_theme_templates, Some((_, true))));
    state.flush_backend_services(&mut services, None, None);
    let restarted_dark =
        BackendServices::new_headless(tmp.path()).expect("restarted dark services");
    assert_eq!(
        restarted_dark.config.config().theme.mode,
        kaze_config::config_types::ThemeMode::Dark
    );

    state.pending_theme_templates = None;
    state.dirty_all = false;
    state
        .handle_action("theme-mode-toggle")
        .expect("toggle dark to light");
    assert_eq!(
        state.settings.config.theme.mode,
        kaze_config::config_types::ThemeMode::Light
    );
    assert!(state.dark_mode);
    assert!(!state.effective_theme_mode_dark());
    assert!(!state.build_bar_snapshot().dark_mode);
    assert!(state.dirty_all);
    assert_eq!(state.theme_hub_palettes[0].3, light_swatches);
    assert!(matches!(state.pending_theme_templates, Some((_, false))));
    state.flush_backend_services(&mut services, None, None);
    let restarted_light =
        BackendServices::new_headless(tmp.path()).expect("restarted light services");
    assert_eq!(
        restarted_light.config.config().theme.mode,
        kaze_config::config_types::ThemeMode::Light
    );

    state.dirty_all = false;
    state
        .handle_action("theme-mode dark")
        .expect("ipc theme-mode dark");
    assert!(state.dirty_all);
    assert!(state.effective_theme_mode_dark());
}

#[test]
fn settings_window_theme_mode_queues_templates_and_drains_without_duplicate_apply() {
    let tmp = tempfile::tempdir().expect("tempdir");
    fs::write(
        tmp.path().join("config.toml"),
        "[theme]\nmode = \"light\"\n",
    )
    .expect("write config.toml");
    let mut services = BackendServices::new_headless(tmp.path()).expect("headless services");
    let mut state = ShellGuiState::new();
    state.live_mode = true;
    state.apply_config(services.config.config().clone(), None);
    assert!(!state.dark_mode);
    assert!(state.pending_theme_templates.is_none());
    assert!(state.pending_hooks.is_empty());

    state
        .settings
        .set("theme.mode", serde_json::Value::String("dark".to_owned()));
    state.persist_settings_patches();
    state.flush_backend_services(&mut services, None, None);
    assert!(state.dark_mode);
    assert!(matches!(state.pending_theme_templates, Some((_, true))));
    assert_eq!(
        state
            .pending_hooks
            .iter()
            .filter(|(kind, _)| *kind == kaze_hooks::HookKind::ThemeModeChanged)
            .count(),
        1
    );
    let restarted = BackendServices::new_headless(tmp.path()).expect("restarted services");
    assert_eq!(
        restarted.config.config().theme.mode,
        kaze_config::config_types::ThemeMode::Dark
    );

    state.pending_theme_templates = None;
    state.pending_hooks.clear();
    state.pending_settings_patches.push(SettingsPatch {
        path: "theme.mode".to_owned(),
        value: serde_json::Value::String("dark".to_owned()),
    });
    state.flush_backend_services(&mut services, None, None);
    assert!(state.pending_theme_templates.is_none());
    assert!(state.pending_hooks.is_empty());

    state.pending_config_reload = true;
    assert!(!state.has_pending_backend_work());
    state.flush_backend_services(&mut services, None, None);
    assert!(state.pending_config_reload);

    state.pending_config_reload = false;
    state
        .panel_manager
        .open(PanelId::Custom("setup-wizard".to_owned()));
    state.rendered_panel = Some(PanelId::Custom("setup-wizard".to_owned()));
    state.last_panel_hits = vec![HitRegion {
        id: "mode:light".to_owned(),
        rect: Rect {
            x: 10.0,
            y: 10.0,
            width: 80.0,
            height: 30.0,
        },
    }];
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point { x: 20.0, y: 20.0 },
            button: 1,
        },
    ));
    assert_eq!(
        state.settings.config.theme.mode,
        kaze_config::config_types::ThemeMode::Dark
    );
    state.flush_backend_services(&mut services, None, None);
    assert_eq!(
        state.settings.config.theme.mode,
        kaze_config::config_types::ThemeMode::Light
    );
    assert!(matches!(state.pending_theme_templates, Some((_, false))));
    let restarted_wizard =
        BackendServices::new_headless(tmp.path()).expect("restarted wizard services");
    assert_eq!(
        restarted_wizard.config.config().theme.mode,
        kaze_config::config_types::ThemeMode::Light
    );
}

#[test]
fn json_to_toml_persists_arrays_and_objects_across_restart() {
    let nested = serde_json::json!({
        "tags": ["alpha", "beta"],
        "meta": { "enabled": true, "count": 3 }
    });
    let converted = json_to_toml(&nested).expect("nested json converts to toml");
    let table = converted.as_table().expect("table");
    assert_eq!(
        table
            .get("tags")
            .and_then(toml::Value::as_array)
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(
        table
            .get("meta")
            .and_then(toml::Value::as_table)
            .and_then(|m| m.get("count"))
            .and_then(toml::Value::as_integer),
        Some(3)
    );
    assert!(json_to_toml(&serde_json::Value::Null).is_none());
    assert!(json_to_toml(&serde_json::json!(["ok", null])).is_none());

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut services = BackendServices::new_headless(tmp.path()).expect("headless services");
    let mut state = ShellGuiState::new();
    state.apply_config(services.config.config().clone(), None);
    state.pending_settings_patches.push(SettingsPatch {
        path: "dock.pinned".to_owned(),
        value: serde_json::json!(["foot", "firefox"]),
    });
    state.pending_settings_patches.push(SettingsPatch {
        path: "widget.taskbar.pinned".to_owned(),
        value: serde_json::json!(["foot"]),
    });
    state.pending_settings_patches.push(SettingsPatch {
        path: "shell.launcher.pinned".to_owned(),
        value: serde_json::json!(["foot.desktop"]),
    });
    state.pending_settings_patches.push(SettingsPatch {
        path: "plugins.enabled".to_owned(),
        value: serde_json::json!(["kaze/demo-plugin"]),
    });
    state.flush_backend_services(&mut services, None, None);

    let restarted = BackendServices::new_headless(tmp.path()).expect("restarted services");
    let cfg = restarted.config.config();
    assert_eq!(
        cfg.dock.pinned,
        vec!["foot".to_owned(), "firefox".to_owned()]
    );
    assert_eq!(
        cfg.widgets
            .get("taskbar")
            .and_then(|w| w.find_setting("pinned"))
            .and_then(|v| v.as_strings()),
        Some(&["foot".to_owned()][..])
    );
    assert_eq!(cfg.shell.launcher.pinned, vec!["foot.desktop".to_owned()]);
    assert_eq!(cfg.plugins.enabled, vec!["kaze/demo-plugin".to_owned()]);
}

#[test]
fn dock_toggle_persists_override_while_runtime_actions_do_not() {
    let tmp = tempfile::tempdir().expect("tempdir");
    fs::write(tmp.path().join("config.toml"), "[dock]\nenabled = false\n")
        .expect("write config.toml");
    let mut services = BackendServices::new_headless(tmp.path()).expect("headless services");
    let mut state = ShellGuiState::new();
    state.apply_config(services.config.config().clone(), None);
    assert!(!state.dock_visible);

    state.handle_action("dock-show").expect("dock-show");
    state.flush_backend_services(&mut services, None, None);
    assert!(
        BackendServices::new_headless(tmp.path())
            .expect("restarted after show")
            .config
            .config()
            .dock
            .enabled
    );

    state.handle_action("dock-hide").expect("dock-hide");
    state.flush_backend_services(&mut services, None, None);
    assert!(
        !BackendServices::new_headless(tmp.path())
            .expect("restarted after hide")
            .config
            .config()
            .dock
            .enabled
    );

    state.handle_action("dock-toggle").expect("dock-toggle");
    state.flush_backend_services(&mut services, None, None);
    assert!(
        BackendServices::new_headless(tmp.path())
            .expect("restarted after toggle")
            .config
            .config()
            .dock
            .enabled
    );

    state.pending_settings_patches.clear();
    state
        .handle_action("bar-auto-hide-set on")
        .expect("bar-auto-hide-set");
    state
        .handle_action("bar-layer-set overlay")
        .expect("bar-layer-set");
    state
        .handle_action("bar-reserve-toggle")
        .expect("bar-reserve-toggle");
    state.handle_action("osd-disable").expect("osd-disable");
    state
        .handle_action("desktop-widgets-hide")
        .expect("desktop-widgets-hide");
    assert!(state.pending_settings_patches.is_empty());
}

#[test]
fn wallpaper_fill_mode_and_favorites_persist_across_restart() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let wp = tmp.path().join("wall.png");
    fs::write(&wp, b"fake").expect("write wall");
    let wp_str = wp.to_string_lossy().into_owned();

    let mut services = BackendServices::new_headless(tmp.path()).expect("headless services");
    let mut state = ShellGuiState::new();
    state.apply_config(services.config.config().clone(), Some(wp_str.clone()));
    assert_eq!(state.wallpaper_panel.fill_mode, "crop");

    for expected in ["fit", "stretch", "center", "repeat", "span", "crop"] {
        let action = state.parity_wallpaper_action("crop");
        assert_eq!(
            action,
            Some(WallpaperPanelAction::CycleFillMode(expected.to_owned()))
        );
        state.flush_backend_services(&mut services, None, None);
        assert!(services.config.problem().is_none());
        let restarted = BackendServices::new_headless(tmp.path()).expect("restarted fill_mode");
        assert_eq!(
            restarted.config.config().wallpaper.fill_mode.as_str(),
            expected
        );
    }

    let _ = state.parity_wallpaper_action("crop");
    state.flush_backend_services(&mut services, None, None);
    let restarted_fit = BackendServices::new_headless(tmp.path()).expect("restarted fit");
    let mut restored_state = ShellGuiState::new();
    restored_state.apply_config(restarted_fit.config.config().clone(), None);
    assert_eq!(restored_state.wallpaper_panel.fill_mode, "fit");

    assert!(state.parity_wallpaper_action("favorite-current").is_none());
    assert!(state.has_pending_backend_work());
    state.flush_backend_services(&mut services, None, None);
    let restarted_fav = BackendServices::new_headless(tmp.path()).expect("restarted fav");
    assert!(restarted_fav
        .config
        .wallpaper()
        .favorites
        .iter()
        .any(|fav| fav.path == wp_str));
    restored_state.sync_wallpaper_favorites(restarted_fav.config.wallpaper());
    assert!(restored_state.wallpaper_favorites.contains(&wp_str));

    assert!(state.parity_wallpaper_action("favorite-current").is_none());
    state.flush_backend_services(&mut services, None, None);
    let restarted_unfav = BackendServices::new_headless(tmp.path()).expect("restarted unfav");
    assert!(restarted_unfav.config.wallpaper().favorites.is_empty());
}

#[test]
fn apply_config_solar_auto_coordinate_change_and_non_parity_fill_mode_persist() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = kaze_config::config_types::Config::default();
    cfg.theme.mode = kaze_config::config_types::ThemeMode::Auto;
    let now = SystemTime::now();
    let mut day_lon = None;
    let mut night_lon = None;
    for step in -18..=18 {
        let lon = f64::from(step) * 10.0;
        let is_night = kaze_theme::theme_service::Schedule::solar(Some(0.0), Some(lon), now).night;
        if is_night && night_lon.is_none() {
            night_lon = Some(lon);
        } else if !is_night && day_lon.is_none() {
            day_lon = Some(lon);
        }
    }
    let day_lon = day_lon.expect("found daytime longitude");
    let night_lon = night_lon.expect("found nighttime longitude");

    let mut state = ShellGuiState::new();
    state.live_mode = true;
    cfg.location.latitude = Some(0.0);
    cfg.location.longitude = Some(day_lon);
    state.apply_config(cfg.clone(), None);
    assert!(!state.dark_mode);
    state.pending_theme_templates = None;
    state.pending_hooks.clear();

    cfg.location.longitude = Some(night_lon);
    state.apply_config(cfg, None);
    assert!(state.dark_mode);
    assert!(matches!(state.pending_theme_templates, Some((_, true))));
    assert!(state
        .pending_hooks
        .iter()
        .any(|(kind, _)| *kind == kaze_hooks::HookKind::ThemeModeChanged));

    let mut services = BackendServices::new_headless(tmp.path()).expect("headless services");
    let mut wp_state = ShellGuiState::new();
    wp_state.apply_config(services.config.config().clone(), None);
    wp_state
        .panel_manager
        .open(PanelId::Custom("wallpaper".to_owned()));
    wp_state.rendered_panel = None;
    wp_state.last_panel_hits.clear();
    assert!(wp_state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point { x: 40.0, y: 60.0 },
            button: 1,
        },
    ));
    assert_eq!(wp_state.wallpaper_panel.fill_mode, "fit");
    wp_state.flush_backend_services(&mut services, None, None);
    let restarted = BackendServices::new_headless(tmp.path()).expect("restarted non-parity");
    assert_eq!(
        restarted.config.config().wallpaper.fill_mode.as_str(),
        "fit"
    );
}

#[test]
fn caelestia_screen_frame_emits_surface_strips_exclusive_zones_and_bar_aligned_corners() {
    let mut state = ShellGuiState::new();
    let mut cfg = state.settings.config.clone();
    if cfg.bars.is_empty() {
        cfg.bars
            .push(kaze_config::config_types::BarConfig::default());
    }
    cfg.bars[0].position = "left".to_owned();
    cfg.bars[0].thickness = 48;
    cfg.bars[0].margin_edge = 0;
    cfg.bars[0].margin_ends = kaze_config::config_types::LengthSpec::from_pixels(0);
    cfg.shell.screen_corners.enabled = true;
    cfg.shell.screen_corners.size = 24;
    cfg.shell.screen_corners.frame_thickness = 10;
    cfg.shell.screen_corners.surface_color = true;
    cfg.shell.screen_corners.follow_bar_edge = true;
    state.apply_config(cfg, None);

    let surfaces = state.render_surfaces(1920, 1080, false, None);
    let find = |id: &str| {
        surfaces
            .iter()
            .find(|(spec, _)| spec.id == id)
            .unwrap_or_else(|| panic!("missing surface {id}"))
    };

    assert!(surfaces
        .iter()
        .all(|(spec, _)| spec.id != "kaze-screen-frame-left"));
    assert!(surfaces
        .iter()
        .all(|(spec, _)| spec.id != "kaze-screen-frame-zone-left"));

    let (top, top_scene) = find("kaze-screen-frame-top");
    assert_eq!(top.width, 1920 - 48);
    assert_eq!(top.height, 10);
    assert_eq!(top.margins, (0, 0, 0, 48));
    assert_eq!(top.exclusive_zone, -1);
    assert_eq!(top.input_rect, Some((0, 0, 0, 0)));
    assert_eq!(top.role, LayerRole::Top);
    assert_eq!(top_scene.commands.len(), 1);

    let (top_zone, _) = find("kaze-screen-frame-zone-top");
    assert_eq!(top_zone.role, LayerRole::Bottom);
    assert_eq!(top_zone.exclusive_zone, 10);
    assert_eq!(top_zone.input_rect, Some((0, 0, 0, 0)));

    let (right, _) = find("kaze-screen-frame-right");
    assert_eq!(right.width, 10);
    assert_eq!(right.height, 1080);
    assert_eq!(right.exclusive_zone, -1);

    let (right_zone, _) = find("kaze-screen-frame-zone-right");
    assert_eq!(right_zone.role, LayerRole::Bottom);
    assert_eq!(right_zone.exclusive_zone, 10);

    let (bottom, _) = find("kaze-screen-frame-bottom");
    assert_eq!(bottom.width, 1920 - 48);
    assert_eq!(bottom.height, 10);
    assert_eq!(bottom.margins, (0, 0, 0, 48));

    let (tl, _) = find("kaze-screen-corner-tl");
    assert_eq!(tl.width, 24);
    assert_eq!(tl.height, 24);
    assert_eq!(tl.margins, (10, 0, 0, 48));
    let (tr, _) = find("kaze-screen-corner-tr");
    assert_eq!(tr.margins, (10, 10, 0, 0));
    let (bl, _) = find("kaze-screen-corner-bl");
    assert_eq!(bl.margins, (0, 0, 10, 48));
    let (br, _) = find("kaze-screen-corner-br");
    assert_eq!(br.margins, (0, 10, 10, 0));

    state.bar_visible = false;
    let hidden_bar_surfaces = state.render_surfaces(1920, 1080, false, None);
    let left_strip = hidden_bar_surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-screen-frame-left")
        .expect("left frame strip when bar hidden");
    assert_eq!(left_strip.0.width, 10);
    let tl_hidden = hidden_bar_surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-screen-corner-tl")
        .expect("tl corner when bar hidden");
    assert_eq!(tl_hidden.0.margins, (10, 0, 0, 10));

    assert!(THEME_HUB_PRESETS.iter().any(|p| p.0 == "caelestia"));
    assert_eq!(
        crate::application_ipc::canonical_layout_preset("caelestia"),
        Some("zentui")
    );

    state.bar_visible = true;
    let secondary = state.render_secondary_output_surfaces("HDMI-A-1", 1920, 1080, false);
    assert!(secondary
        .iter()
        .any(|(spec, _)| spec.id == "kaze-screen-frame-top:HDMI-A-1"));
    assert!(secondary
        .iter()
        .any(|(spec, _)| spec.id == "kaze-screen-frame-zone-top:HDMI-A-1"));
    assert!(secondary
        .iter()
        .any(|(spec, _)| spec.id == "kaze-screen-corner-tl:HDMI-A-1"
            && spec.margins == (10, 0, 0, 48)));

    let mut osd_cfg = state.settings.config.clone();
    osd_cfg.osd.orientation = "vertical".to_owned();
    osd_cfg.osd.position_vertical = "center_right".to_owned();
    osd_cfg.osd.border = false;
    osd_cfg.osd.border_width = 0.0;
    osd_cfg.osd.offset_x = 18;
    osd_cfg.shell.popup_shadows = true;
    osd_cfg.shell.panel.shadow = true;
    osd_cfg.shell.panel.launcher_position = "bottom_center".to_owned();
    osd_cfg.shell.panel.open_near_click_launcher = false;
    osd_cfg.shell.launcher.search_position =
        kaze_config::config_types::LauncherSearchPosition::Bottom;
    state.apply_config(osd_cfg, None);
    state.osd = kaze_shell_panels::osd::Osd::new(
        kaze_shell_panels::osd::OsdKind::Volume,
        0.65,
        Duration::from_secs(5),
    );
    let osd_surfaces = state.render_surfaces(1920, 1080, false, None);
    let (osd_spec, _) = osd_surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-osd")
        .expect("vertical osd surface");
    assert_eq!(osd_spec.anchor, Anchor::RIGHT);
    assert_eq!(osd_spec.margins, (0, 18, 0, 0));
    assert!(
        osd_spec.height > osd_spec.width,
        "expected vertical OSD pill, got {}x{}",
        osd_spec.width,
        osd_spec.height
    );

    assert!(state.handle_action("panel-open launcher").is_ok());
    let launcher_surfaces = state.render_surfaces(1920, 1080, false, None);
    let (launcher_spec, _) = launcher_surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .expect("bottom-center launcher panel");
    assert_eq!(launcher_spec.anchor, Anchor::BOTTOM);
    assert!(
        launcher_spec.margins.2 >= 10,
        "bottom-center launcher must clear 10px bottom screen frame, got margins {:?}",
        launcher_spec.margins
    );

    assert!(state
        .handle_action("panel-open control-center home")
        .is_ok());
    let cc_surfaces = state.render_surfaces(1920, 1080, false, None);
    let (cc_spec, _) = cc_surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .expect("control-center panel");
    assert!(
        cc_spec.margins.3 >= 48,
        "control-center must not overlap 48px left bar, got margins {:?}",
        cc_spec.margins
    );
    assert!(
        cc_spec.margins.0 >= 10,
        "control-center must clear 10px top frame, got margins {:?}",
        cc_spec.margins
    );

    let mut alpha_cfg = state.settings.config.clone();
    alpha_cfg.bars[0].background_opacity = 0.8;
    state.apply_config(alpha_cfg, None);
    let alpha_surfaces = state.render_surfaces(1920, 1080, false, None);
    let (_, alpha_top_scene) = alpha_surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-screen-frame-top")
        .expect("alpha top frame");
    match alpha_top_scene.commands[0] {
        kaze_render::RenderCommand::RoundedRect { color, .. } => {
            assert_eq!(color.a, 204);
        }
        _ => panic!("expected rounded rect on top frame"),
    }
}

#[test]
fn caelestia_preset_bar_fits_cleanly_at_1080p_and_768p() {
    let raw = r#"
[shell]
corner_radius_scale = 1.45
button_borders = false
card_borders = false
input_borders = false
popup_borders = false
popup_shadows = true

[shell.screen_corners]
enabled = true
size = 24
frame_thickness = 10
surface_color = true
follow_bar_edge = true

[bar]
order = [ "default" ]

[bar.default]
position = "left"
thickness = 48
padding = 8
widget_spacing = 10
margin_edge = 0
margin_ends = 0
background_opacity = 1.0
border_width = 0.0
radius = 0
hover_highlight = true
start = [ "caelestia_os", "group:caelestia_ws" ]
center = [ "active_window" ]
end = [ "record", "present", "tray", "group:caelestia_clock", "group:caelestia_status", "caelestia_power" ]

[[bar.default.capsule_group]]
id = "caelestia_ws"
members = [ "ws" ]
fill = "surface_container"
border = ""
border_width = 0.0
radius = 18
padding = 6.0
widget_spacing = 6
opacity = 1.0

[[bar.default.capsule_group]]
id = "caelestia_clock"
members = [ "caelestia_clock" ]
fill = "surface_container"
border = ""
border_width = 0.0
radius = 18
padding = 6.0
widget_spacing = 4
opacity = 1.0

[[bar.default.capsule_group]]
id = "caelestia_status"
members = [ "net", "bt", "vol", "bat", "notifications" ]
fill = "surface_container"
border = ""
border_width = 0.0
radius = 18
padding = 6.0
widget_spacing = 7
opacity = 1.0

[widget.ws]
type = "workspaces"
style = "focus_hint"
occupied_bg = true
show_labels = true
show_icons = false
active_pill_size = 2.0

[widget.caelestia_os]
type = "custom_button"
glyph = "kaze-shell"
icon_color = "primary"
scale = 1.15

[widget.active_window]
type = "active_window"
display = "icon_and_text"
invert_rotation = true
icon_size = 16
min_length = 40
max_length = 240
title_scroll = "on_hover"
show_empty_label = true
empty_label = "Desktop"

[widget.caelestia_clock]
type = "clock"
vertical_format = "{:%H\n%M}"
show_glyph = false
font_scale = 1.25
color = "tertiary"

[widget.caelestia_power]
type = "custom_button"
glyph = "power"
icon_color = "error"
scale = 1.05

[widget.net]
type = "network"
show_label = false

[widget.bt]
type = "bluetooth"
show_label = false

[widget.vol]
type = "volume"
hide_label_when_muted = true
hide_when_inactive = true

[widget.bat]
type = "battery"
show_label = false

[widget.record]
type = "custom_button"
enabled = false
glyph = "video"

[widget.present]
type = "custom_button"
enabled = false
glyph = "presentation"
"#;
    let parsed: kaze_config::config_types::Config = toml::from_str(raw).expect("caelestia config");
    let mut state = ShellGuiState::new();
    state.apply_config(parsed, None);
    state.workspaces = (1..=5)
        .map(|id| Workspace {
            selector: String::new(),
            coordinate: None,
            occupied: false,
            urgent: false,
            id,
            name: id.to_string(),
            active: id == 1,
        })
        .collect();
    state.running_windows = vec![
        LiveWindow {
            urgent: false,
            id: "w1".into(),
            title: "Firefox - Caelestia Shell Architecture".into(),
            app_id: "firefox".into(),
            workspace: "1".into(),
            focused: true,
        },
        LiveWindow {
            urgent: false,
            id: "w2".into(),
            title: "Foot".into(),
            app_id: "foot".into(),
            workspace: "2".into(),
            focused: false,
        },
    ];
    state.active_window_title = "Firefox - Caelestia Shell Architecture".into();
    state.clock_text = "14:25".into();
    state.network_connected = true;
    state.bluetooth_available = true;
    state.battery_percent = Some(82);

    for (mw, mh) in [(1920, 1080), (1366, 768)] {
        let surfaces = state.render_surfaces(mw, mh, false, None);
        let (bar_spec, bar_scene) = surfaces
            .iter()
            .find(|(spec, _)| spec.id == "kaze-bar")
            .expect("caelestia bar surface");
        assert!(bar_spec.width >= 48);
        assert_eq!(bar_spec.exclusive_zone, 48);
        assert_eq!(bar_spec.input_rect, Some((0, 0, 48, mh as i32)));
        assert_eq!(bar_spec.height, mh);
        let paint = bar_scene.paint_scene.as_ref().expect("bar paint scene");
        assert!(paint.ops.len() > 10);
        let entry = state
            .bar_caches
            .get("__primary__")
            .expect("primary bar cache");
        assert!(
            entry.hits.len() >= 10,
            "expected all caelestia bar widgets rendered"
        );
        for hit in &entry.hits {
            assert!(
                hit.rect.x >= 0.0 && hit.rect.x + hit.rect.width <= 48.5,
                "hit overflowed bar width at {mw}x{mh}: {:?}",
                hit.rect
            );
            assert!(
                hit.rect.y >= 0.0 && hit.rect.y + hit.rect.height <= mh as f32 + 0.5,
                "hit overflowed bar height at {mw}x{mh}: {:?}",
                hit.rect
            );
        }
    }
}

#[test]
fn caelestia_config_activates_m3_rendering_for_lockscreen_polkit_dialogs_wizard_and_color_picker() {
    let mut caelestia_cfg = kaze_config::config_types::Config::default();
    caelestia_cfg.shell.corner_radius_scale = 1.45;
    caelestia_cfg.shell.button_borders = false;
    caelestia_cfg.shell.card_borders = false;
    caelestia_cfg.shell.input_borders = false;
    caelestia_cfg.shell.popup_borders = false;
    caelestia_cfg.shell.panel.borders = false;

    let mut sharp_cfg = kaze_config::config_types::Config::default();
    sharp_cfg.shell.corner_radius_scale = 0.0;
    sharp_cfg.shell.button_borders = true;
    sharp_cfg.shell.card_borders = true;
    sharp_cfg.shell.input_borders = true;
    sharp_cfg.shell.popup_borders = true;
    sharp_cfg.shell.panel.borders = true;

    let expected_m3_theme = parity_session::control_theme_from_config(&caelestia_cfg);

    let mut state = ShellGuiState::new();
    assert_eq!(
        state.color_picker_state.theme,
        parity_session::control_theme_from_config(&state.settings.config),
        "ShellGuiState::new must initialize color_picker_state.theme from loaded config"
    );
    state.monitor_w = 1280;
    state.monitor_h = 720;
    state.clock_text = "09:42".to_owned();
    state.date_text = "Wednesday, December 9".to_owned();
    state.lockscreen.user_name = "khoa".to_owned();
    state.apply_config(caelestia_cfg.clone(), None);

    assert_eq!(state.color_picker_state.theme, expected_m3_theme);

    state.locked = true;
    state.lockscreen.reset_for_lock();
    state.lockscreen.user_name = "khoa".to_owned();
    let _ = state.handle_input(
        "kaze-lockscreen",
        InputEvent::TextInput(TextEvent::Commit("pw".into())),
    );
    let lock_scene = state.render_lock_scene_for(1280, 720);
    let lock_paint = lock_scene
        .paint_scene
        .as_ref()
        .expect("m3 lock paint scene");
    assert!(
        lock_paint.ops.iter().any(|op| {
            matches!(op, kaze_render::PaintOp::Text { payload, .. } if payload.text == "09")
        }),
        "expected M3 split hour text on lockscreen"
    );
    assert!(
        lock_paint.ops.iter().any(|op| {
            matches!(op, kaze_render::PaintOp::Text { payload, .. } if payload.text == "42")
        }),
        "expected M3 split minute text on lockscreen"
    );
    assert!(
        lock_paint.ops.iter().any(|op| {
            matches!(
                op,
                kaze_render::PaintOp::Text { payload, .. }
                    if payload.text == "WEDNESDAY, DECEMBER 9"
            )
        }),
        "expected M3 uppercase date on lockscreen"
    );
    assert!(
        lock_paint.ops.iter().any(|op| {
            matches!(
                op,
                kaze_render::PaintOp::Rect { rect: r, style, .. }
                    if (r.height - 48.0).abs() < 0.5
                        && (style.radii.tl - 24.0).abs() < 0.5
                        && style.border_width == 0.0
            )
        }),
        "expected M3 borderless 48px pill password input on lockscreen"
    );
    let (_, lock_hits) = parity_session::render_lockscreen_parity(
        &state.lock_parity_state(1280, 720),
        &Palette::from_theme_style(&state.style),
    );
    let mut non_m3_lock_state = state.lock_parity_state(1280, 720);
    non_m3_lock_state.theme = parity_session::control_theme_from_config(&sharp_cfg);
    let (_, non_m3_lock_hits) = parity_session::render_lockscreen_parity(
        &non_m3_lock_state,
        &Palette::from_theme_style(&state.style),
    );
    let reveal_hit = lock_hits
        .iter()
        .find(|h| h.id == "reveal")
        .expect("lockscreen reveal hit");
    let non_m3_reveal_hit = non_m3_lock_hits
        .iter()
        .find(|h| h.id == "reveal")
        .expect("non-m3 lockscreen reveal hit");
    assert!(
        (reveal_hit.rect.x - non_m3_reveal_hit.rect.x).abs() > 100.0,
        "M3 lockscreen reveal hit should sit on opposite side from non-M3"
    );
    assert!(!state.lockscreen.password_revealed);
    assert!(state.handle_input(
        "kaze-lockscreen",
        InputEvent::Press {
            position: Point {
                x: reveal_hit.rect.x + reveal_hit.rect.width * 0.5,
                y: reveal_hit.rect.y + reveal_hit.rect.height * 0.5,
            },
            button: 1,
        },
    ));
    assert!(
        state.lockscreen.password_revealed,
        "clicking M3 lockscreen reveal hit must match rendered geometry"
    );
    state.locked = false;

    state.polkit.action_message = "Authenticate to run privileged tool".to_owned();
    state.polkit.identities = vec!["khoa".to_owned(), "root".to_owned()];
    state.polkit.set_password("secret");
    let polkit_panel = state
        .render_parity_panel(&PanelId::Custom("polkit".to_owned()), 1920, 1080)
        .expect("m3 polkit panel");
    let polkit_paint = polkit_panel
        .scene
        .paint_scene
        .as_ref()
        .expect("m3 polkit paint scene");
    assert!(
        polkit_paint.ops.iter().any(|op| {
            matches!(
                op,
                kaze_render::PaintOp::Rect { rect: r, style, .. }
                    if r.width >= 470.0 && style.radii.tl >= 24.0 && style.border_width == 0.0
            )
        }),
        "expected borderless M3 polkit popup frame"
    );
    assert!(
        polkit_paint.ops.iter().any(|op| {
            matches!(
                op,
                kaze_render::PaintOp::Rect { rect: r, style, .. }
                    if (r.height - 44.0).abs() < 0.5
                        && (style.radii.tl - 22.0).abs() < 0.5
                        && style.border_width == 0.0
            )
        }),
        "expected borderless 44px M3 polkit password pill"
    );
    for id in ["password", "authenticate", "cancel", "identity"] {
        assert!(
            polkit_panel.hits.iter().any(|h| h.id == id),
            "missing polkit hit {id}"
        );
    }
    state
        .panel_manager
        .open(PanelId::Custom("polkit".to_owned()));
    let _ = state.render_surface_specs(1920, 1080);
    let id_hit = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "identity")
        .expect("rendered M3 polkit identity hit")
        .rect;
    assert_eq!(state.polkit.selected_identity(), Some("khoa"));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point {
                x: id_hit.x + id_hit.width * 0.5,
                y: id_hit.y + id_hit.height * 0.5,
            },
            button: 1,
        },
    ));
    assert_eq!(
        state.polkit.selected_identity(),
        Some("root"),
        "clicking M3 polkit identity button must cycle identity"
    );

    state.avatar_file_dialog = Some(kaze_shell_session::dialogs::FileDialog {
        directory: "/home/khoa/Pictures".to_owned(),
        entries: vec!["avatar.png".to_owned()],
        selected: Some("avatar.png".to_owned()),
        open: true,
    });
    state.avatar_dialog_selected = Some(0);
    let dialog_panel = state
        .render_parity_panel(&PanelId::Custom("avatar-picker".to_owned()), 1920, 1080)
        .expect("m3 avatar dialog panel");
    let dialog_paint = dialog_panel
        .scene
        .paint_scene
        .as_ref()
        .expect("m3 dialog paint scene");
    assert!(
        dialog_paint.ops.iter().any(|op| {
            matches!(
                op,
                kaze_render::PaintOp::Rect { rect: r, style, .. }
                    if r.width >= 700.0 && style.radii.tl >= 24.0 && style.border_width == 0.0
            )
        }),
        "expected borderless M3 file dialog popup frame"
    );
    assert!(
        dialog_paint.ops.iter().any(|op| {
            matches!(
                op,
                kaze_render::PaintOp::Rect { rect: r, style, .. }
                    if r.width >= 600.0
                        && (r.height - 32.0).abs() < 0.5
                        && (style.radii.tl - 16.0).abs() < 0.5
            )
        }),
        "expected M3 breadcrumb pill container in file dialog"
    );
    for id in ["close", "cancel", "apply", "parent", "file:0"] {
        assert!(
            dialog_panel.hits.iter().any(|h| h.id == id),
            "missing dialog hit {id}"
        );
    }
    state.avatar_dialog_selected = None;
    state
        .panel_manager
        .open(PanelId::Custom("avatar-picker".to_owned()));
    let _ = state.render_surface_specs(1920, 1080);
    let file_hit = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "file:0")
        .expect("rendered M3 avatar file hit")
        .rect;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point {
                x: file_hit.x + file_hit.width * 0.5,
                y: file_hit.y + file_hit.height * 0.5,
            },
            button: 1,
        },
    ));
    assert_eq!(state.avatar_dialog_selected, Some(0));

    let wizard_panel = state
        .render_parity_panel(&PanelId::Custom("setup-wizard".to_owned()), 1920, 1080)
        .expect("m3 setup wizard panel");
    let wizard_paint = wizard_panel
        .scene
        .paint_scene
        .as_ref()
        .expect("m3 wizard paint scene");
    assert!(
        wizard_paint.ops.iter().any(|op| {
            matches!(
                op,
                kaze_render::PaintOp::Rect { rect: r, style, .. }
                    if r.width >= 630.0 && style.radii.tl >= 24.0 && style.border_width == 0.0
            )
        }),
        "expected borderless M3 setup wizard popup frame"
    );
    for id in ["close", "cancel", "apply"] {
        assert!(
            wizard_panel.hits.iter().any(|h| h.id == id),
            "missing setup wizard hit {id}"
        );
    }
    state.setup_file_dialog_open = true;
    state.setup_file_dialog_dir = "/home/khoa/Pictures".to_owned();
    state.setup_file_dialog_entries = vec!["wall.png".to_owned()];
    state.setup_file_dialog_selected = Some(0);
    state
        .panel_manager
        .open(PanelId::Custom("setup-wizard".to_owned()));
    let _ = state.render_surface_specs(1920, 1080);
    let wizard_modal_panel = state
        .render_parity_panel(&PanelId::Custom("setup-wizard".to_owned()), 1920, 1080)
        .expect("m3 setup wizard modal panel");
    let wizard_modal_paint = wizard_modal_panel
        .scene
        .paint_scene
        .as_ref()
        .expect("m3 wizard modal paint scene");
    assert!(
        wizard_modal_paint.ops.iter().any(|op| {
            matches!(
                op,
                kaze_render::PaintOp::Rect { rect: r, style, .. }
                    if r.width >= 550.0
                        && r.width < 630.0
                        && style.radii.tl >= 20.0
                        && style.border_width == 0.0
            )
        }),
        "expected borderless M3 setup wizard modal file picker"
    );
    let modal_cancel = state
        .last_panel_hits
        .iter()
        .rev()
        .find(|h| h.id == "file-dialog:cancel")
        .expect("m3 wizard modal cancel hit")
        .rect;
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point {
                x: modal_cancel.x + modal_cancel.width * 0.5,
                y: modal_cancel.y + modal_cancel.height * 0.5,
            },
            button: 1,
        },
    ));
    assert!(!state.setup_file_dialog_open);

    state
        .panel_manager
        .open(PanelId::Custom("color-picker".to_owned()));
    let cp_panel = state
        .render_parity_panel(&PanelId::Custom("color-picker".to_owned()), 1920, 1080)
        .expect("m3 color picker panel");
    let cp_paint = cp_panel
        .scene
        .paint_scene
        .as_ref()
        .expect("m3 color picker paint scene");
    assert!(
        cp_paint.ops.iter().any(|op| {
            matches!(
                op,
                kaze_render::PaintOp::Rect { rect: r, style, .. }
                    if r.width >= 350.0 && style.radii.tl >= 24.0 && style.border_width == 0.0
            )
        }),
        "expected borderless M3 color picker popup frame"
    );
    assert!(
        cp_paint.ops.iter().any(|op| {
            matches!(
                op,
                kaze_render::PaintOp::Rect { rect: r, style, .. }
                    if (r.width - 38.0).abs() < 0.5
                        && (r.height - 38.0).abs() < 0.5
                        && (style.radii.tl - 19.0).abs() < 0.5
            )
        }),
        "expected M3 circular 38px color preview swatch"
    );
    let format_hit = cp_panel
        .hits
        .iter()
        .find(|h| h.id == "format-toggle")
        .expect("color picker format-toggle hit")
        .rect;
    let format_center = Point {
        x: format_hit.x + format_hit.width * 0.5,
        y: format_hit.y + format_hit.height * 0.5,
    };
    state.color_picker_state.theme = kaze_ui::kit_controls::ControlTheme::default();
    assert_eq!(
        state.color_picker_state.format,
        parity_session::ColorPickerFormat::Hex
    );
    let _ = state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: format_center,
            button: 1,
        },
    );
    assert_eq!(
        state.color_picker_state.theme, expected_m3_theme,
        "handle_input must keep color_picker_state.theme synced with control_theme_from_config"
    );
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Release {
            position: format_center,
            button: 1,
        },
    ));
    assert_eq!(
        state.color_picker_state.format,
        parity_session::ColorPickerFormat::Rgb
    );
    state.click_on_release = true;
    let sv_hit = cp_panel
        .hits
        .iter()
        .find(|h| h.id == "saturation-value")
        .expect("m3 color picker saturation-value hit")
        .rect;
    let before_color = state.color_picker_state.current_color();
    let sv_start = Point {
        x: sv_hit.x + sv_hit.width * 0.15,
        y: sv_hit.y + sv_hit.height * 0.15,
    };
    let sv_end = Point {
        x: sv_hit.x + sv_hit.width * 0.85,
        y: sv_hit.y + sv_hit.height * 0.75,
    };
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: sv_start,
            button: 1,
        },
    ));
    assert!(state.handle_input("kaze-panel", InputEvent::Move(sv_end)));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Release {
            position: sv_end,
            button: 1,
        },
    ));
    let after_color = state.color_picker_state.current_color();
    assert!(
        (after_color.r - before_color.r).abs() > 0.05
            || (after_color.g - before_color.g).abs() > 0.05
            || (after_color.b - before_color.b).abs() > 0.05,
        "dragging M3 color picker SV plane with click_on_release must update color"
    );
    state.click_on_release = false;

    state.apply_config(sharp_cfg.clone(), None);
    let expected_sharp_theme = parity_session::control_theme_from_config(&sharp_cfg);
    assert_eq!(state.color_picker_state.theme, expected_sharp_theme);

    let sharp_lock = state.render_lock_scene_for(1280, 720);
    let sharp_lock_paint = sharp_lock
        .paint_scene
        .as_ref()
        .expect("sharp lock paint scene");
    assert!(
        !sharp_lock_paint.ops.iter().any(|op| {
            matches!(op, kaze_render::PaintOp::Text { payload, .. } if payload.text == "09")
        }),
        "sharp preset must not activate M3 split lockscreen clock"
    );
    assert!(sharp_lock_paint.ops.iter().any(|op| {
        matches!(
            op,
            kaze_render::PaintOp::Rect { rect: r, style, .. }
                if r.width >= 300.0 && r.width < 1270.0 && style.radii.tl == 0.0 && style.border_width >= 1.0
        )
    }));

    for (panel_id, min_w) in [
        ("polkit", 470.0_f32),
        ("avatar-picker", 700.0_f32),
        ("setup-wizard", 630.0_f32),
        ("color-picker", 350.0_f32),
    ] {
        let panel = state
            .render_parity_panel(&PanelId::Custom(panel_id.to_owned()), 1920, 1080)
            .unwrap_or_else(|| panic!("sharp {panel_id} panel"));
        let paint = panel
            .scene
            .paint_scene
            .as_ref()
            .unwrap_or_else(|| panic!("sharp {panel_id} paint scene"));
        assert!(
            paint.ops.iter().any(|op| {
                matches!(
                    op,
                    kaze_render::PaintOp::Rect { rect: r, style, .. }
                        if r.width >= min_w && style.radii.tl == 0.0 && style.border_width >= 1.0
                )
            }),
            "sharp preset must keep 0px bordered frame on {panel_id}"
        );
    }
}

#[test]
fn cancelled_toast_swipe_keeps_notification_and_resumes_timeout() {
    for reduced in [false, true] {
        let mut state = ShellGuiState::new();
        state.live_mode = true;
        state.motion.enable_live(1.0);
        state.motion.sync_config(true, 1.0, reduced);
        state.settings.config.notification.width = 340;
        state.settings.config.notification.scale = 1.0;
        state.settings.config.accessibility.ui_scale = 1.0;
        state.push_transient_notification(
            101,
            "Mail".into(),
            "Swipe".into(),
            "Cancel".into(),
            Duration::from_secs(10),
        );
        let _ = state.render_surfaces(1920, 1080, false, None);
        state.motion.snap_all();
        let _ = state.render_surfaces(1920, 1080, false, None);
        let surface = "kaze-toast";
        let start = Point { x: 180.0, y: 42.0 };
        for dx in [30.0, 96.0, -140.0, 140.0] {
            state.handle_input(surface, InputEvent::Move(start));
            assert!(state.handle_input(
                surface,
                InputEvent::Press {
                    position: start,
                    button: 0x110
                }
            ));
            assert!(state.handle_input(
                surface,
                InputEvent::Move(Point {
                    x: start.x + dx,
                    ..start
                })
            ));
            assert!(state.toast_paused_remaining.contains_key(&101));
            state.handle_input("kaze-toast-1", InputEvent::TouchCancel);
            assert!(state.toast_drag.as_ref().is_some_and(|drag| drag.dragging));
            assert!(state.handle_input(surface, InputEvent::TouchCancel));
            assert!(state.toast_drag.is_none());
            assert!(!state.toast_paused_remaining.contains_key(&101));
            assert!(state.notifications.items.iter().any(|n| n.id == 101));
            assert!(state.pending_notif_actions.is_empty());
            assert!(state.motion.exiting_toast_ids().is_empty());
            let mut now = Instant::now();
            for _ in 0..90 {
                now += Duration::from_millis(16);
                state.motion.tick(now);
            }
            assert!(state.motion.toast_swipe_offset(101).abs() < 0.01);
        }
        state.handle_input(
            surface,
            InputEvent::Press {
                position: start,
                button: 1,
            },
        );
        state.handle_input(surface, InputEvent::Move(Point { x: 320.0, ..start }));
        assert!(state.handle_input(surface, InputEvent::Leave));
        assert!(state.notifications.items.iter().all(|n| n.id != 101));
    }
}

#[test]
fn toast_swipe_to_dismiss_snap_back_and_flick_velocity() {
    let mut state = ShellGuiState::new();
    state.live_mode = true;
    state.motion.enable_live(1.0);
    state.motion.sync_config(true, 1.0, false);

    state.push_transient_notification(
        101,
        "Mail".to_owned(),
        "Swipe short".to_owned(),
        "Drag below threshold snaps back".to_owned(),
        Duration::from_secs(10),
    );
    let _ = state.render_surfaces(1920, 1080, true, None);
    state.motion.snap_all();
    let _ = state.render_surfaces(1920, 1080, true, None);
    assert!(state.toast_hits.contains_key("kaze-toast"));

    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Press {
            position: Point { x: 80.0, y: 40.0 },
            button: 1,
        },
    ));
    assert!(state.handle_input("kaze-toast", InputEvent::Move(Point { x: 110.0, y: 42.0 }),));
    assert!(state.toast_drag.as_ref().is_some_and(|d| d.dragging));
    assert!((state.motion.toast_swipe_offset(101) - 30.0).abs() < 1.0);
    if let Some(drag) = state.toast_drag.as_mut() {
        drag.velocity_x = 120.0;
    }
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Release {
            position: Point { x: 110.0, y: 42.0 },
            button: 1,
        },
    ));
    assert!(state.notifications.items.iter().any(|n| n.id == 101));
    assert!(state.toast_drag.is_none());
    assert!(state.motion.has_toast_animations());

    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Press {
            position: Point { x: 40.0, y: 40.0 },
            button: 1,
        },
    ));
    assert!(state.handle_input("kaze-toast", InputEvent::Move(Point { x: 180.0, y: 42.0 }),));
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Release {
            position: Point { x: 180.0, y: 42.0 },
            button: 1,
        },
    ));
    assert!(state.notifications.items.iter().all(|n| n.id != 101));
    assert!(state.motion.exiting_toast_ids().contains(&101));

    state.push_transient_notification(
        102,
        "Chat".to_owned(),
        "Fast flick".to_owned(),
        "High velocity short swipe dismisses".to_owned(),
        Duration::from_secs(10),
    );
    let _ = state.render_surfaces(1920, 1080, true, None);
    state.motion.snap_all();
    let _ = state.render_surfaces(1920, 1080, true, None);
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Press {
            position: Point { x: 120.0, y: 40.0 },
            button: 1,
        },
    ));
    assert!(state.handle_input("kaze-toast", InputEvent::Move(Point { x: 80.0, y: 40.0 }),));
    if let Some(drag) = state.toast_drag.as_mut() {
        drag.velocity_x = -900.0;
    }
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Release {
            position: Point { x: 80.0, y: 40.0 },
            button: 1,
        },
    ));
    assert!(state.notifications.items.iter().all(|n| n.id != 102));
}

#[test]
fn toast_scroll_gestures_expand_collapse_and_horizontal_dismiss() {
    let mut state = ShellGuiState::new();
    state.push_transient_notification(
        201,
        "Notes".to_owned(),
        "Long message".to_owned(),
        "Body text for scroll expand and dismiss test".to_owned(),
        Duration::from_secs(10),
    );
    let _ = state.render_surfaces(1920, 1080, true, None);

    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Scroll {
            position: Point { x: 80.0, y: 40.0 },
            dx: 0.0,
            dy: 2.0,
        },
    ));
    assert!(state.toast_expanded_ids.contains(&201));

    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Scroll {
            position: Point { x: 80.0, y: 40.0 },
            dx: 0.0,
            dy: -2.0,
        },
    ));
    assert!(!state.toast_expanded_ids.contains(&201));

    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Scroll {
            position: Point { x: 80.0, y: 40.0 },
            dx: 20.0,
            dy: 0.0,
        },
    ));
    assert!(state.notifications.items.iter().any(|n| n.id == 201));
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Scroll {
            position: Point { x: 80.0, y: 40.0 },
            dx: 20.0,
            dy: 0.0,
        },
    ));
    assert!(state.notifications.items.iter().all(|n| n.id != 201));
}

#[test]
fn toast_controls_hover_mute_group_expand_resident_window_focus_and_transient_history() {
    let mut state = ShellGuiState::new();
    state.settings.config.notification.group_by_app = true;
    state.push_transient_notification(
        301,
        "Slack".to_owned(),
        "First".to_owned(),
        "One".to_owned(),
        Duration::from_secs(10),
    );
    state.push_transient_notification(
        302,
        "Slack".to_owned(),
        "Second".to_owned(),
        "Two".to_owned(),
        Duration::from_secs(10),
    );
    let surfaces = state.render_surfaces(1920, 1080, true, None);
    let toast_count = surfaces
        .iter()
        .filter(|(s, _)| s.namespace == "kaze-toast")
        .count();
    assert_eq!(toast_count, 1);

    let group_rect = state
        .toast_hits
        .get("kaze-toast")
        .and_then(|(_, hits)| hits.iter().find(|h| h.id == "group").map(|h| h.rect))
        .expect("group badge hit");
    let group_pt = Point {
        x: group_rect.x + group_rect.width * 0.5,
        y: group_rect.y + group_rect.height * 0.5,
    };
    assert!(state.handle_input("kaze-toast", InputEvent::Move(group_pt)));
    assert_eq!(
        state.toast_hover_hit.as_ref().map(|(_, h)| h.as_str()),
        Some("group")
    );
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Press {
            position: group_pt,
            button: 1,
        },
    ));
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Release {
            position: group_pt,
            button: 1,
        },
    ));
    assert!(state.toast_expanded_groups.contains("slack"));
    let expanded_surfaces = state.render_surfaces(1920, 1080, true, None);
    let expanded_toast_count = expanded_surfaces
        .iter()
        .filter(|(s, _)| s.namespace == "kaze-toast")
        .count();
    assert_eq!(expanded_toast_count, 2);

    let mute_rect = state
        .toast_hits
        .get("kaze-toast")
        .and_then(|(_, hits)| hits.iter().find(|h| h.id == "mute-app").map(|h| h.rect))
        .expect("hover mute-app hit");
    let mute_pt = Point {
        x: mute_rect.x + mute_rect.width * 0.5,
        y: mute_rect.y + mute_rect.height * 0.5,
    };
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Press {
            position: mute_pt,
            button: 1,
        },
    ));
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Release {
            position: mute_pt,
            button: 1,
        },
    ));
    assert!(state.is_notification_app_muted("Slack"));
    assert!(state.notifications.items.is_empty());

    let now = Instant::now();
    state.notifications.push(Notification {
        id: 303,
        data: NotificationRequest {
            app_name: "Player".to_owned(),
            summary: "Now playing".to_owned(),
            body: "Track".to_owned(),
            resident: true,
            actions: vec!["next".to_owned(), "Next".to_owned()],
            ..NotificationRequest::default()
        },
        received_time: Some(now),
        expiry_time: Some(now + Duration::from_secs(10)),
        ..Notification::default()
    });
    let _ = state.render_surfaces(1920, 1080, true, None);
    let act_rect = state
        .toast_hits
        .get("kaze-toast")
        .and_then(|(_, hits)| hits.iter().find(|h| h.id == "action:next").map(|h| h.rect))
        .expect("resident action hit");
    let act_pt = Point {
        x: act_rect.x + act_rect.width * 0.5,
        y: act_rect.y + act_rect.height * 0.5,
    };
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Press {
            position: act_pt,
            button: 1,
        },
    ));
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Release {
            position: act_pt,
            button: 1,
        },
    ));
    assert_eq!(state.pending_notif_actions.len(), 1);
    assert!(state.notifications.items.iter().any(|n| n.id == 303));
    state.dismiss_notification(303);

    state.running_windows.push(LiveWindow {
        urgent: false,
        id: "win-tg".to_owned(),
        app_id: "org.telegram.desktop".to_owned(),
        title: "Telegram".to_owned(),
        workspace: "1".to_owned(),
        focused: false,
    });
    state.notifications.push(Notification {
        id: 304,
        data: NotificationRequest {
            app_name: "Telegram".to_owned(),
            desktop_entry: Some("org.telegram.desktop".to_owned()),
            summary: "Alice".to_owned(),
            body: "Hello".to_owned(),
            ..NotificationRequest::default()
        },
        received_time: Some(now),
        expiry_time: Some(now + Duration::from_secs(10)),
        ..Notification::default()
    });
    let _ = state.render_surfaces(1920, 1080, true, None);
    let body_pt = Point { x: 100.0, y: 40.0 };
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Press {
            position: body_pt,
            button: 1,
        },
    ));
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Release {
            position: body_pt,
            button: 1,
        },
    ));
    assert_eq!(state.pending_focus_window.as_deref(), Some("win-tg"));
    assert!(state.notifications.items.iter().all(|n| n.id != 304));

    let tmp_cfg = tempfile::tempdir().expect("tempdir");
    let mut services = BackendServices::new_headless(tmp_cfg.path()).expect("headless services");
    let transient_id = services.notifications.add_or_replace(
        NotificationRequest {
            origin: Origin::External,
            app_name: "Volume".to_owned(),
            summary: "Transient".to_owned(),
            body: "Not persisted".to_owned(),
            transient: true,
            timeout: 5000,
            ..NotificationRequest::default()
        },
        Instant::now(),
        1_700_000_000_000,
    );
    state.notification_history.clear();
    state.sync_notifications_from_backend(&services);
    assert!(state
        .notifications
        .items
        .iter()
        .any(|n| n.id == transient_id));
    assert!(state.notification_history.is_empty());

    state.pending_notification_ops.clear();
    state.open_panel_and_sync(PanelId::Notifications);
    assert!(state
        .pending_notification_ops
        .iter()
        .any(|op| matches!(op, NotificationSyncOp::MarkSeen)));
}

fn panel_key(key: &str, control: bool) -> InputEvent {
    InputEvent::KeyPress {
        key: key.to_owned(),
        modifiers: kaze_ui::input::Modifiers {
            control,
            ..Default::default()
        },
    }
}

fn center_point(rect: Rect) -> Point {
    Point {
        x: rect.x + rect.width * 0.5,
        y: rect.y + rect.height * 0.5,
    }
}

#[test]
fn bar_tooltip_follows_stationary_volume_during_delay_and_after_scroll() {
    let mut state = ShellGuiState::new();
    state.motion.sync_config(false, 1.0, true);
    state.settings.config.bars = vec![kaze_config::config_types::BarConfig {
        show_tooltip: true,
        start_widgets: Vec::new(),
        center_widgets: vec!["volume".into()],
        end_widgets: Vec::new(),
        ..Default::default()
    }];
    state.settings.config.widgets.clear();
    state.audio_volume = 24;
    state.audio_muted = false;
    let _ = state.render_surfaces(1920, 1080, false, None);
    let rect = state.bar_caches["__primary__"]
        .hits
        .iter()
        .find(|hit| hit.tooltip.is_some())
        .expect("volume")
        .rect;
    let position = center_point(rect);
    state.handle_input("kaze-bar", InputEvent::Move(position));
    let due = state.tooltip_candidate.as_ref().expect("pending").2;
    state.audio_volume = 63;
    let _ = state.render_surfaces(1920, 1080, false, None);
    assert_eq!(state.tooltip_candidate.as_ref().expect("pending").2, due);
    assert!(state.tick_tooltip(due));
    let _ = state.render_surfaces(1920, 1080, false, None);
    assert_eq!(state.tooltip_shown.as_ref().expect("shown").0, "Output 63%");
    state.dirty_surfaces.clear();
    assert!(state.handle_input(
        "kaze-bar",
        InputEvent::Scroll {
            position,
            dx: 0.,
            dy: -1.
        }
    ));
    let _ = state.render_surfaces(1920, 1080, false, None);
    assert!(state.audio_volume > 63);
    let tip = state.motion.active_tooltip_snapshot().expect("shown");
    assert_eq!(tip.text, format!("Output {}%", state.audio_volume));
    assert!(state.dirty_surfaces.contains("kaze-tooltip"));
    state.dirty_surfaces.clear();
    let _ = state.render_surfaces(1920, 1080, false, None);
    assert!(!state.dirty_surfaces.contains("kaze-tooltip"));
    state.handle_input("kaze-bar", InputEvent::Leave);
    let _ = state.render_surfaces(1920, 1080, false, None);
    assert!(state.tooltip_candidate.is_none() && state.tooltip_shown.is_none());
}

#[test]
fn secondary_output_bar_updates_tooltip_in_primary_pass_only() {
    let mut state = animated_cc_state();
    state.motion.sync_config(false, 1.0, true);
    state.settings.config.bars = vec![kaze_config::config_types::BarConfig {
        enabled: true,
        show_tooltip: true,
        start_widgets: Vec::new(),
        center_widgets: vec!["volume".into()],
        end_widgets: Vec::new(),
        ..Default::default()
    }];
    state.settings.config.widgets.clear();
    for out in ["A", "B"] {
        state.output_sizes.insert(out.into(), (1280, 720));
    }
    state.audio_volume = 24;
    state.render_surfaces(1280, 720, false, Some("A"));
    state.render_secondary_output_surfaces("B", 1280, 720, false);
    let position = center_point(
        state.bar_caches["B"]
            .hits
            .iter()
            .find(|hit| hit.tooltip.is_some())
            .expect("secondary volume hit")
            .rect,
    );
    state.handle_input("kaze-bar:B", InputEvent::Move(position));
    assert!(state.tick_tooltip(Instant::now() + Duration::from_secs(1)));
    state.audio_volume = 63;
    state.dirty_surfaces.clear();
    let surfaces = state.render_surfaces(1280, 720, false, Some("A"));
    assert!(surfaces.iter().any(|(spec, _)| spec.id == "kaze-tooltip"));
    let tooltip = state
        .motion
        .active_tooltip_snapshot()
        .expect("secondary tooltip");
    assert_eq!(tooltip.text, "Output 63%");
    assert_eq!(tooltip.output.as_deref(), Some("B"));
    assert!(state.dirty_surfaces.contains("kaze-tooltip"));

    state.dirty = false;
    state.dirty_surfaces.clear();
    state.audio_volume = 65;
    state.render_secondary_output_surfaces("B", 1280, 720, false);
    assert!(!state.dirty);
    assert!(state.dirty_surfaces.is_empty());
    assert_eq!(
        state.tooltip_shown.as_ref().expect("shown tooltip").0,
        "Output 63%"
    );
}

#[test]
fn secondary_bar_tooltip_keeps_its_source_until_detached() {
    use kaze_config::config_types::BarConfig;

    let mut state = ShellGuiState::new();
    let bar = BarConfig {
        enabled: true,
        position: "top".into(),
        thickness: 36,
        margin_edge: 0,
        shadow: false,
        concave_edge_corners: false,
        show_tooltip: true,
        start_widgets: Vec::new(),
        center_widgets: vec!["volume".into()],
        end_widgets: Vec::new(),
        ..Default::default()
    };
    state.settings.config.bars = vec![
        bar.clone(),
        BarConfig {
            position: "bottom".into(),
            ..bar
        },
    ];
    state.settings.config.widgets.clear();
    state.output_sizes.insert("DP-1".into(), (1536, 864));
    state.render_surfaces(1536, 864, false, Some("DP-1"));
    let hit = state.bar_caches["DP-1:1"]
        .hits
        .iter()
        .find(|hit| hit.tooltip.is_some())
        .expect("volume tooltip")
        .rect;
    state.handle_input("kaze-bar:DP-1:1", InputEvent::Move(center_point(hit)));
    assert!(state.tick_tooltip(Instant::now() + Duration::from_secs(1)));
    let surfaces = state.render_surfaces(1536, 864, false, Some("DP-1"));
    let (tip, _) = surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-tooltip")
        .expect("shown tooltip");
    assert_eq!(
        tip.margins.0,
        864 - 36 + hit.y.round() as i32 - 6 - tip.height as i32
    );
    assert_eq!(
        state.motion.active_tooltip_snapshot().expect("anchor").edge,
        "bottom"
    );

    state.output_sizes.remove("DP-1");
    state.output_sizes.insert("DP-2".into(), (1536, 864));
    state.prune_bar_instances();
    let surfaces = state.render_surfaces(1536, 864, false, Some("DP-2"));
    assert!(!surfaces.iter().any(|(spec, _)| spec.id == "kaze-tooltip"));
    assert!(state.tooltip_shown.is_none());
}

#[test]
fn rendered_bar_hits_follow_output_and_widget_until_repaint() {
    use kaze_config::config_types::BarConfig;
    use kaze_config::widget_setting_value::WidgetSettingValue;
    let mut state = ShellGuiState::new();
    let bar = BarConfig {
        start_widgets: vec!["workspaces".into(), "volume".into()],
        center_widgets: Vec::new(),
        end_widgets: Vec::new(),
        ..BarConfig::default()
    };
    state.settings.config.bars = vec![bar.clone(), bar];
    state
        .settings
        .config
        .widgets
        .entry("workspaces".to_owned())
        .or_default()
        .settings
        .insert("only_monitor".into(), WidgetSettingValue::Bool(true));
    for output in ["DP-1", "DP-2"] {
        state.output_sizes.insert(output.into(), (1280, 720));
    }
    state.workspaces = (1..=5)
        .map(|id| Workspace {
            selector: String::new(),
            coordinate: None,
            occupied: false,
            urgent: false,
            id,
            name: id.to_string(),
            active: id == 1,
        })
        .collect();
    state.workspace_outputs = (1..=5)
        .map(|id| (id, if id == 5 { "DP-2" } else { "DP-1" }.to_owned()))
        .collect();
    let id = "kaze-bar:DP-2:1";
    state.handle_input(id, InputEvent::Move(Point { x: 1.0, y: 1.0 }));
    assert!(state.bar_caches["DP-2:1"]
        .hits
        .iter()
        .any(|hit| hit.sub_item.as_deref() == Some("ws:5")));
    assert!(!state.bar_caches.contains_key("DP-2"));
    state.render_surfaces(1280, 720, false, Some("DP-1"));
    state.render_secondary_output_surfaces("DP-2", 1280, 720, false);
    let point_for = |key: &str, sub: &str| {
        center_point(
            state.bar_caches[key]
                .hits
                .iter()
                .find(|h| h.sub_item.as_deref() == Some(sub))
                .expect("rendered workspace")
                .rect,
        )
    };
    let first = point_for("DP-1", "ws:1");
    let second = point_for("DP-2:1", "ws:5");
    let volume = center_point(
        state.bar_caches["DP-2:1"]
            .hits
            .iter()
            .find(|hit| hit.widget == 1)
            .expect("volume")
            .rect,
    );
    assert!(state.bar_caches["DP-2:1"]
        .hits
        .iter()
        .all(|hit| hit.sub_item.as_deref() != Some("ws:1")));
    state.workspace_outputs.insert(5, "DP-1".into());
    state.click_on_release = true;
    assert!(state.handle_input(id, InputEvent::Move(second)));
    assert_eq!(
        state.bar_caches["DP-2:1"].hovered,
        Some((0, Some("ws:5".to_owned())))
    );
    assert!(state.handle_input(
        id,
        InputEvent::Press {
            position: second,
            button: 1
        }
    ));
    assert!(state.pending_workspace_switch.is_none());
    assert!(state.handle_input(
        id,
        InputEvent::Release {
            position: second,
            button: 1
        }
    ));
    assert_eq!(state.pending_workspace_switch.take().as_deref(), Some("5"));
    assert!(state.handle_input(
        id,
        InputEvent::Scroll {
            position: second,
            dx: 0.0,
            dy: 1.0
        }
    ));
    assert_eq!(
        state.pending_workspace_switch.take().as_deref(),
        Some("next")
    );
    state.audio_volume = 30;
    assert!(state.handle_input(
        id,
        InputEvent::Scroll {
            position: volume,
            dx: 0.0,
            dy: -1.0
        }
    ));
    assert!(state.pending_workspace_switch.is_none());
    assert!(state.pending_volume.is_some_and(|level| level > 30));
    assert!(state.handle_input(
        id,
        InputEvent::Press {
            position: second,
            button: 1
        }
    ));
    state.workspace_outputs.insert(4, "DP-2".into());
    state.render_secondary_output_surfaces("DP-2", 1280, 720, false);
    assert!(!state.handle_input(
        id,
        InputEvent::Release {
            position: second,
            button: 1
        }
    ));
    assert!(state.pending_workspace_switch.is_none());
    state.click_on_release = false;
    assert!(state.handle_input(
        "kaze-bar",
        InputEvent::Press {
            position: first,
            button: 1
        }
    ));
    assert_eq!(state.pending_workspace_switch.as_deref(), Some("1"));
    assert_eq!(state.focused_output.as_deref(), Some("DP-1"));
}

#[test]
fn clipboard_delete_policy_covers_keyboard_and_toolbar() {
    for pinned in [false, true] {
        for confirm in [false, true] {
            for route in ["keyboard", "delete", "delete:0", "confirm"] {
                let mut state = ShellGuiState::new();
                state.settings.config.shell.clipboard_confirm_clear_history = confirm;
                state.clipboard.entries.push(ClipboardEntry {
                    text: "item".into(),
                    pinned,
                });
                let delete = |state: &mut ShellGuiState| {
                    if route == "keyboard" {
                        state.parity_clipboard_input(&panel_key("Delete", false), None)
                    } else if route == "confirm" {
                        let id = if state.pending_delete_matches(0) {
                            "delete-confirm:0"
                        } else {
                            "delete:0"
                        };
                        state.parity_clipboard_action(id)
                    } else {
                        state.parity_clipboard_action(route)
                    }
                };
                if pinned || confirm {
                    assert!(delete(&mut state).is_none());
                    assert!(state.pending_delete_matches(0));
                    assert!(state.pending_clipboard_ops.is_empty());
                    let view = state
                        .render_parity_panel(&PanelId::Clipboard, 1280, 720)
                        .expect("clipboard");
                    assert!(view.hits.iter().any(|hit| hit.id == "delete-confirm:0"));
                }
                assert_eq!(delete(&mut state), Some(ClipboardAction::Delete(0)));
                assert!(state.clipboard.entries.is_empty());
                assert!(matches!(
                    state.pending_clipboard_ops.as_slice(),
                    [PendingClipboardOp::Delete(_)]
                ));
                assert!(state.clipboard_confirm_delete.is_none());
            }
        }
    }
}

#[test]
fn clipboard_sync_and_shift_cancel_destructive_confirmations() {
    use kaze_wayland::shell_wl::clipboard_service::{
        ClipboardEntry as Record, ClipboardPersistence, ClipboardPersistenceState, ClipboardService,
    };
    struct History;
    impl ClipboardPersistence for History {
        fn load(&mut self) -> Result<Vec<Record>, ClipboardPersistenceState> {
            Ok(["alpha", "beta"]
                .map(|text| Record {
                    mime_type: "text/plain".into(),
                    mime_types: vec!["text/plain".into()],
                    data: Arc::from(text.as_bytes()),
                    captured_at: std::time::SystemTime::UNIX_EPOCH,
                    pinned: false,
                })
                .into())
        }
        fn save(
            &mut self,
            _: &std::collections::VecDeque<Record>,
        ) -> Result<(), ClipboardPersistenceState> {
            Ok(())
        }
    }
    let mut service = ClipboardService::default();
    service.set_persistence(Box::new(History));
    let mut state = ShellGuiState::new();
    state.sync_clipboard_from_wayland(&service);
    assert_eq!(state.clipboard.entries.len(), 2);
    state.parity_clipboard_action("delete:0");
    let generation = state.clipboard_generation;
    state.sync_clipboard_from_wayland(&service);
    assert_eq!(state.clipboard_generation, generation);
    assert!(state.pending_delete_matches(0));
    let beta = state.clipboard_id(1);
    service.remove_history_entry(0);
    assert_eq!(beta.resolve(&service), Some(0));
    assert_eq!(
        state.parity_clipboard_action("delete-confirm:0"),
        Some(ClipboardAction::Delete(0))
    );
    assert!(
        matches!(state.take_clipboard_ops(service.change_serial()).as_slice(), [PendingClipboardOp::Delete(id)] if id.resolve(&service).is_none())
    );
    state.sync_clipboard_from_wayland(&service);
    assert!(state.clipboard_generation > generation);
    assert!(state.clipboard_confirm_delete.is_none());
    assert!(state.parity_clipboard_action("delete-confirm:0").is_none());
    assert_eq!(state.clipboard.entries[0].text, "beta");
    state.parity_clipboard_action("delete:0");
    state.clipboard.entries[0].text = "shifted".into();
    assert!(state.parity_clipboard_action("delete-confirm:0").is_none());
    assert_eq!(state.clipboard.entries.len(), 1);
    state.parity_clipboard_action("clear");
    service.set_entry_pinned(0, true);
    state.sync_clipboard_from_wayland(&service);
    assert!(state.clipboard_confirm_clear.is_none());
    assert!(state.parity_clipboard_action("clear-confirm").is_none());
    assert_eq!(state.clipboard.entries.len(), 1);
    state.parity_clipboard_action("clear");
    state.push_clipboard_text_entry("new".into());
    assert!(state.parity_clipboard_action("clear-keep-pinned").is_none());
    state.clipboard_confirm_clear = Some(generation);
    assert!(state.parity_clipboard_action("clear-confirm").is_none());
    assert!(state.clipboard_confirm_clear.is_none());
    assert_eq!(state.clipboard.entries.len(), 2);
    state.parity_clipboard_action("delete:0");
    assert!(state.pending_delete_matches(0));
    service.clear_history();
    state.sync_clipboard_from_wayland(&service);
    assert!(state.clipboard.entries.is_empty());
    assert!(state.clipboard_confirm_delete.is_none());
    assert!(state.pending_clipboard_ops.is_empty());
}

#[test]
fn clipboard_mirror_preserves_pins_and_metadata_on_local_capture() {
    let mut state = ShellGuiState::new();
    state.settings.config.shell.clipboard_enabled = true;
    state.push_clipboard_text_entry("first".into());
    state.toggle_pin_clipboard_entry(0);
    state.push_clipboard_text_entry("second".into());
    state.toggle_pin_clipboard_entry(1);
    state.push_clipboard_text_entry("first".into());
    state.push_clipboard_text_entry("third".into());
    state.push_clipboard_text_entry("third".into());
    assert_eq!(state.clipboard.entries.len(), 3);
    assert_eq!(state.clipboard.entries[1].text, "first");
    state.toggle_pin_clipboard_entry(0);
    for (index, name) in ["first", "second", "third"].iter().enumerate() {
        assert_eq!(state.clipboard.entries[index].text, *name);
        assert_eq!(state.clipboard.entries[index].pinned, index == 0);
        assert_eq!(state.clipboard_meta[index].id.0.as_ref(), name.as_bytes());
    }
}

#[test]
fn clipboard_copy_button_and_activation_have_distinct_paste_intent() {
    for key in ["button", "c", "Return"] {
        let mut state = ShellGuiState::new();
        state.settings.config.shell.clipboard_auto_paste =
            kaze_config::config_types::ClipboardAutoPasteMode::CtrlV;
        state.push_clipboard_text_entry("test".into());
        state.open_panel_and_sync(PanelId::Clipboard);
        state.render_surface_specs(1280, 720);
        state.click_on_release = false;
        let event = if key == "button" {
            assert_eq!(
                state.parity_clipboard_action("copy:0"),
                Some(ClipboardAction::CopyOnly(0))
            );
            let hit = state
                .last_panel_hits
                .iter()
                .find(|h| h.id == "copy:0")
                .expect("copy");
            InputEvent::Press {
                position: center_point(hit.rect),
                button: 1,
            }
        } else {
            panel_key(key, key == "c")
        };
        assert!(state.handle_input("kaze-panel", event));
        if key == "Return" {
            assert!(matches!(
                state.pending_clipboard_ops.as_slice(),
                [PendingClipboardOp::Copy(_, true)]
            ));
        } else {
            assert!(matches!(
                state.pending_clipboard_ops.as_slice(),
                [PendingClipboardOp::Copy(_, false)]
            ));
            assert!(!state.pending_clipboard_auto_paste);
        }
    }
}

#[test]
fn clipboard_failed_or_missing_copy_never_arms_paste() {
    assert!(!copy_for_auto_paste(Some(0), |_| false));
    assert!(!copy_for_auto_paste(None::<usize>, |_| true));
    assert!(copy_for_auto_paste(Some(0), |_| true));
}

#[test]
fn settings_cut_and_copy_preserve_selection_and_protect_passwords() {
    for (key, secret, reveal) in [
        ("c", false, false),
        ("x", false, false),
        ("c", true, false),
        ("x", true, false),
        ("c", true, true),
        ("x", true, true),
    ] {
        let mut state = ShellGuiState::new();
        let mut input = TextInput::new("example");
        input.set_password(secret);
        if reveal {
            input.set_password(false);
        }
        input.focus(true, 0);
        input.set_selection(1, 4);
        state.settings_text_input = Some(("wallpaper.directory".into(), input));
        state.settings_focus = Some("setting:0".into());
        assert!(state.parity_settings_input(&panel_key(key, true), None));
        let edited = key == "x" && !secret;
        assert_eq!(
            state.settings_text_input.as_ref().expect("input").1.value(),
            if edited { "eple" } else { "example" }
        );
        if secret {
            assert!(state.pending_clipboard_ops.is_empty());
        } else {
            assert!(
                matches!(state.pending_clipboard_ops.as_slice(), [PendingClipboardOp::CopyText(value)] if value == "xam")
            );
        }
        if edited {
            assert!(
                matches!(state.pending_settings_patches.as_slice(), [patch] if patch.path == "wallpaper.directory" && patch.value == "eple")
            );
        } else {
            assert!(state.pending_settings_patches.is_empty());
        }
    }
}

fn session_panel_state() -> ShellGuiState {
    let mut state = ShellGuiState::new();
    state.set_session_runner(|_| panic!("unexpected session action"));
    state.settings.config.lockscreen.enabled = true;
    state.settings.config.shell.session.actions = ["lock", "shutdown"]
        .map(
            |action| kaze_config::config_types::SessionPanelActionConfig {
                action: action.into(),
                countdown_seconds: if action == "shutdown" { 5.0 } else { 0.0 },
                ..Default::default()
            },
        )
        .into();
    state.open_panel_and_sync(PanelId::Custom("session".into()));
    state
}

#[test]
fn session_large_shortcut_badge_does_not_cover_power_icon() {
    use kaze_config::config_types::parse_key_chord_spec;
    let mut state = session_panel_state();
    state.settings.config.shell.session.actions[1].shortcut =
        Some(parse_key_chord_spec("Ctrl+Shift+R").expect("session shortcut"));
    state.settings.config.accessibility.font_scale = 1.6;
    for expressive in [false, true] {
        let shell = &mut state.settings.config.shell;
        shell.corner_radius_scale = if expressive { 1.45 } else { 1.0 };
        shell.panel.borders = !expressive;
        shell.card_borders = !expressive;
        shell.button_borders = !expressive;
        let _ = state.render_surface_specs(1920, 1080);
        assert!(state.handle_input("kaze-panel", panel_key("End", false)));
        let (_, scene) = state
            .render_surface_specs(1920, 1080)
            .into_iter()
            .find(|(spec, _)| spec.id == "kaze-panel")
            .expect("session panel");
        let card = state
            .last_panel_hits
            .iter()
            .find(|h| h.id == "action:1")
            .expect("power card")
            .rect;
        let (mut glyph, mut badge) = (None, None);
        for op in &scene.paint_scene.expect("session paint").ops {
            match op {
                kaze_render::PaintOp::Glyph {
                    rect,
                    payload,
                    transform,
                } if payload.name == "power" => glyph = Some(rect.y + transform.m[7]),
                kaze_render::PaintOp::Rect {
                    rect, transform, ..
                } if (rect.y + transform.m[7] - card.y - if expressive { 8.0 } else { 4.0 })
                    .abs()
                    < 0.1
                    && (rect.x + transform.m[6] + rect.width - card.x - card.width
                        + if expressive { 8.0 } else { 4.0 })
                    .abs()
                        < 0.1 =>
                {
                    badge = Some(rect.y + transform.m[7] + rect.height);
                }
                _ => {}
            }
        }
        assert!(badge.expect("visible hint") <= glyph.expect("power glyph box"));
        assert_eq!(
            state
                .panel_hit(center_point(card))
                .expect("center hits the power card")
                .id,
            "action:1"
        );
        assert!(state.session_countdown.is_none());
    }
}

#[test]
fn session_repeat_cannot_confirm_without_another_physical_press() {
    use kaze_config::config_types::parse_key_chord_spec;

    std::thread_local! {
        static SHUTDOWNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    for (key, shortcut, ctrl) in [
        ("Return", None, false),
        ("KP_Enter", None, false),
        ("p", Some("P"), false),
        ("p", Some("Ctrl+P"), true),
    ] {
        SHUTDOWNS.set(0);
        let mut state = session_panel_state();
        state.set_session_runner(|action| {
            assert_eq!(action, SessionAction::Shutdown);
            SHUTDOWNS.set(SHUTDOWNS.get() + 1);
            Ok(())
        });
        if let Some(shortcut) = shortcut {
            state.settings.config.shell.session.actions[1].shortcut =
                Some(parse_key_chord_spec(shortcut).expect("session fixture shortcut"));
        } else {
            assert!(state.handle_input("kaze-panel", panel_key("End", false)));
        }
        let binding = panel_key(key, ctrl);
        assert!(state.handle_input("kaze-panel", binding.clone()));
        let before = state.session_countdown.expect("initial press arms");
        for _ in 0..3 {
            assert!(state.handle_input_with_origin(
                "kaze-panel",
                binding.clone(),
                Some(InputMeta::KeyRepeat),
            ));
        }
        assert_eq!(state.session_countdown, Some(before));
        assert_eq!(SHUTDOWNS.get(), 0);
        let _ = state.handle_input(
            "kaze-panel",
            InputEvent::KeyRelease {
                key: key.into(),
                modifiers: kaze_ui::input::Modifiers {
                    control: ctrl,
                    ..Default::default()
                },
            },
        );
        assert!(state.handle_input("kaze-panel", binding));
        assert_eq!(SHUTDOWNS.get(), 1);
    }
}

#[test]
fn session_navigation_cancels_shutdown_before_enter_or_expiry() {
    for key in ["Home", "Tab", "ISO_Left_Tab", "Left", "Right", "Up", "Down"] {
        let mut state = session_panel_state();
        state.settings.config.shell.session.grid = true;
        state.settings.config.shell.session.grid_columns = 1;
        assert!(state.activate_session_entry_at(1));
        assert!(state.session_countdown.is_some());
        assert!(state.handle_input("kaze-panel", panel_key(key, false)));
        assert_eq!(state.session_selected_idx, 0);
        assert!(state.session_countdown.is_none());
        assert!(!state.session_menu.confirming());
        assert!(!state.tick_session_countdown(Instant::now() + Duration::from_secs(6)));
        assert!(state.handle_input("kaze-panel", panel_key("Return", false)));
        assert!(state.locked);
    }
}

#[test]
fn session_hover_and_entry_replacement_cancel_armed_action() {
    let mut state = session_panel_state();
    state.render_surface_specs(1280, 720);
    assert!(state.activate_session_entry_at(1));
    let lock = state
        .last_panel_hits
        .iter()
        .find(|hit| hit.id == "action:0")
        .expect("lock button");
    assert!(state.handle_input("kaze-panel", InputEvent::Move(center_point(lock.rect))));
    assert!(state.session_countdown.is_none());
    assert!(state.activate_session_entry_at(1));
    state.settings.config.shell.session.actions[1].command = Some("different".into());
    assert!(!state.tick_session_countdown(Instant::now() + Duration::from_secs(6)));
    assert!(state.session_countdown.is_none());
    assert!(state.activate_session_entry_at(1));
    state.settings.config.shell.session.actions[1].enabled = false;
    assert!(!state.tick_session_countdown(Instant::now() + Duration::from_secs(6)));
    assert!(state.session_countdown.is_none());
}

#[test]
fn session_shortcuts_require_visible_entry_and_exact_modifiers() {
    use kaze_config::config_types::parse_key_chord_spec;
    let mut state = session_panel_state();
    state.settings.config.shell.session.actions[1].enabled = false;
    state.settings.config.shell.session.actions[1].shortcut =
        Some(parse_key_chord_spec("P").expect("P"));
    assert!(!state.handle_input("kaze-panel", panel_key("p", false)));
    assert!(!state.handle_input("kaze-panel", panel_key("r", false)));
    assert!(state.session_countdown.is_none());
    state.settings.config.shell.session.actions[1].enabled = true;
    for (binding, control) in [("L", false), ("Ctrl+L", true)] {
        state.settings.config.shell.session.actions[1].shortcut =
            Some(parse_key_chord_spec(binding).expect("shortcut"));
        assert!(!state.handle_input("kaze-panel", panel_key("l", !control)));
        assert!(state.session_countdown.is_none());
        assert!(state.handle_input("kaze-panel", panel_key("l", control)));
        assert_eq!(state.session_selected_idx, 1);
        assert!(state.session_countdown.is_some());
        assert_eq!(
            state.session_menu.pending_confirm,
            Some(SessionAction::Shutdown)
        );
        assert!(state.handle_input("kaze-panel", panel_key("Escape", false)));
    }
}

#[test]
fn session_entry_commands_keep_original_hook_and_replace_power_action() {
    let mut state = session_panel_state();
    state.live_mode = true;
    state.settings.config.shell.session.power.shutdown = Some("global".into());
    for (action, command, hook, expected) in [
        (
            "shutdown",
            Some(" local "),
            kaze_hooks::HookKind::ShuttingDown,
            "local",
        ),
        (
            "shutdown",
            None,
            kaze_hooks::HookKind::ShuttingDown,
            "global",
        ),
        (
            "reboot",
            Some(" restart "),
            kaze_hooks::HookKind::Rebooting,
            "restart",
        ),
        (
            "logout",
            Some(" custom "),
            kaze_hooks::HookKind::LoggingOut,
            "custom",
        ),
    ] {
        state.execute_session_entry(action, command);
        assert_eq!(
            state.pending_blocking_session.take(),
            Some((hook, SessionAction::Shell(expected.into())))
        );
    }
    state.set_session_runner(|sa| {
        assert_eq!(sa, SessionAction::Shell("override".into()));
        Ok(())
    });
    let mut config = state.settings.config.clone();
    config.shell.session.power.suspend = Some("override".into());
    state.apply_config(config, None);
    (state.session_runner)(SessionAction::Suspend).expect("deferred suspend");
    for action in [
        "lock",
        "lock_and_suspend",
        "suspend",
        "hibernate",
        "command",
    ] {
        state.execute_session_entry(action, Some(" override "));
        assert!(!state.locked);
    }
}

#[test]
fn launcher_usage_requires_opt_in_success_and_enabled_tracking_at_flush() {
    use kaze_launcher::usage_tracker::UsageTracker;
    let tmp = tempfile::tempdir().expect("tracker");
    let mut state = ShellGuiState::new();
    state.launcher_usage = UsageTracker::load(tmp.path());
    let id = "/fixture/launcher.desktop";
    let activate = |state: &mut ShellGuiState, provider: &str, exec: &str| {
        state.desktop_entries = vec![DesktopEntry {
            path: PathBuf::from(id),
            name: "Fixture".into(),
            exec: exec.into(),
            ..Default::default()
        }];
        state.open_panel_and_sync(PanelId::Launcher);
        state.launcher.set_results(vec![LauncherResult {
            id: id.into(),
            provider_id: provider.into(),
            title: "Fixture".into(),
            desktop_entry_path: PathBuf::from(id),
            ..Default::default()
        }]);
        assert!(state.handle_input("kaze-panel", panel_key("Return", false)));
    };
    state.settings.config.shell.launcher.track_usage = false;
    activate(&mut state, "Applications", "/bin/true");
    assert!(state.pending_usage_record.is_none());
    state.flush_launcher_usage();
    assert_eq!(state.launcher_usage.recent_count("Applications"), 0);
    state.settings.config.shell.launcher.track_usage = true;
    activate(&mut state, "Applications", "/fixture/no-such-executable");
    assert!(state.pending_usage_record.is_none());
    activate(&mut state, "calculator", "/bin/true");
    assert!(state.pending_usage_record.is_none());
    activate(&mut state, "Applications", "/bin/true");
    assert!(state.pending_usage_record.is_some());
    state.settings.config.shell.launcher.track_usage = false;
    state.flush_launcher_usage();
    assert_eq!(state.launcher_usage.count("Applications", id), 0);
    assert!(!tmp.path().join("usage_counts.json").exists());
    assert!(!tmp.path().join("recently_used.json").exists());
    state.settings.config.shell.launcher.track_usage = true;
    state.pending_usage_record = Some(("calculator".into(), id.into()));
    state.flush_launcher_usage();
    assert_eq!(state.launcher_usage.recent_count("calculator"), 0);
    activate(&mut state, "Applications", "/bin/true");
    state.flush_launcher_usage();
    assert_eq!(state.launcher_usage.count("Applications", id), 1);
    let saved = UsageTracker::load(tmp.path());
    assert_eq!(saved.count("Applications", id), 1);
    assert_eq!(saved.recent_count("Applications"), 1);
}

#[test]
fn launcher_usage_checks_panel_and_registered_dmenu_providers() {
    use kaze_launcher::usage_tracker::UsageTracker;
    let tmp = tempfile::tempdir().expect("usage");
    let mut state = ShellGuiState::new();
    state.launcher_usage = UsageTracker::load(tmp.path());
    let activate = |state: &mut ShellGuiState, provider: &str| {
        state.open_panel_and_sync(PanelId::Launcher);
        state.launcher.set_results(vec![LauncherResult {
            id: "panel:clipboard".into(),
            provider_id: provider.into(),
            title: "Clipboard".into(),
            ..Default::default()
        }]);
        assert!(state.handle_input("kaze-panel", panel_key("Return", false)));
    };
    for enabled in [false, true] {
        state.settings.config.shell.launcher.track_usage = enabled;
        activate(&mut state, "Panels");
        assert_eq!(state.panel_manager.active(), Some(&PanelId::Clipboard));
        assert_eq!(state.pending_usage_record.is_some(), enabled);
        state.flush_launcher_usage();
        assert_eq!(
            state.launcher_usage.count("Panels", "panel:clipboard"),
            u32::from(enabled)
        );
    }
    state.settings.config.shell.launcher.dmenu.entries.push(
        kaze_config::config_types::DmenuEntryConfig {
            id: "local".into(),
            ..Default::default()
        },
    );
    activate(&mut state, "dmenu.local");
    assert!(state.panel_manager.active().is_none());
    assert!(
        matches!(state.pending_clipboard_ops.as_slice(), [PendingClipboardOp::CopyText(text)] if text == "panel:clipboard")
    );
    assert!(state.pending_usage_record.is_none());
    state.sync_clipboard_from_wayland(&Default::default());
    assert!(state.pending_usage_record.is_none());
    state.queue_launcher_usage("dmenu.local", "value");
    assert!(state.pending_usage_record.is_some());
    assert!(state.has_pending_backend_work());
    state.settings.config.shell.launcher.dmenu.entries.clear();
    let mut services = BackendServices::new_headless(tmp.path()).expect("configuration");
    state.flush_backend_services(&mut services, None, None);
    assert_eq!(state.launcher_usage.recent_count("dmenu.local"), 0);
}

#[test]
fn wallpaper_selection_commits_connector_preset_and_all_outputs() {
    use kaze_config::config_types::ThemeMode;
    let tmp = tempfile::tempdir().expect("wallpaper");
    let mut services = BackendServices::new_headless(tmp.path()).expect("configuration");
    let mut state = ShellGuiState::new();
    state.output_sizes.insert("DP-1".into(), (1280, 720));
    state.output_sizes.insert("DP-2".into(), (1280, 720));
    services
        .config
        .set_wallpaper_path(None, "/base.png")
        .expect("default");
    services
        .config
        .set_wallpaper_path(Some("DP-1"), "/left.png")
        .expect("left");
    services
        .config
        .add_wallpaper_favorite("/right.png", None)
        .expect("favorite");
    services
        .config
        .set_wallpaper_favorite_theme_mode("/right.png", ThemeMode::Light)
        .expect("preset");
    state.sync_wallpaper_favorites(services.config.wallpaper());
    state.wallpaper_path = Some("/base.png".into());
    state.wallpaper_panel.set_items(vec![WallpaperEntry {
        path: "/right.png".into(),
        name: "Right".into(),
        active: false,
    }]);
    state
        .panel_manager
        .open(PanelId::Custom("wallpaper".into()));
    state.parity_wallpaper_action("monitor-select:DP-2");
    assert!(state.handle_input("kaze-panel", panel_key("Return", false)));
    state.flush_backend_services(&mut services, None, None);
    assert_eq!(state.wallpaper_for_output(None), Some("/base.png"));
    assert_eq!(state.wallpaper_for_output(Some("DP-1")), Some("/left.png"));
    assert_eq!(state.wallpaper_for_output(Some("DP-2")), Some("/right.png"));
    assert_eq!(state.settings.config.theme.mode, ThemeMode::Light);
    assert!(state.dirty_surfaces.contains("kaze-wallpaper:DP-2"));
    let restarted = BackendServices::new_headless(tmp.path()).expect("reload");
    assert_eq!(
        restarted.config.wallpaper().wallpaper_path("DP-2", None),
        "/right.png"
    );
    state.parity_wallpaper_action("monitor-select:ALL");
    state.apply_selected_wallpaper("/both.png");
    state.flush_backend_services(&mut services, None, None);
    let restarted = BackendServices::new_headless(tmp.path()).expect("reload");
    assert_eq!(restarted.config.wallpaper().default_path, "/both.png");
    for output in ["DP-1", "DP-2"] {
        assert_eq!(state.wallpaper_for_output(Some(output)), Some("/both.png"));
        assert_eq!(
            restarted.config.wallpaper().monitor_paths[output],
            "/both.png"
        );
        assert!(state
            .dirty_surfaces
            .contains(&format!("kaze-wallpaper:{output}")));
    }
    state.handle_action("wallpaper-next ALL").expect("next");
    state.flush_backend_services(&mut services, None, None);
    for output in ["DP-1", "DP-2"] {
        assert_eq!(state.wallpaper_for_output(Some(output)), Some("/right.png"));
    }
    state.launcher_usage = kaze_launcher::usage_tracker::UsageTracker::load(tmp.path());
    state.queue_wallpaper_selection(None, "/both.png", true);
    state.flush_backend_services(&mut services, None, None);
    assert_eq!(
        state
            .launcher_usage
            .count("Wallpaper", "wallpaper:/both.png"),
        1
    );
}

fn press_setting(state: &mut ShellGuiState, id: &str) {
    assert!(state.parity_settings_press(
        HitRegion {
            id: id.to_owned(),
            rect: Rect::default()
        },
        Point { x: 0.0, y: 0.0 }
    ));
}

#[test]
fn settings_reset_is_scoped_confirmed_and_cancelled_on_navigation() {
    let tmp = tempfile::tempdir().expect("settings");
    let mut services = BackendServices::new_headless(tmp.path()).expect("configuration");
    services
        .config
        .set_override(&["theme", "mode"], toml::Value::String("light".into()))
        .expect("theme");
    services
        .config
        .set_override(
            &["shell", "launcher", "track_usage"],
            toml::Value::Boolean(false),
        )
        .expect("launcher");
    let mut state = ShellGuiState::new();
    state.settings_overridden_paths = services.config.overridden_paths();
    state.apply_config(services.config.config().clone(), None);
    state.open_panel_and_sync(PanelId::Custom("settings".into()));
    press_setting(&mut state, "tab:0");
    let before = fs::read(services.config.paths().settings_path.clone()).expect("settings");
    let has_label = |state: &mut ShellGuiState, label: &str| {
        let panel = state
            .render_parity_panel(&PanelId::Custom("settings".into()), 1280, 720)
            .expect("settings");
        panel.scene.paint_scene.as_ref().expect("settings paint").ops.iter()
            .any(|op| matches!(op, kaze_render::PaintOp::Text { payload, .. } if payload.text == label))
    };
    press_setting(&mut state, "reset-page");
    assert!(has_label(&mut state, "Confirm Reset Page"));
    assert_eq!(
        state.pending_settings_reset,
        Some(PendingSettingsReset::Page(0))
    );
    press_setting(&mut state, "menu:reset-defaults");
    assert_eq!(
        state.pending_settings_reset,
        Some(PendingSettingsReset::All)
    );
    assert!(state.settings_menu_open);
    assert!(has_label(&mut state, "Confirm Reset All"));
    assert!(state.pending_settings_clears.is_empty());
    state.flush_backend_services(&mut services, None, None);
    assert_eq!(
        fs::read(services.config.paths().settings_path.clone()).expect("settings"),
        before
    );
    assert!(state.handle_input("kaze-panel", panel_key("Escape", false)));
    assert!(state.pending_settings_reset.is_none());
    assert!(state.panel_manager.active().is_some());
    press_setting(&mut state, "reset-page");
    press_setting(&mut state, "tab:1");
    assert!(state.pending_settings_reset.is_none());
    press_setting(&mut state, "tab:0");
    press_setting(&mut state, "menu:reset-defaults");
    press_setting(&mut state, "reset-page");
    assert!(state.pending_settings_clears.is_empty());
    press_setting(&mut state, "reset-page");
    assert!(state.pending_settings_reset.is_none());
    state.flush_backend_services(&mut services, None, None);
    assert_eq!(
        services.config.overridden_paths(),
        ["shell.launcher.track_usage"]
    );
    assert!(!state.settings.config.shell.launcher.track_usage);
    press_setting(&mut state, "menu:reset-defaults");
    state.close_panel_and_sync();
    assert!(state.pending_settings_reset.is_none());
    state.open_panel_and_sync(PanelId::Custom("settings".into()));
    press_setting(&mut state, "menu:reset-defaults");
    assert!(state.pending_settings_clears.is_empty());
    press_setting(&mut state, "menu:reset-defaults");
    state.flush_backend_services(&mut services, None, None);
    assert!(state.settings.config.shell.launcher.track_usage);
    assert!(services.config.overridden_paths().is_empty());
    assert!(BackendServices::new_headless(tmp.path())
        .expect("reloaded settings")
        .config
        .overridden_paths()
        .is_empty());
}

mod wave2b {
    use super::*;
    use kaze_config::{
        config_types::{BarConfig, BarMonitorOverride, PanelPlacement, WidgetConfig},
        widget_setting_value::WidgetSettingValue as V,
    };
    fn two_bars() -> ShellGuiState {
        let mut s = ShellGuiState::new();
        s.output_sizes.insert("A".into(), (1000, 800));
        s.output_sizes.insert("B".into(), (1000, 800));
        s.settings.config.bars = ["first", "second"]
            .into_iter()
            .map(|name| BarConfig {
                name: name.into(),
                enabled: true,
                position: if name == "first" { "top" } else { "bottom" }.into(),
                start_widgets: vec!["clock".into()],
                center_widgets: vec![],
                end_widgets: vec![],
                ..Default::default()
            })
            .collect();
        s
    }
    fn indices(s: &ShellGuiState, output: &str) -> Vec<usize> {
        s.matching_bars_for_output(Some(output), 1000, 800)
            .into_iter()
            .map(|(i, _)| i)
            .collect()
    }
    #[test]
    fn per_monitor_enablement_is_independent() {
        let mut s = two_bars();
        s.settings.config.bars[0].enabled = false;
        s.settings.config.bars[0]
            .monitor_overrides
            .push(BarMonitorOverride {
                r#match: "B".into(),
                enabled: Some(true),
                ..Default::default()
            });
        s.settings.config.bars[1]
            .monitor_overrides
            .push(BarMonitorOverride {
                r#match: "B".into(),
                enabled: Some(false),
                ..Default::default()
            });
        assert_eq!(indices(&s, "A"), [1]);
        assert_eq!(indices(&s, "B"), [0]);
    }
    #[test]
    fn named_ipc_targets_only_requested_instances() -> Result<(), String> {
        let mut s = two_bars();
        s.handle_action("bar-hide second A")?;
        assert_eq!(indices(&s, "A"), [0]);
        assert_eq!(indices(&s, "B"), [0, 1]);
        s.handle_action("bar-toggle first B")?;
        assert_eq!(indices(&s, "A"), [0]);
        assert_eq!(indices(&s, "B"), [1]);
        s.handle_action("bar-show second")?;
        assert_eq!(indices(&s, "A"), [0, 1]);
        assert_eq!(indices(&s, "B"), [1]);
        assert!(s.handle_action("bar-hide missing A").is_err());
        s.handle_action("bar-hide")?;
        assert!(indices(&s, "B").is_empty());
        s.handle_action("bar-show second B")?;
        assert_eq!(indices(&s, "B"), [1]);
        assert!(indices(&s, "A").is_empty());
        Ok(())
    }
    #[test]
    fn auto_hide_hover_and_attached_panel_are_local() -> Result<(), String> {
        let mut s = two_bars();
        for b in &mut s.settings.config.bars {
            b.auto_hide = true;
        }
        let cfg = s.settings.config.bars[1].clone();
        s.bar_auto_hide_by_output
            .entry("A:1".into())
            .or_default()
            .on_enter();
        assert!(s.bar_target("A:1", Some("A"), &cfg));
        assert!(!s.bar_target("A", Some("A"), &cfg));
        assert!(!s.bar_target("B:1", Some("B"), &cfg));
        s.settings.config.shell.panel.clipboard_placement = PanelPlacement::Attached;
        s.handle_action("panel-open clipboard")?;
        s.panel_bar = Some(("B".into(), 1));
        assert!(s.bar_held("B:1"));
        assert!(!s.bar_held("A:1") && !s.bar_held("B"));
        s.settings.config.shell.panel.clipboard_placement = PanelPlacement::Floating;
        assert!(!s.bar_held("B:1"));
        Ok(())
    }
    #[test]
    fn hidden_and_disconnected_bars_retire_marquee_spectrum_and_seconds() -> Result<(), String> {
        let mut s = two_bars();
        s.settings.config.widgets.insert(
            "active_window".into(),
            WidgetConfig {
                settings: [("title_scroll".into(), V::String("always".into()))].into(),
                ..Default::default()
            },
        );
        s.settings.config.widgets.insert(
            "clock".into(),
            WidgetConfig {
                settings: [("format".into(), V::String("%T".into()))].into(),
                ..Default::default()
            },
        );
        s.settings.config.bars[1].start_widgets = vec![
            "clock".into(),
            "audio_visualizer".into(),
            "active_window".into(),
        ];
        s.active_window_title = "short".into();
        s.clock_unix_seconds = 3662;
        s.render_surfaces(1000, 800, false, Some("A"));
        assert!(!s.bar_has_active_marquee());
        assert!(s.bar_has_audio_visualizer() && s.bar_wants_second_ticks());
        s.media_spectrum = vec![0.1, 0.2];
        assert_eq!(
            s.build_bar_snapshot_for_output(Some("A")).audio_spectrum,
            s.media_spectrum
        );
        s.active_window_title = "Long title ".repeat(90);
        s.render_surfaces(1000, 800, false, Some("A"));
        assert!(s.bar_has_active_marquee());
        s.handle_action("bar-hide second A")?;
        assert!(!s.bar_has_active_marquee() && !s.bar_has_audio_visualizer());
        assert!(!s.bar_caches.contains_key("A:1"));
        s.render_surfaces(1000, 800, false, Some("B"));
        assert!(s.bar_has_active_marquee());
        s.output_sizes.remove("B");
        assert!(!s.bar_has_active_marquee());
        s.prune_bar_instances();
        assert!(!s.bar_caches.contains_key("B:1"));
        s.settings
            .config
            .widgets
            .get_mut("clock")
            .expect("clock")
            .settings
            .insert("format".into(), V::String("%H:%M".into()));
        s.render_surfaces(1000, 800, false, Some("A"));
        assert!(!s.bar_wants_second_ticks());
        Ok(())
    }
    #[test]
    fn privacy_filters_by_device_and_ignores_invalid_patterns() {
        let mut s = ShellGuiState::new();
        s.settings.config.shell.privacy.mic_filter_regex = "^Recorder$".into();
        s.settings.config.shell.privacy.cam_filter_regex = "[".into();
        s.apply_privacy_captures((
            vec!["Recorder".into()],
            vec!["Recorder".into(), "Recorder".into()],
            vec!["Share".into()],
        ));
        let snap = s.build_bar_snapshot();
        assert!(snap.privacy_mic_apps.is_empty() && !snap.privacy_mic);
        assert_eq!(snap.privacy_camera_apps, ["Recorder"]);
        assert_eq!(snap.privacy_screen_apps, ["Share"]);
    }
    fn entry(id: i32, children: Vec<TrayMenuItem>) -> TrayMenuItem {
        TrayMenuItem::Entry {
            id,
            label: id.to_string(),
            enabled: true,
            checked: None,
            children,
        }
    }
    #[test]
    fn tray_refresh_remaps_ancestors_hover_and_scroll_by_id() {
        let mut s = ShellGuiState::new();
        let menu = entry(10, vec![entry(30, vec![entry(44, vec![])])]);
        s.apply_tray_menu_loaded(
            "demo".into(),
            "/menu".into(),
            0,
            0,
            None,
            Some(22),
            vec![menu],
        );
        s.tray_submenu_path = vec![0, 0];
        s.tray_submenu_hovered = vec![Some(0), Some(0)];
        s.tray_menu_hovered = Some(0);
        s.tray_menu_scroll = 15.;
        s.tray_submenu_scroll = vec![16., 12.];
        s.apply_tray_submenu_refresh(
            "demo",
            "/menu",
            10,
            vec![
                entry(20, vec![]),
                TrayMenuItem::Separator,
                entry(30, vec![entry(40, vec![]), entry(44, vec![])]),
            ],
        );
        assert_eq!(s.tray_submenu_path, [0, 1]);
        assert_eq!(s.tray_submenu_hovered, [Some(1), Some(1)]);
        assert_eq!(s.tray_submenu_scroll, [16., 12.]);
        assert_eq!(s.tray_menu_scroll, 15.);
        s.apply_tray_submenu_refresh("demo", "/menu", 10, vec![entry(20, vec![])]);
        assert_eq!(s.tray_submenu_path, [0]);
        assert_eq!(s.tray_submenu_scroll, [16.]);
    }
    #[test]
    fn overview_capture_seeds_launcher_and_requests_close_on_launch() {
        for compositor in ["niri", "umbriel"] {
            let mut s = ShellGuiState::new();
            s.compositor_detected = compositor.into();
            s.native_overview = true;
            let shell = &mut s.settings.config.shell;
            shell.niri_overview_type_to_launch_enabled = true;
            shell.umbriel_overview_type_to_launch_enabled = true;
            shell.niri_overview_close_on_launch_enabled = true;
            shell.umbriel_overview_close_on_launch_enabled = true;
            assert!(s
                .render_surface_specs(1000, 800)
                .iter()
                .any(|(spec, _)| spec.id == "kaze-overview-capture"
                    && spec.keyboard_mode == KeyboardMode::Exclusive));
            assert!(!s.handle_input("kaze-overview-capture", panel_key("a", true)));
            assert!(s.handle_input("kaze-overview-capture", panel_key("q", false)));
            assert_eq!(s.launcher.query(), "q");
            assert!(!s.overview_capture_enabled());
            s.app_launched();
            assert!(s.pending_close_overview);
        }
    }
    #[test]
    fn origin_bar_controls_layer_overlap_and_shield_rectangles() -> Result<(), String> {
        let mut s = two_bars();
        let second = &mut s.settings.config.bars[1];
        second.layer = "top".into();
        second.thickness = 50;
        second.margin_edge = 7;
        second.margin_opposite_edge = 6;
        second.panel_overlap = 4;
        second.margin_ends.value = 20;
        s.settings.config.shell.panel.clipboard_placement = PanelPlacement::Attached;
        s.settings.config.shell.panel.floating_layer = "bottom".into();
        s.handle_action("panel-open clipboard")?;
        s.panel_bar = Some(("A".into(), 1));
        let mut entries = s
            .render_surfaces(1000, 800, false, Some("A"))
            .into_iter()
            .map(|(spec, scene)| (spec, Some("A".into()), scene))
            .collect::<Vec<_>>();
        let panel = &entries
            .iter()
            .find(|(spec, _, _)| spec.id == "kaze-panel")
            .expect("panel")
            .0;
        assert_eq!(panel.role, LayerRole::Top);
        assert!(panel.anchor.contains(Anchor::BOTTOM));
        let bounds = wayland_loop::surface_input_bounds(panel, 1000, 800);
        assert_eq!(800 - bounds.1 - bounds.3, 59);
        let mut foreign = entries
            .iter()
            .find(|(s, _, _)| s.namespace == "kaze-bar")
            .expect("bar")
            .clone();
        foreign.1 = Some("B".into());
        entries.push(foreign);
        let holes = wayland_loop::shield_exclusions(&entries);
        let holes = &holes["kaze-panel-shield"];
        assert_eq!(holes.len(), 3);
        assert!(holes.contains(&bounds));
        assert!(holes.contains(&(20, 743, 960, 50)), "{holes:?}");
        s.settings.config.shell.panel.clipboard_placement = PanelPlacement::Floating;
        let surfaces = s.render_surfaces(1000, 800, false, Some("A"));
        let panel = &surfaces
            .iter()
            .find(|(spec, _)| spec.id == "kaze-panel")
            .expect("floating")
            .0;
        assert_eq!(panel.role, LayerRole::Bottom);
        Ok(())
    }
    #[test]
    fn focus_grab_relaxes_only_eligible_panels() {
        for panel in [
            PanelId::ControlCenter,
            PanelId::Calendar,
            PanelId::Clipboard,
        ] {
            assert_eq!(
                resolve_panel_keyboard_mode(&panel, true, false),
                KeyboardMode::Exclusive
            );
            assert_eq!(
                resolve_panel_keyboard_mode(&panel, true, true),
                KeyboardMode::OnDemand
            );
        }
        for panel in [
            PanelId::Launcher,
            PanelId::Switcher,
            PanelId::Custom("lock".into()),
        ] {
            assert_eq!(
                resolve_panel_keyboard_mode(&panel, true, true),
                KeyboardMode::Exclusive
            );
        }
        assert_eq!(
            resolve_panel_keyboard_mode(&PanelId::Clipboard, false, true),
            KeyboardMode::Exclusive
        );
    }
    #[test]
    fn polkit_and_launcher_bypass_focus_grab_with_non_stealing_shield() {
        assert!(!panel_uses_focus_grab(&PanelId::Custom("polkit".into())));
        assert!(!panel_uses_focus_grab(&PanelId::Launcher));
        assert!(!panel_uses_focus_grab(&PanelId::Custom("confirm".into())));
        assert!(!panel_uses_focus_grab(&PanelId::Custom("settings".into())));
        assert!(panel_uses_focus_grab(&PanelId::ControlCenter));
        assert!(panel_uses_focus_grab(&PanelId::Clipboard));

        let mut state = ShellGuiState::new();
        state.use_focus_grab = true;
        state.settings.config.shell.panel.floating_layer = "bottom".into();
        state.polkit_return_panel = Some(PanelId::Custom("settings".into()));
        state.polkit_cookie = Some("cookie-shield".into());
        state.open_panel_and_sync(PanelId::Custom("polkit".into()));
        assert!(state.panel_keyboard_relax_at.is_none());

        let surfaces = state.render_surface_specs(1920, 1080);
        let polkit_panel = surfaces
            .iter()
            .find(|(spec, _)| spec.id == "kaze-panel")
            .map(|(spec, _)| spec)
            .expect("polkit panel");
        assert_eq!(polkit_panel.namespace, "kaze-polkit");
        assert_eq!(polkit_panel.role, LayerRole::Overlay);
        assert_eq!(polkit_panel.keyboard_mode, KeyboardMode::Exclusive);

        let polkit_shield = surfaces
            .iter()
            .find(|(spec, _)| spec.id == "kaze-panel-shield")
            .map(|(spec, _)| spec)
            .expect("polkit shield");
        assert_eq!(polkit_shield.role, LayerRole::Overlay);
        assert_eq!(polkit_shield.keyboard_mode, KeyboardMode::None);

        let secondary = state.render_secondary_output_surfaces("DP-2", 1920, 1080, false);
        let secondary_shield = secondary
            .iter()
            .find(|(spec, _)| spec.id == "kaze-panel-shield:DP-2")
            .map(|(spec, _)| spec)
            .expect("secondary polkit shield");
        assert_eq!(secondary_shield.keyboard_mode, KeyboardMode::None);

        assert!(state.handle_input(
            "kaze-panel-shield",
            InputEvent::Press {
                position: Point { x: 20.0, y: 20.0 },
                button: 1,
            },
        ));
        assert_eq!(
            state.panel_manager.active(),
            Some(&PanelId::Custom("settings".into()))
        );
        assert!(state.polkit_cookie.is_none());
        assert!(state.pending_media_net.iter().any(|cmd| matches!(
            cmd,
            LiveMediaNetCommand::CancelPolkit { cookie } if cookie == "cookie-shield"
        )));

        state.open_panel_and_sync(PanelId::Launcher);
        let launcher_surfaces = state.render_surface_specs(1920, 1080);
        let launcher_panel = launcher_surfaces
            .iter()
            .find(|(spec, _)| spec.id == "kaze-panel")
            .map(|(spec, _)| spec)
            .expect("launcher panel");
        assert_eq!(launcher_panel.keyboard_mode, KeyboardMode::Exclusive);
        let launcher_shield = launcher_surfaces
            .iter()
            .find(|(spec, _)| spec.id == "kaze-panel-shield")
            .map(|(spec, _)| spec)
            .expect("launcher shield");
        assert_eq!(launcher_shield.keyboard_mode, KeyboardMode::None);
        let launcher_secondary = state.render_secondary_output_surfaces("DP-2", 1920, 1080, false);
        assert!(launcher_secondary
            .iter()
            .any(|(spec, _)| spec.id == "kaze-panel-shield:DP-2"
                && spec.keyboard_mode == KeyboardMode::None));

        state.open_panel_and_sync(PanelId::ControlCenter);
        let cc_surfaces = state.render_surface_specs(1920, 1080);
        assert!(!cc_surfaces
            .iter()
            .any(|(spec, _)| spec.id == "kaze-panel-shield"));
        let cc_secondary = state.render_secondary_output_surfaces("DP-2", 1920, 1080, false);
        assert!(!cc_secondary
            .iter()
            .any(|(spec, _)| spec.id == "kaze-panel-shield:DP-2"));
    }
    #[test]
    fn readline_and_standard_shortcuts_are_distinct() {
        for (key, text, cursor) in [
            ("a", "abc def", 0),
            ("e", "abc def", 7),
            ("b", "abc def", 2),
            ("f", "abc def", 4),
            ("h", "ab def", 2),
            ("d", "abcdef", 3),
            ("k", "abc", 3),
            ("u", " def", 0),
            ("w", " def", 0),
        ] {
            let mut input = TextInput::new("abc def");
            input.set_selection(3, 3);
            assert!(drive_text_input(&mut input, &panel_key(key, true), 1, true)
                .is_some_and(|result| result.handled));
            assert_eq!((input.value(), input.cursor()), (text, cursor), "{key}");
        }
        let mut input = TextInput::new("abc def");
        drive_text_input(&mut input, &panel_key("a", true), 1, false);
        assert_eq!(input.selection(), Some(0..7));
        drive_text_input(&mut input, &panel_key("u", true), 2, false);
        assert_eq!(input.value(), "");
    }
    #[test]
    fn wave2b_native_window_urgency_and_named_workspace_occupancy() {
        let mut s = ShellGuiState::new();
        s.running_windows = crate::live_compositor::parse_hyprland_clients(
            r#"[{"address":"abc","workspace":{"type":"named","address":"dev"},"urgent":true}]"#,
        );
        s.workspaces = vec![kaze_shell_bar::bar::Workspace {
            id: -42,
            selector: "name:dev".into(),
            name: "dev".into(),
            active: true,
            ..Default::default()
        }];
        s.windows_known = true;
        let snapshot = s.build_bar_snapshot_for_output(None);
        assert!(snapshot.windows[0].urgent);
        assert_eq!(snapshot.windows[0].workspace_id, -42);
        assert!(snapshot.workspaces[0].urgent);
        assert!(!snapshot.workspaces[0].alerted);
        assert!(snapshot.workspaces[0].occupied);
        assert!(!kaze_shell_bar::auto_hide::wants_pinned_visible(
            &snapshot, false, None
        ));
        s.running_windows.clear();
        let snapshot = s.build_bar_snapshot_for_output(None);
        assert!(!snapshot.workspaces[0].urgent);
        assert!(!snapshot.workspaces[0].occupied);
        assert!(kaze_shell_bar::auto_hide::wants_pinned_visible(
            &snapshot, false, None
        ));
    }
    #[test]
    fn settings_tab_stays_stable_cycles_and_activates() -> Result<(), String> {
        let mut s = ShellGuiState::new();
        s.handle_action("panel-open settings")?;
        s.render_surface_specs(960, 600);
        let targets = s.with_settings_layout(parity_session::settings_focus_targets);
        let last = targets.last().expect("targets").0.id.clone();
        s.settings_focus = None;
        assert!(s.parity_settings_input(&panel_key("ISO_Left_Tab", false), None));
        assert_eq!(s.settings_focus.as_deref(), Some(last.as_str()));
        if let Some((hit, Some(view))) = targets.last() {
            if hit.rect.y + hit.rect.height > view.y + view.height {
                assert!(s.settings_scroll > 0.0 || s.settings_sidebar_scroll > 0.0);
            }
        }
        s.render_surface_specs(960, 600);
        assert_eq!(s.settings_focus.as_deref(), Some(last.as_str()));
        assert!(s.parity_settings_input(&panel_key("Tab", false), None));
        assert_eq!(s.settings_focus.as_deref(), Some(targets[0].0.id.as_str()));
        let idx = targets
            .iter()
            .position(|(h, _)| h.id == "advanced-toggle")
            .expect("advanced");
        s.settings_focus = Some(
            targets[(idx + targets.len() - 1) % targets.len()]
                .0
                .id
                .clone(),
        );
        assert!(s.parity_settings_input(&panel_key("Tab", false), None));
        let before = s.settings_advanced;
        assert!(s.parity_settings_input(&panel_key("Space", false), None));
        assert_ne!(s.settings_advanced, before);
        Ok(())
    }
    #[test]
    fn clipboard_scrollbar_and_page_keys_use_measured_viewports() -> Result<(), String> {
        let mut s = ShellGuiState::new();
        s.handle_action("panel-open clipboard")?;
        s.clipboard.entries = (0..100)
            .map(|i| ClipboardEntry {
                text: format!("{i} {}", "preview line\n".repeat(150)),
                pinned: false,
            })
            .collect();
        s.render_surface_specs(1300, 980);
        let m = s.clipboard_metrics;
        assert!(m.history.max_offset() > 0. && m.preview.max_offset() > 0.);
        for (id, pane) in [
            ("history-scrollbar", m.history),
            ("preview-scrollbar", m.preview),
        ] {
            let (vp, extent, _) = s
                .scrollbar_params_for(id, pane.viewport)
                .expect("scrollbar");
            assert_eq!((vp, extent), (pane.viewport, pane.extent));
            assert!(s.apply_scrollbar_offset(id, 0., f32::MAX));
        }
        assert_eq!(s.clipboard_scroll, m.history.max_offset());
        assert_eq!(s.clipboard_preview_scroll, m.preview.max_offset());
        s.clipboard_scroll = 0.;
        s.parity_clipboard_input(&panel_key("PageDown", false), None);
        assert_eq!(
            s.clipboard.selected,
            (m.history.viewport.height / m.stride).floor() as usize
        );
        assert_eq!(s.clipboard_preview_scroll, 0.);
        let _ = s.parity_clipboard_input(
            &InputEvent::Scroll {
                position: center_point(m.preview.viewport),
                dy: 10000.,
                dx: 0.,
            },
            None,
        );
        assert!(
            s.clipboard_preview_scroll > 0. && s.clipboard_preview_scroll <= m.preview.max_offset()
        );
        Ok(())
    }
}

mod wave3b {
    use super::*;
    use kaze_config::config_types::{
        BarConfig, ClipboardAutoPasteMode, DockMonitorOverride, PanelTransparencyMode,
    };
    use kaze_wayland::shell_wl::virtual_keyboard_service::VirtualPasteShortcut;

    #[test]
    fn paste_shortcut_image_action_and_emoji_provider_parity() {
        assert_eq!(
            resolve_virtual_paste_shortcut(ClipboardAutoPasteMode::Auto, true),
            Some(VirtualPasteShortcut::CtrlV)
        );
        assert_eq!(
            resolve_virtual_paste_shortcut(ClipboardAutoPasteMode::Auto, false),
            Some(VirtualPasteShortcut::CtrlShiftV)
        );
        assert_eq!(
            crate::live_features::build_clipboard_image_action_command(
                "satty -f {path}",
                Path::new("/tmp/a b.png"),
            ),
            "satty -f '/tmp/a b.png'"
        );
        assert_eq!(
            crate::live_features::build_clipboard_image_action_command(
                "cat {stdin}",
                Path::new("/tmp/x.png"),
            ),
            "cat -- '/tmp/x.png' | cat -"
        );
        let emojis = crate::live_features::search_emoji("fire");
        assert!(!emojis.is_empty());
        let hex = crate::live_features::search_emoji("u+2014");
        assert!(hex.iter().any(|item| item.badge == "\u{2014}"));

        let mut cfg = kaze_config::Config::default();
        cfg.shell.launcher.provider_prefix = "/".to_owned();
        let mut features = crate::live_features::LiveFeatures::new_headless();
        let results = features.search_providers_with_config(
            "/emoji smile",
            &[],
            &[],
            &[],
            &cfg.shell.launcher,
        );
        assert!(results
            .iter()
            .any(|r| r.provider_id.eq_ignore_ascii_case("emoji")));
    }

    #[test]
    fn cc_shortcuts_power_reverse_cycle_and_calendar_spanning_events() -> Result<(), String> {
        let mut s = ShellGuiState::new();
        let initial_dark = s.dark_mode;
        assert!(s.parity_control_action("shortcut:dark_mode").is_none());
        assert_ne!(s.dark_mode, initial_dark);

        s.handle_action("panel-open control-center")?;
        s.render_surface_specs(1920, 1080);
        let pp_hit = s
            .last_panel_hits
            .iter()
            .find(|h| h.id == "toggle:5")
            .expect("power profile hit")
            .rect;
        s.pending_power_commands.clear();
        assert!(s.handle_input(
            "kaze-panel",
            InputEvent::Press {
                position: center_point(pp_hit),
                button: 3,
            },
        ));
        assert!(matches!(
            s.pending_power_commands.last(),
            Some(LivePowerCommand::CyclePowerProfile(-1))
        ));

        let range = cc_event_day_range(1_704_067_200, 1_704_240_000, true);
        let (start_ymd, end_ymd) = range.expect("valid day range");
        assert!(end_ymd > start_ymd);
        Ok(())
    }

    #[test]
    fn switcher_scopes_empty_clear_modifier_release_and_dock_monitor_scoping() -> Result<(), String>
    {
        let mut s = ShellGuiState::new();
        s.output_sizes.insert("DP-1".into(), (1920, 1080));
        s.output_sizes.insert("HDMI-A-1".into(), (1920, 1080));
        s.focused_output = Some("DP-1".into());
        s.active_workspace = 1;
        s.workspaces = vec![
            Workspace {
                id: 1,
                name: "1".into(),
                active: true,
                occupied: true,
                urgent: false,
                selector: "1".into(),
                coordinate: None,
            },
            Workspace {
                id: 2,
                name: "2".into(),
                active: false,
                occupied: true,
                urgent: false,
                selector: "2".into(),
                coordinate: None,
            },
        ];
        s.workspace_outputs.insert(1, "DP-1".into());
        s.workspace_outputs.insert(2, "HDMI-A-1".into());
        s.running_windows = vec![
            LiveWindow {
                id: "w1".into(),
                title: "One".into(),
                app_id: "foot".into(),
                workspace: "1".into(),
                focused: true,
                urgent: false,
            },
            LiveWindow {
                id: "w2".into(),
                title: "Two".into(),
                app_id: "firefox".into(),
                workspace: "2".into(),
                focused: false,
                urgent: false,
            },
        ];
        s.handle_action("window-switcher hold all")?;
        assert_eq!(s.switcher.windows.len(), 2);
        s.handle_action("window-switcher hold current")?;
        assert_eq!(s.switcher.windows.len(), 1);
        assert_eq!(s.switcher.windows[0].0, "w1");

        s.switcher_shortcut.capture(8);
        assert!(!s.switcher_handle_modifier_release(1));
        assert!(s.switcher_handle_modifier_release(8));

        s.running_windows.clear();
        s.rebuild_switcher_windows();
        assert!(s.switcher.windows.is_empty());

        let mut cfg_empty_dock = s.settings.config.clone();
        cfg_empty_dock.dock.pinned.clear();
        s.apply_config(cfg_empty_dock, None);
        let dock = s.build_dock_for_output(Some("DP-1"));
        assert!(dock.state.apps.is_empty());

        s.settings.config.dock.enabled = false;
        s.settings
            .config
            .dock
            .monitor_overrides
            .push(DockMonitorOverride {
                r#match: "HDMI-A-1".into(),
                enabled: Some(true),
                ..DockMonitorOverride::default()
            });
        let dp1 = s.render_surfaces(1920, 1080, false, Some("DP-1"));
        assert!(!dp1.iter().any(|(spec, _)| spec.namespace == "kaze-dock"));
        let hdmi = s.render_surfaces(1920, 1080, false, Some("HDMI-A-1"));
        assert!(hdmi.iter().any(|(spec, _)| spec.namespace == "kaze-dock"));
        Ok(())
    }

    #[test]
    fn settings_multibar_plugins_step_bounds_wizard_and_chrome_parity() -> Result<(), String> {
        let mut s = ShellGuiState::new();
        assert_eq!(
            parity_session::setting_stepper_step("shell.launcher.width"),
            10
        );
        assert_eq!(
            parity_session::setting_stepper_bounds("shell.launcher.width"),
            Some((560, 1100))
        );
        assert_eq!(
            parity_session::setting_stepper_bounds("shell.screen_corners.size"),
            Some((1, 100))
        );
        assert!(s.parity_settings_press(
            HitRegion {
                id: "bar:create".into(),
                rect: Rect::default(),
            },
            Point::default(),
        ));
        assert_eq!(s.settings.config.bars.len(), 2);
        assert!(s.settings_target_bar.is_some());

        s.settings.config.plugins.enabled = vec!["clock-ext".into()];
        assert!(s.parity_settings_press(
            HitRegion {
                id: "plugin:clock-ext:toggle".into(),
                rect: Rect::default(),
            },
            Point::default(),
        ));
        assert!(s.settings.config.plugins.enabled.is_empty());
        assert!(s.installed_plugins.iter().any(|p| p == "clock-ext"));

        s.settings_error = Some("Invalid override".into());
        assert!(s.parity_settings_press(
            HitRegion {
                id: "settings-error:dismiss".into(),
                rect: Rect::default(),
            },
            Point::default(),
        ));
        assert!(s.settings_error.is_none());

        assert!(
            (kaze_config::config_types::panel_card_opacity_for_transparency_mode(
                PanelTransparencyMode::Soft,
                kaze_config::config_types::detached_panel_background_opacity_for_transparency_mode(
                    PanelTransparencyMode::Soft,
                ),
            ) - 0.88)
                .abs()
                < 0.001
        );
        assert!(
            (kaze_config::config_types::panel_card_opacity_for_transparency_mode(
                PanelTransparencyMode::Glass,
                kaze_config::config_types::detached_panel_background_opacity_for_transparency_mode(
                    PanelTransparencyMode::Glass,
                ),
            ) - 0.65)
                .abs()
                < 0.001
        );

        let dir = std::env::temp_dir().join(format!("kaze-wp-ui-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state_path = dir.join("ui-state.toml");
        crate::live_features::save_wallpaper_browser_state(&state_path, 2, true);
        assert_eq!(
            crate::live_features::load_wallpaper_browser_state(&state_path),
            (2, true)
        );
        let _ = std::fs::remove_dir_all(&dir);

        let mut hidden_bar_state = ShellGuiState::new();
        hidden_bar_state.settings.config.bars = vec![BarConfig {
            auto_hide: true,
            ..BarConfig::default()
        }];
        let specs = hidden_bar_state.render_surfaces(1920, 1080, false, None);
        let bar_spec = specs
            .iter()
            .find(|(spec, _)| spec.id == "kaze-bar")
            .map(|(spec, _)| spec)
            .expect("hidden bar spec");
        assert_eq!(bar_spec.height, 3);
        Ok(())
    }

    #[test]
    fn audit_every_settings_descriptor_end_to_end() {
        let dir = std::env::temp_dir().join(format!("kaze-settings-audit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg_dir = dir.join("config");
        let state_dir = dir.join("state");
        let _ = std::fs::create_dir_all(&cfg_dir);
        let _ = std::fs::create_dir_all(&state_dir);
        let paths = kaze_config::ConfigPaths::new(&cfg_dir, &state_dir);
        let mut svc = kaze_config::ConfigService::with_watch(paths, false).expect("config service");
        let cfg = svc.config().clone();
        let json_cfg = serde_json::to_value(&cfg).expect("serialize config");

        let mut issues: Vec<String> = Vec::new();
        for idx in 0..512 {
            let Some(path) = parity_session::setting_resolved_path(idx, &cfg) else {
                if parity_session::setting_action_id(idx).is_none() {
                    break;
                }
                continue;
            };
            let val = path.split('.').try_fold(&json_cfg, |root, key| {
                root.get(key)
                    .or_else(|| key.parse::<usize>().ok().and_then(|i| root.get(i)))
            });
            let segments: Vec<&str> = path.split('.').collect();
            let check_roundtrip = |svc: &mut kaze_config::ConfigService,
                                   tv: toml::Value,
                                   label: &str,
                                   issues: &mut Vec<String>| {
                match svc.set_override(&segments, tv.clone()) {
                    Err(err) => {
                        issues.push(format!("[{idx}] SET_OVERRIDE FAIL {path} ({label}): {err}"));
                    }
                    Ok(_) => {
                        let after = serde_json::to_value(svc.config()).expect("after json");
                        let got = path.split('.').try_fold(&after, |root, key| {
                            root.get(key)
                                .or_else(|| key.parse::<usize>().ok().and_then(|i| root.get(i)))
                        });
                        match (&tv, got) {
                            (toml::Value::Boolean(b), Some(serde_json::Value::Bool(gb)))
                                if b == gb => {}
                            (toml::Value::Integer(i), Some(serde_json::Value::Number(gn)))
                                if gn.as_i64() == Some(*i) => {}
                            (toml::Value::Float(f), Some(serde_json::Value::Number(gn)))
                                if gn.as_f64().is_some_and(|gf| (gf - f).abs() < 0.02) => {}
                            (toml::Value::String(s), Some(serde_json::Value::String(gs)))
                                if s == gs => {}
                            (toml::Value::String(s), None) if s.is_empty() => {}
                            (toml::Value::Array(arr), Some(serde_json::Value::Array(ga)))
                                if arr.len() == ga.len()
                                    && arr
                                        .iter()
                                        .zip(ga.iter())
                                        .all(|(a, g)| a.as_str() == g.as_str()) => {}
                            _ => {
                                issues.push(format!(
                                    "[{idx}] ROUNDTRIP MISMATCH {path} ({label}): wrote={tv:?} got={got:?}"
                                ));
                            }
                        }
                    }
                }
            };
            if let Some((min, max, _step)) = parity_session::setting_slider_bounds(&path) {
                if val.is_none_or(|v| !v.is_number()) {
                    issues.push(format!("[{idx}] SLIDER TYPE MISMATCH: {path} json={val:?}"));
                } else {
                    check_roundtrip(&mut svc, toml::Value::Float(min), "min", &mut issues);
                    check_roundtrip(&mut svc, toml::Value::Float(max), "max", &mut issues);
                }
            } else if let Some((min, max)) = parity_session::setting_stepper_bounds(&path) {
                if val.is_none_or(|v| v.as_i64().is_none()) {
                    issues.push(format!("[{idx}] STEPPER NOT I64: {path} json={val:?}"));
                } else {
                    check_roundtrip(&mut svc, toml::Value::Integer(min), "min", &mut issues);
                    check_roundtrip(&mut svc, toml::Value::Integer(max), "max", &mut issues);
                }
            } else if !parity_session::setting_choice_keys(&path).is_empty() {
                let choices = parity_session::setting_choice_keys(&path);
                let cur_str = val.and_then(serde_json::Value::as_str).unwrap_or("");
                if !choices.iter().any(|c| c == cur_str) {
                    issues.push(format!(
                        "[{idx}] CHOICE DEFAULT NOT IN OPTIONS: {path} default='{cur_str}' options={choices:?}"
                    ));
                }
                let mut ui_probe = ShellGuiState::new();
                ui_probe.pending_settings_patches.clear();
                let hit = HitRegion {
                    id: format!("setting:{idx}"),
                    rect: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 200.0,
                        height: 32.0,
                    },
                };
                assert!(
                    ui_probe.parity_settings_press(hit, Point { x: 100.0, y: 16.0 }),
                    "choice setting:{idx} ({path}) failed to handle press"
                );
                if ui_probe.pending_settings_patches.is_empty() {
                    issues.push(format!("[{idx}] CHOICE PRESS EMITTED NO PATCH: {path}"));
                }
                for choice in choices {
                    check_roundtrip(
                        &mut svc,
                        toml::Value::String(choice.clone()),
                        &choice,
                        &mut issues,
                    );
                }
            } else if parity_session::setting_is_string_list(&path) {
                if val.is_none_or(|v| !v.is_array()) {
                    issues.push(format!(
                        "[{idx}] STRING_LIST TYPE MISMATCH: {path} json={val:?}"
                    ));
                } else {
                    let sample = if path.ends_with(".start")
                        || path.ends_with(".center")
                        || path.ends_with(".end")
                    {
                        toml::Value::Array(vec![toml::Value::String("clock".to_owned())])
                    } else if path.contains("templates") {
                        toml::Value::Array(vec![toml::Value::String("foot".to_owned())])
                    } else if path.starts_with("keybinds.") {
                        toml::Value::Array(vec![toml::Value::String("Ctrl+k".to_owned())])
                    } else {
                        toml::Value::Array(vec![toml::Value::String("DP-1".to_owned())])
                    };
                    check_roundtrip(&mut svc, sample, "list", &mut issues);
                }
            } else if parity_session::setting_is_text(&path) {
                if let Some(v) = val {
                    if !v.is_string() && !v.is_null() {
                        issues.push(format!("[{idx}] TEXT TYPE MISMATCH: {path} json={v}"));
                        continue;
                    }
                }
                let sample = if path.contains("archive_path") {
                    "/tmp/kaze-test-archive.jsonl"
                } else if path.contains("wallpaper") || path.contains("directory") {
                    "/tmp"
                } else if path.contains("custom_palette") {
                    "nord"
                } else if path.contains("community_palette") {
                    "Oxocarbon"
                } else if path.contains("time_format") {
                    "{:%H:%M}"
                } else {
                    "test-val"
                };
                check_roundtrip(
                    &mut svc,
                    toml::Value::String(sample.to_owned()),
                    sample,
                    &mut issues,
                );
            } else if let Some(b) = val.and_then(serde_json::Value::as_bool) {
                check_roundtrip(&mut svc, toml::Value::Boolean(!b), "toggle", &mut issues);
            } else {
                issues.push(format!(
                    "[{idx}] UNKNOWN/UNHANDLED KIND: {path} json={val:?}"
                ));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        for issue in &issues {
            eprintln!("AUDIT ISSUE: {issue}");
        }
        assert!(issues.is_empty(), "found {} settings issues", issues.len());
    }

    #[test]
    fn settings_runtime_wiring_and_widget_inspector_are_real() {
        assert_eq!(normalize_shell_time_format("{:%H:%M}"), "%H:%M");
        assert_eq!(normalize_shell_time_format("{:%I:%M %p}"), "%I:%M %p");
        assert_eq!(normalize_shell_time_format("12h"), "%I:%M %p");
        assert_eq!(normalize_shell_time_format("24h"), "%H:%M");
        assert_eq!(normalize_shell_time_format(""), "%H:%M");

        let mut state = ShellGuiState::new();
        let mut cfg = state.settings.config.clone();
        cfg.shell.time_format = "{:%H:%M:%S}".to_owned();
        cfg.shell.screen_time_enabled = false;
        cfg.lockscreen.blurred_desktop = false;
        cfg.shell.launcher.show_icons = false;
        cfg.shell.launcher.show_navigation_labels = false;
        cfg.control_center.calendar_tab.show_events_card = false;
        state.apply_config(cfg.clone(), None);

        assert_eq!(state.clock_text.matches(':').count(), 2);
        assert_eq!(state.cc_screen_time_total, "Disabled");
        assert!(state.cc_screen_time_apps.is_empty());

        let tex =
            kaze_render::core::Texture::new(1, 1, vec![60, 80, 100, 255]).expect("fixture texture");
        let mut lock_state_no_blur = state.lock_parity_state(1280, 720);
        lock_state_no_blur.wallpaper = Some(&tex);
        assert!(!lock_state_no_blur.blurred_desktop);
        let (no_blur_scene, _) = parity_session::render_lockscreen_parity_with_theme(
            &lock_state_no_blur,
            &kaze_ui::Palette::dark_default(),
            parity_session::control_theme_from_config(&cfg),
        );
        let has_blur_off = no_blur_scene.paint_scene.as_ref().is_some_and(|ps| {
            ps.ops
                .iter()
                .any(|op| matches!(op, kaze_render::PaintOp::BlurRegion { .. }))
        });
        assert!(
            !has_blur_off,
            "lockscreen.blurred_desktop=false must suppress BlurRegion"
        );

        let mut blur_cfg = cfg.clone();
        blur_cfg.lockscreen.blurred_desktop = true;
        state.apply_config(blur_cfg.clone(), None);
        let mut lock_state_blur = state.lock_parity_state(1280, 720);
        lock_state_blur.wallpaper = Some(&tex);
        assert!(lock_state_blur.blurred_desktop);
        let (blur_scene, _) = parity_session::render_lockscreen_parity_with_theme(
            &lock_state_blur,
            &kaze_ui::Palette::dark_default(),
            parity_session::control_theme_from_config(&blur_cfg),
        );
        let has_blur_on = blur_scene.paint_scene.as_ref().is_some_and(|ps| {
            ps.ops
                .iter()
                .any(|op| matches!(op, kaze_render::PaintOp::BlurRegion { .. }))
        });
        assert!(
            has_blur_on,
            "lockscreen.blurred_desktop=true must emit BlurRegion"
        );

        let ws_fields = parity_session::widget_inspector_fields(&cfg, "workspaces");
        let ws_keys: Vec<&str> = ws_fields.iter().map(|(k, _)| k.as_str()).collect();
        assert!(ws_keys.contains(&"focused_output_only"));
        assert!(ws_keys.contains(&"hide_when_empty"));
        assert!(ws_keys.contains(&"show_icons"));
        assert!(!ws_keys.contains(&"only_monitor"));
        assert!(!ws_keys.contains(&"all_monitors"));
        assert!(!ws_keys.contains(&"show_window_icons"));

        let win_fields = parity_session::widget_inspector_fields(&cfg, "active_window");
        let win_keys: Vec<&str> = win_fields.iter().map(|(k, _)| k.as_str()).collect();
        assert!(win_keys.contains(&"max_length"));
        assert!(!win_keys.contains(&"max_width"));
        assert!(!win_keys.contains(&"show_class"));
    }

    #[test]
    fn optimizer_tab_context_parsers_calibration_and_two_click_rollback() {
        for ctx in [
            "optimizer",
            "optimize",
            "mirror",
            "mirrors",
            "tune",
            "tuner",
        ] {
            assert_eq!(
                resolve_settings_context(ctx),
                Some((parity_session::SETTINGS_OPTIMIZER_TAB, 0))
            );
        }

        let mirror_status = r#"{
            "version": "2.0",
            "parallel_downloads": 5,
            "backup_count": 2,
            "has_rollback": true,
            "rollback_tx": {"tx_id": "20261213_070000"},
            "staged_writes": 1,
            "timers": ["reflector.timer"],
            "groups": [
                {
                    "basename": "mirrorlist",
                    "repos": ["core", "extra"],
                    "primary_host": "mirror.old.example",
                    "server_count": 4
                }
            ]
        }"#;
        let parsed_m =
            optimizer::parse_mirror_status_json(mirror_status).expect("valid mirror status JSON");
        assert_eq!(parsed_m.parallel_downloads, 5);
        assert_eq!(parsed_m.backup_count, 2);
        assert!(parsed_m.has_rollback);
        assert_eq!(parsed_m.staged_writes, 1);
        assert_eq!(parsed_m.groups.len(), 1);

        let prog_line = r#"{"type":"progress","pct":48,"phase":"mirrorlist: Phase 2A","elapsed":3.4,"groups":[{"name":"mirrorlist","state":"active","detail":"2A 2/4"}],"leaders":[{"host":"mirror.fast.example","mbps":412.5,"ttfb_ms":19.0}]}"#;
        match optimizer::parse_mirror_ndjson_line(prog_line) {
            Some(optimizer::MirrorStreamLine::Progress(p)) => {
                assert_eq!(p.pct, 48);
                let leaders = p.leaders.expect("leaders field present");
                assert_eq!(leaders.len(), 1);
                assert_eq!(leaders[0].host, "mirror.fast.example");
            }
            other => panic!("expected Progress, got {other:?}"),
        }

        let rep_line = r#"{"type":"report","report":{"mode":"dry-run","fast":true,"bench":true,"current_pd":5,"parallel_downloads":{"ok":true,"recommended_pd":8,"results":[{"pd":8,"mbps":420.0},{"pd":5,"mbps":310.0}]},"bench_pre":{"net_mbps":260.0},"staged_writes":1,"applied":false,"active_timers":[],"groups":[{"basename":"mirrorlist","repos":["core","extra"],"current_primary":"https://mirror.old.example/$repo/os/$arch","gain_pct":38.2,"changed":true,"urgent":false,"ranked":[{"url":"https://mirror.fast.example/$repo/os/$arch","b_eff":380.0,"b4_mbps":740.0,"ttfb_ms":21.0,"score":372.0}]}]}}"#;
        let parsed_rep = match optimizer::parse_mirror_ndjson_line(rep_line) {
            Some(optimizer::MirrorStreamLine::Report(r)) => r,
            other => panic!("expected Report, got {other:?}"),
        };
        assert_eq!(parsed_rep.recommended_pd, Some(8));
        assert!(!parsed_rep.recommended_pd_heuristic);
        assert!(parsed_rep.bench_summary.contains("Stage 3 A/B:"));
        assert!(parsed_rep.bench_summary.contains("PD=8 (420 Mbps)"));
        assert_eq!(parsed_rep.staged_writes, 1);
        assert_eq!(parsed_rep.groups[0].ranked[0].host, "mirror.fast.example");

        let tune_status = r#"{
            "action": "status",
            "applied": true,
            "applied_at": "2026-12-13 07:00:00 UTC",
            "snapshot": {
                "cpu_threads": 16,
                "has_zram": true,
                "nics": [{"name": "enp5s0", "speed_mbps": 1000, "is_default_route": true}],
                "disks": [{"name": "nvme0n1", "rotational": false, "transport": "nvme"}]
            },
            "plan": {
                "summary": {
                    "mem_gib": 31.2,
                    "cpu_threads": 16,
                    "has_zram": true,
                    "swappiness": 150,
                    "effective_mbps": 1000,
                    "rtt_ms": 40,
                    "congestion_control": "bbr",
                    "default_qdisc": "fq",
                    "rmem_max": 16777216
                },
                "files": [
                    {"rel_path": "/etc/sysctl.d/90-kaze-tune.conf"},
                    {"rel_path": "/etc/udev/rules.d/90-kaze-io.rules"}
                ]
            }
        }"#;
        let parsed_t =
            optimizer::parse_tune_status_json(tune_status).expect("valid kaze-tune JSON");
        assert!(parsed_t.applied);
        assert_eq!(parsed_t.detected_bw_mbps, 1000);
        assert_eq!(parsed_t.effective_rtt_ms, 40);
        assert!(parsed_t.network_summary.contains("bbr+fq"));
        assert!(parsed_t.storage_summary.contains("nvme0n1 (nvme)"));
        assert_eq!(
            parsed_t.planned_files,
            vec!["90-kaze-tune.conf", "90-kaze-io.rules"]
        );

        let mut opt = optimizer::OptimizerState::new();
        opt.apply_mirror_status(parsed_m);
        opt.apply_mirror_report(parsed_rep);
        opt.apply_tune_status(parsed_t);
        assert_eq!(opt.view.mirror.staged_writes, 1);

        opt.view.tune.bw_override_mbps = Some(2500);
        opt.view.tune.rtt_override_ms = Some(80);
        opt.view.tune.wifi_powersave = "off".to_owned();
        assert_eq!(
            opt.tune_calibration_args("--apply"),
            vec![
                "--apply",
                "--json",
                "--bandwidth-mbps",
                "2500",
                "--rtt-ms",
                "80",
                "--wifi-powersave",
                "off"
            ]
        );

        assert!(!opt.view.mirror.confirm_rollback);
        opt.press_mirror_rollback(&None);
        assert!(opt.view.mirror.confirm_rollback);

        assert!(!opt.view.tune.confirm_rollback);
        opt.press_tune_rollback(&None);
        assert!(opt.view.tune.confirm_rollback);

        let mut state = ShellGuiState::new();
        assert!(state.parity_control_action("sys-tool:mirror").is_none());
        assert_eq!(
            state.panel_manager.active(),
            Some(&PanelId::Custom("settings".into()))
        );
        assert_eq!(
            state.settings_page.map(|(_, p)| p),
            Some(parity_session::SETTINGS_OPTIMIZER_TAB)
        );
    }

    #[test]
    fn optimizer_and_settings_audit_regressions_hold_end_to_end() {
        assert!(
            kaze_config::Config::default().shell.polkit_agent,
            "polkit_agent must default true for upgraded configs"
        );

        let zero_healthy = r#"{"type":"report","report":{"scan_id":"s-zero","mode":"dry-run","fast":true,"bench":false,"zero_healthy_groups":1,"staged_writes":0,"applied":false,"active_timers":{},"groups":[{"basename":"mirrorlist","repos":["core"],"reason":"no mirrors passed saturation benchmark","ranked":{}}]}}"#;
        let zrep = match optimizer::parse_mirror_ndjson_line(zero_healthy) {
            Some(optimizer::MirrorStreamLine::Report(r)) => r,
            other => panic!("expected Report, got {other:?}"),
        };
        assert_eq!(zrep.zero_healthy_groups, 1);
        let mut opt = optimizer::OptimizerState::new();
        opt.apply_mirror_report(zrep);
        assert!(
            opt.view.mirror.error_message.is_some(),
            "zero healthy groups must set error_message, never optimal"
        );
        assert!(opt.view.mirror.status_message.is_none());

        opt.view.mirror.running = true;
        opt.view.mirror.cancellable = true;
        opt.view.mirror.progress_pct = 12;
        opt.apply_mirror_progress(optimizer::MirrorProgressPayload {
            pct: 4,
            phase: "monotonic check".to_owned(),
            elapsed_secs: 1.5,
            group_states: Vec::new(),
            leaders: Some(Vec::new()),
        });
        assert_eq!(
            opt.view.mirror.progress_pct, 12,
            "mirror progress must be monotonic"
        );

        assert!(optimizer::parse_mirror_status_json("null").is_err());
        assert!(optimizer::parse_mirror_status_json("{}").is_err());
        assert!(optimizer::parse_tune_status_json("{}").is_err());

        let drift_tune = r#"{
            "action": "status",
            "applied": true,
            "effective_status": "overridden",
            "has_managed_files": true,
            "override_conflicts": [{"key":"net.core.rmem_max","expected":"60047360","actual":"16777216","files":["/etc/sysctl.d/99-network-performance.conf"]}],
            "wifi_status": {"requested":"off","action":"unsupported_no_nm","nm_active":false},
            "snapshot": {"cpu_threads": 8, "has_zram": true, "nics": {}, "disks": {}},
            "plan": {
                "summary": {
                    "mem_gib": 16.0,
                    "cpu_threads": 8,
                    "has_zram": true,
                    "primary_iface": "enp5s0",
                    "detected_mbps": 1000,
                    "effective_mbps": 1000,
                    "rtt_ms": 80,
                    "congestion_control": "bbr",
                    "default_qdisc": "fq",
                    "rmem_max": 16777216
                },
                "files": [{"rel_path": "/etc/sysctl.d/90-kaze-tune.conf"}],
                "remove_files": ["/etc/NetworkManager/conf.d/90-kaze-wifi.conf"]
            }
        }"#;
        let pt = optimizer::parse_tune_status_json(drift_tune).expect("drift tune JSON");
        assert_eq!(pt.effective_status, "overridden");
        assert!(pt.has_managed_files);
        assert_eq!(pt.storage_summary, "No physical block disks detected");
        assert!(pt
            .override_warning
            .as_deref()
            .is_some_and(|w| w.contains("99-network-performance.conf")));
        assert!(pt
            .wifi_note
            .as_deref()
            .is_some_and(|w| w.contains("NetworkManager is not active")));
        assert_eq!(pt.remove_files, vec!["90-kaze-wifi.conf"]);

        let mut state = ShellGuiState::new();
        state.live_mode = true;
        state.open_panel_and_sync(PanelId::Custom("settings".into()));
        assert!(!state.has_pending_live_backends());
        let _ = super::wayland_loop::apply_polkit_requested(
            &mut state,
            "cookie-1".to_owned(),
            "Authenticate".to_owned(),
            "dialog-password".to_owned(),
            vec![1000],
        );
        assert!(
            state.has_pending_live_backends(),
            "PolkitRequested must queue BeginPolkit for immediate flush"
        );
        assert_eq!(
            state.polkit_return_panel,
            Some(PanelId::Custom("settings".into())),
            "PolkitRequested must remember Settings for post-auth restoration"
        );
        assert!(state.try_handle_panel_escape());
        assert_eq!(
            state.panel_manager.active(),
            Some(&PanelId::Custom("settings".into())),
            "Cancelling Polkit must restore Settings"
        );

        state.settings.set_query("clipboard");
        state.pending_settings_reset = None;
        assert!(state.parity_settings_press(
            HitRegion {
                id: "reset-page".to_owned(),
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 32.0,
                },
            },
            Point::default()
        ));
        assert!(
            state.pending_settings_reset.is_none(),
            "reset-page must not arm during global search"
        );

        state.settings_focus = Some("opt:mirror:fast".to_owned());
        assert!(state.parity_settings_input(
            &InputEvent::TextInput(TextEvent::Commit(" ".to_owned())),
            None
        ));
        assert_eq!(
            state.settings_focus.as_deref(),
            Some("opt:mirror:fast"),
            "Space TextInput must not steal focus from non-text control into search"
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let mut services = BackendServices::new_headless(dir.path()).expect("headless services");
        state.parity_settings_press(
            HitRegion {
                id: "bar:create".to_owned(),
                rect: Rect::default(),
            },
            Point::default(),
        );
        state.flush_backend_services(&mut services, None, None);
        assert!(
            services
                .config
                .config()
                .bars
                .iter()
                .any(|b| b.name == "bar-2"),
            "New Bar must persist cleanly via override_context"
        );
        assert!(state.settings_error.is_none());

        state.settings_target_bar = Some("bar-2".to_owned());
        state.parity_settings_press(
            HitRegion {
                id: "bar:rename".to_owned(),
                rect: Rect::default(),
            },
            Point::default(),
        );
        assert!(state.parity_settings_input(
            &InputEvent::KeyPress {
                key: "Return".to_owned(),
                modifiers: kaze_ui::input::Modifiers::default(),
            },
            None
        ));
        state.settings_target_bar = Some("bar-2".to_owned());
        state.parity_settings_press(
            HitRegion {
                id: "bar:rename".to_owned(),
                rect: Rect::default(),
            },
            Point::default(),
        );
        state.parity_settings_input(
            &InputEvent::TextInput(TextEvent::Commit("_extra".to_owned())),
            None,
        );
        state.parity_settings_input(
            &InputEvent::KeyPress {
                key: "Return".to_owned(),
                modifiers: kaze_ui::input::Modifiers::default(),
            },
            None,
        );
        state.flush_backend_services(&mut services, None, None);
        assert!(
            services
                .config
                .config()
                .bars
                .iter()
                .any(|b| b.name == "bar-2_extra"),
            "Rename Bar must persist cleanly without losing overrides"
        );

        state.parity_settings_press(
            HitRegion {
                id: "hook:add".to_owned(),
                rect: Rect::default(),
            },
            Point::default(),
        );
        state.flush_backend_services(&mut services, None, None);
        assert!(
            !services.config.config().hooks.commands.is_empty(),
            "hook:add must persist hook entry"
        );
        state.parity_settings_press(
            HitRegion {
                id: "hook:0:remove".to_owned(),
                rect: Rect::default(),
            },
            Point::default(),
        );
        state.flush_backend_services(&mut services, None, None);
        assert!(
            services.config.config().hooks.commands.is_empty(),
            "hook:0:remove must remove hook entry"
        );

        let bat_fields = parity_session::widget_inspector_fields(services.config.config(), "bat");
        assert!(
            bat_fields.iter().any(|(k, _)| k == "warning_threshold"),
            "Widget Inspector must resolve bat alias to battery schema"
        );
        assert!(
            bat_fields.iter().any(|(k, _)| k == "label_content"),
            "Widget Inspector battery must use canonical label_content"
        );
    }

    #[test]
    fn round2_settings_config_runtime_parity_regressions() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cfg_dir = dir.path().join("config");
        std::fs::create_dir_all(&cfg_dir).expect("mkdir cfg");
        std::fs::write(
            cfg_dir.join("config.toml"),
            "[bar]\norder = [\"default\"]\n\n[bar.default]\nradius = 0\nradius_top_left = 0\nradius_top_right = 0\nradius_bottom_left = 0\nradius_bottom_right = 0\n\n[hooks]\nstarted = [\"echo base\"]\n",
        )
        .expect("write base config");

        let mut services = BackendServices::new_headless(&cfg_dir).expect("headless services");
        let mut state = ShellGuiState::new();
        state.live_mode = true;
        state.settings.config = services.config.config().clone();
        state.settings_overridden_paths = services.config.overridden_paths();
        state.settings_renameable_bars = services.config.override_only_bars();
        state.apply_config(services.config.config().clone(), None);

        state
            .settings
            .set("bar.default.radius", serde_json::json!(16));
        state.persist_settings_patches();
        state.flush_backend_services(&mut services, None, None);
        let bar0 = &services.config.config().bars[0];
        assert_eq!(bar0.radius, 16);
        assert_eq!(bar0.radius_top_left, 16);
        assert_eq!(bar0.radius_top_right, 16);
        assert_eq!(bar0.radius_bottom_left, 16);
        assert_eq!(bar0.radius_bottom_right, 16);

        state.pending_config_reload = false;
        state.pending_monitor_refresh = false;
        state.pending_hooks.clear();
        state.settings.set("theme.mode", serde_json::json!("light"));
        state
            .settings
            .set("calendar.enabled", serde_json::json!(true));
        state
            .settings
            .set("brightness.enable_ddcutil", serde_json::json!(true));
        state
            .settings
            .set("accessibility.font_scale", serde_json::json!(1.25));
        state.persist_settings_patches();
        state.flush_backend_services(&mut services, None, None);
        assert!(
            state.pending_config_reload,
            "before_config diff must trigger reload for settings mutations"
        );
        assert!(
            state.pending_monitor_refresh,
            "brightness change must trigger monitor refresh"
        );
        assert!(
            state
                .pending_hooks
                .iter()
                .any(|(kind, _)| *kind == kaze_hooks::HookKind::ThemeModeChanged),
            "theme.mode toggle in Settings must fire ThemeModeChanged hook"
        );
        assert!(
            (state.style.typography_scale - 1.25).abs() < 0.01,
            "accessibility.font_scale must survive apply_config"
        );

        state.open_panel_and_sync(PanelId::Custom("settings".into()));
        state.settings_subview = 2;
        state.parity_settings_press(
            HitRegion {
                id: "hook:0:kind".to_owned(),
                rect: Rect::default(),
            },
            Point::default(),
        );
        state.flush_backend_services(&mut services, None, None);
        assert!(
            !services
                .config
                .config()
                .hooks
                .commands
                .contains_key(&kaze_config::config_types::HookKind::Started),
            "cycling hook kind away from config.toml Started must not resurrect Started"
        );
        assert!(
            services
                .config
                .config()
                .hooks
                .commands
                .contains_key(&kaze_config::config_types::HookKind::WallpaperChanged),
            "cycling hook kind must move command to WallpaperChanged"
        );
        state.parity_settings_press(
            HitRegion {
                id: "hook:0:cmd".to_owned(),
                rect: Rect::default(),
            },
            Point::default(),
        );
        state.parity_settings_input(
            &InputEvent::TextInput(TextEvent::Commit(" --edited".to_owned())),
            None,
        );
        state.flush_backend_services(&mut services, None, None);
        assert_eq!(
            services
                .config
                .config()
                .hooks
                .commands
                .get(&kaze_config::config_types::HookKind::WallpaperChanged)
                .and_then(|v| v.first())
                .map(String::as_str),
            Some("echo base --edited")
        );
        state.parity_settings_press(
            HitRegion {
                id: "hook:0:remove".to_owned(),
                rect: Rect::default(),
            },
            Point::default(),
        );
        state.flush_backend_services(&mut services, None, None);
        assert!(
            services.config.config().hooks.commands.is_empty(),
            "removing last hook must persist empty array instead of resurrecting base hook"
        );

        assert!(
            !state.settings_renameable_bars.contains("default"),
            "config.toml default bar must not be marked renameable"
        );
        state.polkit_return_panel = Some(PanelId::Custom("settings".into()));
        state.polkit_cookie = Some("cookie-cancel-restore".into());
        state.polkit_authenticating = true;
        state.open_panel_and_sync(PanelId::Custom("polkit".into()));
        state.dismiss_polkit_and_restore();
        assert_eq!(
            state.panel_manager.active(),
            Some(&PanelId::Custom("settings".into())),
            "Polkit Cancel must restore return panel"
        );
        assert!(state.polkit_return_panel.is_none());
        assert!(!state.polkit_authenticating);

        let mut opt = super::super::optimizer::OptimizerState::new();
        opt.view.mirror.running = true;
        opt.view.mirror.error_message = Some("0 healthy mirrors".to_owned());
        opt.refresh_mirror_status(&None);
        assert_eq!(
            opt.view.mirror.error_message.as_deref(),
            Some("0 healthy mirrors"),
            "refresh_mirror_status must be ignored while scan is running"
        );

        let mut clip_state = ShellGuiState::new();
        clip_state.settings.config.keybinds.cancel =
            vec![kaze_config::config_types::parse_key_chord_spec("Ctrl+q")
                .expect("parse cancel chord")];
        clip_state.open_panel_and_sync(PanelId::Custom("settings".into()));
        assert!(clip_state.handle_input(
            "kaze-panel",
            InputEvent::KeyPress {
                key: "q".to_owned(),
                modifiers: kaze_ui::input::Modifiers {
                    control: true,
                    ..Default::default()
                },
            }
        ));
        assert!(
            clip_state.panel_manager.active().is_none(),
            "custom keybinds.cancel chord must close top-level Settings"
        );

        assert!(ShellGuiState::is_scrollbar_hit_id("content-scroll"));
        assert!(ShellGuiState::is_scrollbar_hit_id("sidebar-scroll"));
    }

    #[test]
    fn dashboard_system_monitor_samples_when_config_monitor_disabled_and_resorts_full_process_list()
    {
        let dir = tempfile::tempdir().expect("tempdir");
        let procfs = dir.path().join("proc");
        let sysfs = dir.path().join("sys");
        std::fs::create_dir_all(procfs.join("net")).expect("proc net");
        std::fs::create_dir_all(sysfs.join("devices/system/cpu")).expect("sys cpu");
        std::fs::write(
            procfs.join("stat"),
            "cpu  100 0 50 850 0 0 0 0 0 0\ncpu0 50 0 25 425 0 0 0 0 0 0\ncpu1 50 0 25 425 0 0 0 0 0 0\n",
        )
        .expect("write stat 1");
        std::fs::write(
            procfs.join("meminfo"),
            "MemTotal:       16384000 kB\nMemAvailable:    8192000 kB\nSwapTotal:       2097152 kB\nSwapFree:        1048576 kB\n",
        )
        .expect("write meminfo");
        std::fs::write(procfs.join("loadavg"), "0.50 0.40 0.30 1/100 999\n").expect("loadavg");
        std::fs::write(procfs.join("net/dev"), "eth0: 1000 0 0 0 0 0 0 0 2000\n").expect("net 1");

        let mut state = ShellGuiState::new();
        state.settings.config.system.monitor.enabled = false;
        assert!(!state.needs_system_monitor());

        state.open_panel_and_sync(PanelId::ControlCenter);
        state.control_center.active_tab = ControlCenterTab::System;
        assert!(state.needs_system_monitor());

        let mon_cfg =
            super::super::wayland_loop::monitor_config_from(&state.settings.config.system.monitor);
        assert!(
            mon_cfg.enabled,
            "monitor_config_from must keep service enabled so Dashboard works when idle monitor is disabled"
        );
        let mut monitor = kaze_system::system_monitor_service::SystemMonitorService::with_paths(
            mon_cfg,
            kaze_system::system_monitor_service::MonitorPaths {
                procfs: procfs.clone(),
                sysfs,
            },
        );
        monitor.retain_cpu_cores();
        monitor.set_active(state.needs_system_monitor());
        assert!(monitor.is_running());

        let t0 = Instant::now();
        assert_eq!(monitor.deadline(t0), Some(t0));
        assert!(monitor.sample(t0, std::time::SystemTime::UNIX_EPOCH));
        super::super::system_helpers::apply_system_stats(&mut state, &monitor);
        assert_eq!(state.ram_percent, 50.0);
        assert!(!state.ram_detail.is_empty());
        assert!(
            state.cpu_history.is_empty(),
            "initial baseline sample must not push a fake 0% CPU history point"
        );
        let warmup_deadline = monitor.deadline(t0).expect("warmup deadline");
        assert!(
            warmup_deadline <= t0 + Duration::from_millis(250),
            "baseline capture must schedule fast <=250ms warmup sample"
        );

        std::fs::write(
            procfs.join("stat"),
            "cpu  160 0 70 870 0 0 0 0 0 0\ncpu0 90 0 35 425 0 0 0 0 0 0\ncpu1 70 0 35 445 0 0 0 0 0 0\n",
        )
        .expect("write stat 2");
        std::fs::write(procfs.join("net/dev"), "eth0: 5000 0 0 0 0 0 0 0 4000\n").expect("net 2");
        let t1 = t0 + Duration::from_millis(250);
        assert!(monitor.sample(t1, std::time::SystemTime::UNIX_EPOCH));
        super::super::system_helpers::apply_system_stats(&mut state, &monitor);
        assert!(
            state.cpu_percent > 70.0,
            "second sample must populate real CPU usage, got {}",
            state.cpu_percent
        );
        assert_eq!(state.cpu_cores.len(), 2);
        assert_eq!(state.cpu_history.len(), 1);
        assert!(state.net_rx_bps.unwrap_or(0.0) > 0.0);

        state.top_processes_all = vec![
            (10, "cpu-hog-1".into(), 40.0, 20),
            (11, "cpu-hog-2".into(), 30.0, 20),
            (12, "cpu-hog-3".into(), 20.0, 20),
            (13, "cpu-hog-4".into(), 10.0, 20),
            (14, "cpu-hog-5".into(), 5.0, 20),
            (15, "ram-giant".into(), 0.1, 8192),
        ];
        state.top_processes = state.top_processes_all.iter().take(5).cloned().collect();
        state.process_sort_ram = false;
        assert!(state.parity_control_action("sys-sort:ram").is_none());
        assert_eq!(
            state.top_processes[0].1, "ram-giant",
            "switching to RAM sort must re-sort full process list, not only truncated top 5"
        );
        assert!(state.parity_control_action("sys-sort:cpu").is_none());
        assert_eq!(state.top_processes[0].1, "cpu-hog-1");
    }
}

fn tray_width_state(
    columns: i64,
    size: f64,
    count: usize,
    click_on_release: bool,
) -> ShellGuiState {
    use kaze_config::config_types::WidgetConfig;
    use kaze_config::widget_setting_value::WidgetSettingValue as V;
    let mut state = ShellGuiState::new();
    state.motion.enable_live(1.0);
    state.motion.sync_config(true, 1.0, true);
    state.click_on_release = click_on_release;
    state.tray_meta = (0..count)
        .map(|i| LiveTrayItem {
            id: format!("fixture-tray-{i}"),
            title: format!("Tray Application {}", i + 1),
            icon_name: "application-x-executable".into(),
            icon_theme_path: String::new(),
            attention: false,
            icon_rgba: None,
            attention_icon_rgba: None,
            overlay_icon_rgba: None,
            tooltip: String::new(),
            has_menu: false,
            item_is_menu: false,
        })
        .collect();
    let mut tray_cfg = WidgetConfig::default();
    tray_cfg.settings.insert("drawer".into(), V::Bool(true));
    tray_cfg
        .settings
        .insert("drawer_columns".into(), V::Integer(columns));
    tray_cfg
        .settings
        .insert("drawer_item_size".into(), V::Float(size));
    state
        .settings
        .config
        .widgets
        .insert("tray".into(), tray_cfg);
    let bar_cfg = state.settings.config.bars[0].clone();
    state.apply_bar_event_for(
        &bar_cfg,
        None,
        BarEvent::TrayActivate("__tray_drawer__".into()),
        Some(Rect {
            x: 340.0,
            y: 10.0,
            width: 30.0,
            height: 24.0,
        }),
    );
    assert_eq!(
        state
            .active_tray_menu
            .as_ref()
            .expect("drawer open")
            .view
            .items
            .len(),
        count
    );
    state
}

#[test]
fn tray_drawer_pointer_hits_match_painted_width_in_both_click_modes() {
    let surface = "kaze-tray-menu";
    for (columns, size, width, x, expected) in [
        (3, 24.0, 180, 172.0, true),
        (3, 24.0, 180, 177.0, false),
        (3, 52.0, 220, 213.0, true),
        (5, 64.0, 420, 300.0, true),
        (5, 64.0, 420, 413.0, true),
        (5, 64.0, 420, 417.0, false),
    ] {
        for click_on_release in [false, true] {
            let mut state = tray_width_state(columns, size, 5, click_on_release);
            let specs = state.render_surface_specs(1920, 1080);
            assert_eq!(
                specs
                    .iter()
                    .find(|(spec, _)| spec.id == surface)
                    .expect("rendered drawer")
                    .0
                    .width,
                width
            );
            let position = Point { x, y: 51.0 };
            assert_eq!(
                state.handle_input(surface, InputEvent::Move(position)),
                expected
            );
            assert_eq!(state.tray_menu_hovered, expected.then_some(1));
            assert_eq!(
                state.handle_input(
                    surface,
                    InputEvent::Press {
                        position,
                        button: 0x110
                    }
                ),
                expected
            );
            assert_eq!(state.pressed_target.is_some(), expected && click_on_release);
            assert_eq!(
                state.pending_tray_commands.len(),
                usize::from(expected && !click_on_release)
            );
            assert_eq!(
                state.handle_input(
                    surface,
                    InputEvent::Release {
                        position,
                        button: 0x110
                    }
                ),
                expected && click_on_release
            );
            assert!(state.pressed_target.is_none());
            assert_eq!(state.active_tray_menu.is_none(), expected);
            if expected {
                assert!(matches!(state.pending_tray_commands.as_slice(),
                    [LiveTrayCommand::Activate {id, ..}] if id == "fixture-tray-1"));
            } else {
                assert!(state.pending_tray_commands.is_empty());
            }
        }
    }
}

#[test]
fn tray_width_follows_last_drawn_geometry_across_config_change() {
    use kaze_config::widget_setting_value::WidgetSettingValue as V;
    let mut state = tray_width_state(5, 64.0, 5, true);
    let surface = "kaze-tray-menu";
    let wide = Point { x: 300.0, y: 51.0 };
    let narrow_padding = Point { x: 177.0, y: 51.0 };
    let common = Point { x: 100.0, y: 51.0 };
    let press = |position| InputEvent::Press {
        position,
        button: 0x110,
    };
    let release = |position| InputEvent::Release {
        position,
        button: 0x110,
    };
    let paint = |s: &mut ShellGuiState| {
        s.render_surface_specs(1920, 1080)
            .into_iter()
            .find(|(sp, _)| sp.id == surface)
            .expect("repainted drawer")
            .0
            .width
    };
    assert_eq!(paint(&mut state), 420);
    let mut cfg = state.settings.config.clone();
    let tray = cfg.widgets.get_mut("tray").expect("configured drawer");
    tray.settings.insert("drawer_columns".into(), V::Integer(2));
    tray.settings
        .insert("drawer_item_size".into(), V::Float(24.0));
    state.apply_config(cfg, None);
    let can_press_painted = state.handle_input(surface, press(wide));
    let actual_width = paint(&mut state);
    let can_release_padding = state.handle_input(surface, release(narrow_padding));
    assert!(state.pressed_target.is_none());
    assert!(state.pending_tray_commands.is_empty());
    let can_move_padding = state.handle_input(surface, InputEvent::Move(narrow_padding));
    let narrow_hover = state.tray_menu_hovered;
    let can_press_common = state.handle_input(surface, press(common));
    let can_release_common = state.handle_input(surface, release(common));
    let activates_only_second = matches!(state.pending_tray_commands.as_slice(),[LiveTrayCommand::Activate{id,..}] if id=="fixture-tray-1");
    assert_eq!(actual_width, 180);
    assert!(can_press_painted);
    assert!(!can_move_padding && !can_release_padding && narrow_hover.is_none());
    assert!(can_press_common && can_release_common && activates_only_second);
}

fn cc_key_page_state(click_on_release: bool) -> (ShellGuiState, tempfile::TempDir) {
    use kaze_config::config_types::ControlCenterSidebarMode::Full;
    let temp = tempfile::tempdir().expect("scratch appliance");
    let mut state = ShellGuiState::new();
    state.settings.config = Default::default();
    state.easyeffects = EasyEffectsService::with_paths(
        temp.path().join("no-fixture-socket"),
        Vec::new(),
        Vec::new(),
    );
    state.motion.enable_live(1.0);
    state.motion.sync_config(false, 1.0, true);
    state.settings.config.control_center.sidebar_mode = Full;
    state.settings.config.control_center.sidebar_section_mode = Full;
    state.click_on_release = click_on_release;
    state.audio_output_device = Some("Fixture Output".into());
    state.audio_input_device = Some("Fixture Input".into());
    state.audio_volume = 50;
    state.control_center.volume = 0.5;
    state.open_panel_and_sync(PanelId::ControlCenter);
    state.control_center.active_tab = ControlCenterTab::Audio;
    let _ = state.render_surface_specs(1920, 1080);
    (state, temp)
}

#[test]
fn control_center_keyboard_tab_cancels_volume_drag_and_repaints_notifications() {
    let (mut state, _isolated) = cc_key_page_state(true);
    state.settings.config.control_center.sidebar_order =
        vec!["audio".into(), "notifications".into()];
    state.render_surfaces(1920, 1080, false, None);
    let slider = wizard_hit(&state, "slider:volume");
    let position = center_point(slider);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position,
            button: 1
        }
    ));
    assert!(state.panel_slider.is_some());
    let volume = state.audio_volume;
    state.pending_volume = None;
    state.dirty = false;
    state.dirty_surfaces.clear();

    assert!(state.handle_input("kaze-panel", panel_key("Tab", false)));
    assert_eq!(
        state.control_center.active_tab,
        ControlCenterTab::Notifications
    );
    assert!(state.panel_slider.is_none());
    assert!(state.dirty_surfaces.contains("kaze-panel"));
    state.handle_input(
        "kaze-panel",
        InputEvent::Move(Point {
            x: slider.x + slider.width - 1.0,
            ..position
        }),
    );
    assert_eq!(state.audio_volume, volume);
    assert_eq!(state.pending_volume, None);
}

#[test]
fn control_center_ipc_tab_switch_clears_scroll_and_metrics() {
    let mut state = animated_cc_state();
    state.open_or_toggle_panel(false, "control-center", Some("network"), None);
    assert_eq!(state.control_center.active_tab, ControlCenterTab::Network);
    let metrics = panels::ControlCenterScrollMetrics {
        viewport: Rect {
            height: 200.0,
            ..Default::default()
        },
        extent: 600.0,
        offset: 320.0,
        scale: 1.0,
    };
    state.cc_scroll = metrics.offset;
    state.motion.snap_cc_scroll(metrics.offset);
    state.cc_network_scroll = Some(metrics);
    state.cc_weather_scroll = Some(metrics);
    state.cc_notification_scroll_max = Some(400.0);
    state.open_or_toggle_panel(false, "control-center", Some("weather"), None);
    assert_eq!(state.control_center.active_tab, ControlCenterTab::Weather);
    assert_eq!(state.cc_scroll, 0.0);
    assert_eq!(state.motion.sync_cc_scroll(0.0), 0.0);
    assert!(state.cc_network_scroll.is_none());
    assert!(state.cc_weather_scroll.is_none());
    assert!(state.cc_notification_scroll_max.is_none());
}

fn cc_key_page_roving_to(state: &mut ShellGuiState, id: &str) {
    assert!(
        state.last_panel_hits.iter().any(|hit| hit.id == id),
        "focus target rendered"
    );
    for _ in 0..state.last_panel_hits.len() {
        assert!(state.handle_input("kaze-panel", panel_key("ArrowDown", false)));
        if state.cc_keyboard_focused_hit.as_deref() == Some(id) {
            return;
        }
    }
    panic!("roving did not reach {id:?}");
}

fn cc_key_page_click_tab(state: &mut ShellGuiState, tab: ControlCenterTab) {
    let target = format!("tab:{}", tab.id());
    let hit = state
        .last_panel_hits
        .iter()
        .find(|hit| hit.id == target)
        .expect("rendered tab");
    let position = center_point(hit.rect);
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position,
            button: 0x110
        }
    ));
    if state.click_on_release {
        assert!(state.handle_input(
            "kaze-panel",
            InputEvent::Release {
                position,
                button: 0x110
            }
        ));
    }
    assert_eq!(state.control_center.active_tab, tab);
}

#[test]
fn cc_tab_switch_clears_hidden_audio_controls_in_both_click_modes() {
    for click_on_release in [false, true] {
        for (id, key, destination) in [
            ("audio-mute", "Return", ControlCenterTab::Home),
            ("slider:volume", "ArrowRight", ControlCenterTab::Monitor),
        ] {
            let (mut state, _isolated) = cc_key_page_state(click_on_release);
            cc_key_page_roving_to(&mut state, id);
            cc_key_page_click_tab(&mut state, destination);
            let _ = state.render_surface_specs(1920, 1080);
            assert!(!state.last_panel_hits.iter().any(|hit| hit.id == id));
            assert!(state.cc_keyboard_focused_hit.is_none());
            let _ = state.handle_input("kaze-panel", panel_key(key, false));
            assert!(!state.audio_muted && !state.pending_mute_toggle);
            assert_eq!(state.audio_volume, 50);
            assert!(state.pending_volume.is_none());
        }
    }
}

#[test]
fn cc_tab_change_does_not_roam_old_hits_before_redraw() {
    for mouse in [false, true] {
        let (mut state, _isolated) = cc_key_page_state(true);
        assert_eq!(
            ControlCenter::roving_focus_step(&state.last_panel_hits, None, false).as_deref(),
            Some("mic-mute")
        );
        if mouse {
            cc_key_page_click_tab(&mut state, ControlCenterTab::Home);
        } else {
            assert!(state.handle_input("kaze-panel", panel_key("1", true)));
            assert_eq!(state.control_center.active_tab, ControlCenterTab::Home);
        }
        let _ = state.handle_input("kaze-panel", panel_key("ArrowUp", false));
        let _ = state.handle_input("kaze-panel", panel_key("Return", false));
        assert!(state.cc_keyboard_focused_hit.is_none());
        assert!(!state.pending_mic_mute_toggle);
        assert_eq!(state.cc_scroll, 0.0);
        let _ = state.render_surface_specs(1920, 1080);
        assert!(state.handle_input("kaze-panel", panel_key("ArrowDown", false)));
        assert_eq!(state.cc_keyboard_focused_hit.as_deref(), Some("tab:home"));
    }
}

#[test]
fn cc_tab_open_command_clears_focus_of_previous_tab() {
    let (mut state, _isolated) = cc_key_page_state(true);
    cc_key_page_roving_to(&mut state, "slider:volume");
    state
        .handle_action("panel-open cc monitor")
        .expect("open the Monitor tab");
    assert_eq!(state.control_center.active_tab, ControlCenterTab::Monitor);
    let _ = state.render_surface_specs(1920, 1080);
    assert!(state.cc_keyboard_focused_hit.is_none());
    let _ = state.handle_input("kaze-panel", panel_key("ArrowRight", false));
    assert_eq!(state.audio_volume, 50);
    assert!(state.pending_volume.is_none());
}

fn avatar_scroll_fixture(count: usize, grid: bool, m3: bool) -> (ShellGuiState, tempfile::TempDir) {
    let fixture = tempfile::tempdir().expect("avatar fixture");
    for i in 0..count {
        fs::write(
            fixture.path().join(format!("Avatar {i:02}.png")),
            b"fixture",
        )
        .expect("fake image");
    }
    fs::write(fixture.path().join(".hidden-avatar.png"), b"fixture").expect("fake hidden image");
    let mut state = ShellGuiState::new();
    state.motion.enable_live(1.0);
    state.motion.sync_config(false, 1.0, true);
    state.click_on_release = true;
    state.settings.config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
    state.settings.config.shell.avatar_path = fixture
        .path()
        .join("unselected.png")
        .to_string_lossy()
        .into_owned();
    state.open_panel_and_sync(PanelId::ControlCenter);
    let _ = state.render_surface_specs(1920, 1080);
    let avatar = avatar_scroll_hit(&state, "avatar");
    avatar_scroll_click(&mut state, center_point(avatar));
    assert_eq!(
        state.panel_manager.active(),
        Some(&PanelId::Custom("avatar-picker".into()))
    );
    state.avatar_dialog_grid = grid;
    (state, fixture)
}

fn avatar_scroll_hit(s: &ShellGuiState, id: &str) -> Rect {
    s.last_panel_hits
        .iter()
        .find(|hit| hit.id == id)
        .unwrap_or_else(|| panic!("missing rendered {id}"))
        .rect
}

fn avatar_scroll_click(s: &mut ShellGuiState, p: Point) {
    s.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: p,
            button: 0x110,
        },
    );
    s.handle_input(
        "kaze-panel",
        InputEvent::Release {
            position: p,
            button: 0x110,
        },
    );
}

#[test]
fn avatar_scrollbar_thumb_and_track_follow_painted_picker() {
    let surface = "kaze-panel";
    for (grid, m3) in [(false, false), (true, true)] {
        let (mut state, _fixture) = avatar_scroll_fixture(45, grid, m3);
        let _ = state.render_surface_specs(1920, 1080);
        assert!(!state.last_panel_hits.iter().any(|hit| hit.id == "file:45"));
        let track = avatar_scroll_hit(&state, "scroll");
        let position = center_point(avatar_scroll_hit(&state, "scrollbar"));
        assert!(state.handle_input(
            surface,
            InputEvent::Press {
                position,
                button: 0x110
            }
        ));
        assert!(state.active_scrollbar.is_some());
        let position = Point {
            x: position.x,
            y: track.y + track.height - 1.0,
        };
        assert!(state.handle_input(surface, InputEvent::Move(position)));
        assert!(state.handle_input(
            surface,
            InputEvent::Release {
                position,
                button: 0x110
            }
        ));
        assert!(state.active_scrollbar.is_none() && state.pressed_target.is_none());
        let _ = state.render_surface_specs(1920, 1080);
        let last = avatar_scroll_hit(&state, "file:45");
        assert_eq!(last.height, if grid { 116.0 } else { 32.0 });
        assert!(state.avatar_dialog_selected.is_none());
        let bottom = state.avatar_dialog_scroll;
        assert!(bottom > 0.0);

        let track = avatar_scroll_hit(&state, "scroll");
        let jump = Point {
            x: center_point(track).x,
            y: track.y + track.height * 0.2,
        };
        avatar_scroll_click(&mut state, jump);
        assert!(state.avatar_dialog_scroll < bottom);
        assert!(state.active_scrollbar.is_none());
        assert!(state.avatar_dialog_selected.is_none());
        assert!(state.pending_accounts_avatar_sync.is_none());
    }
}

#[test]
fn avatar_scrollbar_wheel_reverses_after_clamping_at_bottom() {
    let surface = "kaze-panel";
    for grid in [false, true] {
        let (mut state, _fixture) = avatar_scroll_fixture(45, grid, false);
        let _ = state.render_surface_specs(1920, 1080);
        let position = center_point(avatar_scroll_hit(&state, "file:1"));
        let wheel = |dy| InputEvent::Scroll {
            position,
            dx: 0.0,
            dy,
        };
        for _ in 0..40 {
            assert!(state.handle_input(surface, wheel(1.0)));
        }
        let _ = state.render_surface_specs(1920, 1080);
        let _ = avatar_scroll_hit(&state, "file:45");
        let (viewport, extent) = state.avatar_file_scroll_geometry();
        let bottom = state.avatar_dialog_scroll;
        let thumb = avatar_scroll_hit(&state, "scrollbar");
        assert_eq!(bottom, extent - viewport.height);
        assert!(state.handle_input(surface, wheel(-1.0)));
        let _ = state.render_surface_specs(1920, 1080);
        assert_eq!(state.avatar_dialog_scroll, bottom - 40.0);
        assert!(avatar_scroll_hit(&state, "scrollbar").y < thumb.y);
    }
}

fn avatar_scroll_project(scene: &Scene, point: Point) -> Point {
    scene.transition.as_ref().map_or(point, |tr| Point {
        x: point.x * tr.scale_x + tr.translate_x + tr.pivot_x * (1.0 - tr.scale_x),
        y: point.y * tr.scale_y + tr.translate_y + tr.pivot_y * (1.0 - tr.scale_y),
    })
}

#[test]
fn avatar_scrollbar_follows_actual_opening_pose_and_touch_cancel() {
    let surface = "kaze-panel";
    let (mut state, _fixture) = avatar_scroll_fixture(45, true, true);
    state.motion.sync_config(true, 1.0, false);
    state.motion.set_gpu_transitions(true);
    let panel = PanelId::Custom("avatar-picker".into());
    let render = |s: &mut ShellGuiState| {
        s.render_surface_specs(1920, 1080)
            .into_iter()
            .find(|(spec, _)| spec.id == surface)
            .expect("avatar picker layer")
            .1
    };
    let _ = render(&mut state);
    let start = Instant::now();
    let visible = (1..=24).find_map(|step| {
        state.motion.tick(start + Duration::from_millis(step * 16));
        let scene = render(&mut state);
        let thumb = center_point(avatar_scroll_hit(&state, "scrollbar"));
        let position = avatar_scroll_project(&scene, thumb);
        let mapped = state.motion.panel_source_point(&panel, position);
        (scene.transition.is_some() && mapped.is_some()).then_some((step, thumb, position))
    });
    let (step, thumb, position) = visible.expect("visible thumb before opening settled");
    let touch = Some(InputMeta::Touch);
    assert!(state.handle_input_with_origin(
        surface,
        InputEvent::Press {
            position,
            button: 0x110
        },
        touch,
    ));
    assert!(state.active_scrollbar.is_some());
    state
        .motion
        .tick(start + Duration::from_millis((step + 2) * 16));
    let scene = render(&mut state);
    let position = avatar_scroll_project(&scene, thumb);
    assert!(state.handle_input_with_origin(surface, InputEvent::Move(position), touch));
    assert!(state.avatar_dialog_scroll.abs() < 0.01);
    let target = avatar_scroll_project(&scene, center_point(avatar_scroll_hit(&state, "scroll")));
    assert!(state.handle_input_with_origin(surface, InputEvent::Move(target), touch));
    let offset = state.avatar_dialog_scroll;
    assert!(offset > 0.0);
    let _ = state.handle_input_with_origin(surface, InputEvent::TouchCancel, touch);
    assert!(state.active_scrollbar.is_none() && state.pressed_target.is_none());
    let _ = state.handle_input(surface, InputEvent::Move(position));
    assert_eq!(state.avatar_dialog_scroll, offset);
    assert!(state.avatar_dialog_selected.is_none() && state.pending_accounts_avatar_sync.is_none());
}

fn media_seek_test_fixture(m3: bool, playing: bool) -> (ShellGuiState, LiveMediaNetSnapshot) {
    let mut state = ShellGuiState::new();
    state.settings.config.shell.animation.enabled = false;
    if m3 {
        let shell = &mut state.settings.config.shell;
        shell.corner_radius_scale = 1.45;
        shell.card_borders = false;
        shell.button_borders = false;
        shell.popup_borders = false;
        shell.panel.borders = false;
    }
    state.motion.enable_live(1.0);
    state.motion.sync_config(false, 1.0, true);
    let snapshot = LiveMediaNetSnapshot {
        media_title: "Quiet Morning".into(),
        media_artist: "Fixture Quartet".into(),
        media_player: "Fixture Player".into(),
        media_players: vec!["Fixture Player".into()],
        media_track_id: Some("/org/mpris/MediaPlayer2/Track/fixture_a".into()),
        media_playing: playing,
        media_position_us: 12_000_000,
        media_length_us: 180_000_000,
        ..Default::default()
    };
    state.apply_media_net_snapshot(snapshot.clone());
    state.open_panel_and_sync(PanelId::ControlCenter);
    state.control_center.active_tab = ControlCenterTab::Media;
    let _ = state.render_surface_specs(1920, 1080);
    (state, snapshot)
}

fn media_seek_test_point(state: &ShellGuiState, fraction: f32) -> Point {
    let seek = state
        .last_panel_hits
        .iter()
        .find(|hit| hit.id == "slider:media-seek")
        .expect("visible media seek slider")
        .rect;
    Point {
        x: seek.x + seek.width * fraction,
        y: seek.y + seek.height * 0.5,
    }
}

fn media_seek_rendered_times(state: &mut ShellGuiState) -> Vec<String> {
    let surfaces = state.render_surface_specs(1920, 1080);
    let paint = surfaces
        .iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .expect("media panel")
        .1
        .paint_scene
        .as_ref()
        .expect("paint scene");
    paint
        .ops
        .iter()
        .filter_map(|op| {
            if let kaze_render::PaintOp::Text { payload, .. } = op {
                let bytes = payload.text.as_bytes();
                if bytes.len() == 5
                    && bytes[2] == b':'
                    && bytes
                        .iter()
                        .enumerate()
                        .all(|(i, byte)| i == 2 || byte.is_ascii_digit())
                {
                    return Some(payload.text.clone());
                }
            }
            None
        })
        .collect()
}

#[test]
fn media_seek_drag_previews_pointer_without_stalling_authoritative_samples() {
    let surface = "kaze-panel";
    for (m3, playing) in [(false, false), (true, false), (true, true)] {
        let (mut state, snapshot) = media_seek_test_fixture(m3, playing);
        let start = media_seek_test_point(&state, 0.70);
        let position = media_seek_test_point(&state, 0.77);
        assert!(state.handle_input(
            surface,
            InputEvent::Press {
                position: start,
                button: 0x110
            }
        ));
        assert!(state.handle_input(surface, InputEvent::Move(position)));
        assert!(state.media_seek_drag_active());
        let target = state.media_position_us;
        assert!((120_000_000..150_000_000).contains(&target));
        let total_queued = state.pending_media_net.len();
        assert!(
            matches!(state.pending_media_net.last(), Some(LiveMediaNetCommand::MediaSetPositionUs(value)) if *value == target)
        );
        let before = media_seek_rendered_times(&mut state);
        assert!(before.contains(&format!(
            "{:02}:{:02}",
            target / 60_000_000,
            target / 1_000_000 % 60
        )));
        state.apply_media_net_snapshot(LiveMediaNetSnapshot {
            media_position_us: 13_000_000,
            ..snapshot.clone()
        });
        if playing {
            state.media_position_synced_at = Some(Instant::now() - Duration::from_secs(8));
        }
        assert_eq!(state.media_position_us, 13_000_000);
        assert_eq!(media_seek_rendered_times(&mut state), before);
        assert_eq!(state.pending_media_net.len(), total_queued);
        assert!(state.handle_input(
            surface,
            InputEvent::Release {
                position,
                button: 0x110
            }
        ));
        assert!(!state.media_seek_drag_active());
        assert!(state.media_seek_preview_us.is_none());
        state.apply_media_net_snapshot(LiveMediaNetSnapshot {
            media_position_us: target + 2_000_000,
            ..snapshot
        });
        assert_eq!(state.media_position_us, target + 2_000_000);
    }
}

#[test]
fn media_seek_drag_cannot_continue_on_new_track_or_player() {
    let surface = "kaze-panel";
    for change in ["track", "player", "unseekable"] {
        let (mut state, mut snapshot) = media_seek_test_fixture(false, false);
        let start = media_seek_test_point(&state, 0.70);
        let moved = media_seek_test_point(&state, 0.83);
        assert!(state.handle_input(
            surface,
            InputEvent::Press {
                position: start,
                button: 0x110
            }
        ));
        assert!(state.media_seek_drag_active());
        state.pending_media_net.clear();
        match change {
            "track" => {
                snapshot.media_track_id = Some("/org/mpris/MediaPlayer2/Track/fixture_b".into())
            }
            "player" => snapshot.media_player = "Different Fixture Player".into(),
            _ => snapshot.media_length_us = 0,
        }
        snapshot.media_position_us = 3_000_000;
        state.apply_media_net_snapshot(snapshot);
        let _ = state.render_surface_specs(1920, 1080);
        assert!(!state.media_seek_drag_active());
        assert!(state.media_seek_preview_us.is_none());
        let _ = state.handle_input(surface, InputEvent::Move(moved));
        let _ = state.handle_input(
            surface,
            InputEvent::Release {
                position: moved,
                button: 0x110,
            },
        );
        assert_eq!(state.media_position_us, 3_000_000);
        assert!(state.pending_media_net.is_empty());
    }
}

#[test]
fn media_seek_drag_without_track_id_and_touch_cancel() {
    let surface = "kaze-panel";
    let touch = Some(InputMeta::Touch);
    let (mut state, mut snapshot) = media_seek_test_fixture(true, false);
    snapshot.media_track_id = None;
    state.apply_media_net_snapshot(snapshot.clone());
    let _ = state.render_surface_specs(1920, 1080);
    let position = media_seek_test_point(&state, 0.70);
    assert!(state.handle_input_with_origin(
        surface,
        InputEvent::Press {
            position,
            button: 0x110
        },
        touch
    ));
    let preview = state.media_seek_preview_us;
    snapshot.media_position_us = 13_000_000;
    state.apply_media_net_snapshot(snapshot.clone());
    assert!(state.media_seek_drag_active() && preview.is_some());
    assert_eq!(state.media_seek_preview_us, preview);
    let total_queued = state.pending_media_net.len();
    let _ = state.handle_input_with_origin(surface, InputEvent::TouchCancel, touch);
    assert!(state.panel_slider.is_none());
    assert!(state.media_seek_preview_us.is_none());
    assert!(media_seek_rendered_times(&mut state)
        .iter()
        .any(|time| time == "00:13"));
    assert_eq!(state.pending_media_net.len(), total_queued);

    let position = media_seek_test_point(&state, 0.70);
    assert!(state.handle_input_with_origin(
        surface,
        InputEvent::Press {
            position,
            button: 0x110
        },
        touch
    ));
    snapshot.media_title = "New Unknown-ID Track".into();
    state.apply_media_net_snapshot(snapshot);
    assert!(!state.media_seek_drag_active());
    assert!(state.media_seek_preview_us.is_none());
}

fn annotate_gesture_test_state() -> ShellGuiState {
    let mut state = make_test_annotation_state(1920, 1080);
    state.settings.config.shell.animation.enabled = false;
    state.motion.sync_config(false, 1.0, true);
    let _ = state.render_surface_specs(1920, 1080);
    state
}

fn annotate_gesture_press(state: &mut ShellGuiState, position: Point, touch: bool) {
    let surface = "kaze-panel";
    let meta = touch.then_some(InputMeta::Touch);
    if touch {
        let _ = state.handle_input_with_origin(surface, InputEvent::Move(position), meta);
    }
    assert!(state.handle_input_with_origin(
        surface,
        InputEvent::Press {
            position,
            button: 0x110
        },
        meta,
    ));
}

fn annotate_gesture_release(state: &mut ShellGuiState, position: Point, touch: bool) {
    let surface = "kaze-panel";
    let meta = touch.then_some(InputMeta::Touch);
    assert!(state.handle_input_with_origin(
        surface,
        InputEvent::Release {
            position,
            button: 0x110
        },
        meta,
    ));
    if touch {
        let _ = state.handle_input_with_origin(surface, InputEvent::Leave, meta);
    }
}

fn annotate_gesture_contents(
    state: &ShellGuiState,
) -> &[kaze_capture::annotation_document::Annotation] {
    state
        .annotation_overlay
        .as_ref()
        .expect("annotation overlay")
        .document
        .annotations()
}

#[test]
fn annotation_touch_cancel_discards_the_draft_not_committed_marks() {
    let surface = "kaze-panel";
    let touch = Some(InputMeta::Touch);
    let mut state = annotate_gesture_test_state();
    assert!(state.handle_input(surface, panel_key("2", false)));
    let anchor = Point { x: 230.0, y: 350.0 };
    let end = Point { x: 550.0, y: 450.0 };
    annotate_gesture_press(&mut state, anchor, false);
    assert!(state.handle_input(surface, InputEvent::Move(end)));
    annotate_gesture_release(&mut state, end, false);
    let committed = annotate_gesture_contents(&state).to_vec();
    assert_eq!(committed.len(), 1);

    let touch_start = Point { x: 810.0, y: 410.0 };
    let touch_end = Point {
        x: 1180.0,
        y: 605.0,
    };
    annotate_gesture_press(&mut state, touch_start, true);
    assert!(state.handle_input_with_origin(surface, InputEvent::Move(touch_end), touch));
    assert_eq!(annotate_gesture_contents(&state).len(), 2);
    assert!(state.handle_input_with_origin(surface, InputEvent::TouchCancel, touch));
    assert_eq!(annotate_gesture_contents(&state), committed);
    assert!(!state
        .annotation_overlay
        .as_ref()
        .expect("overlay")
        .has_active_gesture());
    let _ = state.handle_input(
        surface,
        InputEvent::Move(Point {
            x: 1230.0,
            y: 640.0,
        }),
    );
    assert_eq!(annotate_gesture_contents(&state), committed);

    annotate_gesture_press(&mut state, touch_start, true);
    assert!(state.handle_input_with_origin(surface, InputEvent::Move(touch_end), touch));
    annotate_gesture_release(&mut state, touch_end, true);
    assert_eq!(annotate_gesture_contents(&state).len(), 2);
    let document = &mut state.annotation_overlay.as_mut().expect("overlay").document;
    assert!(document.undo());
    assert_eq!(document.annotations(), committed);
    assert!(document.undo());
    assert!(document.annotations().is_empty());
}

#[test]
fn annotation_touch_cancel_restores_a_tentatively_erased_mark() {
    let surface = "kaze-panel";
    let touch = Some(InputMeta::Touch);
    let mut state = annotate_gesture_test_state();
    assert!(state.handle_input(surface, panel_key("5", false)));
    let start = Point { x: 260.0, y: 380.0 };
    let end = Point { x: 560.0, y: 380.0 };
    annotate_gesture_press(&mut state, start, false);
    assert!(state.handle_input(surface, InputEvent::Move(end)));
    annotate_gesture_release(&mut state, end, false);
    let committed = annotate_gesture_contents(&state).to_vec();
    assert_eq!(committed.len(), 1);
    assert!(state.handle_input(surface, panel_key("9", false)));
    annotate_gesture_press(&mut state, Point { x: 380.0, y: 380.0 }, true);
    assert!(annotate_gesture_contents(&state).is_empty());
    assert!(state.handle_input_with_origin(surface, InputEvent::TouchCancel, touch));
    assert_eq!(annotate_gesture_contents(&state), committed);
    let document = &mut state.annotation_overlay.as_mut().expect("overlay").document;
    assert!(document.undo());
    assert!(document.annotations().is_empty());
    assert!(document.redo());
    assert_eq!(document.annotations(), committed);
}

#[test]
fn annotation_unrelated_touch_cancel_preserves_mouse_draw_and_released_text() {
    let surface = "kaze-panel";
    let touch = Some(InputMeta::Touch);
    let mut state = annotate_gesture_test_state();
    let start = Point { x: 410.0, y: 280.0 };
    let end = Point { x: 620.0, y: 400.0 };
    let swatch = |s: &ShellGuiState| {
        center_point(
            s.last_panel_hits
                .iter()
                .find(|h| h.id == "annotate:color:1")
                .expect("color button")
                .rect,
        )
    };
    assert!(state.handle_input(surface, panel_key("2", false)));
    annotate_gesture_press(&mut state, start, false);
    assert!(state.handle_input(surface, InputEvent::Move(end)));
    let control = swatch(&state);
    annotate_gesture_press(&mut state, control, true);
    let mouse_draft = annotate_gesture_contents(&state).to_vec();
    let _ = state.handle_input_with_origin(surface, InputEvent::TouchCancel, touch);
    assert!(state
        .annotation_overlay
        .as_ref()
        .expect("overlay")
        .has_active_gesture());
    assert_eq!(annotate_gesture_contents(&state), mouse_draft);
    annotate_gesture_release(&mut state, end, false);

    assert!(state.handle_input(surface, panel_key("7", false)));
    annotate_gesture_press(&mut state, start, true);
    annotate_gesture_release(&mut state, start, true);
    assert!(state.handle_input(
        surface,
        InputEvent::TextInput(TextEvent::Commit("Fixture note".into()))
    ));
    let text = annotate_gesture_contents(&state).to_vec();
    assert_eq!(text.last().expect("text draft").text, "Fixture note");
    let control = swatch(&state);
    annotate_gesture_press(&mut state, control, true);
    let _ = state.handle_input_with_origin(surface, InputEvent::TouchCancel, touch);
    assert!(state
        .annotation_overlay
        .as_ref()
        .expect("overlay")
        .is_editing_text());
    assert_eq!(annotate_gesture_contents(&state), text);
    assert!(state.handle_input(surface, panel_key("Return", false)));
    assert!(!state
        .annotation_overlay
        .as_ref()
        .expect("overlay")
        .has_active_gesture());
    assert_eq!(annotate_gesture_contents(&state), text);
}

fn vm_toolbar_fixture(m3: bool, family: &str) -> ShellGuiState {
    let mut state = ShellGuiState::new();
    state.motion.enable_live(1.0);
    state.motion.sync_config(false, 1.0, true);
    state.click_on_release = true;
    state.settings.config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
    state.settings.config.shell.button_borders = false;
    state.settings.config.shell.card_borders = false;
    state.settings.config.shell.popup_borders = false;
    state.settings.config.shell.font_family = family.into();
    state.open_panel_and_sync(PanelId::Custom("settings".into()));
    state.settings_page = Some((state.settings.active_tab(), parity_session::SETTINGS_VM_TAB));
    assert!(state.vm_settings_visible());
    state.vm_hub_items = (1..=12)
        .map(|i| crate::live_features::VmLauncherEntry {
            name: format!("fixture-vm-{i}"),
            distro: "alpine".into(),
            state: "stopped".into(),
            ..Default::default()
        })
        .collect();
    state
}

fn vm_toolbar_drawn_tabs(state: &mut ShellGuiState) -> [(Rect, String); 2] {
    let frames = state.render_surface_specs(1920, 1080);
    let (_, scene) = frames
        .iter()
        .find(|(s, _)| s.id == "kaze-panel")
        .expect("rendered Settings surface");
    let ops = &scene
        .paint_scene
        .as_ref()
        .expect("retained Settings paint scene")
        .ops;
    ["vm-tab:instances", "vm-tab:create"].map(|id| {
        let hit = state
            .last_panel_hits
            .iter()
            .filter(|hit| hit.id == id)
            .min_by(|a, b| a.rect.y.total_cmp(&b.rect.y))
            .expect("rendered VM toolbar tab");
        let r = hit.rect;
        assert_eq!(
            state.panel_hit(center_point(r)).map(|h| h.id.as_str()),
            Some(id)
        );
        let mut labels = ops.iter().filter_map(|op| match op {
            kaze_render::PaintOp::Text { rect, payload, .. }
                if (r.y - rect.y).abs() < 0.01
                    && rect.x >= r.x
                    && rect.x + rect.width <= r.x + r.width + 0.01 =>
            {
                Some(payload.text.clone())
            }
            _ => None,
        });
        let text = labels.next().expect("visible tab label");
        assert!(labels.next().is_none());
        (r, text)
    })
}

#[test]
fn vm_toolbar_titles_remain_readable_across_supported_text_scales() {
    for m3 in [false, true] {
        for family in ["", "DejaVu Sans Mono"] {
            for width in [640, 768, 1080] {
                let mut state = vm_toolbar_fixture(m3, family);
                state.settings_window_size = Some((width, 720));
                for font_scale in [1.0, 1.25, 1.6, 2.0, 2.5] {
                    state.settings.config.accessibility.font_scale = font_scale;
                    state.vm_hub_tab = extras::VmHubTab::Instances;
                    let labels = vm_toolbar_drawn_tabs(&mut state);
                    let ctx = format!(
                        "m3={m3}, family={family:?}, width={width}, font scale={font_scale}"
                    );
                    assert!(
                        matches!(labels[0].1.as_str(), "Instances (12)" | "Instances" | "VMs"),
                        "{ctx}: {}",
                        labels[0].1
                    );
                    assert!(
                        matches!(
                            labels[1].1.as_str(),
                            "Quick Create (5)" | "Create (5)" | "Quick Create" | "Create"
                        ),
                        "{ctx}: {}",
                        labels[1].1
                    );
                    if family.is_empty() && font_scale == 1.0 {
                        assert_eq!(labels[0].1, "Instances (12)", "{ctx}");
                        assert_eq!(labels[1].1, "Quick Create (5)", "{ctx}");
                    }
                    state.vm_hub_tab = extras::VmHubTab::Create;
                    assert_eq!(vm_toolbar_drawn_tabs(&mut state), labels, "{ctx}");
                }
            }
        }
    }
}

#[test]
fn vm_toolbar_compact_create_keeps_the_same_press_and_release_target() {
    for m3 in [false, true] {
        let mut state = vm_toolbar_fixture(m3, "");
        state.settings_window_size = Some((640, 480));
        state.settings.config.accessibility.font_scale = 2.5;
        let labels = vm_toolbar_drawn_tabs(&mut state);
        let position = center_point(labels[1].0);
        let button = 0x110;
        assert!(state.handle_input("kaze-panel", InputEvent::Press { position, button }));
        assert_eq!(state.vm_hub_tab, extras::VmHubTab::Instances);
        assert!(state.handle_input("kaze-panel", InputEvent::Release { position, button }));
        assert_eq!(state.vm_hub_tab, extras::VmHubTab::Create);
        assert_eq!(vm_toolbar_drawn_tabs(&mut state), labels);
        assert_eq!(state.vm_hub_items.len(), 12);
        assert!(
            state.ime_state().0,
            "Quick Create keeps its normal name-entry route"
        );
    }
}

fn avatar_filter_hit_ids(state: &ShellGuiState) -> Vec<&str> {
    state
        .last_panel_hits
        .iter()
        .filter_map(|hit| hit.id.starts_with("file:").then_some(hit.id.as_str()))
        .collect()
}

fn avatar_filter_commit(state: &mut ShellGuiState, text: &str) -> bool {
    state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(TextEvent::Commit(text.into())),
    )
}

#[test]
fn avatar_filter_search_edits_live_results_and_keeps_the_original_file_ids() {
    for m3 in [false, true] {
        for grid in [false, true] {
            let (mut state, _folder) = avatar_scroll_fixture(45, grid, m3);
            state.settings.config.shell.button_borders = !m3;
            state.settings.config.shell.card_borders = !m3;
            state.settings.config.shell.popup_borders = !m3;
            let initial_path = state.settings.config.shell.avatar_path.clone();
            let specs = state.render_surface_specs(1920, 1080);
            let (spec, _) = specs
                .iter()
                .find(|(spec, _)| spec.id == "kaze-panel")
                .expect("Avatar's real popup surface");
            assert_ne!(spec.keyboard_mode, KeyboardMode::None);
            assert!(!state.ime_state().0);
            let old_row = center_point(avatar_scroll_hit(&state, "file:1"));
            assert!(state.handle_input(
                "kaze-panel",
                InputEvent::Scroll {
                    position: old_row,
                    dx: 0.0,
                    dy: 1.0
                }
            ));
            assert!(state.avatar_dialog_scroll > 0.0);

            let _ = state.render_surface_specs(1920, 1080);
            let stale_rect = state
                .last_panel_hits
                .iter()
                .find(|hit| hit.id.starts_with("file:"))
                .expect("a visible result before filtering")
                .rect;
            let stale_point = center_point(stale_rect);
            avatar_scroll_click(&mut state, stale_point);
            assert!(state.avatar_dialog_selected.is_some());

            let search = avatar_scroll_hit(&state, "search");
            avatar_scroll_click(&mut state, center_point(search));
            assert_eq!(
                state.ime_state(),
                (
                    true,
                    false,
                    Some((
                        search.x as i32,
                        search.y as i32,
                        search.width as i32,
                        search.height as i32
                    ))
                )
            );
            assert!(state.handle_input(
                "kaze-panel",
                InputEvent::Press {
                    position: stale_point,
                    button: 0x110,
                }
            ));
            assert!(state.pressed_target.is_some());
            assert!(avatar_filter_commit(&mut state, "AVATAR 29"));
            assert!(state.pressed_target.is_none());
            assert!(
                avatar_filter_hit_ids(&state).is_empty(),
                "old hits must not survive a filter edit"
            );
            let _ = state.handle_input(
                "kaze-panel",
                InputEvent::Release {
                    position: stale_point,
                    button: 0x110,
                },
            );
            assert!(state.avatar_dialog_selected.is_none());
            assert_eq!(state.avatar_dialog_scroll, 0.0);
            assert_eq!(state.ime_surrounding(), Some(("AVATAR 29", 9, 9)));

            let _ = state.render_surface_specs(1920, 1080);
            let target = state
                .avatar_file_dialog
                .as_ref()
                .expect("picker still open")
                .entries
                .iter()
                .position(|name| name == "Avatar 29.png")
                .expect("unfiltered slot");
            let matching_id = format!("file:{target}");
            assert_eq!(avatar_filter_hit_ids(&state), [matching_id.as_str()]);
            let result = center_point(avatar_scroll_hit(&state, &matching_id));
            avatar_scroll_click(&mut state, result);
            assert_eq!(state.avatar_dialog_selected, Some(target));
            assert!(!state.ime_state().0, "clicking a result exits text edit");
            assert!(!avatar_filter_commit(&mut state, "ignored"));
            assert_eq!(state.settings.config.shell.avatar_path, initial_path);
            assert!(state.pending_accounts_avatar_sync.is_none());
        }
    }
}

#[test]
fn avatar_filter_overflow_click_keeps_home_and_arrow_right_visible() {
    let (mut state, _fixture) = avatar_scroll_fixture(2, false, false);
    let text = "Start of search ".to_owned() + &"overflow ".repeat(20) + "end";
    state.avatar_dialog_filter.set_value(&text);
    let paint_x = |state: &mut ShellGuiState| {
        state
            .render_surfaces(1920, 1080, false, None)
            .into_iter()
            .find(|(spec, _)| spec.id == "kaze-panel")
            .and_then(|(_, scene)| scene.paint_scene)
            .expect("avatar picker paint")
            .ops
            .iter()
            .find_map(|op| match op {
                kaze_render::PaintOp::Text {
                    rect,
                    payload,
                    transform,
                } if payload.text == text => Some(transform.transform_point(rect.x, rect.y).0),
                _ => None,
            })
            .expect("search text x")
    };
    let start = paint_x(&mut state);
    assert!(state.handle_input("kaze-panel", panel_key("f", true)));
    assert!(state.handle_input("kaze-panel", panel_key("End", false)));
    assert!(paint_x(&mut state) < start - 100.0);
    let clear = wizard_hit(&state, "search/clear");
    avatar_scroll_click(
        &mut state,
        Point {
            x: clear.x - 10.0,
            y: center_point(clear).y,
        },
    );
    assert!(state.avatar_dialog_filter.cursor() > text.len() * 3 / 4);
    assert!(state.handle_input("kaze-panel", panel_key("Home", false)));
    assert!(state.handle_input("kaze-panel", panel_key("ArrowRight", false)));
    assert_eq!(state.avatar_dialog_filter.cursor(), 1);
    assert!((paint_x(&mut state) - start).abs() < 0.05);

    let clear = center_point(wizard_hit(&state, "search/clear"));
    avatar_scroll_click(&mut state, clear);
    assert!(state.avatar_dialog_filter.value().is_empty());
    assert!(state.avatar_dialog_filter.focused());
    state.render_surfaces(1920, 1080, false, None);
    assert_eq!(avatar_filter_hit_ids(&state).len(), 2);
}

#[test]
fn avatar_filter_search_supports_ime_caret_and_reopen_without_applying() {
    let (mut state, folder) = avatar_scroll_fixture(12, false, true);
    for name in ["Cafe sample.png", "Caf\u{e9} sample.png"] {
        fs::write(folder.path().join(name), b"synthetic file").expect("fake unicode image");
    }
    let album = folder.path().join("Studio");
    fs::create_dir(&album).expect("synthetic subfolder");
    fs::write(album.join("portrait.png"), b"fixture").expect("synthetic image in subfolder");
    let keep_avatar = state.settings.config.shell.avatar_path.clone();
    assert!(state.handle_input("kaze-panel", panel_key("Escape", false)));
    let _ = state.render_surface_specs(1920, 1080);
    let button = center_point(avatar_scroll_hit(&state, "avatar"));
    avatar_scroll_click(&mut state, button);
    let _ = state.render_surface_specs(1920, 1080);

    assert!(state.handle_input("kaze-panel", panel_key("f", true)));
    assert!(state.ime_state().0);
    assert!(avatar_filter_commit(&mut state, "Caf"));
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(TextEvent::PreeditRange {
            text: "\u{e9}".into(),
            cursor_begin: 0,
            cursor_end: 2,
        })
    ));
    let _ = state.render_surface_specs(1920, 1080);
    assert_eq!(state.ime_surrounding(), Some(("Caf", 3, 3)));
    assert_eq!(avatar_filter_hit_ids(&state).len(), 2);
    assert!(avatar_filter_commit(&mut state, "\u{e9}"));
    let _ = state.render_surface_specs(1920, 1080);
    assert_eq!(state.ime_surrounding(), Some(("Caf\u{e9}", 5, 5)));
    assert_eq!(avatar_filter_hit_ids(&state).len(), 1);

    let search = avatar_scroll_hit(&state, "search");
    avatar_scroll_click(
        &mut state,
        Point {
            x: search.x + 2.0,
            y: center_point(search).y,
        },
    );
    assert_eq!(state.ime_surrounding(), Some(("Caf\u{e9}", 0, 0)));
    assert!(avatar_filter_commit(&mut state, "Z"));
    let frames = state.render_surface_specs(1920, 1080);
    assert!(avatar_filter_hit_ids(&state).is_empty());
    let (_, scene) = frames
        .iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .expect("filtered dialog");
    assert!(scene.paint_scene.as_ref().expect("retained dialog scene").ops.iter().any(
        |op| matches!(op, kaze_render::PaintOp::Text {payload, ..} if payload.text == "No matching files")
    ));
    assert!(state.handle_input("kaze-panel", panel_key("BackSpace", false)));
    assert_eq!(state.ime_surrounding(), Some(("Caf\u{e9}", 0, 0)));
    assert!(state.handle_input("kaze-panel", panel_key("u", true)));
    assert_eq!(state.ime_surrounding(), Some(("", 0, 0)));
    let _ = state.render_surface_specs(1920, 1080);
    assert!(avatar_filter_hit_ids(&state).len() > 1);

    assert!(avatar_filter_commit(&mut state, "Avatar 0"));
    assert!(state.handle_input("kaze-panel", panel_key("Escape", false)));
    assert_eq!(state.panel_manager.active(), Some(&PanelId::ControlCenter));
    assert!(!state.ime_state().0);
    let _ = state.render_surface_specs(1920, 1080);
    let button = center_point(avatar_scroll_hit(&state, "avatar"));
    avatar_scroll_click(&mut state, button);
    let _ = state.render_surface_specs(1920, 1080);
    assert!(!state.ime_state().0);
    assert!(avatar_filter_hit_ids(&state).len() > 1);
    assert!(state.avatar_dialog_selected.is_none());
    let search = center_point(avatar_scroll_hit(&state, "search"));
    avatar_scroll_click(&mut state, search);
    assert_eq!(state.ime_surrounding(), Some(("", 0, 0)));
    assert!(avatar_filter_commit(&mut state, "Studio"));
    let _ = state.render_surface_specs(1920, 1080);
    let matching = avatar_filter_hit_ids(&state);
    assert_eq!(matching.len(), 1);
    let album_rect = avatar_scroll_hit(&state, matching[0]);
    avatar_scroll_click(&mut state, center_point(album_rect));
    assert!(avatar_filter_hit_ids(&state).is_empty());
    let _ = state.render_surface_specs(1920, 1080);
    assert_eq!(avatar_filter_hit_ids(&state), ["file:0"]);
    assert!(state
        .avatar_file_dialog
        .as_ref()
        .expect("open fixture album")
        .directory
        .ends_with("/Studio"));
    let parent = center_point(avatar_scroll_hit(&state, "parent"));
    avatar_scroll_click(&mut state, parent);
    let _ = state.render_surface_specs(1920, 1080);
    assert!(avatar_filter_hit_ids(&state).len() > 1);
    assert_eq!(state.settings.config.shell.avatar_path, keep_avatar);
    assert!(state.pending_accounts_avatar_sync.is_none());
}

fn timer_text_fixture(m3: bool) -> ShellGuiState {
    let mut state = ShellGuiState::new();
    state.settings.config = Default::default();
    state.settings.config.shell.panel.shadow = m3;
    state.motion.enable_live(1.0);
    state.motion.sync_config(false, 1.0, true);
    state.settings.config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
    state.settings.config.shell.button_borders = !m3;
    state.settings.config.shell.card_borders = !m3;
    state.settings.config.shell.popup_borders = !m3;
    state.click_on_release = true;
    state.cc_timer_dnd = false;
    state.open_panel_and_sync(PanelId::ControlCenter);
    state
}

fn timer_text_frame(state: &mut ShellGuiState) -> Scene {
    state.mark_panel_dirty();
    state
        .render_surfaces(1920, 1080, false, None)
        .into_iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .expect("Control Center surface")
        .1
}

fn timer_pill_caption(scene: &Scene, target: Rect) -> Option<&str> {
    scene.paint_scene.as_ref()?.ops.iter().find_map(|op| {
        if let kaze_render::PaintOp::Text {
            rect,
            payload,
            transform,
        } = op
        {
            let (left, top) = transform.transform_point(rect.x, rect.y);
            let (right, _) = transform.transform_point(rect.x + rect.width, rect.y);
            if (top - target.y).abs() < 0.01
                && left >= target.x - 0.01
                && right <= target.x + target.width + 0.01
            {
                return Some(payload.text.as_str());
            }
        }
        None
    })
}

#[test]
fn focus_timer_numeric_buttons_keep_the_full_caption_in_their_hit_box() {
    use kaze_config::config_types::ControlCenterSidebarMode;
    let mut counts = [0; 2];
    for m3 in [false, true] {
        let mut state = timer_text_fixture(m3);
        for width in [600, 720] {
            for sidebar in [
                ControlCenterSidebarMode::Full,
                ControlCenterSidebarMode::None,
            ] {
                for font_scale in [1.0, 1.25, 1.6, 2.0, 2.5] {
                    state.settings.config.control_center.width = width;
                    state.settings.config.control_center.sidebar_mode = sidebar;
                    state.settings.config.accessibility.font_scale = font_scale;
                    state.focus_timer = FocusTimerState::Idle;
                    let idle = state
                        .render_parity_panel(&PanelId::ControlCenter, 1920, 1080)
                        .expect("Control Center idle layout");
                    for hit in idle
                        .hits
                        .iter()
                        .filter(|h| h.id.starts_with("timer-preset:"))
                    {
                        let minutes = hit.id.trim_start_matches("timer-preset:");
                        let expected = format!("{minutes}m");
                        assert_eq!(
                            timer_pill_caption(&idle.scene, hit.rect),
                            Some(expected.as_str()),
                            "m3={m3} width={width} sidebar={sidebar:?} font={font_scale}"
                        );
                        assert_eq!(
                            idle.hits
                                .iter()
                                .rev()
                                .find(|h| h.rect.contains(center_point(hit.rect)))
                                .map(|h| h.id.as_str()),
                            Some(hit.id.as_str())
                        );
                        counts[0] += 1;
                    }
                    state.focus_timer = FocusTimerState::Paused {
                        remaining: Duration::from_secs(139),
                        total_secs: 300,
                        label: "Synthetic focus".into(),
                        dnd_restore_off: false,
                    };
                    let paused = state
                        .render_parity_panel(&PanelId::ControlCenter, 1920, 1080)
                        .expect("Control Center paused layout");
                    if let Some(hit) = paused.hits.iter().find(|h| h.id == "timer-add:5") {
                        assert_eq!(timer_pill_caption(&paused.scene, hit.rect), Some("+5m"));
                        assert_eq!(
                            paused
                                .hits
                                .iter()
                                .rev()
                                .find(|h| h.rect.contains(center_point(hit.rect)))
                                .map(|h| h.id.as_str()),
                            Some("timer-add:5")
                        );
                        counts[1] += 1;
                    }
                }
            }
        }
    }
    println!(
        "READABLE TIMER TARGETS idle={} extend={}",
        counts[0], counts[1]
    );
    assert!(
        counts[0] >= 40 && counts[1] >= 15,
        "insufficient timer coverage: {counts:?}"
    );
}

#[test]
fn focus_timer_countdown_keeps_the_digits_before_decorative_text() {
    for m3 in [false, true] {
        let mut state = timer_text_fixture(m3);
        state.settings.config.control_center.width = 600;
        state.settings.config.control_center.sidebar_mode =
            kaze_config::config_types::ControlCenterSidebarMode::Full;
        for font_scale in [1.0, 2.0, 2.5] {
            state.settings.config.accessibility.font_scale = font_scale;
            let mut last_actions = None;
            for remaining in [139u64, 138, 133] {
                state.focus_timer = FocusTimerState::Paused {
                    remaining: Duration::from_secs(remaining),
                    total_secs: 300,
                    label: "Synthetic focus".into(),
                    dnd_restore_off: false,
                };
                let scene = timer_text_frame(&mut state);
                let find = |id| {
                    state
                        .last_panel_hits
                        .iter()
                        .find(|h| h.id == id)
                        .map(|h| h.rect)
                };
                let stop = find("timer-stop").expect("stop stays reachable");
                let toggle = find("timer-toggle").expect("resume stays reachable");
                let actions = (stop, toggle, find("timer-add:5"));
                if let Some(old) = last_actions {
                    assert_eq!(old, actions, "a seconds tick must not move timer actions");
                }
                last_actions = Some(actions);
                let prefix = format!("02:{:02}", remaining % 60);
                let display = scene
                    .paint_scene
                    .as_ref()
                    .expect("timer text scene")
                    .ops
                    .iter()
                    .find_map(|op| {
                        if let kaze_render::PaintOp::Text {
                            rect,
                            payload,
                            transform,
                        } = op
                        {
                            let (_, top) = transform.transform_point(rect.x, rect.y);
                            if (top - stop.y).abs() < 0.01 && payload.text.starts_with("02:") {
                                return Some(payload.text.as_str());
                            }
                        }
                        None
                    });
                assert!(
                    display.is_some_and(|text| text.starts_with(&prefix)),
                    "m3={m3} font={font_scale}: {display:?} does not start with {prefix}"
                );
                if font_scale == 1.0 {
                    assert!(display.is_some_and(|text| text.ends_with("Paused")));
                }
            }
        }
    }
}

#[test]
fn focus_timer_repainted_numeric_controls_do_not_change_their_actions() {
    let mut state = timer_text_fixture(false);
    state.settings.config.control_center.width = 600;
    let idle = timer_text_frame(&mut state);
    let named = |s: &ShellGuiState, id| {
        s.last_panel_hits
            .iter()
            .find(|h| h.id == id)
            .expect("timer target")
            .rect
    };
    let preset = named(&state, "timer-preset:15");
    assert_eq!(timer_pill_caption(&idle, preset), Some("15m"));
    avatar_scroll_click(&mut state, center_point(preset));
    assert_eq!(state.timer_status_snapshot(Instant::now()).total_secs, 900);
    let running = timer_text_frame(&mut state);
    let add = named(&state, "timer-add:5");
    assert_eq!(timer_pill_caption(&running, add), Some("+5m"));
    avatar_scroll_click(&mut state, center_point(add));
    assert_eq!(state.timer_status_snapshot(Instant::now()).total_secs, 1200);
    assert!(!state.notifications.dnd);
}

fn dock_button_fixture(
    edge: kaze_config::config_types::DockEdge,
) -> (ShellGuiState, tempfile::TempDir) {
    let out = tempfile::tempdir().expect("isolated icon directory");
    let renderer = kaze_render::SoftwareRenderer::new(1.0);
    let mut s = ShellGuiState::new();
    s.motion.enable_live(1.0);
    s.motion.sync_config(false, 1.0, true);
    s.click_on_release = true;
    s.dock_visible = true;
    s.running_windows.clear();
    s.desktop_entries.clear();
    s.pinned_apps.clear();
    s.icon_paths.clear();
    for (index, rgba) in [
        [245, 80, 106, 255],
        [99, 204, 148, 255],
        [103, 154, 243, 255],
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("fixture-pin-{index}");
        let path = PathBuf::from(format!("/fixture/{name}.desktop"));
        let image = out.path().join(format!("pin-{index}.png"));
        let mut pixels = renderer
            .render(&Scene::new(24, 24), None)
            .expect("fixture icon");
        pixels.data_mut().copy_from_slice(&rgba.repeat(24 * 24));
        pixels.save_png(&image).expect("fixture icon file");
        s.icon_paths.insert(
            path.to_string_lossy().into_owned(),
            image.to_string_lossy().into_owned(),
        );
        s.pinned_apps.push(name.clone());
        s.desktop_entries.push(DesktopEntry {
            id: name.clone(),
            name,
            path,
            ..Default::default()
        });
    }
    let cfg = &mut s.settings.config.dock;
    cfg.enabled = true;
    cfg.auto_hide = false;
    cfg.smart_auto_hide = false;
    cfg.show_running = false;
    cfg.magnification = false;
    cfg.position = edge;
    cfg.pinned = s.pinned_apps.clone();
    (s, out)
}

fn dock_button_icon(s: &ShellGuiState, index: usize) -> Rect {
    let mut dock = s.build_dock_for_output(Some("__primary__"));
    dock.draw_list(&s.style)
        .commands
        .into_iter()
        .find_map(|cmd| {
            if let kaze_ui::DrawCommand::Image { rect, source } = cmd {
                source
                    .ends_with(&format!("pin-{index}.png"))
                    .then_some(rect)
            } else {
                None
            }
        })
        .expect("real dock icon")
}

fn dock_button_armed(s: &mut ShellGuiState, vertical: bool) -> Point {
    let start = center_point(dock_button_icon(s, 0));
    let mut end = center_point(dock_button_icon(s, 2));
    if vertical {
        end.y -= 8.0;
    } else {
        end.x -= 8.0;
    }
    assert!(s.handle_input(
        "kaze-dock",
        InputEvent::Press {
            position: start,
            button: 0x110
        }
    ));
    let press = s.dock_drag_press.as_mut().expect("held primary button");
    press.hold_deadline = Instant::now() - Duration::from_millis(1);
    assert!(press.active.is_none());
    assert!(s.handle_input("kaze-dock", InputEvent::Move(end)));
    assert_eq!(
        s.dock_drag_press
            .as_ref()
            .and_then(|d| d.active.as_ref())
            .map(|d| d.target_index),
        Some(2)
    );
    end
}

fn dock_pending_pin_writes(s: &ShellGuiState) -> usize {
    s.pending_settings_patches
        .iter()
        .filter(|p| p.path == "dock.pinned")
        .count()
}

#[test]
fn dock_only_primary_release_finishes_the_pinned_drag() {
    use kaze_config::config_types::DockEdge;
    for (edge, vertical) in [(DockEdge::Bottom, false), (DockEdge::Left, true)] {
        for other in [0x111, 0x112] {
            let (mut s, _dir) = dock_button_fixture(edge);
            let original = s.pinned_apps.clone();
            let position = dock_button_armed(&mut s, vertical);
            assert_eq!(
                s.pressed_target.as_ref().map(|target| target.button),
                Some(0x110)
            );
            let _ = s.handle_input(
                "kaze-dock",
                InputEvent::Press {
                    position,
                    button: other,
                },
            );
            let _ = s.handle_input(
                "kaze-dock",
                InputEvent::Release {
                    position,
                    button: other,
                },
            );
            assert_eq!(
                s.pinned_apps, original,
                "secondary release must not persist a reorder"
            );
            assert_eq!(s.settings.config.dock.pinned, original);
            assert_eq!(dock_pending_pin_writes(&s), 0);
            assert_eq!(
                s.pressed_target.as_ref().map(|target| target.button),
                Some(0x110)
            );
            assert_eq!(
                s.dock_drag_press
                    .as_ref()
                    .and_then(|d| d.active.as_ref())
                    .map(|d| d.target_index),
                Some(2)
            );
            assert!(s.active_tray_menu.is_none() && s.pending_close_window.is_none());

            assert!(s.handle_input(
                "kaze-dock",
                InputEvent::Release {
                    position,
                    button: 0x110
                }
            ));
            assert_eq!(
                s.pinned_apps,
                [
                    original[1].clone(),
                    original[2].clone(),
                    original[0].clone()
                ]
            );
            assert_eq!(dock_pending_pin_writes(&s), 1);
            assert!(s.dock_drag_press.is_none() && s.pressed_target.is_none());
            assert!(s.pending_focus_window.is_none());
        }
    }
}

#[test]
fn dock_primary_tap_and_secondary_context_menu_work_without_drag() {
    use kaze_config::config_types::DockEdge;
    let (mut s, _dir) = dock_button_fixture(DockEdge::Bottom);
    s.running_windows = vec![LiveWindow {
        id: "local-synthetic-window".into(),
        title: "fixture-pin-0".into(),
        app_id: "fixture-pin-0".into(),
        workspace: "1".into(),
        focused: false,
        urgent: false,
    }];
    let position = center_point(dock_button_icon(&s, 0));
    assert!(s.handle_input(
        "kaze-dock",
        InputEvent::Press {
            position,
            button: 0x110
        }
    ));
    assert!(s.handle_input(
        "kaze-dock",
        InputEvent::Release {
            position,
            button: 0x110
        }
    ));
    assert_eq!(
        s.pending_focus_window.as_deref(),
        Some("local-synthetic-window")
    );
    assert!(s.dock_drag_press.is_none());
    assert_eq!(dock_pending_pin_writes(&s), 0);

    assert!(s.handle_input(
        "kaze-dock",
        InputEvent::Press {
            position,
            button: 0x111
        }
    ));
    assert!(s.handle_input(
        "kaze-dock",
        InputEvent::Release {
            position,
            button: 0x111
        }
    ));
    assert!(s.active_tray_menu.as_ref().is_some_and(|m| m.from_dock));
    assert_eq!(dock_pending_pin_writes(&s), 0);
}

#[test]
fn dock_touch_cancel_discards_drag_preview_without_queueing_a_reorder() {
    let (mut s, _dir) = dock_button_fixture(kaze_config::config_types::DockEdge::Bottom);
    let original = s.pinned_apps.clone();
    let start = center_point(dock_button_icon(&s, 0));
    let target = center_point(dock_button_icon(&s, 2));
    let origin = Some(InputMeta::Touch);
    assert!(s.handle_input_with_origin(
        "kaze-dock",
        InputEvent::Press {
            position: start,
            button: 0x110
        },
        origin
    ));
    s.dock_drag_press
        .as_mut()
        .expect("touch long-press")
        .hold_deadline = Instant::now() - Duration::from_millis(1);
    assert!(s.handle_input_with_origin("kaze-dock", InputEvent::Move(target), origin));
    assert!(s
        .dock_drag_press
        .as_ref()
        .is_some_and(|d| d.active.is_some()));
    assert!(s.handle_input_with_origin("kaze-dock", InputEvent::TouchCancel, origin));
    assert_eq!(s.pinned_apps, original);
    assert_eq!(dock_pending_pin_writes(&s), 0);
    assert!(s.dock_drag_press.is_none() && s.pressed_target.is_none());
    assert!(s.pending_focus_window.is_none());
}

fn toast_pose_fixture(position: &str, m3: bool) -> ShellGuiState {
    let mut s = ShellGuiState::new();
    s.motion.enable_live(1.0);
    s.motion.sync_config(true, 1.0, false);
    s.motion.set_gpu_transitions(false);
    s.settings.config.notification.position = position.into();
    s.settings.config.notification.follow_focused_output = false;
    s.settings.config.notification.show_progress_bar = false;
    s.settings.config.notification.group_by_app = false;
    s.settings.config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
    s.settings.config.shell.card_borders = !m3;
    s.settings.config.shell.button_borders = !m3;
    s.settings.config.shell.popup_borders = !m3;
    s.push_transient_notification(
        9741,
        "Fixture".into(),
        "Example toast".into(),
        "Synthetic notification for the close control".into(),
        Duration::from_secs(60),
    );
    s
}

fn toast_pose_frame(s: &mut ShellGuiState) -> (SurfaceSpec, Scene) {
    s.render_surface_specs(1920, 1080)
        .into_iter()
        .find(|(sp, _)| sp.id == "kaze-toast")
        .expect("actual toast surface")
}

fn toast_pose_close(s: &ShellGuiState) -> Rect {
    s.toast_hits
        .get("kaze-toast")
        .expect("toast hit list")
        .1
        .iter()
        .find(|h| h.id == "close")
        .expect("close control")
        .rect
}

fn toast_pose_point(scene: &Scene, p: Point) -> Point {
    let t = scene.transition.as_ref().expect("moving toast");
    Point {
        x: t.pivot_x + (p.x - t.pivot_x) * t.scale_x + t.translate_x,
        y: t.pivot_y + (p.y - t.pivot_y) * t.scale_y + t.translate_y,
    }
}

fn toast_pose_press(s: &mut ShellGuiState, p: Point, button: u32) -> bool {
    s.handle_input(
        "kaze-toast",
        InputEvent::Press {
            position: p,
            button,
        },
    )
}

fn toast_pose_exists(s: &ShellGuiState) -> bool {
    s.notifications.items.iter().any(|n| n.id == 9741)
}

fn toast_pose_advance(s: &mut ShellGuiState) {
    assert!(s.motion.prepare_animation_frame());
    assert!(s.motion.tick(Instant::now() + Duration::from_millis(100)));
}

#[test]
fn toast_entry_clicks_require_visible_geometry_and_use_the_painted_button() {
    for m3 in [false, true] {
        for gpu_transition_source in [false, true] {
            let mut state = toast_pose_fixture("top_left", m3);
            state.motion.set_gpu_transitions(gpu_transition_source);
            let (_, invisible) = toast_pose_frame(&mut state);
            let renderer = kaze_render::SoftwareRenderer::new(1.0);
            let frame = renderer
                .render(&invisible, None)
                .expect("opening toast raster");
            assert!(frame.data().as_chunks::<4>().0.iter().all(|p| p[3] == 0));
            let nominal = center_point(toast_pose_close(&state));
            for button in [0x110, 0x111, 0x112] {
                assert!(!toast_pose_press(&mut state, nominal, button));
                assert!(
                    toast_pose_exists(&state),
                    "invisible start must not dismiss"
                );
                assert!(state.pending_notification_ops.is_empty());
                assert!(state.toast_drag.is_none());
                assert!(state.toast_paused_remaining.is_empty());
            }

            toast_pose_advance(&mut state);
            let (_, moving) = toast_pose_frame(&mut state);
            let raw = toast_pose_close(&state);
            let actual = toast_pose_point(&moving, center_point(raw));
            let frame = renderer.render(&moving, None).expect("painted close");
            assert!(!raw.contains(actual));
            assert!(
                frame
                    .pixel(actual.x as u32, actual.y as u32)
                    .expect("button pixel")
                    .alpha()
                    > 0
            );
            assert!(toast_pose_press(&mut state, actual, 0x110));
            assert!(!toast_pose_exists(&state));
            assert!(matches!(
                state.pending_notification_ops.as_slice(),
                [NotificationSyncOp::Dismiss(9741)]
            ));
        }
    }
}

#[test]
fn toast_snap_back_keeps_swipe_delta_and_the_moving_close_target() {
    let mut state = toast_pose_fixture("top_left", true);
    let _ = toast_pose_frame(&mut state);
    state.motion.snap_all();
    let (_, settled) = toast_pose_frame(&mut state);
    assert!(settled.transition.is_none());
    let start = Point { x: 160.0, y: 70.0 };
    assert!(toast_pose_press(&mut state, start, 0x110));
    state.toast_drag.as_mut().expect("body capture").last_time =
        Instant::now() - Duration::from_millis(300);
    let end = Point {
        x: start.x - 50.0,
        ..start
    };
    assert!(state.handle_input("kaze-toast", InputEvent::Move(end)));
    assert_eq!(state.motion.toast_swipe_offset(9741), -50.0);
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Release {
            position: end,
            button: 0x110
        }
    ));
    assert!(toast_pose_exists(&state));
    assert!(state.toast_drag.is_none());
    let (_, snapshot) = toast_pose_frame(&mut state);
    assert!(
        (snapshot
            .transition
            .as_ref()
            .expect("return pose")
            .translate_x
            + 50.0)
            .abs()
            < 0.001
    );
    let raw = toast_pose_close(&state);
    let actual = toast_pose_point(&snapshot, center_point(raw));
    assert!(!raw.contains(actual));
    assert!(toast_pose_press(&mut state, actual, 0x110));
    assert!(!toast_pose_exists(&state));
    assert!(matches!(
        state.pending_notification_ops.as_slice(),
        [NotificationSyncOp::Dismiss(9741)]
    ));
}

#[test]
fn toast_body_press_does_not_activate_on_release_outside_the_moving_card() {
    let mut state = toast_pose_fixture("top_left", false);
    let _ = toast_pose_frame(&mut state);
    toast_pose_advance(&mut state);
    let (_, frame) = toast_pose_frame(&mut state);
    let visible = toast_pose_point(&frame, Point { x: 160.0, y: 70.0 });
    assert!(toast_pose_press(&mut state, visible, 0x110));
    assert_eq!(
        state
            .toast_drag
            .as_ref()
            .and_then(|d| d.initial_hit.as_deref()),
        Some("toast")
    );
    let outside = Point { y: 1.0, ..visible };
    let render = kaze_render::SoftwareRenderer::new(1.0)
        .render(&frame, None)
        .expect("opening toast raster");
    let rgba_offset = ((outside.y as usize * frame.width as usize) + outside.x as usize) * 4;
    assert_eq!(render.data()[rgba_offset + 3], 0);
    let _ = state.handle_input("kaze-toast", InputEvent::Move(outside));
    assert!(!state.toast_drag.as_ref().expect("pressed body").dragging);
    assert!(state.toast_paused_remaining.contains_key(&9741));
    assert!(state.handle_input(
        "kaze-toast",
        InputEvent::Release {
            position: outside,
            button: 0x110
        }
    ));
    assert!(toast_pose_exists(&state));
    assert!(state.toast_drag.is_none());
    assert!(state.pending_notification_ops.is_empty());
    assert!(state.toast_paused_remaining.is_empty());
    assert_eq!(state.hovered_toast_id, None);
    assert!(state.toast_hover_hit.is_none());
}

#[test]
fn setup_wizard_body_scroll_keeps_footer_and_modal_independent() {
    for m3 in [false, true] {
        for (w, h) in [(1920, 1080), (1280, 720)] {
            for font_scale in [1.0, 2.0, 2.5] {
                let mut state = wizard_scrollbar_fixture(false);
                state.motion.sync_config(false, 1.0, true);
                state.settings.config.accessibility.font_scale = font_scale;
                let shell = &mut state.settings.config.shell;
                shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
                shell.button_borders = !m3;
                shell.card_borders = !m3;
                shell.popup_borders = !m3;
                state.setup_file_dialog_open = false;
                state.wizard_wallpaper_colors = true;
                let render = |s: &mut ShellGuiState| {
                    let (sp, scene) = s
                        .render_surface_specs(w, h)
                        .into_iter()
                        .find(|(sp, _)| sp.id == "kaze-panel")
                        .expect("setup wizard surface");
                    assert!(sp.height <= h && sp.width <= w);
                    assert_eq!((sp.width, sp.height), (scene.width, scene.height));
                };
                render(&mut state);
                let start = wizard_hit(&state, "apply");
                let body = state.setup_wizard_body;
                let footer = center_point(start);
                assert_eq!(
                    state.panel_hit(footer).map(|h| h.id.as_str()),
                    Some("apply")
                );
                let wheel = |position, dy| InputEvent::Scroll {
                    position,
                    dx: 0.0,
                    dy,
                };
                assert!(!state.handle_input("kaze-panel", wheel(footer, 1.0)));
                assert_eq!(state.setup_wizard_body.offset, 0.0);
                if font_scale == 1.0 {
                    assert_eq!(body.max_offset(), 0.0);
                    continue;
                }
                assert!(body.max_offset() > 0.0);
                assert!(state.handle_input("kaze-panel", wheel(center_point(body.viewport), 1.0)));
                assert!(state.setup_wizard_body.offset > 0.0);
                assert!(!state
                    .last_panel_hits
                    .iter()
                    .any(|hit| hit.id.starts_with("palette:")));
                render(&mut state);
                assert_eq!(wizard_hit(&state, "apply"), start);
                assert!(state.handle_input("kaze-panel", wheel(center_point(body.viewport), 100.0)));
                render(&mut state);
                let end = wizard_hit(&state, "scheme:m3-monochrome");
                assert!(
                    end.y >= body.viewport.y
                        && end.y + end.height <= body.viewport.y + body.viewport.height
                );
                assert_eq!(
                    state.panel_hit(center_point(end)).map(|h| h.id.as_str()),
                    Some("scheme:m3-monochrome")
                );
                assert_eq!(state.setup_wizard_body.offset, body.max_offset());
                let stored_body = state.setup_wizard_body.offset;
                state.setup_file_dialog_open = true;
                render(&mut state);
                let modal_point = center_point(state.setup_file_scroll_geometry().0);
                assert!(state.handle_input("kaze-panel", wheel(modal_point, 3.0)));
                assert_eq!(state.setup_wizard_body.offset, stored_body);
                assert_eq!(state.setup_file_dialog_scroll, 120.0);
                state.setup_file_dialog_open = false;
                render(&mut state);
                assert_eq!(wizard_hit(&state, "apply"), start);
                assert_eq!(wizard_hit(&state, "scheme:m3-monochrome"), end);
                let track = wizard_hit(&state, "wizard-body-scrollbar:track");
                let toward_top = Point {
                    y: track.y + 2.0,
                    ..center_point(track)
                };
                let _ = state.handle_input(
                    "kaze-panel",
                    InputEvent::Press {
                        position: toward_top,
                        button: 0x110,
                    },
                );
                assert!(state.setup_wizard_body.offset < stored_body);
            }
        }
    }
}

#[test]
fn setup_wizard_body_touch_defers_tap_and_never_activates_a_drag_source() {
    let mut state = wizard_scrollbar_fixture(false);
    state.motion.sync_config(false, 1.0, true);
    state.settings.config.accessibility.font_scale = 2.5;
    state.click_on_release = false;
    state.setup_file_dialog_open = false;
    state.wizard_wallpaper_colors = true;
    let frame = |s: &mut ShellGuiState| {
        let _ = s.render_surface_specs(1920, 1080);
    };
    frame(&mut state);
    let pos = center_point(wizard_hit(&state, "mode:light"));
    let touch = Some(InputMeta::Touch);
    let send =
        |s: &mut ShellGuiState, event| s.handle_input_with_origin("kaze-panel", event, touch);
    let press = |position| InputEvent::Press {
        position,
        button: 0x110,
    };
    let release = |position| InputEvent::Release {
        position,
        button: 0x110,
    };
    let move_up = Point {
        x: pos.x,
        y: pos.y - 70.0,
    };
    assert!(send(&mut state, press(pos)));
    assert!(state.pending_settings_patches.is_empty());
    assert!(send(&mut state, InputEvent::Move(move_up)));
    assert_eq!(state.setup_wizard_body.offset, 70.0);
    frame(&mut state);
    assert!(send(&mut state, release(move_up)));
    assert!(state.pending_settings_patches.is_empty() && state.setup_wizard_touch.is_none());
    assert!(state.update_setup_wizard_body_scroll(0.0));
    frame(&mut state);
    assert!(send(&mut state, press(pos)));
    assert!(send(&mut state, release(pos)));
    assert_eq!(
        state
            .pending_settings_patches
            .iter()
            .filter(|p| p.path == "theme.mode")
            .count(),
        1
    );
    frame(&mut state);
    assert!(send(&mut state, press(pos)));
    let _ = send(&mut state, InputEvent::TouchCancel);
    assert!(state.setup_wizard_touch.is_none() && state.pressed_target.is_none());
    let _ = send(&mut state, release(pos));
    assert_eq!(
        state
            .pending_settings_patches
            .iter()
            .filter(|p| p.path == "theme.mode")
            .count(),
        1
    );
    frame(&mut state);
    let footer = center_point(wizard_hit(&state, "apply"));
    assert!(send(&mut state, press(footer)));
    assert!(state.setup_wizard.completed());
    assert!(state.panel_manager.active().is_none());
}

#[test]
fn setup_wizard_close_and_release_outside_opening_pose_clear_touch() {
    let panel = PanelId::Custom("setup-wizard".into());
    let mut state = wizard_scrollbar_fixture(false);
    state.settings.config = Default::default();
    state.settings.config.accessibility.font_scale = 2.5;
    state.motion.sync_config(false, 1.0, true);
    state.setup_file_dialog_open = false;
    state.wizard_wallpaper_colors = true;
    let send = |state: &mut ShellGuiState, event| {
        state.handle_input_with_origin("kaze-panel", event, Some(InputMeta::Touch))
    };
    let press = |position| InputEvent::Press {
        position,
        button: 1,
    };
    state.render_surfaces(1920, 1080, false, None);
    let position = center_point(wizard_hit(&state, "mode:light"));
    assert!(send(&mut state, press(position)));
    assert!(state.setup_wizard_touch.is_some());
    assert!(state
        .pressed_target
        .as_ref()
        .is_some_and(|target| target.panel_item.is_none()));
    state.close_panel_and_sync();
    assert!(state.setup_wizard_touch.is_none() && state.pressed_target.is_none());
    state.render_surfaces(1920, 1080, false, None);

    state.motion.enable_live(1.0);
    state.motion.sync_config(true, 1.0, false);
    state.motion.set_gpu_transitions(true);
    state.open_panel_and_sync(panel.clone());
    let (_, mut scene) = state
        .render_surfaces(1920, 1080, false, None)
        .into_iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .expect("opening wizard");
    let button = wizard_hit(&state, "mode:light");
    scene.transition = Some(kaze_render::scene::SurfaceTransition {
        clip_rect: Some(kaze_render::Rect::new(
            button.x,
            button.y,
            button.width,
            button.height,
        )),
        ..Default::default()
    });
    state.motion.record_panel_pose(&scene);
    assert!(send(&mut state, press(center_point(button))));
    assert!(state.setup_wizard_touch.is_some());
    let outside = Point {
        x: button.x,
        y: button.y - 2.0,
    };
    assert!(state.motion.panel_button_point(&panel, outside).is_none());
    assert!(send(
        &mut state,
        InputEvent::Release {
            position: outside,
            button: 1
        }
    ));
    assert!(state.setup_wizard_touch.is_none() && state.pressed_target.is_none());
    assert!(state.pending_settings_patches.is_empty());
}

#[test]
fn confirm_wraps_the_body_without_moving_buttons_or_triggering_actions() {
    let msg="Continue with this preview using the theme and animation settings you selected? Check the summary before choosing Confirm; nothing will be saved yet.";
    let mut state = ShellGuiState::new();
    state.motion.sync_config(false, 1.0, true);
    state.panel_manager.open(PanelId::Custom("confirm".into()));
    state.confirm_dialog = Some((ConfirmDialog::new("Preview settings", msg), String::new()));
    let (spec, scene) = state
        .render_surface_specs(1920, 1080)
        .into_iter()
        .find(|(sp, _)| sp.id == "kaze-panel")
        .expect("visible confirm popup");
    let buttons = state.last_panel_hits.clone();
    let bounds = ConfirmDialog::message_bounds(spec.width, spec.height);
    let paint = scene
        .paint_scene
        .as_ref()
        .expect("wrapped confirmation text");
    let (body, payload) = paint
        .ops
        .iter()
        .find_map(|op| match op {
            kaze_render::PaintOp::Text { rect, payload, .. } if payload.text == msg => {
                Some((rect, payload))
            }
            _ => None,
        })
        .expect("full message is retained");
    assert_eq!(
        (body.x, body.y, body.width, body.height),
        (bounds.x, bounds.y, bounds.width, bounds.height)
    );
    assert!(payload.max_lines > 1);
    let fit = kaze_render::with_exact_text(|engine| {
        engine.measure_text(&kaze_render::text::exact::TextSpec {
            text: payload.text.clone(),
            font_family: payload.font_family.clone(),
            font_weight: payload.font_weight,
            font_size: payload.font_size,
            max_width: Some(body.width),
            wrap: true,
            word_wrap: true,
            ..kaze_render::text::exact::TextSpec::default()
        })
    });
    assert!(fit.line_count >= 2 && fit.line_count <= payload.max_lines as usize);
    let focus_before = state
        .confirm_dialog
        .as_ref()
        .expect("dialog")
        .0
        .selected
        .clone();
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Tab".into(),
            modifiers: Default::default()
        }
    ));
    assert_ne!(
        state
            .confirm_dialog
            .as_ref()
            .expect("dialog remains open")
            .0
            .selected,
        focus_before
    );
    let _ = state.render_surface_specs(1920, 1080);
    assert_eq!(state.last_panel_hits, buttons);
    assert!(state.pending_bar_exec_commands.is_empty());
}

fn osd_fade_fixture(m3: bool, direct_scene: bool) -> ShellGuiState {
    let mut s = ShellGuiState::new();
    s.settings.config = Default::default();
    s.settings.config.osd.enabled = true;
    s.settings.config.osd.hide_delay_ms = 10_000;
    s.settings.config.island.absorb_osd = Some(false);
    s.settings.config.osd.kinds.brightness = true;
    s.settings.config.osd.position = "bottom_center".into();
    s.settings.config.osd.follow_focused_output = false;
    s.settings.config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
    s.settings.config.shell.button_borders = !m3;
    s.settings.config.shell.card_borders = !m3;
    s.settings.config.shell.popup_borders = !m3;
    s.motion.enable_live(1.0);
    s.motion.sync_config(true, 1.0, false);
    s.motion.set_gpu_transitions(direct_scene);
    s
}

fn osd_fade_proof_frame(state: &mut ShellGuiState) -> (SurfaceSpec, Scene) {
    state
        .render_surfaces(1920, 1080, false, None)
        .into_iter()
        .find(|(sp, _)| sp.id == "kaze-osd")
        .expect("visible synthetic OSD")
}

const OSD_PROGRESS_LONG_CAPTION: &str =
    "Installing downloaded language packages for offline speech recognition";

fn osd_progress_caption_fixture(m3: bool, scale: f32) -> ShellGuiState {
    let mut state = osd_fade_fixture(m3, false);
    state.motion.sync_config(true, 1.0, true);
    state.settings.config.osd.kinds.custom = true;
    state.settings.config.accessibility.ui_scale = scale;
    state
}

fn osd_progress_caption_frame(
    state: &mut ShellGuiState,
    caption: &str,
    progress: f32,
) -> (SurfaceSpec, Scene) {
    let payload = serde_json::json!({"icon": "star", "text": caption, "progress": progress});
    state
        .handle_action(&format!("osd-show {payload}"))
        .expect("fixture custom OSD JSON");
    assert!(state.osd_content.is_some());
    state.osd.show_for_ms(300_000);
    osd_fade_proof_frame(state)
}

fn osd_progress_caption_geometry(scene: &Scene) -> (f32, f32, f32, Option<(f32, f32)>, String) {
    use kaze_render::PaintOp;
    let ops = &scene.paint_scene.as_ref().expect("OSD operations").ops;
    let glyph = ops
        .iter()
        .find_map(|op| match op {
            PaintOp::Glyph { rect, payload, .. } if payload.name == "star" => Some(rect),
            _ => None,
        })
        .expect("custom status glyph");
    let (label, text) = ops
        .iter()
        .find_map(|op| match op {
            PaintOp::Text { rect, payload, .. } => Some((rect, payload.text.clone())),
            _ => None,
        })
        .expect("custom status label");
    let icon_right = glyph.x + glyph.width;
    let track = ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::Rect { rect, .. }
                if rect.x >= icon_right
                    && rect.height <= glyph.height * 0.6
                    && (rect.y + rect.height * 0.5 - glyph.y - glyph.height * 0.5).abs() <= 1.0
                    && rect.width > 0.0 =>
            {
                Some((rect.x, rect.x + rect.width))
            }
            _ => None,
        })
        .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
    (icon_right, label.x, label.x + label.width, track, text)
}

#[test]
fn custom_osd_progress_keeps_track_and_caption_disjoint() {
    let renderer = kaze_render::SoftwareRenderer::new(1.0);
    for (m3, scale) in [(false, 1.0), (true, 1.5)] {
        let mut state = osd_progress_caption_fixture(m3, scale);
        for (input, truncated) in [("Installing", false), (OSD_PROGRESS_LONG_CAPTION, true)] {
            let (first_spec, first) = osd_progress_caption_frame(&mut state, input, 0.22);
            let (last_spec, last) = osd_progress_caption_frame(&mut state, input, 0.78);
            let (icon_right, text_x, text_right, track, text) =
                osd_progress_caption_geometry(&last);
            let (track_start, track_end) = track.expect("track is visible regardless of caption");
            assert_eq!(first_spec, last_spec);
            assert!(
                track_start > icon_right && track_end < text_x && text_right < last.width as f32
            );
            assert!(track_end - track_start >= 47.0 * scale);
            if truncated {
                assert!(
                    text.ends_with('\u{2026}')
                        && input.starts_with(text.trim_end_matches('\u{2026}'))
                );
            } else {
                assert_eq!(text, input);
            }
            let low = renderer.render(&first, None).expect("progress at 22%");
            let high = renderer.render(&last, None).expect("progress at 78%");
            assert_ne!(low.data(), high.data(), "progress changes visible pixels");
        }
    }
}

fn osd_fade_proof_step(state: &mut ShellGuiState, dt: Duration) {
    assert!(state.motion.prepare_animation_frame());
    assert!(state.motion.tick(Instant::now() + dt));
}

#[test]
fn interrupted_osd_fades_keep_opacity_and_motion_at_direction_change() {
    for m3 in [false, true] {
        for direct in [false, true] {
            for enter in [false, true] {
                let mut state = osd_fade_fixture(m3, direct);
                let show = |state: &mut ShellGuiState| {
                    state.show_osd(OsdKind::Brightness, 0.52, false);
                    state.osd.show_for_ms(300_000);
                };
                show(&mut state);
                let _ = osd_fade_proof_frame(&mut state);
                if !enter {
                    state.motion.snap_all();
                    let _ = osd_fade_proof_frame(&mut state);
                    state.hide_osd();
                    let _ = osd_fade_proof_frame(&mut state);
                }
                osd_fade_proof_step(&mut state, Duration::from_millis(35));
                let (spec, pre) = osd_fade_proof_frame(&mut state);
                if enter {
                    state.hide_osd();
                } else {
                    show(&mut state);
                }
                let (same_spec, post) = osd_fade_proof_frame(&mut state);
                let start = pre.transition.as_ref().expect("moving fade");
                let end = post.transition.as_ref().expect("reversed fade");
                assert_eq!(spec, same_spec);
                assert_eq!(start.scale_x, end.scale_x);
                assert_eq!(start.translate_y, end.translate_y);
                assert!(
                    (start.opacity - end.opacity).abs() <= f32::EPSILON,
                    "alpha jumped for M3={m3} direct={direct} was_opening={enter}: {} -> {}",
                    start.opacity,
                    end.opacity
                );
                assert!(end.opacity > 0.10 && end.opacity < 1.0);
                let renderer = kaze_render::SoftwareRenderer::new(1.0);
                let previous = renderer.render(&pre, None).expect("before reversal");
                let next = renderer
                    .render(&post, None)
                    .expect("same paint at reversal");
                assert_eq!(
                    previous.data(),
                    next.data(),
                    "unchanged content and pose must not flash"
                );
                let now = Instant::now();
                for i in 1..=80 {
                    state.motion.tick(now + Duration::from_millis(i * 16));
                }
                let end = state
                    .render_surfaces(1920, 1080, false, None)
                    .into_iter()
                    .find(|(sp, _)| sp.id == "kaze-osd");
                if enter {
                    assert!(end.is_none());
                } else {
                    assert!(end
                        .expect("reversed opening settles visibly")
                        .1
                        .transition
                        .is_none());
                }
            }
        }
    }
}

fn tray_reload_entry(id: i32, text: &str, children: Vec<TrayMenuItem>) -> TrayMenuItem {
    TrayMenuItem::Entry {
        id,
        label: text.into(),
        enabled: true,
        checked: None,
        children,
    }
}

fn tray_reload_key(s: &mut ShellGuiState, key: &str) -> bool {
    s.handle_input(
        "kaze-tray-menu",
        InputEvent::KeyPress {
            key: key.into(),
            modifiers: Default::default(),
        },
    )
}

fn tray_reload_fixture() -> ShellGuiState {
    let mut state = ShellGuiState::new();
    state.motion.enable_live(1.0);
    let chosen = tray_reload_entry(42, "Keep this selected", Vec::new());
    let first_children = std::iter::once(chosen)
        .chain((100..132).map(|id| tray_reload_entry(id, &format!("Item {id}"), Vec::new())))
        .collect();
    assert!(state.apply_live_events(
        vec![LiveBackendEvent::TrayMenuLoaded {
            item_id: "mock-tray".into(),
            menu_path: "/SyntheticMenu".into(),
            anchor_x: 230,
            anchor_y: 46,
            local_anchor_rect: None,
            serial: Some(42),
            items: vec![tray_reload_entry(2, "Actions", first_children)],
        }],
        None,
        &mut HashMap::new(),
    ));
    state
}

fn tray_reload_refresh(state: &mut ShellGuiState, selected_last: bool) {
    let mut new_children: Vec<_> = (100..132)
        .map(|id| tray_reload_entry(id, &format!("Item {id}"), Vec::new()))
        .collect();
    let chosen = tray_reload_entry(42, "Keep this selected", Vec::new());
    new_children.insert(if selected_last { new_children.len() } else { 0 }, chosen);
    assert!(state.apply_live_events(
        vec![LiveBackendEvent::TraySubmenuRefreshed {
            item_id: "mock-tray".into(),
            menu_path: "/SyntheticMenu".into(),
            parent_menu_item_id: 2,
            items: new_children,
        }],
        None,
        &mut HashMap::new(),
    ));
}

fn tray_reload_paint(state: &mut ShellGuiState) -> Vec<(SurfaceSpec, Scene)> {
    let _ = state.render_surface_specs(1920, 1080);
    state.motion.snap_all();
    state
        .render_surface_specs(1920, 1080)
        .into_iter()
        .filter(|(spec, _)| {
            spec.id == "kaze-tray-menu" || spec.id.starts_with("kaze-tray-submenu-")
        })
        .collect()
}

fn tray_reload_row_is_painted(layers: &[(SurfaceSpec, Scene)], label: &str) -> bool {
    let (spec, scene) = layers
        .iter()
        .find(|(spec, _)| spec.id == "kaze-tray-submenu-1")
        .expect("open submenu");
    scene
        .paint_scene
        .as_ref()
        .expect("tray paint")
        .ops
        .iter()
        .any(|op| {
            matches!(op, kaze_render::PaintOp::Text{rect, payload,..}
            if payload.text == label && rect.y >= 2.0 && rect.bottom() <= spec.height as f32 - 2.0)
        })
}

#[test]
fn tray_keyboard_focus_stays_visible_on_async_submenu_refresh() {
    let mut state = tray_reload_fixture();
    assert!(tray_reload_key(&mut state, "Home"));
    assert!(tray_reload_key(&mut state, "Right"));
    assert_eq!(state.tray_submenu_hovered, [Some(0)]);
    let before = tray_reload_paint(&mut state);
    assert!(tray_reload_row_is_painted(&before, "Keep this selected"));
    assert!(state.pending_tray_commands.iter().any(|cmd| matches!(
        cmd,
        LiveTrayCommand::AboutToShow {
            menu_item_id: 2,
            ..
        }
    )));
    tray_reload_refresh(&mut state, true);
    let after = tray_reload_paint(&mut state);
    assert_eq!(state.tray_submenu_hovered, [Some(32)]);
    eprintln!(
        "submenu focus index={:?}, scroll={:?}, selection painted={}",
        state.tray_submenu_hovered,
        state.tray_submenu_scroll,
        tray_reload_row_is_painted(&after, "Keep this selected")
    );
    assert!(tray_reload_row_is_painted(&after, "Keep this selected"));
    tray_reload_refresh(&mut state, false);
    let back_at_top = tray_reload_paint(&mut state);
    assert_eq!(state.tray_submenu_hovered, [Some(0)]);
    assert!(tray_reload_row_is_painted(
        &back_at_top,
        "Keep this selected"
    ));
    assert!(tray_reload_key(&mut state, "Enter"));
    assert!(state.active_tray_menu.is_none());
    assert!(state.pending_tray_commands.iter().any(|cmd| matches!(
        cmd,
        LiveTrayCommand::ClickMenuItem {
            menu_item_id: 42,
            ..
        }
    )));
}

#[test]
fn tray_focus_refresh_does_not_displace_mouse_or_wheel_scroll() {
    let submenu = "kaze-tray-submenu-1";
    for wheel in [false, true] {
        let mut state = tray_reload_fixture();
        assert!(tray_reload_key(&mut state, "Home"));
        assert!(tray_reload_key(&mut state, "Right"));
        let _ = tray_reload_paint(&mut state);
        let position = Point { x: 36.0, y: 20.0 };
        if wheel {
            assert!(state.handle_input(
                submenu,
                InputEvent::Scroll {
                    dx: 0.0,
                    dy: 1.0,
                    position,
                }
            ));
        } else {
            assert!(state.handle_input(submenu, InputEvent::Move(Point { x: 36.0, y: 51.0 })));
            assert!(state.handle_input(submenu, InputEvent::Move(position)));
        }
        assert_eq!(state.tray_submenu_hovered, [Some(0)]);
        let initial = state.tray_submenu_scroll[0];
        assert_eq!(initial, if wheel { 30.0 } else { 0.0 });
        tray_reload_refresh(&mut state, true);
        let layers = tray_reload_paint(&mut state);
        assert_eq!(state.tray_submenu_scroll, [initial]);
        assert_eq!(state.tray_submenu_hovered, [Some(32)]);
        assert!(!tray_reload_row_is_painted(&layers, "Keep this selected"));
        assert!(!state
            .pending_tray_commands
            .iter()
            .any(|command| matches!(command, LiveTrayCommand::ClickMenuItem { .. })));
    }
}

#[test]
fn tray_keyboard_focus_refresh_reveals_moved_parent_and_keeps_child() {
    let mut state = tray_reload_fixture();
    assert!(tray_reload_key(&mut state, "Home"));
    assert!(tray_reload_key(&mut state, "Right"));
    let first = tray_reload_paint(&mut state);
    assert!(tray_reload_row_is_painted(&first, "Keep this selected"));
    let action = state
        .active_tray_menu
        .as_ref()
        .expect("tray remains open")
        .view
        .items[0]
        .clone();
    let items = (100..132)
        .map(|id| tray_reload_entry(id, &format!("Item {id}"), Vec::new()))
        .chain(std::iter::once(action))
        .collect();
    assert!(state.apply_live_events(
        vec![LiveBackendEvent::TrayMenuLoaded {
            item_id: "mock-tray".into(),
            menu_path: "/SyntheticMenu".into(),
            anchor_x: 0,
            anchor_y: 0,
            local_anchor_rect: None,
            serial: None,
            items,
        }],
        None,
        &mut HashMap::new(),
    ));
    let layers = tray_reload_paint(&mut state);
    assert_eq!(state.tray_submenu_path, [32]);
    assert_eq!(state.tray_submenu_hovered, [Some(0)]);
    assert!(tray_reload_row_is_painted(&layers, "Keep this selected"));
    let (spec, scene) = layers
        .iter()
        .find(|(spec, _)| spec.id == "kaze-tray-menu")
        .expect("root tray");
    assert!(scene.paint_scene.as_ref().expect("tray paint").ops.iter().any(|op|
        matches!(op, kaze_render::PaintOp::Text {rect,payload,..}
            if payload.text == "Actions" && rect.y >= 2.0 && rect.bottom() <= spec.height as f32 - 2.0)));
    assert!(tray_reload_key(&mut state, "Left"));
    assert!(state.tray_submenu_path.is_empty());
    assert_eq!(state.tray_menu_hovered, Some(32));
    assert!(tray_reload_key(&mut state, "Escape"));
    assert!(state.active_tray_menu.is_none());
    assert!(!state.tray_menu_keyboard_focus);
}

#[test]
fn tray_keyboard_focus_refresh_without_layout_change_keeps_exact_pixels() {
    let mut state = tray_reload_fixture();
    assert!(tray_reload_key(&mut state, "Home"));
    assert!(tray_reload_key(&mut state, "Right"));
    let before = tray_reload_paint(&mut state);
    tray_reload_refresh(&mut state, false);
    let after = tray_reload_paint(&mut state);
    assert_eq!(state.tray_submenu_scroll, [0.0]);
    assert_eq!(before.len(), after.len());
    let renderer = kaze_render::SoftwareRenderer::new(1.0);
    for ((before_spec, old), (after_spec, refreshed)) in before.iter().zip(&after) {
        assert_eq!(before_spec, after_spec);
        assert_eq!(
            renderer
                .render(old, None)
                .expect("original tray frame")
                .data(),
            renderer
                .render(refreshed, None)
                .expect("updated tray frame")
                .data(),
        );
    }
}

const MARQUEE_FIXTURE_TITLE: &str =
    "First part: File Browser \u{2013} Activity \u{2013} Documents \u{2013} Terminal \u{2013} Archive \u{2013} Window details";

fn bar_hover_marquee_fixture(mode: &str, edge: &str, uptime_ms: u64) -> ShellGuiState {
    use kaze_config::config_types::{BarConfig, WidgetConfig};
    use kaze_config::widget_setting_value::WidgetSettingValue;
    let mut state = ShellGuiState::new();
    state.ui_started_at = Instant::now() - Duration::from_millis(uptime_ms);
    state.active_window_title = MARQUEE_FIXTURE_TITLE.into();
    state.settings.config.bars = vec![BarConfig {
        position: edge.into(),
        start_widgets: vec!["active_window".into()],
        center_widgets: Vec::new(),
        end_widgets: Vec::new(),
        ..Default::default()
    }];
    state.settings.config.widgets.insert(
        "active_window".into(),
        WidgetConfig {
            settings: [
                (
                    "title_scroll".into(),
                    WidgetSettingValue::String(mode.into()),
                ),
                ("max_length".into(), WidgetSettingValue::Integer(144)),
            ]
            .into(),
            ..Default::default()
        },
    );
    state
}

fn bar_hover_marquee_frame(state: &mut ShellGuiState) -> (SurfaceSpec, Scene) {
    state
        .render_surfaces(1920, 1080, false, None)
        .into_iter()
        .find(|(spec, _)| spec.id == "kaze-bar")
        .expect("rendered primary bar")
}

fn bar_hover_marquee_enter_widget(state: &mut ShellGuiState, index: usize) {
    let cache = state.bar_caches.values().next().expect("primary bar cache");
    let hit = cache
        .hits
        .iter()
        .find(|hit| hit.widget == index && hit.sub_item.is_none())
        .expect("title hit target");
    let position = center_point(hit.rect);
    assert!(state.handle_input("kaze-bar", InputEvent::Move(position)));
}

fn bar_hover_marquee_enter(state: &mut ShellGuiState) {
    bar_hover_marquee_enter_widget(state, 0);
}

fn bar_hover_marquee_label_x(scene: &Scene, title: &str) -> f32 {
    scene
        .paint_scene
        .as_ref()
        .expect("bar renderer paint")
        .ops
        .iter()
        .find_map(|op| match op {
            kaze_render::PaintOp::Text { rect, payload, .. } if payload.text == title => {
                Some(rect.x)
            }
            _ => None,
        })
        .expect("scrolling title")
}

fn bar_hover_marquee_title_x(scene: &Scene) -> f32 {
    bar_hover_marquee_label_x(scene, MARQUEE_FIXTURE_TITLE)
}

#[test]
fn bar_on_hover_marquee_does_not_inherit_shell_uptime() {
    let mut s = bar_hover_marquee_fixture("on_hover", "top", 1_800);
    let _idle = bar_hover_marquee_frame(&mut s);
    bar_hover_marquee_enter(&mut s);
    let (_, first) = bar_hover_marquee_frame(&mut s);
    let (_, second) = bar_hover_marquee_frame(&mut s);
    let ox = bar_hover_marquee_title_x(&first);
    let nx = bar_hover_marquee_title_x(&second);
    eprintln!(
        "first title x={ox}, following immediate frame x={nx}, shell clock={}",
        s.motion_elapsed_ms()
    );
    assert_eq!(ox, nx, "the title should stay still for its opening pause");
    let renderer = kaze_render::SoftwareRenderer::new(1.0);
    assert_eq!(
        renderer
            .render(&first, None)
            .expect("first hover image")
            .data(),
        renderer
            .render(&second, None)
            .expect("next hover image")
            .data()
    );
    assert!(s.bar_has_active_marquee());
}

fn bar_hover_marquee_inline_offset(scene: &Scene, edge: &str) -> f32 {
    if matches!(edge, "top" | "bottom") {
        return bar_hover_marquee_title_x(scene);
    }
    scene
        .paint_scene
        .as_ref()
        .expect("bar renderer paint")
        .ops
        .iter()
        .find_map(|op| match op {
            kaze_render::PaintOp::Image { rect, .. } if rect.height > 200.0 => Some(rect.y),
            _ => None,
        })
        .expect("rotated overflowing title")
}

#[test]
fn bar_on_hover_marquee_dwell_repeat_and_leave_match_all_edges() {
    for edge in ["top", "bottom", "left", "right"] {
        let mut s = bar_hover_marquee_fixture("on_hover", edge, 2300);
        let _ = bar_hover_marquee_frame(&mut s);
        bar_hover_marquee_enter(&mut s);
        let (_, at_entry) = bar_hover_marquee_frame(&mut s);
        let (_, during_pause) = bar_hover_marquee_frame(&mut s);
        let x0 = bar_hover_marquee_inline_offset(&at_entry, edge);
        assert_eq!(
            x0,
            bar_hover_marquee_inline_offset(&during_pause, edge),
            "{edge}"
        );
        assert!(s.bar_has_active_marquee(), "{edge}");

        s.ui_started_at -= Duration::from_millis(1200);
        let (_, in_motion) = bar_hover_marquee_frame(&mut s);
        assert!(
            (bar_hover_marquee_inline_offset(&in_motion, edge) - x0).abs() > 10.0,
            "{edge}"
        );
        let hit = s
            .bar_caches
            .values()
            .next()
            .expect("cache")
            .hits
            .iter()
            .find(|hit| hit.widget == 0 && hit.sub_item.is_none())
            .expect("title hit");
        let mut position = center_point(hit.rect);
        position.x += 1.0;
        let _ = s.handle_input("kaze-bar", InputEvent::Move(position));
        let (_, still_moving) = bar_hover_marquee_frame(&mut s);
        assert!(
            (bar_hover_marquee_inline_offset(&still_moving, edge) - x0).abs() > 10.0,
            "{edge}"
        );

        assert!(s.handle_input("kaze-bar", InputEvent::Leave));
        let _ = bar_hover_marquee_frame(&mut s);
        assert!(!s.bar_has_active_marquee(), "{edge}");
        bar_hover_marquee_enter(&mut s);
        let (_, on_reenter) = bar_hover_marquee_frame(&mut s);
        assert_eq!(
            bar_hover_marquee_inline_offset(&on_reenter, edge),
            x0,
            "{edge}"
        );
    }
}

#[test]
fn bar_marquee_always_and_none_keep_existing_behavior_on_hover() {
    for mode in ["always", "none"] {
        let mut s = bar_hover_marquee_fixture(mode, "top", 1800);
        let _ = bar_hover_marquee_frame(&mut s);
        s.ui_started_at = Instant::now() - Duration::from_millis(1800);
        let (_, base) = bar_hover_marquee_frame(&mut s);
        let first_x = bar_hover_marquee_title_x(&base);
        bar_hover_marquee_enter(&mut s);
        s.ui_started_at = Instant::now() - Duration::from_millis(1800);
        let (_, entered) = bar_hover_marquee_frame(&mut s);
        assert!(
            (first_x - bar_hover_marquee_title_x(&entered)).abs() <= 2.0,
            "{mode}"
        );

        s.ui_started_at -= Duration::from_millis(1200);
        let (_, later) = bar_hover_marquee_frame(&mut s);
        let shift = (first_x - bar_hover_marquee_title_x(&later)).abs();
        if mode == "always" {
            assert!(s.bar_has_active_marquee());
            assert!(shift > 30.0);
        } else {
            assert!(!s.bar_has_active_marquee());
            assert_eq!(shift, 0.0);
        }
    }
}

#[test]
fn bar_on_hover_marquee_transfer_starts_media_at_its_own_pause() {
    let media_label = "Live recording: long sample title from a mock player around the city";
    let mut state = bar_hover_marquee_fixture("on_hover", "top", 1800);
    state.settings.config.widgets.insert(
        "media".into(),
        state.settings.config.widgets["active_window"].clone(),
    );
    state.settings.config.bars[0]
        .start_widgets
        .push("media".into());
    state.media_title = media_label.into();
    let _ = bar_hover_marquee_frame(&mut state);
    bar_hover_marquee_enter_widget(&mut state, 0);
    let (_, window_started) = bar_hover_marquee_frame(&mut state);
    state.ui_started_at -= Duration::from_millis(1200);
    let (_, window_moving) = bar_hover_marquee_frame(&mut state);
    assert!(
        bar_hover_marquee_title_x(&window_started) - bar_hover_marquee_title_x(&window_moving)
            > 10.0
    );

    bar_hover_marquee_enter_widget(&mut state, 1);
    let (_, media_start) = bar_hover_marquee_frame(&mut state);
    let (_, media_pause) = bar_hover_marquee_frame(&mut state);
    let media_x = bar_hover_marquee_label_x(&media_start, media_label);
    assert_eq!(
        media_x,
        bar_hover_marquee_label_x(&media_pause, media_label)
    );

    state.ui_started_at -= Duration::from_millis(1200);
    let (_, media_moving) = bar_hover_marquee_frame(&mut state);
    assert!(media_x - bar_hover_marquee_label_x(&media_moving, media_label) > 10.0);
    assert!(state.pending_media_net.is_empty());
}

fn audio_panel_drag_fixture(click_release: bool) -> ShellGuiState {
    let mut state = ShellGuiState::new();
    state.settings.config.shell.animation.enabled = false;
    state.click_on_release = click_release;
    state.audio_streams = vec![
        LiveAudioStream {
            id: 77,
            title: "Fixture Browser".into(),
            volume: 0.5,
            muted: false,
        },
        LiveAudioStream {
            id: 78,
            title: "Fixture Music".into(),
            volume: 0.5,
            muted: false,
        },
    ];
    state.open_panel_and_sync(PanelId::ControlCenter);
    state.control_center.active_tab = ControlCenterTab::Audio;
    let _ = audio_panel_drag_frame(&mut state);
    state
}

fn audio_panel_drag_frame(state: &mut ShellGuiState) -> (SurfaceSpec, Scene) {
    state
        .render_surface_specs(1920, 1080)
        .into_iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .expect("rendered audio panel")
}

fn audio_panel_drag_point(state: &ShellGuiState, id: u32, fraction: f32) -> Point {
    let row = state
        .last_panel_hits
        .iter()
        .find(|hit| hit.id == format!("slider:app:{id}"))
        .expect("visible synthetic stream slider")
        .rect;
    Point {
        x: row.x + row.width * fraction,
        y: row.y + row.height * 0.5,
    }
}

#[test]
fn audio_panel_drag_survives_unrelated_button_release() {
    const PANEL: &str = "kaze-panel";
    for click_release in [false, true] {
        for foreign_button in [0x111, 0x112] {
            let mut s = audio_panel_drag_fixture(click_release);
            let start = audio_panel_drag_point(&s, 77, 0.22);
            let continue_to = audio_panel_drag_point(&s, 77, 0.78);
            assert!(s.handle_input(
                PANEL,
                InputEvent::Press {
                    position: start,
                    button: 0x110
                }
            ));
            assert!(s.panel_slider.is_some());
            let volume_at_start = s.audio_streams[0].volume;
            let _ = s.handle_input(
                PANEL,
                InputEvent::Press {
                    position: start,
                    button: foreign_button,
                },
            );
            let _ = s.handle_input(
                PANEL,
                InputEvent::Release {
                    position: start,
                    button: foreign_button,
                },
            );
            let drag_survives = s.panel_slider.is_some();
            let _ = s.handle_input(PANEL, InputEvent::Move(continue_to));
            eprintln!(
                "release_mode={click_release}, foreign_button=0x{foreign_button:x}, drag_survives={drag_survives}, volume {volume_at_start:.3}->{:.3}",
                s.audio_streams[0].volume
            );
            assert!(drag_survives);
            assert!(s.audio_streams[0].volume > 0.68);
            assert_eq!(s.audio_streams[1].volume, 0.5);
            assert!(
                matches!(s.pending_audio_ops.last(), Some(PendingAudioOp::StreamVolume(77, v)) if *v > 0.68)
            );
            assert!(s.handle_input(
                PANEL,
                InputEvent::Release {
                    position: continue_to,
                    button: 0x110
                }
            ));
            assert!(s.panel_slider.is_none());
            let settled = s.audio_streams[0].volume;
            let _ = s.handle_input(PANEL, InputEvent::Move(start));
            assert_eq!(s.audio_streams[0].volume, settled);
        }
    }
}

#[test]
fn audio_panel_drag_clears_pending_same_panel_secondary_click() {
    const PANEL: &str = "kaze-panel";
    let mut state = audio_panel_drag_fixture(true);
    let mute_point = center_point(
        state
            .last_panel_hits
            .iter()
            .find(|hit| hit.id == "app-mute:78")
            .expect("visible mute button")
            .rect,
    );
    let position = audio_panel_drag_point(&state, 77, 0.43);
    assert!(state.handle_input(
        PANEL,
        InputEvent::Press {
            position: mute_point,
            button: 3
        }
    ));
    assert!(state
        .pressed_target
        .as_ref()
        .is_some_and(|target| target.hit_id == "app-mute:78"));
    assert!(state.handle_input(
        PANEL,
        InputEvent::Press {
            position,
            button: 1
        }
    ));
    assert!(state.panel_slider.is_some());
    assert!(state.pressed_target.is_none());
    assert!(state.handle_input(
        PANEL,
        InputEvent::Release {
            position,
            button: 1
        }
    ));
    let _ = state.handle_input(
        PANEL,
        InputEvent::Release {
            position: mute_point,
            button: 3,
        },
    );
    assert!(state.panel_slider.is_none());
    assert!(!state.audio_streams[1].muted);
    assert!(state
        .pending_audio_ops
        .iter()
        .all(|op| matches!(op, PendingAudioOp::StreamVolume(77, _))));
}

#[test]
fn audio_panel_finger_drag_release_and_cancel_still_end_drag() {
    const PANEL: &str = "kaze-panel";
    let touch = Some(InputMeta::Touch);
    for cancel in [false, true] {
        let mut state = audio_panel_drag_fixture(true);
        let down = audio_panel_drag_point(&state, 77, 0.26);
        let moved = audio_panel_drag_point(&state, 77, 0.63);
        assert!(state.handle_input_with_origin(
            PANEL,
            InputEvent::Press {
                position: down,
                button: 0x110
            },
            touch
        ));
        assert!(state.handle_input_with_origin(PANEL, InputEvent::Move(moved), touch));
        assert!(state.panel_slider.is_some());
        let volume = state.audio_streams[0].volume;
        assert!((0.58..0.68).contains(&volume));
        let _ = state.handle_input_with_origin(
            PANEL,
            if cancel {
                InputEvent::TouchCancel
            } else {
                InputEvent::Release {
                    position: moved,
                    button: 0x110,
                }
            },
            touch,
        );
        assert!(state.panel_slider.is_none());
        let _ = state.handle_input_with_origin(PANEL, InputEvent::Move(down), touch);
        assert_eq!(state.audio_streams[0].volume, volume);
    }
}

fn cc_weather_scroll_fixture(hourly: bool) -> ShellGuiState {
    let mut state = ShellGuiState::new();
    state.settings.config.weather.enabled = true;
    state.settings.config.shell.animation.enabled = false;
    state.click_on_release = false;
    state.cc_weather_temp = "22\u{b0}C".into();
    state.cc_weather_desc = "Partly cloudy".into();
    state.cc_weather_location = "Fixture weather".into();
    state.cc_weather_feels_like = "21\u{b0}C".into();
    state.cc_weather_humidity = "54%".into();
    state.cc_weather_wind = "8 km/h".into();
    state.cc_weather_daily = (15..=21)
        .map(|day| {
            (
                format!("2026-12-{day:02}"),
                "weather-sunny".into(),
                "22/18\u{b0}C".into(),
                "Clear".into(),
            )
        })
        .collect();
    state.cc_weather_hourly = (0..24)
        .map(|hour| {
            (
                format!("{hour:02}:00"),
                "weather-cloud-sun".into(),
                "22\u{b0}C".into(),
                "20%".into(),
            )
        })
        .collect();
    state.open_panel_and_sync(PanelId::ControlCenter);
    state.control_center.active_tab = ControlCenterTab::Weather;
    state.cc_weather_forecast_mode = usize::from(hourly);
    state
}

fn cc_weather_scroll_frame(s: &mut ShellGuiState) -> (SurfaceSpec, Scene) {
    s.render_surface_specs(1920, 1080)
        .into_iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .expect("actual 1080p Weather panel")
}

fn cc_weather_scroll_rows(scene: &Scene, hourly: bool) -> Vec<String> {
    scene
        .paint_scene
        .as_ref()
        .expect("paint scene")
        .ops
        .iter()
        .filter_map(|op| match op {
            kaze_render::PaintOp::Text { payload, .. }
                if if hourly {
                    payload.text.len() == 5 && payload.text.ends_with(":00")
                } else {
                    payload.text.starts_with("2026-12-")
                } =>
            {
                Some(payload.text.clone())
            }
            _ => None,
        })
        .collect()
}

fn cc_weather_scroll_key(s: &mut ShellGuiState, key: &str, shift: bool) -> bool {
    s.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: key.into(),
            modifiers: kaze_ui::input::Modifiers {
                shift,
                ..Default::default()
            },
        },
    )
}

fn cc_weather_mode_click(s: &mut ShellGuiState, mode: usize) {
    let segment = s
        .last_panel_hits
        .iter()
        .find(|hit| hit.id == format!("weather-forecast-mode:{mode}"))
        .expect("painted forecast segment")
        .rect;
    let _ = s.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: center_point(segment),
            button: 0x110,
        },
    );
    assert_eq!(s.cc_weather_forecast_mode, mode);
}

#[test]
fn cc_weather_forecast_end_then_reverse_page_actually_moves_visible_rows() {
    let mut s = cc_weather_scroll_fixture(false);
    let (_, first) = cc_weather_scroll_frame(&mut s);
    assert!(cc_weather_scroll_rows(&first, false)
        .iter()
        .any(|row| row == "2026-12-15"));
    assert!(cc_weather_scroll_key(&mut s, "End", false));
    let (_, at_end) = cc_weather_scroll_frame(&mut s);
    let bottom = cc_weather_scroll_rows(&at_end, false);
    assert!(bottom.iter().any(|row| row == "2026-12-21"));
    let end_offset = s.cc_scroll;
    assert!(cc_weather_scroll_key(&mut s, "Page_Up", true));
    let (_, up) = cc_weather_scroll_frame(&mut s);
    let above = cc_weather_scroll_rows(&up, false);
    eprintln!(
        "End offset {end_offset}, Shift+PageUp offset {}: {bottom:?} -> {above:?}",
        s.cc_scroll
    );
    assert_ne!(bottom, above, "one reverse page should visibly scroll");
}

#[test]
fn cc_weather_forecast_mode_switch_starts_at_first_day() {
    let mut s = cc_weather_scroll_fixture(true);
    let _ = cc_weather_scroll_frame(&mut s);
    assert!(cc_weather_scroll_key(&mut s, "End", false));
    let (_, hour_end) = cc_weather_scroll_frame(&mut s);
    assert!(cc_weather_scroll_rows(&hour_end, true)
        .iter()
        .any(|row| row == "23:00"));
    cc_weather_mode_click(&mut s, 0);
    let (_, day_beginning) = cc_weather_scroll_frame(&mut s);
    let days = cc_weather_scroll_rows(&day_beginning, false);
    eprintln!(
        "Hourly End \u{2192} Daily offset {} visible {days:?}",
        s.cc_scroll
    );
    assert!(
        days.iter().any(|day| day == "2026-12-15"),
        "the first Daily view should show today's row"
    );
}

#[test]
fn cc_weather_forecast_wheel_thumb_and_shrinking_rows_share_the_viewport() {
    const SURFACE: &str = "kaze-panel";
    for expressive in [false, true] {
        let mut s = cc_weather_scroll_fixture(false);
        s.settings.config.shell.corner_radius_scale = if expressive { 1.45 } else { 1.0 };
        s.settings.config.shell.button_borders = !expressive;
        s.settings.config.shell.card_borders = !expressive;
        s.settings.config.shell.popup_borders = !expressive;
        s.settings.config.shell.panel.shadow = !expressive;
        s.settings.config.accessibility.ui_scale = if expressive { 1.5 } else { 1.0 };
        let _ = cc_weather_scroll_frame(&mut s);
        s.cc_weather_refresh_requested = false;
        assert!(cc_weather_scroll_key(&mut s, "End", false));
        let (_, bottom) = cc_weather_scroll_frame(&mut s);
        let measured = s.cc_weather_scroll.expect("measured Weather viewport");
        let max = measured.max_offset();
        assert_eq!(s.cc_scroll, max);
        assert!(max > 48.0);

        cc_weather_mode_click(&mut s, 0);
        assert_eq!(s.cc_scroll, max);
        assert!(s.handle_input(
            SURFACE,
            InputEvent::Scroll {
                position: center_point(measured.viewport),
                dx: 0.0,
                dy: -1.0
            }
        ));
        let (_, reversed) = cc_weather_scroll_frame(&mut s);
        assert_eq!(s.cc_scroll, max - 48.0);
        let renderer = kaze_render::SoftwareRenderer::new(1.0);
        assert_ne!(
            renderer.render(&bottom, None).expect("end raster").data(),
            renderer
                .render(&reversed, None)
                .expect("wheel reversal raster")
                .data()
        );

        assert!(cc_weather_scroll_key(&mut s, "Home", false));
        let _ = cc_weather_scroll_frame(&mut s);
        let thumb = s
            .last_panel_hits
            .iter()
            .find(|hit| hit.id == "weather-scrollbar")
            .expect("painted thumb")
            .rect;
        let thumb_point = center_point(thumb);
        assert!(s.handle_input(
            SURFACE,
            InputEvent::Press {
                position: thumb_point,
                button: 0x110
            }
        ));
        assert!(s.active_scrollbar.as_ref().is_some_and(|drag| drag.thumb_id
            == "weather-scrollbar"
            && (drag.max_offset - max).abs() < 0.05));
        let far_end = Point {
            x: thumb_point.x,
            y: measured.viewport.y + measured.viewport.height,
        };
        assert!(s.handle_input(SURFACE, InputEvent::Move(far_end)));
        assert!(s.handle_input(
            SURFACE,
            InputEvent::Release {
                position: far_end,
                button: 0x110
            }
        ));
        assert!((s.cc_scroll - max).abs() < 0.05);
        assert!(s.active_scrollbar.is_none());

        s.cc_weather_daily.truncate(2);
        let (_, short_list) = cc_weather_scroll_frame(&mut s);
        assert_eq!(s.cc_scroll_limit(), 0.0);
        assert_eq!(s.cc_scroll, 0.0);
        assert!(cc_weather_scroll_rows(&short_list, false)
            .iter()
            .any(|r| r == "2026-12-15"));
        assert!(!s
            .last_panel_hits
            .iter()
            .any(|hit| hit.id == "weather-scrollbar"));
        assert!(!s.cc_weather_refresh_requested);
    }
}

#[test]
fn cc_weather_forecast_switches_reset_a_settled_scroll_spring_before_paint() {
    let mut s = cc_weather_scroll_fixture(true);
    s.settings.config.shell.animation.enabled = true;
    s.motion.enable_live(1.0);
    s.motion.sync_config(true, 1.0, false);
    let _ = cc_weather_scroll_frame(&mut s);
    s.motion.snap_all();
    for (old_hourly, new, expected) in [(true, 0, "2026-12-15"), (false, 1, "00:00")] {
        let _ = cc_weather_scroll_frame(&mut s);
        assert!(cc_weather_scroll_key(&mut s, "End", false));
        let _ = cc_weather_scroll_frame(&mut s);
        s.motion.snap_all();
        let (_, bottom) = cc_weather_scroll_frame(&mut s);
        let top_old = if old_hourly { "00:00" } else { "2026-12-15" };
        assert!(!cc_weather_scroll_rows(&bottom, old_hourly)
            .iter()
            .any(|r| r == top_old));

        cc_weather_mode_click(&mut s, new);
        let (_, first) = cc_weather_scroll_frame(&mut s);
        assert!(cc_weather_scroll_rows(&first, new == 1)
            .iter()
            .any(|row| row == expected));
        assert_eq!(s.cc_scroll, 0.0);
        assert_eq!(s.motion.sync_cc_scroll(0.0), 0.0);
    }
}

fn notification_reply_press(s: &mut ShellGuiState, id: &str, x: f32) {
    let rect = s
        .last_panel_hits
        .iter()
        .find(|hit| hit.id == id)
        .unwrap_or_else(|| panic!("visible hit: {id}"))
        .rect;
    let pos = Point {
        x: rect.x + rect.width * x,
        y: rect.y + rect.height / 2.0,
    };
    let _ = s.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: pos,
            button: 0x110,
        },
    );
    let _ = s.handle_input(
        "kaze-panel",
        InputEvent::Release {
            position: pos,
            button: 0x110,
        },
    );
}

fn notification_reply_frame(state: &mut ShellGuiState) -> (SurfaceSpec, Scene) {
    state
        .render_surface_specs(1920, 1080)
        .into_iter()
        .find(|(spec, _)| spec.id == "kaze-panel")
        .expect("actual notification panel")
}

fn notification_reply_commit(state: &mut ShellGuiState, value: &str) {
    assert!(state.handle_input(
        "kaze-panel",
        InputEvent::TextInput(TextEvent::Commit(value.into()))
    ));
}

fn notification_reply_fixture(
    panel: PanelId,
    m3: bool,
    click_release: bool,
    draft: &str,
) -> ShellGuiState {
    let mut s = ShellGuiState::new();
    s.settings.config.shell.animation.enabled = false;
    s.settings.config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
    s.settings.config.shell.button_borders = !m3;
    s.settings.config.shell.card_borders = !m3;
    s.settings.config.shell.popup_borders = !m3;
    s.settings.config.shell.panel.shadow = !m3;
    s.settings.config.shell.font_family = "DejaVu Sans".into();
    s.settings.config.accessibility.ui_scale = if m3 { 1.25 } else { 1.0 };
    s.settings.config.accessibility.font_scale = if m3 { 1.5 } else { 1.0 };
    s.click_on_release = click_release;
    s.push_notification(
        7701,
        "Mock Chat".into(),
        "A fixture message".into(),
        "No backend connected".into(),
    );
    s.notification_history
        .last_mut()
        .expect("mock history row")
        .data
        .actions = vec!["inline-reply".into(), "Reply".into()];
    s.cc_expanded_notifications.insert(7701);
    s.open_panel_and_sync(panel);
    s.control_center.active_tab = ControlCenterTab::Notifications;
    let _ = notification_reply_frame(&mut s);
    notification_reply_press(&mut s, "notification-action:7701:inline-reply", 0.5);
    assert!(s
        .cc_reply_state
        .as_ref()
        .is_some_and(|(id, ti, _)| *id == 7701 && ti.focused()));
    let _ = notification_reply_frame(&mut s);
    notification_reply_commit(&mut s, draft);
    let _ = notification_reply_frame(&mut s);
    s
}

#[test]
fn notification_reply_waits_for_its_row_to_be_visible_before_sending() {
    const DRAFT: &str = "Synthetic draft marker";
    const GROUP: &str = "notification-group:Mock Chat";
    const SEND: &str = "notification-reply-send:7701";
    for panel in [PanelId::Notifications, PanelId::ControlCenter] {
        for click_release in [false, true] {
            for (hide, show) in [
                (GROUP, GROUP),
                ("notification-filter:3", "notification-filter:0"),
            ] {
                let mut s =
                    notification_reply_fixture(panel.clone(), click_release, click_release, DRAFT);
                s.push_notification(
                    7702,
                    "Mock Chat".into(),
                    "Second fixture".into(),
                    "Synthetic only".into(),
                );
                let _ = notification_reply_frame(&mut s);
                assert_eq!(s.visible_notification_reply_id(), Some(7701));
                assert!(s.ime_state().0);
                notification_reply_press(&mut s, hide, 0.22);

                assert!(
                    s.last_panel_hits.iter().any(|hit| hit.id == SEND),
                    "stale source frame retained"
                );
                assert!(!s.ime_state().0);
                assert!(s.ime_surrounding().is_none());
                notification_reply_press(&mut s, SEND, 0.5);
                let _ = s.handle_input("kaze-panel", panel_key("Return", false));
                let _ = s.handle_input(
                    "kaze-panel",
                    InputEvent::TextInput(TextEvent::Paste(" should not edit".into())),
                );
                assert!(s.pending_notif_actions.is_empty());
                assert_eq!(
                    s.cc_reply_state
                        .as_ref()
                        .expect("preserved draft")
                        .1
                        .value(),
                    DRAFT
                );

                let _ = notification_reply_frame(&mut s);
                assert!(s.last_panel_hits.iter().all(|hit| hit.id != SEND));
                notification_reply_press(&mut s, show, 0.22);
                let _ = s.handle_input("kaze-panel", panel_key("Return", false));
                assert!(s.pending_notif_actions.is_empty());

                let _ = notification_reply_frame(&mut s);
                assert_eq!(s.visible_notification_reply_id(), Some(7701));
                if click_release {
                    notification_reply_press(&mut s, SEND, 0.5);
                } else {
                    assert!(s.handle_input("kaze-panel", panel_key("Return", false)));
                }
                assert!(matches!(
                    s.pending_notif_actions.as_slice(),
                    [(7701, key, text, _)] if key == "inline-reply" && text == DRAFT
                ));
            }
        }
    }
}

#[test]
fn notification_reply_in_a_single_remaining_row_can_still_send() {
    let mut s = notification_reply_fixture(PanelId::Notifications, false, true, "Fixture draft");
    s.push_notification(7702, "Mock Chat".into(), "Second fixture".into(), "".into());
    let _ = notification_reply_frame(&mut s);
    notification_reply_press(&mut s, "notification-group:Mock Chat", 0.22);
    let _ = notification_reply_frame(&mut s);
    assert!(s.visible_notification_reply_id().is_none());
    s.remove_notification_from_history(7702);
    let _ = notification_reply_frame(&mut s);
    assert_eq!(s.visible_notification_reply_id(), Some(7701));
    notification_reply_press(&mut s, "notification-reply-send:7701", 0.5);
    assert_eq!(s.pending_notif_actions.len(), 1);
}

#[test]
fn notification_reply_caret_click_then_type_edits_the_visible_insertion_point() {
    let mut s = notification_reply_fixture(PanelId::Notifications, false, true, "Draft marker");
    assert_eq!(
        s.cc_reply_state.as_ref().expect("open reply").1.cursor(),
        "Draft marker".len()
    );
    let opening_ops = s.pending_notification_ops.len();
    notification_reply_press(&mut s, "notification-reply-input", 0.005);
    let cursor = s
        .cc_reply_state
        .as_ref()
        .expect("unchanged reply id")
        .1
        .cursor();
    notification_reply_commit(&mut s, "X");
    let answer = s.cc_reply_state.as_ref().expect("unsent reply").1.value();
    eprintln!("left field click moved caret to {cursor}, typed X produced {answer:?}");
    assert_eq!(answer, "XDraft marker");
    assert!(s.pending_notif_actions.is_empty());
    assert_eq!(s.pending_notification_ops.len(), opening_ops);
}

fn notification_reply_painted_caret(scene: &Scene, input: Rect) -> f32 {
    let mut caret = scene
        .paint_scene
        .as_ref()
        .expect("reply paint")
        .ops
        .iter()
        .filter_map(|op| match op {
            kaze_render::PaintOp::Rect {
                rect, transform, ..
            } if (0.8..=3.5).contains(&rect.width) && rect.height > 6.0 => {
                let (x, y) = transform.transform_point(rect.x, rect.y + rect.height * 0.5);
                input.contains(Point { x, y }).then_some(x)
            }
            _ => None,
        });
    let x = caret.next().expect("visible caret in reply field");
    assert!(caret.next().is_none(), "unique caret in reply field");
    x
}

#[test]
fn notification_reply_caret_matches_painted_unicode_position_at_both_scales() {
    let text = "\u{110}\u{e3} s\u{1eed}a r\u{1ed3}i";
    let boundary = "\u{110}\u{e3} ".len();
    for panel in [PanelId::Notifications, PanelId::ControlCenter] {
        for m3 in [false, true] {
            for release in [false, true] {
                let mut s = notification_reply_fixture(panel.clone(), m3, release, text);
                assert!(s.handle_input("kaze-panel", panel_key("Home", false)));
                for _ in 0..3 {
                    assert!(s.handle_input("kaze-panel", panel_key("Right", false)));
                }
                assert_eq!(
                    s.cc_reply_state.as_ref().expect("draft").1.cursor(),
                    boundary
                );
                let (_, reference) = notification_reply_frame(&mut s);
                let input = s
                    .last_panel_hits
                    .iter()
                    .find(|hit| hit.id == "notification-reply-input")
                    .expect("painted reply field")
                    .rect;
                let expected_x = notification_reply_painted_caret(&reference, input);
                assert!(s.handle_input("kaze-panel", panel_key("End", false)));
                let _ = notification_reply_frame(&mut s);
                notification_reply_press(
                    &mut s,
                    "notification-reply-input",
                    (expected_x - input.x) / input.width,
                );
                assert_eq!(
                    s.cc_reply_state.as_ref().expect("draft").1.cursor(),
                    boundary,
                    "{panel:?} M3={m3} click-release={release}"
                );
                let (_, clicked) = notification_reply_frame(&mut s);
                assert_eq!(
                    notification_reply_painted_caret(&clicked, input),
                    expected_x
                );
                notification_reply_commit(&mut s, "\u{111}\u{e3} ");
                assert_eq!(
                    s.cc_reply_state.as_ref().expect("draft").1.value(),
                    "\u{110}\u{e3} \u{111}\u{e3} s\u{1eed}a r\u{1ed3}i"
                );
                assert!(s.pending_notif_actions.is_empty());
            }
        }
    }
}

#[test]
fn notification_reply_caret_accounts_for_horizontally_scrolled_draft() {
    let draft = "a long draft with proportional glyphs. ".repeat(12);
    for m3 in [false, true] {
        let mut s = notification_reply_fixture(PanelId::Notifications, m3, true, &draft);
        let (_, before) = notification_reply_frame(&mut s);
        let input = s
            .last_panel_hits
            .iter()
            .find(|hit| hit.id == "notification-reply-input")
            .expect("painted reply field")
            .rect;
        let shown_text_left = before
            .paint_scene
            .as_ref()
            .expect("reply paint")
            .ops
            .iter()
            .find_map(|op| match op {
                kaze_render::PaintOp::Text {
                    rect,
                    payload,
                    transform,
                } if payload.text == draft => Some(transform.transform_point(rect.x, rect.y).0),
                _ => None,
            })
            .expect("full draft is painted into a viewport");
        assert!(shown_text_left < input.x - 60.0);
        let started = Instant::now();
        notification_reply_press(&mut s, "notification-reply-input", 0.53);
        eprintln!(
            "{}-byte scrolled draft click: {:?} (M3={m3})",
            draft.len(),
            started.elapsed()
        );
        let at = s.cc_reply_state.as_ref().expect("draft").1.cursor();
        assert!(at > draft.len() / 2 && at < draft.len());
        let (_, after) = notification_reply_frame(&mut s);
        let visible_cursor = notification_reply_painted_caret(&after, input);
        assert!((visible_cursor - (input.x + input.width * 0.53)).abs() < 12.0);
        notification_reply_commit(&mut s, "X");
        let expected = format!("{}X{}", &draft[..at], &draft[at..]);
        assert_eq!(
            s.cc_reply_state.as_ref().expect("unsent draft").1.value(),
            expected
        );
        assert!(s.pending_notif_actions.is_empty());
        assert!(s.pending_clipboard_ops.is_empty());
    }
}

fn desktop_retarget_fixture(x: f32, y: f32) -> ShellGuiState {
    let mut s = ShellGuiState::new();
    s.clock_text = "12:34".into();
    s.desktop_widgets.add_builtin(
        DesktopWidgetKind::Clock,
        "fixture-output",
        Rect {
            x,
            y,
            width: 240.0,
            height: 112.0,
        },
    );
    s.desktop_widgets.set_edit_mode(true);
    s
}

fn desktop_retarget_frame(state: &mut ShellGuiState, w: u32, h: u32) -> (SurfaceSpec, Scene) {
    state.monitor_w = w;
    state.monitor_h = h;
    state
        .render_surface_specs(w, h)
        .into_iter()
        .find(|(spec, _)| spec.id == "kaze-desktop-widgets")
        .expect("actual desktop widget surface")
}

fn desktop_retarget_card(scene: &Scene) -> kaze_render::Rect {
    scene
        .commands
        .iter()
        .find_map(|command| match command {
            kaze_render::RenderCommand::RoundedRect { rect, .. }
                if rect.width == 240.0 && rect.height == 112.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("painted clock bounds")
}

#[test]
fn desktop_widget_drag_targets_the_card_visible_on_a_smaller_output() {
    let mut s = desktop_retarget_fixture(2256.0, 1232.0);
    let (_, full) = desktop_retarget_frame(&mut s, 2560, 1440);
    let stored = s.desktop_widgets.cards()[0].rect;
    let card_full = desktop_retarget_card(&full);
    assert_eq!((card_full.x, card_full.y), (stored.x, stored.y));
    let (spec, small) = desktop_retarget_frame(&mut s, 1920, 1080);
    assert_eq!((spec.width, spec.height), (1920, 1080));
    let visible = desktop_retarget_card(&small);
    assert_eq!((visible.x, visible.y), (1680.0, 968.0));
    assert_eq!(s.desktop_widgets.cards()[0].rect, stored);
    let grab = Point {
        x: visible.x + 48.0,
        y: visible.y + 32.0,
    };
    let frame = kaze_render::SoftwareRenderer::new(1.0)
        .render(&small, None)
        .expect("1080p raster");
    assert!(
        frame
            .pixel(grab.x as u32, grab.y as u32)
            .expect("visible card")
            .alpha()
            > 0
    );
    let started = s.handle_input(
        "kaze-desktop-widgets",
        InputEvent::Press {
            position: grab,
            button: 0x110,
        },
    );
    let moved = s.handle_input(
        "kaze-desktop-widgets",
        InputEvent::Move(Point {
            x: 1360.0,
            y: 848.0,
        }),
    );
    let (_, later) = desktop_retarget_frame(&mut s, 1920, 1080);
    let painted = desktop_retarget_card(&later);
    eprintln!(
        "visible-before=({},{}) press={started} move={moved} visible-after=({},{})",
        visible.x, visible.y, painted.x, painted.y
    );
    assert!(started && moved);
    assert_eq!((painted.x, painted.y), (1312.0, 816.0));
    assert!(s.handle_input(
        "kaze-desktop-widgets",
        InputEvent::Release {
            position: Point {
                x: 1360.0,
                y: 848.0
            },
            button: 0x110
        }
    ));
    assert!(!s.handle_input("kaze-desktop-widgets", InputEvent::Move(grab)));
    assert_eq!(
        (
            s.desktop_widgets.cards()[0].rect.x,
            s.desktop_widgets.cards()[0].rect.y
        ),
        (1312.0, 816.0)
    );
}

#[test]
fn desktop_widget_retarget_noop_and_resize_restore_the_existing_placement() {
    let mut state = desktop_retarget_fixture(1552.0, 848.0);
    let (_, original) = desktop_retarget_frame(&mut state, 1920, 1080);
    let saved = state.desktop_widgets.cards()[0].clone();
    for (w, h) in [(1367, 733), (1280, 720)] {
        let (_, short) = desktop_retarget_frame(&mut state, w, h);
        let displayed = desktop_retarget_card(&short);
        assert_eq!(
            (displayed.x, displayed.y),
            (w as f32 - 240.0, h as f32 - 112.0)
        );
        assert_eq!(state.desktop_widgets.cards()[0], saved);
        let pos = Point {
            x: displayed.x + 37.25,
            y: displayed.y + 18.75,
        };
        assert!(state.handle_input(
            "kaze-desktop-widgets",
            InputEvent::Press {
                position: pos,
                button: 1
            }
        ));
        assert!(state.handle_input("kaze-desktop-widgets", InputEvent::Move(pos)));
        assert!(state.handle_input(
            "kaze-desktop-widgets",
            InputEvent::Release {
                position: pos,
                button: 1
            }
        ));
        assert_eq!(state.desktop_widgets.cards()[0], saved);
        assert_eq!(
            state
                .desktop_widgets
                .placements_for_output("fixture-output")[0]
                .rect,
            saved.rect
        );
    }

    let (_, restored) = desktop_retarget_frame(&mut state, 1920, 1080);
    assert_eq!(
        desktop_retarget_card(&original),
        desktop_retarget_card(&restored)
    );
    let software = kaze_render::SoftwareRenderer::new(1.0);
    assert_eq!(
        software
            .render(&original, None)
            .expect("original clock pixels")
            .data(),
        software
            .render(&restored, None)
            .expect("restored clock pixels")
            .data()
    );
    state.desktop_widgets.set_edit_mode(false);
    let visible = desktop_retarget_card(&restored);
    let point = Point {
        x: visible.x + 48.0,
        y: visible.y + 32.0,
    };
    assert!(!state.handle_input(
        "kaze-desktop-widgets",
        InputEvent::Press {
            position: point,
            button: 1
        }
    ));
    assert_eq!(state.desktop_widgets.cards()[0], saved);
}

#[test]
fn desktop_widget_retarget_uses_the_topmost_visible_card() {
    let mut s = desktop_retarget_fixture(1552.0, 848.0);
    let bottom = s.desktop_widgets.cards()[0].clone();
    let top_id = s.desktop_widgets.add_builtin(
        DesktopWidgetKind::Notes,
        "fixture-output",
        Rect {
            x: 1664.0,
            y: 896.0,
            width: 240.0,
            height: 112.0,
        },
    );
    let _ = desktop_retarget_frame(&mut s, 1280, 720);
    let grab = Point {
        x: 1088.0,
        y: 640.0,
    };
    let drop = Point { x: 896.0, y: 544.0 };
    assert!(s.handle_input(
        "kaze-desktop-widgets",
        InputEvent::Press {
            position: grab,
            button: 0x110
        }
    ));
    assert!(s.handle_input("kaze-desktop-widgets", InputEvent::Move(drop)));
    assert!(s.handle_input(
        "kaze-desktop-widgets",
        InputEvent::Release {
            position: drop,
            button: 0x110
        }
    ));
    assert_eq!(s.desktop_widgets.cards()[0], bottom);
    let top = &s.desktop_widgets.cards()[1];
    assert_eq!(top.id, top_id);
    assert_eq!((top.rect.x, top.rect.y), (848.0, 512.0));
    let placements = s.desktop_widgets.placements_for_output("fixture-output");
    assert_eq!(placements[0].rect, bottom.rect);
    assert_eq!(placements[1].rect, top.rect);
}

#[test]
fn launcher_ctrl_backtab_cycles_sections_by_keysym() {
    let mut state = ShellGuiState::new();
    state.motion.sync_config(false, 1.0, true);
    state.settings.config.shell.launcher.layout = kaze_config::config_types::LauncherLayout::Full;
    state.panel_manager.open(PanelId::Launcher);
    let _ = state.render_surface_specs(1920, 1080);
    let key = |key: &str, control: bool, shift: bool| InputEvent::KeyPress {
        key: key.into(),
        modifiers: kaze_ui::input::Modifiers {
            control,
            shift,
            ..Default::default()
        },
    };
    assert!(state.handle_input("kaze-panel", key("Tab", true, false)));
    assert_eq!(state.launcher_section, 1);
    for name in ["Tab", "ISO_Left_Tab"] {
        state.handle_input("kaze-panel", key(name, false, true));
        assert_eq!(state.launcher_section, 1);
    }
    for (name, shift, section) in [
        ("ISO_Left_Tab", true, 0),
        ("ISO_Left_Tab", false, 2),
        ("Tab", true, 1),
        ("Tab", false, 2),
        ("Tab", false, 0),
    ] {
        state.dirty = false;
        assert!(state.handle_input("kaze-panel", key(name, true, shift)));
        assert!(state.dirty);
        assert_eq!(state.launcher_section, section);
        assert_eq!(state.panel_manager.active(), Some(&PanelId::Launcher));
    }
}

#[test]
fn overview_click_keeps_rendered_current_window_identity() {
    let surface = "kaze-panel";
    let mut failures = 0;
    for (mode, id, valid, redraw) in [
        ("remove-pending", "overview-win:alpha", false, false),
        ("remove-drawn", "overview-win:alpha", false, true),
        ("reorder-drawn", "overview-win:alpha", false, true),
        ("reorder-pending", "overview-win:alpha", true, false),
        ("title-changed", "overview-win:alpha", true, true),
        ("filter-pending", "overview-win:alpha", false, false),
        ("workspace-removed", "overview-ws:1", false, false),
        ("workspace-stable", "overview-ws:1", true, true),
        ("close-pending", "overview-win-close:alpha", false, false),
        ("close-stable", "overview-win-close:alpha", true, true),
        ("instant-pending", "overview-win:alpha", false, false),
        ("instant-stable", "overview-win:alpha", true, false),
        ("middle-pending", "overview-win:alpha", false, false),
        ("middle-stable", "overview-win:alpha", true, false),
    ] {
        let mut s = ShellGuiState::new();
        s.motion.sync_config(false, 1.0, true);
        s.click_on_release = !mode.starts_with("instant");
        s.workspaces = [(1, "Code"), (2, "Web")]
            .into_iter()
            .map(|(id, name)| Workspace {
                id,
                name: name.into(),
                ..Default::default()
            })
            .collect();
        s.running_windows = [
            ("alpha", "Alpha Editor", "1"),
            ("beta", "Beta Terminal", "1"),
            ("gamma", "Gamma Browser", "2"),
        ]
        .into_iter()
        .map(|(id, title, workspace)| LiveWindow {
            id: id.into(),
            title: title.into(),
            workspace: workspace.into(),
            app_id: "fixture".into(),
            focused: false,
            urgent: false,
        })
        .collect();
        s.open_panel_and_sync(PanelId::Overview);
        if id.starts_with("overview-win-close:") {
            s.handle_input(surface, panel_key("Tab", false));
        }
        let _ = s.render_surface_specs(1920, 1080);
        let target = s
            .last_panel_hits
            .iter()
            .find(|h| h.id == id)
            .expect("initial hit");
        let position = if id == "overview-ws:1" {
            Point {
                x: target.rect.x + target.rect.width / 2.0,
                y: target.rect.y + 8.0,
            }
        } else {
            center_point(target.rect)
        };
        assert_eq!(
            s.panel_hit(position).map(|h| h.id.as_str()),
            Some(id),
            "{mode}"
        );
        let press = |button| InputEvent::Press { position, button };
        let release = |button| InputEvent::Release { position, button };
        let deferred = !mode.starts_with("middle") && !mode.starts_with("instant");
        if deferred {
            assert!(s.handle_input(surface, press(1)));
            assert_eq!(
                s.pressed_target.as_ref().map(|r| r.hit_id.as_str()),
                Some(id)
            );
        }
        let mut windows = s.running_windows.clone();
        let mut workspaces = s.workspaces.clone();
        match mode {
            "remove-pending" | "remove-drawn" | "close-pending" | "middle-pending"
            | "instant-pending" => windows.retain(|w| w.id != "alpha"),
            "reorder-drawn" | "reorder-pending" => windows.swap(0, 1),
            "title-changed" => windows[0].title = "Updated Editor".into(),
            "workspace-removed" => workspaces.retain(|w| w.id != 1),
            "filter-pending" => {
                assert!(s.handle_input(
                    surface,
                    InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("Web".into()))
                ));
            }
            _ => {}
        }
        s.replace_workspace_snapshot(workspaces, windows);
        if redraw {
            let _ = s.render_surface_specs(1920, 1080);
        }
        if deferred {
            s.handle_input(surface, release(1));
        } else {
            s.handle_input(
                surface,
                press(if mode.starts_with("middle") { 2 } else { 1 }),
            );
        }
        let stays = s.panel_manager.active() == Some(&PanelId::Overview);
        let (focus, close, ws, expected_stays) = if !valid {
            (None, None, None, true)
        } else if id.starts_with("overview-win-close:") || mode.starts_with("middle") {
            (None, Some("alpha"), None, true)
        } else if id.starts_with("overview-ws:") {
            (None, None, Some("1"), false)
        } else {
            (Some("alpha"), None, None, false)
        };
        let pass = (
            s.pending_focus_window.as_deref(),
            s.pending_close_window.as_deref(),
            s.pending_workspace_switch.as_deref(),
            stays,
        ) == (focus, close, ws, expected_stays);
        failures += usize::from(!pass);
        eprintln!(
            "OV mode={mode} focus={:?} close={:?} workspace={:?} stays={stays} pass={pass}",
            s.pending_focus_window, s.pending_close_window, s.pending_workspace_switch
        );
    }
    assert_eq!(failures, 0);
}

#[test]
fn switcher_closing_neighbor_preserves_selected_window() {
    use kaze_config::config_types::WindowSwitcherStyle;

    let surface = "kaze-panel";
    let mut failures = 0;
    for style in [
        WindowSwitcherStyle::Compact,
        WindowSwitcherStyle::Carousel,
        WindowSwitcherStyle::Grid,
        WindowSwitcherStyle::Icons,
    ] {
        for (mode, selected, target, names, expected) in [
            ("earlier", 1, 0, 3, Some("beta")),
            ("earlier-deep", 2, 1, 4, Some("gamma")),
            ("later", 0, 1, 4, Some("alpha")),
            ("selected-middle", 1, 1, 4, Some("gamma")),
            ("selected-last", 3, 3, 4, Some("gamma")),
            ("selected-only", 0, 0, 1, None),
        ] {
            let mut s = ShellGuiState::new();
            s.motion.sync_config(false, 1.0, true);
            s.settings.config.shell.window_switcher.style = style;
            s.settings.config.shell.window_switcher.mru = false;
            s.settings.config.shell.window_switcher.show_caption = true;
            s.switcher_scope = "all".into();
            let apps = [
                ("alpha", "Alpha Editor"),
                ("beta", "Beta Terminal"),
                ("gamma", "Gamma Browser"),
                ("delta", "Delta Viewer"),
            ];
            s.running_windows = apps[..names]
                .iter()
                .map(|(id, title)| LiveWindow {
                    id: (*id).into(),
                    title: (*title).into(),
                    app_id: (*id).into(),
                    workspace: "1".into(),
                    focused: false,
                    urgent: false,
                })
                .collect();
            s.open_panel_and_sync(PanelId::Switcher);
            s.switcher.selected = selected;
            let _ = s.render_surface_specs(1920, 1080);
            let hit_id = format!("window:{target}");
            let Some(hit) = s.last_panel_hits.iter().find(|h| h.id == hit_id) else {
                panic!("style={style:?} mode={mode} target={hit_id} missing");
            };
            let position = center_point(hit.rect);
            assert_eq!(
                s.panel_hit(position).map(|h| h.id.as_str()),
                Some(hit_id.as_str())
            );
            assert!(s.handle_input(
                surface,
                InputEvent::Press {
                    position,
                    button: 0x112
                }
            ));
            assert_eq!(s.pending_close_window.as_deref(), Some(apps[target].0));
            let highlighted = s
                .switcher
                .windows
                .get(s.switcher.selected)
                .map(|w| w.0.clone());
            let active = s.panel_manager.active() == Some(&PanelId::Switcher);
            if active {
                let _ = s.render_surface_specs(1920, 1080);
                assert!(s.handle_input(surface, panel_key("Return", false)));
            }
            let queued = s.pending_focus_window.as_deref();
            let pass = highlighted.as_deref() == expected
                && queued == expected
                && active == expected.is_some();
            failures += usize::from(!pass);
            eprintln!("SWITCHER style={style:?} mode={mode} focused={highlighted:?} expected={expected:?} return={queued:?} pass={pass}");
        }
    }
    assert_eq!(failures, 0);
}

#[test]
fn vm_name_pointer_places_caret_in_quick_create() {
    let surface = "kaze-panel";
    for (m3, font_scale, (width, height)) in [
        (false, 1.0, (980, 680)),
        (true, 1.25, (980, 680)),
        (true, 2.0, (640, 480)),
    ] {
        for release in [true, false] {
            for (mode, expected) in [
                ("left", "Xalpha"),
                ("right", "alphaX"),
                ("clear", "X"),
                ("middle", "alXpha"),
            ] {
                let mut s = ShellGuiState::new();
                s.motion.sync_config(false, 1.0, true);
                s.settings.config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
                s.settings.config.shell.popup_borders = !m3;
                s.settings.config.shell.card_borders = !m3;
                s.settings.config.shell.button_borders = !m3;
                s.settings.config.accessibility.font_scale = font_scale;
                s.click_on_release = release;
                s.panel_manager.open(PanelId::Custom("settings".into()));
                s.settings_page = Some((s.settings.active_tab(), parity_session::SETTINGS_VM_TAB));
                assert!(s.vm_settings_visible());
                s.settings_window_size = Some((width, height));
                s.vm_hub_tab = extras::VmHubTab::Create;
                let text = |value: &str| InputEvent::TextInput(TextEvent::Commit(value.into()));
                let _ = s.render_surface_specs(1920, 1080);
                assert!(s.handle_input(surface, text("alpha")));
                assert_eq!(s.vm_hub_name_input.value(), "alpha");
                let painted_caret = if mode == "middle" {
                    assert!(s.handle_input(surface, panel_key("Home", false)));
                    for _ in 0..2 {
                        assert!(s.handle_input(surface, panel_key("Right", false)));
                    }
                    assert_eq!(s.vm_hub_name_input.cursor(), 2);
                    let reference = s.render_surface_specs(1920, 1080);
                    let (_, scene) = reference
                        .iter()
                        .find(|(p, _)| p.id == surface)
                        .expect("Settings");
                    let input = s
                        .last_panel_hits
                        .iter()
                        .find(|h| h.id == "filter")
                        .expect("VM name")
                        .rect;
                    let offset = scene
                        .paint_scene
                        .as_ref()
                        .expect("Settings paint")
                        .ops
                        .iter()
                        .find_map(|op| match op {
                            kaze_render::PaintOp::Rect {
                                rect, transform, ..
                            } if (0.8..=3.5).contains(&rect.width) && rect.height > 6.0 => {
                                let (x, y) =
                                    transform.transform_point(rect.x, rect.y + rect.height * 0.5);
                                input.contains(Point { x, y }).then_some(x)
                            }
                            _ => None,
                        })
                        .expect("painted caret");
                    assert!(s.handle_input(surface, panel_key("End", false)));
                    Some(offset)
                } else {
                    None
                };
                let _ = s.render_surface_specs(1920, 1080);
                assert_eq!(s.vm_hub_name_input.cursor(), 5);
                let id = if mode == "clear" {
                    "filter/clear"
                } else {
                    "filter"
                };
                let target = s
                    .last_panel_hits
                    .iter()
                    .find(|h| h.id == id)
                    .expect("painted VM field");
                let mut position = center_point(target.rect);
                if mode == "left" {
                    position.x = target.rect.x + 3.0;
                } else if let Some(x) = painted_caret {
                    position.x = x;
                }
                assert_eq!(s.panel_hit(position).map(|h| h.id.as_str()), Some(id));
                assert!(s.handle_input(
                    surface,
                    InputEvent::Press {
                        position,
                        button: 0x110
                    }
                ));
                let _ = s.handle_input(
                    surface,
                    InputEvent::Release {
                        position,
                        button: 0x110,
                    },
                );
                let caret = s.vm_hub_name_input.cursor();
                assert!(s.handle_input(surface, text("X")));
                assert_eq!(
                s.vm_hub_name_input.value(), expected,
                "mode={mode} M3={m3} fs={font_scale} size={width}x{height}, release={release}, caret={caret}"
            );
            }
        }
    }
}

#[test]
fn settings_modified_filter_never_edits_a_hidden_field() {
    let surface = "kaze-panel";
    for (m3, (width, height), font_scale) in [(false, (1080, 918), 1.0), (true, (980, 680), 1.25)] {
        for (mode, overridden, start_filtered, expected) in [
            ("hide", false, false, "search"),
            ("retain", true, false, "font"),
            ("show", true, true, "font"),
        ] {
            let mut s = ShellGuiState::new();
            s.motion.sync_config(false, 1.0, true);
            s.settings.config.shell.font_family = "DejaVu Sans".into();
            s.settings.config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
            s.settings.config.shell.popup_borders = !m3;
            s.settings.config.shell.card_borders = !m3;
            s.settings.config.shell.button_borders = !m3;
            s.settings.config.accessibility.font_scale = font_scale;
            s.click_on_release = true;
            s.panel_manager.open(PanelId::Custom("settings".into()));
            s.settings_window_size = Some((width, height));
            s.settings_page = Some((s.settings.active_tab(), 0));
            s.settings_subtab = 1;
            s.settings_expanded_groups = Some(vec![1]);
            s.settings_advanced = Some(true);
            s.settings_overridden_only = start_filtered;
            if overridden {
                s.settings_overridden_paths = vec!["shell.font_family".into()];
            }
            let render = |s: &mut ShellGuiState| {
                s.render_surface_specs(1920, 1080)
                    .into_iter()
                    .find(|(spec, _)| spec.id == surface)
                    .expect("settings panel")
            };
            let _ = render(&mut s);
            let row = s
                .last_panel_hits
                .iter()
                .find(|hit| {
                    hit.id
                        .strip_prefix("setting:")
                        .and_then(|rest| rest.parse::<usize>().ok())
                        .and_then(|index| {
                            parity_session::setting_resolved_path_for_bar(
                                index,
                                &s.settings.config,
                                None,
                            )
                        })
                        .as_deref()
                        == Some("shell.font_family")
                })
                .expect("printed Font Family")
                .clone();
            let pos = center_point(row.rect);
            assert_eq!(
                s.panel_hit(pos).map(|h| h.id.as_str()),
                Some(row.id.as_str())
            );
            assert!(s.handle_input(
                surface,
                InputEvent::Press {
                    position: pos,
                    button: 0x110
                }
            ));
            assert!(s.handle_input(
                surface,
                InputEvent::Release {
                    position: pos,
                    button: 0x110
                }
            ));
            assert_eq!(
                s.settings_text_input.as_ref().expect("editor").0,
                "shell.font_family"
            );
            assert_eq!(s.settings_focus.as_deref(), Some(row.id.as_str()));
            assert!(s.handle_input(
                surface,
                InputEvent::TextInput(TextEvent::Preedit("draft".into())),
            ));
            assert!(s
                .settings_text_input
                .as_ref()
                .expect("editor")
                .1
                .preedit_cursor_range()
                .is_some());
            assert!(s.handle_input(surface, panel_key("o", true)));
            if expected == "font" {
                assert!(s
                    .settings_text_input
                    .as_ref()
                    .expect("editor")
                    .1
                    .preedit_cursor_range()
                    .is_some());
                assert_eq!(s.settings_focus.as_deref(), Some(row.id.as_str()));
            } else {
                assert_eq!(s.settings_focus.as_deref(), Some("overridden-toggle"));
                assert!(s.settings_text_input.is_none());
            }
            assert_eq!(s.settings_overridden_only, !start_filtered);
            let _ = render(&mut s);
            let visible = s.last_panel_hits.iter().any(|hit| hit.id == row.id);
            assert_eq!(visible, expected == "font");
            let hidden_editor = s.settings_text_input.is_some() && !visible;
            let ime = s.ime_state().0;
            assert!(s.handle_input(
                surface,
                InputEvent::TextInput(TextEvent::Commit("X".into()))
            ));
            let written = s
                .pending_settings_patches
                .iter()
                .any(|p| p.path == "shell.font_family");
            let search = s.settings.query();
            if expected == "font" {
                assert!(written && search.is_empty() && ime, "mode={mode} M3={m3}");
            } else {
                assert_eq!(s.settings.config.shell.font_family, "DejaVu Sans");
                assert!(!hidden_editor && !ime && !written, "mode={mode} M3={m3}");
                assert_eq!(search, "X");
            }
        }
    }
}

#[test]
fn wallpaper_wheel_reverses_immediately_at_the_painted_bottom() {
    let surface = "kaze-panel";
    for (m3, scale, show_names, count) in [
        (false, 1.0, true, 35usize),
        (true, 1.25, true, 35),
        (true, 1.25, false, 35),
        (false, 1.0, false, 4),
    ] {
        let mut state = ShellGuiState::new();
        state.motion.sync_config(false, 1.0, true);
        state.settings.config.shell.corner_radius_scale = if m3 { 1.45 } else { 1.0 };
        state.settings.config.shell.popup_borders = !m3;
        state.settings.config.shell.card_borders = !m3;
        state.settings.config.shell.button_borders = !m3;
        state.settings.config.accessibility.ui_scale = scale;
        state.settings.config.shell.panel.wallpaper_show_names = show_names;
        state.wallpaper_panel.set_items(
            (0..count)
                .map(|idx| {
                    let r = 60 + 67 * idx % 150;
                    let g = 95 + 31 * idx % 130;
                    let b = 114 + 23 * idx % 120;
                    kaze_shell_panels::wallpaper_panel::WallpaperEntry {
                        path: format!("color:#{r:02x}{g:02x}{b:02x}"),
                        name: format!("Sample {idx}"),
                        active: false,
                    }
                })
                .collect(),
        );
        state
            .panel_manager
            .open(PanelId::Custom("wallpaper".into()));
        let frame = |s: &mut ShellGuiState| {
            s.render_surface_specs(1920, 1080)
                .into_iter()
                .find(|(sp, _)| sp.id == surface)
                .expect("wallpaper popup")
        };
        let _ = frame(&mut state);
        let grid = state
            .last_panel_hits
            .iter()
            .find(|h| h.id == "wallpaper-grid")
            .expect("wallpaper-grid")
            .rect;
        let place = center_point(grid);
        let scroll = |dy| InputEvent::Scroll {
            position: place,
            dx: 0.0,
            dy,
        };
        let rows = |s: &ShellGuiState| {
            s.last_panel_hits
                .iter()
                .filter(|h| h.id.starts_with("wallpaper:"))
                .map(|h| (h.id.clone(), h.rect.y, h.rect.height))
                .collect::<Vec<_>>()
        };
        let top = rows(&state);
        assert!(top.iter().any(|(id, _, _)| id == "wallpaper:0"));
        for _ in 0..12 {
            state.handle_input(surface, scroll(1.0));
        }
        let _ = frame(&mut state);
        let bottom = rows(&state);
        assert!(bottom
            .iter()
            .any(|(id, _, _)| id == &format!("wallpaper:{}", count - 1)));
        let bottom_logical = state.wallpaper_panel.scroll_offset;
        state.handle_input(surface, scroll(-1.0));
        let _ = frame(&mut state);
        let reversed = rows(&state);
        let moved = bottom != reversed;
        let pass = if count > 4 {
            top != bottom && moved
        } else {
            top == bottom && !moved
        };
        assert!(pass,"M3={m3} scale={scale} names={show_names} count={count} logical={bottom_logical}->{} painted_moved={moved}",state.wallpaper_panel.scroll_offset);
        if count > 4 {
            state.wallpaper_panel.scroll_offset = count.div_ceil(5) - 1;
            let _ = frame(&mut state);
            assert_eq!(rows(&state), bottom);
            state.handle_input(surface, scroll(-1.0));
            let _ = frame(&mut state);
            assert_eq!(rows(&state), reversed);
        }
    }
}

#[test]
fn region_mouse_drag_waits_for_its_own_button_on_both_surface_routes() {
    use kaze_capture::screenshot_geometry::LogicalRect as CapRect;
    use kaze_capture::screenshot_region_gesture::DragMode;
    use kaze_capture::ScreenshotRegionOverlay;

    let original = CapRect {
        x: 430,
        y: 330,
        width: 460,
        height: 285,
    };
    for (surface, offset_x) in [("kaze-panel", 0), ("kaze-region-capture:DP-fixture", 1920)] {
        for (selection, mode, start, first, end, expected) in [
            (
                None,
                DragMode::NewSelection,
                (390., 295.),
                (690., 485.),
                (1010., 650.),
                (390, 295, 620, 355),
            ),
            (
                Some(original),
                DragMode::Move,
                (670., 465.),
                (725., 518.),
                (840., 625.),
                (600, 490, 460, 285),
            ),
            (
                Some(original),
                DragMode::RightEdge,
                (890., 465.),
                (970., 465.),
                (1110., 465.),
                (430, 330, 680, 285),
            ),
        ] {
            for other_button in [None, Some(0x111), Some(0x112)] {
                let mut state = ShellGuiState::new();
                state.monitor_w = 1920;
                state.monitor_h = 1080;
                if offset_x != 0 {
                    state.all_output_rects.push((
                        "DP-fixture".into(),
                        OutputRect {
                            x: offset_x,
                            y: 0,
                            width: 1920,
                            height: 1080,
                        },
                    ));
                }
                state.region_overlay = Some(RegionOverlayState {
                    overlay: ScreenshotRegionOverlay::new(
                        CapRect {
                            x: 0,
                            y: 0,
                            width: 1920 + offset_x,
                            height: 1080,
                        },
                        selection.map(|r| CapRect {
                            x: r.x + offset_x,
                            ..r
                        }),
                        true,
                        false,
                    ),
                    backdrop: None,
                    drag_owner: None,
                    hovered_action: None,
                });
                state.open_panel_and_sync(PanelId::Custom("region-capture".into()));
                let pos = |(x, y)| Point { x, y };
                let press = |at, button| InputEvent::Press {
                    position: pos(at),
                    button,
                };
                let release = |at, button| InputEvent::Release {
                    position: pos(at),
                    button,
                };

                assert!(state.handle_input(surface, press(start, 0x110)));
                assert!(state.handle_input(surface, InputEvent::Move(pos(first))));
                let first_rect = state
                    .region_overlay
                    .as_ref()
                    .expect("region remains open")
                    .overlay
                    .valid_selection();
                if let Some(button) = other_button {
                    state.handle_input(surface, press(first, button));
                    state.handle_input(surface, release(first, button));
                }
                let overlay = &state
                    .region_overlay
                    .as_ref()
                    .expect("region remains open")
                    .overlay;
                assert_eq!(overlay.valid_selection(), first_rect);
                assert_eq!(overlay.drag_mode(), mode);
                assert!(
                    !overlay.confirming(),
                    "{surface}, {mode:?}, {other_button:?}"
                );
                assert!(state.handle_input(surface, InputEvent::Move(pos(end))));
                assert!(state.handle_input(surface, release(end, 1)));
                let region = state.region_overlay.as_ref().expect("region remains open");
                assert!(region.drag_owner.is_none());
                assert!(region.overlay.confirming());
                let (x, y, width, height) = expected;
                assert_eq!(
                    region.overlay.valid_selection(),
                    Some(CapRect {
                        x: x + offset_x,
                        y,
                        width,
                        height
                    })
                );

                let key = |key: &str, shift, control| InputEvent::KeyPress {
                    key: key.into(),
                    modifiers: kaze_ui::input::Modifiers {
                        shift,
                        control,
                        ..Default::default()
                    },
                };
                assert!(state.handle_input(surface, key("Right", true, false)));
                assert!(state.handle_input(surface, key("Down", false, true)));
                assert_eq!(
                    state
                        .region_overlay
                        .as_ref()
                        .expect("region remains open")
                        .overlay
                        .valid_selection(),
                    Some(CapRect {
                        x: x + offset_x + 10,
                        y,
                        width,
                        height: height + 1,
                    })
                );
                assert!(state.handle_input(surface, key("Delete", false, false)));
                assert!(state
                    .region_overlay
                    .as_ref()
                    .expect("region remains open")
                    .overlay
                    .valid_selection()
                    .is_none());
                assert!(state.handle_input(surface, key("Escape", false, false)));
                assert!(state.region_overlay.is_none());
                assert!(state.pending_clipboard_ops.is_empty());
                assert!(state.last_region_rect.is_none());
            }
        }
    }
}

#[test]
fn region_non_confirmation_and_escape_keep_distinct_from_button_release() {
    use kaze_capture::screenshot_geometry::LogicalRect as CapRect;
    use kaze_capture::ScreenshotRegionOverlay;
    use std::sync::mpsc::{channel, TryRecvError};

    let desktop = CapRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let a = Point { x: 390., y: 295. };
    let b = Point { x: 690., y: 485. };
    let c = Point { x: 1010., y: 650. };
    let press = |position, button| InputEvent::Press { position, button };
    let release = |position, button| InputEvent::Release { position, button };
    let expected = CapRect {
        x: 390,
        y: 295,
        width: 620,
        height: 355,
    };
    for cancel in [false, true] {
        let mut state = ShellGuiState::new();
        let (tx, rx) = channel();
        state.monitor_w = 1920;
        state.monitor_h = 1080;
        state.all_output_rects.push((
            "DP-fixture".into(),
            OutputRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
        ));
        state.region_overlay = Some(RegionOverlayState {
            overlay: ScreenshotRegionOverlay::new(desktop, None, false, false),
            backdrop: None,
            drag_owner: None,
            hovered_action: None,
        });
        state.open_panel_and_sync(PanelId::Custom("region-capture".into()));
        state.pending_region_geom_tx = Some(tx);
        let surface = "kaze-region-capture:DP-fixture";
        assert!(state.handle_input(surface, press(a, 1)));
        assert!(state.handle_input(surface, InputEvent::Move(b)));
        state.handle_input(surface, press(b, 3));
        state.handle_input(surface, release(b, 0x111));
        assert!(state.region_overlay.is_some());
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        assert!(state.handle_input(surface, InputEvent::Move(c)));
        if cancel {
            assert!(state.handle_input(
                surface,
                InputEvent::KeyPress {
                    key: "Escape".into(),
                    modifiers: Default::default(),
                }
            ));
            assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
            assert!(state.last_region_rect.is_none());
        } else {
            assert!(state.handle_input(surface, release(c, 0x110)));
            assert_eq!(
                rx.try_recv().as_deref(),
                Ok("390,295 620x355\nDP-fixture\n")
            );
            assert_eq!(state.last_region_rect, Some(expected));
        }
        assert!(state.region_overlay.is_none());
        assert!(state.panel_manager.active().is_none());
        assert!(state.pending_clipboard_ops.is_empty());
    }
}

#[test]
fn region_right_button_keeps_its_existing_drag_and_cancel_behaviors() {
    use kaze_capture::screenshot_geometry::LogicalRect as CapRect;
    use kaze_capture::screenshot_region_gesture::DragMode;
    use kaze_capture::ScreenshotRegionOverlay;

    let desktop = CapRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let remembered = CapRect {
        x: 430,
        y: 330,
        width: 460,
        height: 285,
    };
    let inside = Point { x: 620., y: 460. };
    let moved = Point { x: 655., y: 486. };
    let press = |position, button| InputEvent::Press { position, button };
    let release = |position, button| InputEvent::Release { position, button };
    let surface = "kaze-panel";
    let mut state = ShellGuiState::new();
    state.monitor_w = 1920;
    state.monitor_h = 1080;
    for selection in [None, Some(remembered)] {
        state.region_overlay = Some(RegionOverlayState {
            overlay: ScreenshotRegionOverlay::new(desktop, selection, true, false),
            backdrop: None,
            drag_owner: None,
            hovered_action: None,
        });
        state.open_panel_and_sync(PanelId::Custom("region-capture".into()));
        assert!(state.handle_input(surface, press(inside, 3)));
        if selection.is_none() {
            assert!(state.region_overlay.is_none());
            continue;
        }
        assert!(state.handle_input(surface, InputEvent::Move(moved)));
        state.handle_input(surface, press(moved, 0x110));
        state.handle_input(surface, release(moved, 0x110));
        assert_eq!(
            state
                .region_overlay
                .as_ref()
                .expect("region remains open")
                .overlay
                .drag_mode(),
            DragMode::Move
        );
        assert!(state.handle_input(surface, release(moved, 0x111)));
        let overlay = &state
            .region_overlay
            .as_ref()
            .expect("region remains open")
            .overlay;
        assert!(overlay.confirming());
        assert_eq!(
            overlay.valid_selection(),
            Some(CapRect {
                x: 465,
                y: 356,
                ..remembered
            })
        );
    }
    assert!(state.pending_clipboard_ops.is_empty());
    assert!(state.last_region_rect.is_none());
}

#[test]
fn classic_wallpaper_keyboard_reveal_keeps_selected_caption_unclipped() {
    for scale in [1.0, 1.5] {
        let mut state = ShellGuiState::new();
        state.settings.config = Default::default();
        state.motion.sync_config(false, 1.0, true);
        state.settings.config.shell.corner_radius_scale = 1.0;
        state.settings.config.shell.popup_borders = true;
        state.settings.config.shell.card_borders = true;
        state.settings.config.shell.button_borders = true;
        state.settings.config.accessibility.ui_scale = scale;
        state.settings.config.shell.panel.wallpaper_show_names = true;
        state.wallpaper_panel.set_items(
            (0..25)
                .map(|idx| kaze_shell_panels::wallpaper_panel::WallpaperEntry {
                    path: format!("color:#{:02x}8080", 40 + idx * 5),
                    name: format!("Wall {idx}"),
                    active: false,
                })
                .collect(),
        );
        state.open_panel_and_sync(PanelId::Custom("wallpaper".into()));
        let _ = state.render_surface_specs(1920, 1080);
        let first_h = state
            .last_panel_hits
            .iter()
            .find(|h| h.id == "wallpaper:0")
            .expect("first tile")
            .rect
            .height;
        for _ in 0..3 {
            assert!(state.handle_input("kaze-panel", panel_key("ArrowDown", false)));
        }
        assert!(state.wallpaper_panel.scroll_offset >= 1);
        let _ = state.render_surface_specs(1920, 1080);
        let selected_h = state
            .last_panel_hits
            .iter()
            .find(|h| h.id == "wallpaper:15")
            .expect("row 3 tile")
            .rect
            .height;
        assert!(
            (selected_h - first_h).abs() < 0.01,
            "scale={scale}: selected_h={selected_h} first_h={first_h}"
        );
    }
}

#[test]
fn stale_cc_tab_blocks_fresh_pointer_hits_on_hidden_tab_controls() {
    let (mut state, _temp) = cc_key_page_state(false);
    let slider = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "slider:volume")
        .expect("volume slider")
        .rect;
    let home_tab = state
        .last_panel_hits
        .iter()
        .find(|h| h.id == "tab:home")
        .expect("home tab")
        .rect;
    let slider_pt = Point {
        x: slider.x + slider.width * 0.9,
        y: slider.y + slider.height * 0.5,
    };
    state
        .handle_action("panel-open cc network")
        .expect("switch to network via ipc");
    assert_eq!(state.control_center.active_tab, ControlCenterTab::Network);
    assert!(state.cc_tab_hits_stale);
    assert!(state.panel_hit(slider_pt).is_none());
    let before_vol = state.audio_volume;
    let _ = state.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: slider_pt,
            button: 0x110,
        },
    );
    let _ = state.handle_input(
        "kaze-panel",
        InputEvent::Scroll {
            position: slider_pt,
            dx: 0.0,
            dy: -1.0,
        },
    );
    assert_eq!(state.audio_volume, before_vol);
    assert!(state.panel_slider.is_none());
    assert_eq!(
        state
            .panel_hit(center_point(home_tab))
            .map(|h| h.id.as_str()),
        Some("tab:home")
    );
}
