#![deny(clippy::unwrap_used)]

use kaze_app::application_ipc::ApplicationIpc;
use kaze_app::application_services::BackendServices;
use kaze_app::application_ui::{UiStatusSnapshot, UiSurfaceHost};
use kaze_app::live_backends::LiveBackendEvent;
use kaze_app::live_compositor::{parse_niri_windows, relative_workspace_selector, CompositorKind};
use kaze_app::live_features::spawn_detached_shell_command;
use kaze_app::live_services::backlight_percent;
use kaze_app::shell_gui::ShellGuiState;
use kaze_config::config_types::{BarConfig, Config};
use kaze_core::core::poll_source::PollFd;
use kaze_ipc::IpcService;
use kaze_launcher::launcher_provider::LauncherResult;
use kaze_shell_bar::bar::Workspace;
use kaze_shell_panels::clipboard_panel::ClipboardEntry;
use kaze_shell_panels::control_center::{ControlCenter, ControlCenterAction, ControlCenterTab};
use kaze_shell_panels::launcher_panel::LauncherPanel;
use kaze_shell_panels::notification_toast::NotificationToast;
use kaze_shell_panels::panel_manager::PanelId;
use kaze_shell_panels::switcher::{Switcher, SwitcherAction};
use kaze_shell_panels::wallpaper_panel::{WallpaperEntry, WallpaperPanel};
use kaze_shell_session::session_menu::SessionAction;
use kaze_shell_session::settings_window::{SettingValueType, SettingsTab, SettingsWindow};
use kaze_shell_wayland::Anchor;
use kaze_ui::geometry::{Point, Rect};
use kaze_ui::input::{InputEvent, Modifiers, TextEvent};
use kaze_ui::paint::DrawCommand;
use kaze_ui::ThemeStyle;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn session_ipc_dispatches_to_ui_and_blocks_during_pending_lock() {
    struct SpyHost {
        locked: AtomicBool,
        actions: Mutex<Vec<String>>,
    }
    impl UiSurfaceHost for SpyHost {
        fn dispatch_action(&self, action: &str) -> Result<(), String> {
            self.actions.lock().expect("lock").push(action.to_owned());
            Ok(())
        }
        fn status_snapshot(&self) -> Result<UiStatusSnapshot, String> {
            Ok(UiStatusSnapshot {
                bar_visible: true,
                panel_open: false,
                active_panel_id: None,
                locked: self.locked.load(Ordering::Acquire),
                workspace_alerts: Vec::new(),
                ..UiStatusSnapshot::default()
            })
        }
    }

    let tmp = tempfile::tempdir().expect("tmp");
    let sock = tmp.path().join("ipc.sock");
    let backends = Rc::new(RefCell::new(
        BackendServices::new_headless(tmp.path().join("cfg")).expect("backends"),
    ));
    let shutdown = Arc::new(AtomicBool::new(false));
    let host = Arc::new(SpyHost {
        locked: AtomicBool::new(false),
        actions: Mutex::new(Vec::new()),
    });
    let host_dyn: Arc<dyn UiSurfaceHost> = host.clone();
    let ipc = ApplicationIpc::new(
        &sock,
        Rc::clone(&backends),
        Some(host_dyn),
        Arc::clone(&shutdown),
    )
    .expect("bind");

    let reply = ipc.service().execute("session logout");
    assert_eq!(reply, "ok\n");
    assert!(!shutdown.load(Ordering::Acquire));
    assert_eq!(
        host.actions.lock().expect("lock").as_slice(),
        &["session logout".to_owned()]
    );

    host.locked.store(true, Ordering::Release);
    let denied_shot = ipc.service().execute("screenshot-fullscreen");
    assert_eq!(
        denied_shot,
        "error: screenshot refused while session is locked\n"
    );
    let denied_shutdown = ipc.service().execute("session shutdown");
    assert_eq!(
        denied_shutdown,
        "error: cannot perform session action while session is locked\n"
    );
}

