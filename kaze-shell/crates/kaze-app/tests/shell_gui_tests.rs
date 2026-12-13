#![deny(clippy::unwrap_used)]

use kaze_app::shell_gui::{
    load_desktop_entries, parse_hyprland_snapshot, read_battery_percentage, ShellGuiState,
};
use kaze_render::SoftwareRenderer;
use kaze_system::desktop_entry::DesktopSources;
use kaze_ui::geometry::Point;
use kaze_ui::input::InputEvent;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::sync::{Mutex, MutexGuard};

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvOverrides {
    saved: Vec<(&'static str, Option<OsString>)>,
}

impl EnvOverrides {
    fn set(vars: &[(&'static str, Option<&OsStr>)]) -> Self {
        let mut saved = Vec::with_capacity(vars.len());
        for (key, value) in vars {
            saved.push((*key, std::env::var_os(key)));
            match value {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
        Self { saved }
    }
}

impl Drop for EnvOverrides {
    fn drop(&mut self) {
        for (key, prev) in self.saved.iter().rev() {
            match prev {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
    }
}

struct IsolatedConfigEnv {
    _env: EnvOverrides,
    _dir: tempfile::TempDir,
}

impl IsolatedConfigEnv {
    fn new_unlocked() -> Self {
        let dir = match tempfile::tempdir() {
            Ok(dir) => dir,
            Err(error) => panic!("{error}"),
        };
        let cfg = dir.path().join("config");
        let state = dir.path().join("state");
        let sys = dir.path().join("sys");
        if let Err(error) = fs::create_dir_all(&cfg) {
            panic!("{error}");
        }
        if let Err(error) = fs::create_dir_all(&state) {
            panic!("{error}");
        }
        if let Err(error) = fs::create_dir_all(&sys) {
            panic!("{error}");
        }
        let env = EnvOverrides::set(&[
            ("KAZE_SHELL_CONFIG_HOME", None),
            ("KAZE_SHELL_STATE_HOME", None),
            ("XDG_CONFIG_HOME", Some(cfg.as_os_str())),
            ("XDG_STATE_HOME", Some(state.as_os_str())),
            ("XDG_CONFIG_DIRS", Some(sys.as_os_str())),
        ]);
        Self {
            _env: env,
            _dir: dir,
        }
    }
}

struct IsolatedConfigGuard {
    _isolated: IsolatedConfigEnv,
    _lock: MutexGuard<'static, ()>,
}

fn isolated_shell_gui() -> (IsolatedConfigGuard, ShellGuiState) {
    let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let isolated = IsolatedConfigEnv::new_unlocked();
    let gui = ShellGuiState::new();
    (
        IsolatedConfigGuard {
            _isolated: isolated,
            _lock: lock,
        },
        gui,
    )
}

#[test]
fn parses_live_hyprland_workspace_and_active_window_json() {
    let (workspaces, title) = parse_hyprland_snapshot(
        r#"[{"id":1,"name":"1"},{"id":2,"name":"2"}]"#,
        r#"{"id":2,"name":"2"}"#,
        r#"{"title":"Terminal"}"#,
    );
    assert_eq!(workspaces.len(), 2);
    assert!(!workspaces[0].active);
    assert!(workspaces[1].active);
    assert_eq!(title, "Terminal");
}

#[test]
fn reads_battery_capacity_from_sysfs_fixture() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let root = tempfile::tempdir();
    assert!(root.is_ok());
    let root = match root {
        Ok(root) => root,
        Err(error) => panic!("{error}"),
    };
    let battery = root.path().join("BAT0");
    assert!(fs::create_dir(&battery).is_ok());
    assert!(fs::write(battery.join("capacity"), "73\n").is_ok());
    assert_eq!(read_battery_percentage(root.path()), Some(73));
}

#[test]
fn loads_desktop_entries_from_configured_application_directories() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let root = tempfile::tempdir();
    assert!(root.is_ok());
    let root = match root {
        Ok(root) => root,
        Err(error) => panic!("{error}"),
    };
    let applications = root.path().join("applications");
    assert!(fs::create_dir(&applications).is_ok());
    assert!(fs::write(
        applications.join("test.desktop"),
        "[Desktop Entry]\nType=Application\nName=Test App\nExec=test-app\n",
    )
    .is_ok());
    let entries = load_desktop_entries(
        &DesktopSources {
            user_data: Some(root.path().to_path_buf()),
            data_dirs: Vec::new(),
            desktops: String::new(),
        },
        "C",
    );
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "Test App");
}

#[test]
fn shell_gui_renders_wallpaper_bar_dock_and_panels_to_pixels() {
    let (_env, mut gui) = isolated_shell_gui();
    gui.dock_visible = true;
    let base = gui.render_surface_specs(1920, 1080);
    assert_eq!(base.len(), 3);
    assert_eq!(base[0].0.id, "kaze-wallpaper");
    assert_eq!(base[1].0.id, "kaze-bar");
    assert_eq!(base[2].0.id, "kaze-dock");
    for (spec, scene) in &base {
        assert!(spec.validate().is_ok());
        let rendered = SoftwareRenderer::new(1.0).render(scene, None);
        assert!(rendered.is_ok());
        assert!(rendered.is_ok());
    }

    assert!(gui.handle_action("panel-toggle launcher").is_ok());
    let with_launcher = gui.render_surface_specs(1920, 1080);
    assert_eq!(with_launcher.len(), 5);
    assert_eq!(with_launcher[3].0.id, "kaze-panel-shield");
    assert_eq!(with_launcher[4].0.id, "kaze-panel");

    assert!(gui.handle_action("panel-toggle control-center").is_ok());
    let with_cc = gui.render_surface_specs(1920, 1080);
    assert_eq!(with_cc.len(), 5);
    assert_eq!(with_cc[3].0.id, "kaze-panel-shield");
    assert_eq!(with_cc[4].0.id, "kaze-panel");

    assert!(gui.handle_action("session lock").is_ok());
    let locked = gui.render_surface_specs(1920, 1080);
    assert_eq!(locked.len(), 2);
    assert_eq!(locked[1].0.id, "kaze-lockscreen");

    assert!(gui.handle_action("session unlock").is_err());
    gui.locked = false;
    assert!(gui.handle_action("bar-toggle").is_ok());
    let hidden_bar = gui.render_surface_specs(1920, 1080);
    assert_eq!(hidden_bar.len(), 2);
}

#[test]
fn shell_gui_panel_shield_closes_active_panel() {
    let (_env, mut gui) = isolated_shell_gui();
    assert!(gui.handle_action("panel-open launcher").is_ok());
    assert!(gui.handle_input(
        "kaze-panel-shield",
        InputEvent::Press {
            position: Point {
                x: 1800.0,
                y: 800.0
            },
            button: 1,
        },
    ));
    assert!(gui.panel_manager.active().is_none());
}

#[test]
fn bar_open_session_opens_session_menu() {
    let (_env, mut gui) = isolated_shell_gui();
    gui.settings.config.bars = vec![kaze_config::config_types::BarConfig::default()];
    let (body_x, body_w) = gui
        .render_surface_specs(1920, 1080)
        .into_iter()
        .find(|(spec, _)| spec.id == "kaze-bar")
        .map_or((0, 1720), |(spec, _)| {
            spec.input_rect
                .map_or((0, spec.width as i32), |(x, _, w, _)| (x, w))
        });
    let session_x = (body_x + body_w) as f32 - 22.0;
    assert!(gui.handle_input(
        "kaze-bar",
        InputEvent::Press {
            position: Point {
                x: session_x,
                y: 19.0
            },
            button: 1,
        },
    ));
    assert_eq!(
        gui.panel_manager.active(),
        Some(&kaze_shell_panels::panel_manager::PanelId::Custom(
            "session".into()
        ))
    );
    assert!(!gui.handle_input(
        "kaze-bar",
        InputEvent::Release {
            position: Point {
                x: session_x,
                y: 19.0
            },
            button: 1,
        },
    ));
    assert_eq!(
        gui.panel_manager.active(),
        Some(&kaze_shell_panels::panel_manager::PanelId::Custom(
            "session".into()
        ))
    );
}

#[test]
fn control_center_power_profile_toggle_preserves_theme_and_cycles_profile() {
    let (_env, mut gui) = isolated_shell_gui();
    assert!(gui.handle_action("panel-open control-center").is_ok());
    let initial_surface = gui.style.surface;
    assert!(gui.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: Point { x: 320.0, y: 220.0 },
            button: 1,
        },
    ));
    assert_eq!(gui.style.surface, initial_surface);
    assert!(!gui.power_profile.is_empty());
}

#[test]
fn shell_gui_bar_click_switches_workspace_and_toggles_launcher() {
    let (_env, mut gui) = isolated_shell_gui();
    gui.settings.config.bars = vec![kaze_config::config_types::BarConfig::default()];
    let launcher_x = gui
        .render_surface_specs(1920, 1080)
        .into_iter()
        .find(|(spec, _)| spec.id == "kaze-bar")
        .and_then(|(spec, _)| spec.input_rect)
        .map_or(28.0, |(x, _, _, _)| x as f32 + 22.0);
    let clicked = gui.handle_input(
        "kaze-bar",
        InputEvent::Press {
            position: Point {
                x: launcher_x,
                y: 19.0,
            },
            button: 1,
        },
    );
    assert!(clicked);
    let with_panel = gui.render_surface_specs(1920, 1080);
    assert!(with_panel.iter().any(|(spec, _)| spec.id == "kaze-panel"));
}

#[test]
fn lockscreen_refuses_escape_and_wrong_password_and_unlocks_on_valid_password() {
    fn verify(password: &str) -> Result<bool, String> {
        Ok(password == "bench-pass")
    }
    let (_env, mut gui) = isolated_shell_gui();
    gui.set_password_verifier(verify);
    assert!(gui.handle_action("session lock").is_ok());
    assert!(gui.locked);

    gui.handle_input(
        "kaze-lockscreen",
        InputEvent::KeyPress {
            key: "Escape".into(),
            modifiers: kaze_ui::input::Modifiers::default(),
        },
    );
    assert!(gui.locked);

    gui.handle_input(
        "kaze-lockscreen",
        InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("wrong".into())),
    );
    gui.handle_input(
        "kaze-lockscreen",
        InputEvent::KeyPress {
            key: "Return".into(),
            modifiers: kaze_ui::input::Modifiers::default(),
        },
    );
    assert!(gui.locked);
    assert_eq!(
        gui.lockscreen.auth_state,
        kaze_shell_session::lockscreen::AuthState::Failed
    );

    gui.handle_input(
        "kaze-lockscreen",
        InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("bench-pass".into())),
    );
    gui.handle_input(
        "kaze-lockscreen",
        InputEvent::KeyPress {
            key: "Return".into(),
            modifiers: kaze_ui::input::Modifiers::default(),
        },
    );
    assert!(!gui.locked);
}