#[test]
fn ipc_poll_fds_cover_delayed_client_writes() {
    let tmp = tempfile::tempdir().expect("tmp");
    let sock = tmp.path().join("delayed.sock");
    let mut service = IpcService::new();
    service.start_at(&sock).expect("start");

    let mut client = UnixStream::connect(&sock).expect("connect");
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("timeout");

    let mut fds = Vec::new();
    service.append_poll_fds(&mut fds);
    assert_eq!(fds.len(), 1);
    fds[0].revents = libc::POLLIN;
    service.dispatch_poll(&fds);

    let mut after_accept = Vec::new();
    service.append_poll_fds(&mut after_accept);
    assert_eq!(after_accept.len(), 2);

    client.write_all(b"status\n").expect("write");
    client.shutdown(Shutdown::Write).expect("shutdown write");
    let mut ready = vec![
        PollFd {
            fd: after_accept[0].fd,
            events: after_accept[0].events,
            revents: 0,
        },
        PollFd {
            fd: after_accept[1].fd,
            events: after_accept[1].events,
            revents: libc::POLLIN,
        },
    ];
    service.dispatch_poll(&ready);
    ready.clear();

    let mut response = String::new();
    client.read_to_string(&mut response).expect("read");
    assert!(!response.is_empty());
}

#[test]
fn detached_shell_command_leaves_no_zombies() {
    let my_pid = std::process::id().to_string();
    let count_my_zombies = || -> usize {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return 0;
        };
        entries
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .chars()
                    .all(|ch| ch.is_ascii_digit())
            })
            .filter(|entry| {
                std::fs::read_to_string(entry.path().join("stat")).is_ok_and(|stat| {
                    stat.rfind(')').is_some_and(|rparen| {
                        let mut parts = stat[rparen + 2..].split_whitespace();
                        parts.next() == Some("Z") && parts.next() == Some(my_pid.as_str())
                    })
                })
            })
            .count()
    };

    spawn_detached_shell_command("true").expect("spawn");
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(count_my_zombies(), 0);
}

#[test]
fn compositor_parsers_and_backlight_edge_cases() {
    let niri = r#"{"Ok":{"Windows":[{"id":42,"app_id":"kitty","title":"Shell","workspace_id":3,"is_focused":true}]}}"#;
    let windows = parse_niri_windows(niri);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].id, "42");
    assert_eq!(windows[0].app_id, "kitty");

    let sway_ws = Workspace {
        id: 4,
        name: "4:web".to_owned(),
        active: false,
        ..Default::default()
    };
    assert_eq!(
        relative_workspace_selector(&CompositorKind::Sway, &sway_ws),
        "4:web"
    );
    assert_eq!(backlight_percent(50, 0), None);
    assert_eq!(backlight_percent(50, 100), Some(50));
}

#[test]
fn clipboard_launcher_control_center_switcher_toast_and_wallpaper_regressions() {
    let mut gui = ShellGuiState::new();
    gui.clipboard.entries = vec![
        ClipboardEntry {
            text: "first".into(),
            pinned: false,
        },
        ClipboardEntry {
            text: "second".into(),
            pinned: false,
        },
    ];
    let _ = gui.handle_action("panel-open clipboard");
    gui.dirty = false;
    let handled = gui.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "ArrowDown".into(),
            modifiers: Modifiers::default(),
        },
    );
    assert!(handled);
    assert!(gui.dirty);
    assert_eq!(gui.panel_manager.active(), Some(&PanelId::Clipboard));
    assert_eq!(gui.clipboard.selected, 1);

    let mut launcher = LauncherPanel::default();
    launcher.set_results(vec![LauncherResult {
        id: "app://one".into(),
        provider_id: "Applications".into(),
        title: "One".into(),
        score: 100.0,
        ..LauncherResult::default()
    }]);
    launcher.search("ab");
    let _ = launcher.handle_input(&InputEvent::KeyPress {
        key: "BackSpace".into(),
        modifiers: Modifiers::default(),
    });
    assert_eq!(launcher.query(), "a");
    let right_click = launcher.handle_pointer(
        InputEvent::Press {
            position: Point { x: 40.0, y: 72.0 },
            button: 0x111,
        },
        Rect {
            x: 0.0,
            y: 0.0,
            width: 560.0,
            height: 480.0,
        },
    );
    assert_eq!(right_click, None);

    let mut cc = ControlCenter {
        active_tab: ControlCenterTab::Audio,
        ..ControlCenter::default()
    };
    let cc_bounds = Rect {
        x: 0.0,
        y: 0.0,
        width: 420.0,
        height: 520.0,
    };
    let mic_slide = cc.handle_pointer(
        InputEvent::Press {
            position: Point { x: 210.0, y: 170.0 },
            button: 0x110,
        },
        cc_bounds,
    );
    assert!(matches!(mic_slide, Some(ControlCenterAction::MicVolume(_))));
    let _ = cc.handle_pointer(
        InputEvent::Release {
            position: Point { x: 210.0, y: 170.0 },
            button: 0x110,
        },
        cc_bounds,
    );
    let mic_mute = cc.handle_pointer(
        InputEvent::Press {
            position: Point { x: 210.0, y: 280.0 },
            button: 0x110,
        },
        cc_bounds,
    );
    assert_eq!(mic_mute, Some(ControlCenterAction::ToggleMicMute));
    cc.active_tab = ControlCenterTab::Home;
    assert_eq!(
        cc.handle_pointer(
            InputEvent::Press {
                position: Point { x: 50.0, y: 100.0 },
                button: 0x111,
            },
            cc_bounds,
        ),
        None
    );

    let mut switcher = Switcher {
        windows: (0..6)
            .map(|i| (format!("win-{i}"), format!("Win {i}")))
            .collect(),
        selected: 5,
    };
    let sw_bounds = Rect {
        x: 0.0,
        y: 0.0,
        width: 560.0,
        height: 180.0,
    };
    assert_eq!(
        switcher.handle_input(
            &InputEvent::Press {
                position: Point { x: 20.0, y: 20.0 },
                button: 0x111,
            },
            sw_bounds,
        ),
        None
    );
    let (_, sw_draw) = switcher.render(&ThemeStyle::dark_default(), sw_bounds);
    for region in &sw_draw.hit_regions {
        assert!(region.rect.x + region.rect.width <= sw_bounds.width + 0.5);
    }
    switcher.set_windows(vec![("win-0".into(), "Win 0".into())]);
    assert_eq!(
        switcher.handle_key("Enter"),
        Some(SwitcherAction::Focus("win-0".into()))
    );

    let mut notif = NotificationToast::default();
    notif.items.push(kaze_notification::Notification {
        id: 1,
        ..kaze_notification::Notification::default()
    });
    assert!(!notif.handle_pointer(
        InputEvent::Press {
            position: Point { x: 350.0, y: 16.0 },
            button: 0x111,
        },
        Rect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 460.0,
        },
    ));
    assert_eq!(notif.items.len(), 1);

    let mut wp = WallpaperPanel::default();
    wp.set_items(vec![
        WallpaperEntry {
            path: "/a.png".into(),
            name: "alpha".into(),
            active: false,
        },
        WallpaperEntry {
            path: "/b.png".into(),
            name: "beta".into(),
            active: false,
        },
        WallpaperEntry {
            path: "/c.png".into(),
            name: "gamma".into(),
            active: false,
        },
    ]);
    wp.query = "gamma".into();
    wp.selected = 0;
    let wp_draw = wp.paint_styled(&ThemeStyle::dark_default(), 640.0);
    let highlighted = wp_draw
        .commands
        .iter()
        .any(|cmd| matches!(cmd, DrawCommand::FillRect { rect, .. } if rect.y >= 88.0));
    assert!(highlighted);
}