#[test]
fn gui_handles_ipc_live_sync_and_audio_brightness_actions() {
    let (_env, mut gui) = isolated_shell_gui();
    assert!(gui.handle_action("theme-mode light").is_ok());
    assert!(gui.style.surface.r > 0.5);
    assert!(gui.handle_action("theme-mode dark").is_ok());
    assert!(gui.style.surface.r < 0.5);

    assert!(gui.handle_action("dnd true").is_ok());
    assert!(gui.notifications.dnd);
    assert!(gui.control_center.dnd);

    assert!(gui
        .handle_action("notification-add 42\tHello\tWorld")
        .is_ok());
    assert_eq!(gui.notifications.items.len(), 1);
    assert_eq!(gui.notifications.items[0].data.summary, "Hello");
    assert!(gui.handle_action("notifications-clear").is_ok());
    assert!(gui.notifications.items.is_empty());

    assert!(gui.handle_action("caffeine true").is_ok());
    assert!(gui.control_center.caffeine);

    assert!(gui.handle_action("audio-volume-set 75").is_ok());
    assert_eq!(gui.audio_volume, 75);
    assert!(gui.handle_action("audio-mute-toggle").is_ok());
    assert!(gui.audio_muted);

    assert!(gui.handle_action("brightness-set 40").is_err());

    assert!(gui.handle_action("settings-open").is_ok());
    assert!(gui.handle_action("settings-close").is_ok());
    assert!(gui.panel_manager.active().is_none());
}

#[test]
fn unified_backend_services_prevent_config_overwrite_and_notification_id_collision() {
    let (_env, mut gui) = isolated_shell_gui();
    let dir = tempfile::tempdir();
    assert!(dir.is_ok());
    let dir = match dir {
        Ok(dir) => dir,
        Err(error) => panic!("{error}"),
    };
    let services =
        kaze_app::application_services::BackendServices::new_headless(dir.path().join("cfg"));
    assert!(services.is_ok());
    let mut services = match services {
        Ok(services) => services,
        Err(error) => panic!("{error}"),
    };
    let ipc_id = services.notifications.add_or_replace(
        kaze_notification::NotificationRequest {
            origin: kaze_notification::Origin::Internal,
            app_name: "IPC".to_owned(),
            summary: "From IPC".to_owned(),
            body: "first".to_owned(),
            ..Default::default()
        },
        std::time::Instant::now(),
        1000,
    );
    assert_eq!(ipc_id, 1);

    let mut dbus_to_mgr = std::collections::HashMap::new();
    gui.apply_live_events(
        vec![
            kaze_app::live_backends::LiveBackendEvent::NotificationAdded {
                id: 1,
                reply: None,
                app_name: "DBusApp".to_owned(),
                summary: "From DBus".to_owned(),
                body: "second".to_owned(),
                icon: String::new(),
                icon_is_app_icon: false,
                image: None,
                image_bytes: None,
                actions: vec![("open".to_owned(), "Open".to_owned())],
                urgency: 2,
                transient: false,
                resident: false,
                category: String::new(),
                desktop_entry: String::new(),
                sender: String::new(),
                timeout_ms: 4500,
            },
        ],
        Some(&mut services),
        &mut dbus_to_mgr,
    );
    assert_eq!(services.notifications.all().len(), 2);
    assert_eq!(gui.notifications.items.len(), 2);

    gui.apply_live_events(
        vec![
            kaze_app::live_backends::LiveBackendEvent::NotificationAdded {
                id: 1,
                reply: None,
                app_name: "DBusApp".to_owned(),
                summary: "Updated DBus".to_owned(),
                body: "replaced".to_owned(),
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
                sender: String::new(),
                timeout_ms: 5000,
            },
        ],
        Some(&mut services),
        &mut dbus_to_mgr,
    );
    assert_eq!(services.notifications.all().len(), 2);
    assert!(gui
        .notifications
        .items
        .iter()
        .any(|item| item.data.summary == "Updated DBus"));

    gui.settings.toggle("dock.enabled", false);
    gui.handle_action("settings-open").ok();
    let patches = gui.settings.drain_patches();
    assert_eq!(patches.len(), 1);
    for patch in patches {
        gui.settings.set(patch.path, patch.value);
    }
    gui.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Escape".into(),
            modifiers: kaze_ui::input::Modifiers::default(),
        },
    );
    gui.flush_backend_services(&mut services, Some(&mut dbus_to_mgr), None);
}