#[test]
fn settings_polkit_session_menu_bar_and_notification_metadata_regressions() {
    let mut settings = SettingsWindow::new(Config::default());
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        width: 720.0,
        height: 520.0,
    };
    for _ in 0..500 {
        let _ = settings.handle_pointer(
            InputEvent::Scroll {
                position: Point { x: 300.0, y: 200.0 },
                dx: 0.0,
                dy: -1.0,
            },
            bounds,
        );
    }
    let (_, after_draw) = settings.render(&ThemeStyle::dark_default(), bounds);
    assert!(after_draw
        .hit_regions
        .iter()
        .any(|h| h.id.starts_with("setting-")));

    let mut settings2 = SettingsWindow::new(Config::default());
    settings2.select_tab(SettingsTab::Bar);
    let bar_entries: Vec<_> = settings2
        .registry()
        .into_iter()
        .filter(|e| e.section == SettingsTab::Bar)
        .collect();
    let num_idx = bar_entries
        .iter()
        .position(|e| e.value_type == SettingValueType::Number)
        .expect("numeric bar setting");
    let y = 46.0 + num_idx as f32 * 52.0 + 18.0;
    let _ = settings2.handle_pointer(
        InputEvent::Press {
            position: Point { x: 660.0, y },
            button: 0x110,
        },
        bounds,
    );
    let _ = settings2.handle_pointer(
        InputEvent::Release {
            position: Point { x: 660.0, y },
            button: 0x110,
        },
        bounds,
    );
    let patches = settings2.drain_patches();
    assert!(patches.first().is_some_and(|p| p.value.is_u64()));

    let mut gui = ShellGuiState::new();
    let _ = gui.handle_action("settings-open");
    gui.dirty = false;
    assert!(gui.handle_input(
        "kaze-panel",
        InputEvent::Scroll {
            position: Point { x: 300.0, y: 200.0 },
            dx: 0.0,
            dy: -1.0,
        },
    ));
    assert!(gui.dirty);

    gui.polkit.identities = vec!["uid:1000".into()];
    gui.panel_manager.open(PanelId::Custom("polkit".into()));
    let _ = gui.handle_input(
        "kaze-panel",
        InputEvent::TextInput(TextEvent::Commit("secret".into())),
    );
    assert!(!gui.polkit.password_mask().is_empty());
    let _ = gui.handle_action("panel-open launcher");
    assert!(gui.polkit.password_mask().is_empty());

    gui.session_menu.require_confirmation = true;
    let _ = gui.handle_action("panel-open session");
    gui.dirty = false;
    assert!(gui.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "5".into(),
            modifiers: Modifiers::default(),
        },
    ));
    assert!(gui.dirty);
    assert_eq!(
        gui.session_menu.pending_confirm,
        Some(SessionAction::Shutdown)
    );
    let (_, sm_draw) = gui.session_menu.render(
        &ThemeStyle::dark_default(),
        Rect {
            x: 0.0,
            y: 0.0,
            width: 520.0,
            height: 310.0,
        },
    );
    let confirm_text = sm_draw
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            DrawCommand::Text { text, .. } if text.contains("Confirm") => Some(text.as_str()),
            _ => None,
        })
        .next();
    assert!(confirm_text.is_some_and(|text| text.contains("Shutdown")));

    gui.settings.config.bars = vec![BarConfig {
        position: "bottom".into(),
        ..BarConfig::default()
    }];
    let specs = gui.render_surface_specs(1920, 1080);
    let bar = specs
        .iter()
        .find(|(spec, _)| spec.id == "kaze-bar")
        .expect("bar spec");
    assert!(bar.0.anchor.contains(Anchor::BOTTOM));
    assert!(!bar.0.anchor.contains(Anchor::TOP));

    let tmp = tempfile::tempdir().expect("tmp");
    let mut services = BackendServices::new_headless(tmp.path().join("cfg")).expect("services");
    let mut map = HashMap::new();
    gui.apply_live_events(
        vec![LiveBackendEvent::NotificationAdded {
            id: 7,
            reply: None,
            app_name: "Mail".into(),
            summary: "Urgent".into(),
            body: "Check inbox".into(),
            icon: String::new(),
            icon_is_app_icon: false,
            image: None,
            image_bytes: None,
            actions: vec![("reply".into(), "Reply".into())],
            urgency: 2,
            transient: false,
            resident: false,
            category: String::new(),
            desktop_entry: String::new(),
            sender: String::new(),
            timeout_ms: 9000,
        }],
        Some(&mut services),
        &mut map,
    );
    let stored = services.notifications.all().front().expect("notification");
    assert_eq!(stored.data.urgency, kaze_notification::Urgency::Critical);
    assert_eq!(stored.data.timeout, 9000);
    assert_eq!(
        stored.data.actions,
        vec!["reply".to_owned(), "Reply".to_owned()]
    );
}