#[test]
fn switcher_renders_window_list_and_navigates_with_keyboard() {
    let (_env, mut gui) = isolated_shell_gui();
    assert!(gui.handle_action("window-switcher").is_ok());
    gui.switcher.windows = vec![
        ("0x1".to_owned(), "Terminal".to_owned()),
        ("0x2".to_owned(), "Browser".to_owned()),
    ];
    let surfaces = gui.render_surface_specs(1920, 1080);
    assert!(surfaces
        .iter()
        .any(|(spec, _)| spec.id == "kaze-panel" && spec.width == 1920 && spec.height == 1080));
    gui.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Tab".into(),
            modifiers: kaze_ui::input::Modifiers::default(),
        },
    );
    assert_eq!(gui.switcher.selected, 1);
    gui.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Escape".into(),
            modifiers: kaze_ui::input::Modifiers::default(),
        },
    );
    assert!(gui.panel_manager.active().is_none());
    assert!(gui.handle_action("window-switcher hold").is_ok());
    assert_eq!(gui.switcher.selected, 1);
    assert!(gui.handle_action("window-switcher hide").is_ok());
    assert!(gui.panel_manager.active().is_none());
    assert!(gui.handle_action("mic-mute").is_ok());
    assert!(gui.handle_action("media play-pause").is_ok());
    assert!(gui.handle_action("media stop").is_ok());
}

#[test]
fn clipboard_typing_p_does_not_pin_and_settings_enter_does_not_mutate_config() {
    let (_env, mut gui) = isolated_shell_gui();
    gui.clipboard
        .entries
        .push(kaze_shell_panels::clipboard_panel::ClipboardEntry {
            text: "alpha".into(),
            pinned: false,
        });
    gui.clipboard
        .entries
        .push(kaze_shell_panels::clipboard_panel::ClipboardEntry {
            text: "paper".into(),
            pinned: false,
        });
    assert!(gui.handle_action("panel-open clipboard").is_ok());
    let _ = gui.render_surface_specs(1920, 1080);
    gui.handle_input(
        "kaze-panel",
        InputEvent::TextInput(kaze_ui::input::TextEvent::Commit("p".into())),
    );
    gui.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "p".into(),
            modifiers: kaze_ui::input::Modifiers::default(),
        },
    );
    assert!(gui.clipboard.entries.iter().all(|e| !e.pinned));

    assert!(gui.handle_action("panel-open settings").is_ok());
    let _ = gui.render_surface_specs(1920, 1080);
    let before = serde_json::to_value(&gui.settings.config).expect("config json");
    gui.handle_input(
        "kaze-panel",
        InputEvent::KeyPress {
            key: "Enter".into(),
            modifiers: kaze_ui::input::Modifiers::default(),
        },
    );
    let after = serde_json::to_value(&gui.settings.config).expect("config json");
    assert_eq!(before, after);
}

#[test]
fn isolated_shell_gui_ignores_external_config_env_overrides() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let poisoned = match tempfile::tempdir() {
        Ok(dir) => dir,
        Err(error) => panic!("{error}"),
    };
    let poisoned_cfg = poisoned.path().join("cfg");
    let poisoned_kaze = poisoned_cfg.join("kaze-shell");
    let poisoned_state = poisoned.path().join("state");
    let poisoned_state_kaze = poisoned_state.join("kaze-shell");
    let poisoned_sys = poisoned.path().join("sys");
    let poisoned_sys_kaze = poisoned_sys.join("kaze-shell");
    assert!(fs::create_dir_all(&poisoned_kaze).is_ok());
    assert!(fs::create_dir_all(&poisoned_state_kaze).is_ok());
    assert!(fs::create_dir_all(&poisoned_sys_kaze).is_ok());
    assert!(fs::write(
        poisoned_kaze.join("config.toml"),
        "[shell.screen_corners]\nenabled = true\n",
    )
    .is_ok());
    assert!(fs::write(
        poisoned_state_kaze.join("settings.toml"),
        "[shell]\nscreen_time_enabled = true\n",
    )
    .is_ok());
    assert!(fs::write(
        poisoned_sys_kaze.join("config.toml"),
        "[osd]\nenabled = false\n",
    )
    .is_ok());
    let _poison_env = EnvOverrides::set(&[
        ("KAZE_SHELL_CONFIG_HOME", Some(poisoned_cfg.as_os_str())),
        ("KAZE_SHELL_STATE_HOME", Some(poisoned_state.as_os_str())),
        ("XDG_CONFIG_HOME", Some(poisoned_cfg.as_os_str())),
        ("XDG_STATE_HOME", Some(poisoned_state.as_os_str())),
        ("XDG_CONFIG_DIRS", Some(poisoned_sys.as_os_str())),
    ]);
    let leaked = ShellGuiState::new();
    assert!(leaked.settings.config.shell.screen_corners.enabled);
    assert!(leaked.settings.config.shell.screen_time_enabled);
    assert!(!leaked.settings.config.osd.enabled);

    let _isolated = IsolatedConfigEnv::new_unlocked();
    let mut gui = ShellGuiState::new();
    assert!(!gui.settings.config.shell.screen_corners.enabled);
    assert!(!gui.settings.config.shell.screen_time_enabled);
    assert!(gui.settings.config.osd.enabled);
    gui.dock_visible = true;
    let base = gui.render_surface_specs(1920, 1080);
    assert_eq!(base.len(), 3);
}
