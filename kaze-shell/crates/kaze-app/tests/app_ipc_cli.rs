#![deny(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::error::Error;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kaze_app::{
    application_ipc::ApplicationIpc,
    application_services::BackendServices,
    application_ui::{TimerStatusSnapshot, UiStatusSnapshot, UiSurfaceHost},
    cli_dispatch::run_cli_args,
    shell_gui::ShellGuiState,
    Application,
};
use kaze_ipc::IpcClient;

#[test]
fn application_ipc_round_trip_runs_on_main_loop() -> Result<(), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let config_root = directory.path().join("config");
    let socket = directory.path().join("app.sock");
    let mut application = Application::new();
    application
        .start_ipc_headless_at(&socket, &config_root)
        .map_err(std::io::Error::other)?;
    let client_socket = socket.clone();
    let client = std::thread::spawn(move || -> Result<Vec<String>, String> {
        let mut responses = Vec::new();
        for command in [
            "status",
            "config-set theme.mode 'light'",
            "config-get theme.mode",
            "theme-mode-get",
            "theme-mode-set dark",
            "theme-mode-toggle",
            "theme-mode-get",
            "theme-mode-set invalid",
            "notification-dnd-status",
            "notification-dnd-toggle",
            "notification-dnd-status",
            "notification-dnd-set off",
            "notification-dnd-status",
            "wallpaper-get",
            "color-scheme-get",
            "plugins",
            "log-level-set invalid",
            "log-level-set debug",
            "log-level-status",
            "log-level-set info",
            "caffeine-enable",
            "caffeine-toggle",
            "caffeine-disable",
            "session shutdown",
        ] {
            responses.push(
                IpcClient::send_to(&client_socket, command, Duration::from_secs(3))
                    .map_err(|error| error.to_string())?,
            );
        }
        Ok(responses)
    });
    application.run()?;
    let responses = client
        .join()
        .map_err(|_| "IPC client thread panicked")?
        .map_err(std::io::Error::other)?;
    assert_eq!(responses[0], "error: UI status unavailable\n");
    assert_eq!(responses[1], "ok\n");
    assert_eq!(responses[2], "\"light\"\n");
    assert_eq!(responses[3], "light\n");
    assert_eq!(responses[4], "ok\n");
    assert_eq!(responses[5], "ok\n");
    assert_eq!(responses[6], "light\n");
    assert_eq!(
        responses[7],
        "error: invalid theme mode; expected dark, light, or auto\n"
    );
    assert_eq!(responses[8], "off\n");
    assert_eq!(responses[9], "ok\n");
    assert_eq!(responses[10], "on\n");
    assert_eq!(responses[11], "ok\n");
    assert_eq!(responses[12], "off\n");
    assert!(responses[13].ends_with('\n') && !responses[13].starts_with('{'));
    assert!(responses[14].ends_with('\n') && !responses[14].starts_with('{'));
    assert_eq!(responses[15], "(no plugins installed)\n");
    assert_eq!(
        responses[16],
        "error: expected debug, info, warn, or error\n"
    );
    assert_eq!(responses[17], "ok\n");
    assert_eq!(responses[18], "debug\n");
    assert_eq!(responses[19], "ok\n");
    assert_eq!(responses[20], "ok\n");
    assert_eq!(responses[21], "ok\n");
    assert_eq!(responses[22], "ok\n");
    assert_eq!(responses[23], "ok\n");
    Ok(())
}

struct RecordingUi(Mutex<Vec<String>>);

impl UiSurfaceHost for RecordingUi {
    fn dispatch_action(&self, action: &str) -> Result<(), String> {
        self.0
            .lock()
            .map_err(|_| "action lock poisoned".to_owned())?
            .push(action.to_owned());
        Ok(())
    }

    fn status_snapshot(&self) -> Result<UiStatusSnapshot, String> {
        Ok(UiStatusSnapshot::default())
    }
}

#[test]
fn ipc_state_changes_are_forwarded_to_ui() -> Result<(), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let socket = directory.path().join("app.sock");
    let backends = std::rc::Rc::new(std::cell::RefCell::new(
        BackendServices::new_headless(directory.path().join("config"))
            .map_err(std::io::Error::other)?,
    ));
    let ui = Arc::new(RecordingUi(Mutex::new(Vec::new())));
    let ipc = ApplicationIpc::new(
        &socket,
        std::rc::Rc::clone(&backends),
        Some(ui.clone()),
        Arc::new(AtomicBool::new(false)),
    )
    .map_err(std::io::Error::other)?;
    let client_socket = socket.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    let client = std::thread::spawn(move || {
        let commands = [
            "theme-mode-set light",
            "wallpaper-set /tmp/test.png",
            r#"notification-show {"summary":"Hello JSON","body":"Body JSON","app_name":"Probe","icon":"mail","category":"email","desktop_entry":"probe"}"#,
            "notification-dnd-toggle",
            "brightness-list-backlight-devices",
            "session unlock",
            "workspace-alert-status",
            "mic-mute",
        ];
        let responses = commands
            .into_iter()
            .map(|command| IpcClient::send_to(&client_socket, command, Duration::from_secs(3)))
            .collect::<Result<Vec<_>, _>>();
        let _ = sender.send(responses);
    });
    let responses = loop {
        ipc.dispatch();
        match receiver.try_recv() {
            Ok(responses) => break responses?,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return Err("IPC client ended without a response".into());
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(2))
            }
        }
    };
    client.join().map_err(|_| "IPC client thread panicked")?;
    assert!(responses[..4].iter().all(|response| response == "ok\n"));
    assert!(responses[4].ends_with('\n') && responses[4] != "ok\n");
    assert_eq!(responses[5], "error: invalid session action: unlock\n");
    assert_eq!(responses[6], "(no workspace alerts)\n");
    assert_eq!(responses[7], "ok\n");
    let actions = ui.0.lock().map_err(|_| "action lock poisoned")?;
    assert!(actions.iter().any(|action| action == "mic-mute"));
    assert!(actions.iter().any(|action| action == "theme-mode light"));
    assert!(actions
        .iter()
        .any(|action| action == "wallpaper-set /tmp/test.png"));
    assert!(!actions
        .iter()
        .any(|action| action.starts_with("notification-add ")));
    {
        let services = backends.borrow();
        assert!(services.notifications.all().iter().any(|item| {
            item.data.app_name == "Probe"
                && item.data.summary == "Hello JSON"
                && item.data.body == "Body JSON"
                && item.data.icon.as_deref() == Some("mail")
                && item.data.category.as_deref() == Some("email")
                && item.data.desktop_entry.as_deref() == Some("probe")
        }));
        assert!(services.notifications.history().entries.is_empty());
    }
    assert!(actions.iter().any(|action| action == "dnd true"));
    assert!(!actions.iter().any(|action| action == "session unlock"));
    Ok(())
}

#[test]
fn cli_dispatch_handles_root_commands_and_errors() {
    assert_eq!(run_cli_args(&["--version".to_owned()]), ExitCode::SUCCESS);
    assert_eq!(run_cli_args(&["--help".to_owned()]), ExitCode::SUCCESS);
    assert_eq!(
        run_cli_args(&["plugins".to_owned(), "--help".to_owned()]),
        ExitCode::SUCCESS
    );
    assert_eq!(
        run_cli_args(&["plugins".to_owned(), "lint".to_owned(), "--help".to_owned()]),
        ExitCode::SUCCESS
    );
    assert_eq!(
        run_cli_args(&["msg".to_owned(), "--help".to_owned()]),
        ExitCode::SUCCESS
    );
    assert_eq!(
        run_cli_args(&["config".to_owned(), "--help".to_owned()]),
        ExitCode::SUCCESS
    );
    for shell in ["bash", "zsh", "fish"] {
        assert_eq!(
            run_cli_args(&["completions".to_owned(), shell.to_owned()]),
            ExitCode::SUCCESS
        );
    }
    assert_eq!(run_cli_args(&["--unknown".to_owned()]), ExitCode::from(1));
    assert_eq!(
        run_cli_args(&["unknown-command".to_owned()]),
        ExitCode::from(1)
    );
}

struct LockedUi(
    AtomicBool,
    Mutex<Vec<String>>,
    Mutex<Option<Option<String>>>,
);

impl UiSurfaceHost for LockedUi {
    fn dispatch_action(&self, action: &str) -> Result<(), String> {
        self.1
            .lock()
            .map_err(|_| "action lock poisoned".to_owned())?
            .push(action.to_owned());
        Ok(())
    }

    fn status_snapshot(&self) -> Result<UiStatusSnapshot, String> {
        Ok(UiStatusSnapshot {
            locked: self.0.load(std::sync::atomic::Ordering::Acquire),
            ..UiStatusSnapshot::default()
        })
    }

    fn owned_clipboard_selection(&self) -> Option<Option<String>> {
        self.2.lock().ok().and_then(|slot| slot.clone())
    }
}

#[test]
fn ipc_enforces_lockscreen_guards_and_validates_wallpaper_palette_osd_and_notifications(
) -> Result<(), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let config_root = directory.path().join("config");
    let socket = directory.path().join("locked.sock");
    let backends = std::rc::Rc::new(std::cell::RefCell::new(
        BackendServices::new_headless(config_root.clone()).map_err(std::io::Error::other)?,
    ));
    let ui = Arc::new(LockedUi(
        AtomicBool::new(false),
        Mutex::new(Vec::new()),
        Mutex::new(None),
    ));
    let ipc = ApplicationIpc::new(
        &socket,
        std::rc::Rc::clone(&backends),
        Some(ui.clone()),
        Arc::new(AtomicBool::new(false)),
    )
    .map_err(std::io::Error::other)?;

    let run_cmds = |cmds: Vec<String>| -> Result<Vec<String>, Box<dyn Error>> {
        let client_socket = socket.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        let client = std::thread::spawn(move || {
            let responses = cmds
                .into_iter()
                .map(|command| IpcClient::send_to(&client_socket, &command, Duration::from_secs(3)))
                .collect::<Result<Vec<_>, _>>();
            let _ = sender.send(responses);
        });
        let responses = loop {
            ipc.dispatch();
            match receiver.try_recv() {
                Ok(responses) => break responses?,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err("IPC client ended without a response".into());
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(2))
                }
            }
        };
        client.join().map_err(|_| "IPC client thread panicked")?;
        Ok(responses)
    };

    let unlocked = run_cmds(vec![
        "wallpaper-set color:\u{65e5}".to_owned(),
        "wallpaper-set '/tmp/my walls/test bg.png'".to_owned(),
        "wallpaper-get".to_owned(),
        "color-scheme-set builtin TotallyBogusPalette".to_owned(),
        "color-scheme-set builtin Kanagawa".to_owned(),
        "volume-osd NaN".to_owned(),
        "notification-clear-active".to_owned(),
        "notification-clear-history".to_owned(),
        "notification-dismiss 42".to_owned(),
    ])?;
    assert!(unlocked[0].starts_with("error: "));
    assert_eq!(unlocked[1], "ok\n");
    assert_eq!(unlocked[2], "/tmp/my walls/test bg.png\n");
    assert!(unlocked[3].starts_with("error: "));
    assert_eq!(unlocked[4], "ok\n");
    assert!(unlocked[5].starts_with("error: "));
    assert_eq!(unlocked[6], "ok\n");
    assert_eq!(unlocked[7], "ok\n");
    assert_eq!(unlocked[8], "ok\n");
    {
        let actions = ui.1.lock().map_err(|_| "action lock poisoned")?;
        assert!(actions.iter().any(|a| a == "notifications-clear-active"));
        assert!(actions.iter().any(|a| a == "notifications-clear-history"));
        assert!(actions.iter().any(|a| a == "notification-dismiss 42"));
        assert!(!actions.iter().any(|a| a == "notifications-clear"));
    }

    ui.0.store(true, std::sync::atomic::Ordering::Release);
    let locked = run_cmds(vec![
        "clipboard-text".to_owned(),
        "clipboard-clear".to_owned(),
        "notification-list".to_owned(),
        "notification-dismiss 1".to_owned(),
        "panel-open launcher".to_owned(),
        "settings-open".to_owned(),
        "session menu".to_owned(),
        "config-set theme.mode 'light'".to_owned(),
        "wallpaper-set /tmp/a.png".to_owned(),
        "color-pick screen".to_owned(),
        "window-switcher".to_owned(),
        "workspace-switch next".to_owned(),
        "lockscreen-widgets-edit".to_owned(),
        "volume-up".to_owned(),
        "notification-clear-active".to_owned(),
    ])?;
    for reply in &locked[..13] {
        assert!(
            reply.starts_with("error: ") && reply.contains("locked"),
            "expected lock error, got: {reply}"
        );
    }
    assert_eq!(locked[13], "ok\n");
    assert_eq!(locked[14], "ok\n");

    let locked_bt_theme = run_cmds(vec![
        "bluetooth-toggle".to_owned(),
        "bluetooth-set on".to_owned(),
        "bluetooth-enable".to_owned(),
        "bluetooth-disable".to_owned(),
        "theme-mode-set light".to_owned(),
        "theme-mode-toggle".to_owned(),
        "theme-mode-get".to_owned(),
    ])?;
    for reply in &locked_bt_theme[..6] {
        assert!(
            reply.starts_with("error: ") && reply.contains("locked"),
            "expected lock error, got: {reply}"
        );
    }
    assert!(!locked_bt_theme[6].starts_with("error: "));

    ui.0.store(false, std::sync::atomic::Ordering::Release);
    let cli_timer_line = match kaze_ipc::cli::build_cli_action(&[
        "kaze-shell",
        "msg",
        "timer",
        "start",
        "5m",
        "T\u{1ead}p trung",
    ]) {
        kaze_ipc::cli::CliAction::Send(line) => line,
        other => panic!("expected send action, got: {other:?}"),
    };
    let cli_timer_flag_line = match kaze_ipc::cli::build_cli_action(&[
        "kaze-shell",
        "msg",
        "timer",
        "start",
        "10m",
        "--dnd",
        "--label",
        "Deep Work Session",
    ]) {
        kaze_ipc::cli::CliAction::Send(line) => line,
        other => panic!("expected send action, got: {other:?}"),
    };
    let cli_timer_apostrophe_line = match kaze_ipc::cli::build_cli_action(&[
        "kaze-shell",
        "msg",
        "timer",
        "start",
        "7m",
        "It's Focus Time",
    ]) {
        kaze_ipc::cli::CliAction::Send(line) => line,
        other => panic!("expected send action, got: {other:?}"),
    };
    let timer_replies = run_cmds(vec![
        cli_timer_line,
        cli_timer_flag_line,
        "timer start 3m --no-dnd Focus Sprint".to_owned(),
        cli_timer_apostrophe_line,
        "timer start 5m extra --label Conflict".to_owned(),
    ])?;
    assert_eq!(timer_replies[..4], vec!["ok\n", "ok\n", "ok\n", "ok\n"]);
    assert!(
        timer_replies[4].starts_with("error: "),
        "expected conflicting positional + --label error, got: {}",
        timer_replies[4]
    );
    {
        let actions = ui.1.lock().map_err(|_| "action lock poisoned")?;
        let timer_actions: Vec<&str> = actions
            .iter()
            .filter_map(|a| a.strip_prefix("timer-start "))
            .collect();
        assert_eq!(timer_actions.len(), 4);
        let parsed0: serde_json::Value = serde_json::from_str(timer_actions[0])?;
        assert_eq!(parsed0["secs"], 300);
        assert_eq!(parsed0["dnd"], false);
        assert_eq!(parsed0["label"], "T\u{1ead}p trung");
        let parsed1: serde_json::Value = serde_json::from_str(timer_actions[1])?;
        assert_eq!(parsed1["secs"], 600);
        assert_eq!(parsed1["dnd"], true);
        assert_eq!(parsed1["label"], "Deep Work Session");
        let parsed2: serde_json::Value = serde_json::from_str(timer_actions[2])?;
        assert_eq!(parsed2["secs"], 180);
        assert_eq!(parsed2["dnd"], false);
        assert_eq!(parsed2["label"], "Focus Sprint");
        let parsed3: serde_json::Value = serde_json::from_str(timer_actions[3])?;
        assert_eq!(parsed3["secs"], 420);
        assert_eq!(parsed3["dnd"], false);
        assert_eq!(parsed3["label"], "It's Focus Time");
    }

    *ui.2.lock().map_err(|_| "clipboard lock poisoned")? = Some(Some("owned text".to_owned()));
    let owned_text_reply = run_cmds(vec!["clipboard-text".to_owned()])?;
    assert_eq!(owned_text_reply, vec!["owned text"]);

    *ui.2.lock().map_err(|_| "clipboard lock poisoned")? = Some(None);
    let owned_png_reply = run_cmds(vec!["clipboard-text".to_owned()])?;
    assert_eq!(owned_png_reply, vec![""]);

    *ui.2.lock().map_err(|_| "clipboard lock poisoned")? = None;
    Ok(())
}

struct ConfigurableLockedUi {
    locked: AtomicBool,
    actions: Mutex<Vec<String>>,
    snapshot_error: AtomicBool,
}

impl UiSurfaceHost for ConfigurableLockedUi {
    fn dispatch_action(&self, action: &str) -> Result<(), String> {
        self.actions
            .lock()
            .map_err(|_| "action lock poisoned".to_owned())?
            .push(action.to_owned());
        Ok(())
    }

    fn status_snapshot(&self) -> Result<UiStatusSnapshot, String> {
        if self
            .snapshot_error
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err("shell GUI state lock poisoned".to_owned());
        }
        let locked = self.locked.load(std::sync::atomic::Ordering::Acquire);
        let mut island_activities = BTreeMap::new();
        island_activities.insert("vm".to_owned(), r#"{"name":"corp-vpn"}"#.to_owned());
        let mut render_telemetry = kaze_shell_wayland::RenderTelemetry::default();
        if locked {
            render_telemetry
                .gpu_surfaces
                .push("kaze-lockscreen:DP-1".to_owned());
        } else {
            render_telemetry.gpu_surfaces.push("kaze-bar".to_owned());
        }
        Ok(UiStatusSnapshot {
            bar_visible: true,
            panel_open: true,
            active_panel_id: Some("clipboard".to_owned()),
            locked,
            workspace_alerts: vec!["ws-secret".to_owned()],
            bluetooth_available: true,
            bluetooth_powered: true,
            wifi_enabled: true,
            network_connected: true,
            network_ssid: "PrivateCorpWifi".to_owned(),
            network_kind: "wifi".to_owned(),
            audio_volume: 42,
            audio_muted: false,
            mic_volume: 30,
            mic_muted: false,
            nightlight_active: false,
            render_telemetry,
            wallpaper_path: "/home/alice/Private/bg.png".to_owned(),
            active_workspace_id: 1,
            workspaces: vec![(1, "1:taxes".to_owned(), true, 2)],
            windows: vec![(
                "0xbeef".to_owned(),
                "firefox".to_owned(),
                "Confidential Payroll".to_owned(),
                "1:taxes".to_owned(),
                true,
            )],
            active_window_address: "0xbeef".to_owned(),
            last_settings_target: Some("widget:clock".to_owned()),
            layout_preset: "island".to_owned(),
            display_status: Some(("recording".to_owned(), "/home/alice/demo.mp4".to_owned())),
            island_activities,
            timer_status: TimerStatusSnapshot {
                state: "running".to_owned(),
                remaining_secs: 600,
                total_secs: 1500,
                label: "Secret HR Call".to_owned(),
                dnd_managed: true,
            },
            clipboard_paused: true,
            ..UiStatusSnapshot::default()
        })
    }
}

#[test]
fn ipc_lockscreen_parity_blocks_mutating_and_sensitive_endpoints_and_allows_lock_safe_commands(
) -> Result<(), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let config_root = directory.path().join("config");
    let plugin_dir = config_root.join("plugins").join("secret-plug");
    std::fs::create_dir_all(&plugin_dir)?;
    std::fs::write(
        plugin_dir.join("plugin.toml"),
        "id = \"test/secret-plug\"\nname = \"Secret\"\nversion = \"0.1.0\"\nplugin_api = 60\n\n[[widget]]\nid = \"meter\"\nentry = \"main.luau\"\n",
    )?;
    std::fs::write(plugin_dir.join("main.luau"), "return {}\n")?;
    let socket = directory.path().join("lock-parity.sock");
    let backends = std::rc::Rc::new(std::cell::RefCell::new(
        BackendServices::new_headless(config_root).map_err(std::io::Error::other)?,
    ));
    backends
        .borrow_mut()
        .config
        .set_wallpaper_path(None, "/home/alice/Private/bg.png")
        .map_err(std::io::Error::other)?;
    let ui = Arc::new(ConfigurableLockedUi {
        locked: AtomicBool::new(true),
        actions: Mutex::new(Vec::new()),
        snapshot_error: AtomicBool::new(false),
    });
    let ipc = ApplicationIpc::new(
        &socket,
        std::rc::Rc::clone(&backends),
        Some(ui.clone()),
        Arc::new(AtomicBool::new(false)),
    )
    .map_err(std::io::Error::other)?;

    assert!(!backends.borrow().idle.inhibited());
    let log_level_before = ipc.service().execute("log-level-status");

    let gated_commands = [
        "caffeine-enable",
        "caffeine-disable",
        "caffeine-toggle",
        "caffeine-enable extra",
        "power-set performance",
        "power-set",
        "power-cycle",
        "power-cycle next",
        "nightlight-toggle",
        "nightlight-force-toggle",
        "nightlight-enable",
        "nightlight-disable",
        "nightlight-set on",
        "nightlight-set invalid",
        "nightlight-temperature-set 3500",
        "nightlight-temperature-clear",
        "dock-show",
        "dock-hide",
        "dock-toggle",
        "dock-reload",
        "bar-show",
        "bar-hide",
        "bar-toggle",
        "bar-peek on",
        "bar-auto-hide-set on",
        "bar-layer-set overlay",
        "bar-reserve-toggle",
        "desktop-widgets-show",
        "desktop-widgets-hide",
        "desktop-widgets-toggle",
        "osd-enable",
        "osd-disable",
        "osd-toggle",
        "workspace-alert-add 1",
        "workspace-alert-add-window win1",
        "workspace-alert-clear 1",
        "workspace-alert-clear-all",
        "workspace-alert-status",
        "island-toggle",
        "log-level-set debug",
        "config-get theme.mode",
        "plugins-list",
        "plugins list",
        "network-status",
        "wifi-status",
        "clipboard-text",
        "notification-list",
        "wallpaper-get",
        "wallpaper-get DP-1",
        "timer",
        "timer status",
        "timer start 5m Secret",
        "timer pause",
        "timer resume",
        "timer stop",
        "timer 'unclosed",
        "timer bogus",
        "window-switcher",
        "window-switcher hold",
        "window-switcher reverse",
        "window-switcher close extra",
        "window-switcher bogus",
    ];
    for command in gated_commands {
        let reply = ipc.service().execute(command);
        assert!(
            reply.starts_with("error: ") && reply.contains("locked"),
            "expected lock error for '{command}', got: {reply}"
        );
        for secret in [
            "PrivateCorpWifi",
            "ws-secret",
            "Secret HR Call",
            "Private/bg.png",
            "secret-plug",
            "Confidential Payroll",
            "corp-vpn",
        ] {
            assert!(
                !reply.contains(secret),
                "leaked secret '{secret}' in '{command}': {reply}"
            );
        }
    }
    assert!(
        ui.actions
            .lock()
            .map_err(|_| "action lock poisoned")?
            .is_empty(),
        "gated commands dispatched UI actions while locked"
    );
    assert!(!backends.borrow().idle.inhibited());
    assert_eq!(ipc.service().execute("caffeine-status"), "off\n");
    assert_eq!(ipc.service().execute("log-level-status"), log_level_before);

    ui.locked.store(false, std::sync::atomic::Ordering::Release);
    assert_eq!(ipc.service().execute("caffeine-enable"), "ok\n");
    assert!(backends.borrow().idle.inhibited());
    assert_eq!(ipc.service().execute("caffeine-status"), "on\n");
    ui.actions
        .lock()
        .map_err(|_| "action lock poisoned")?
        .clear();

    ui.locked.store(true, std::sync::atomic::Ordering::Release);
    for command in ["caffeine-disable", "caffeine-toggle"] {
        let reply = ipc.service().execute(command);
        assert!(
            reply.starts_with("error: ") && reply.contains("locked"),
            "expected lock error for '{command}', got: {reply}"
        );
    }
    assert!(backends.borrow().idle.inhibited());
    assert_eq!(ipc.service().execute("caffeine-status"), "on\n");
    assert!(ui
        .actions
        .lock()
        .map_err(|_| "action lock poisoned")?
        .is_empty());

    let status_reply = ipc.service().execute("status");
    let status_json: serde_json::Value = serde_json::from_str(status_reply.trim())?;
    assert_eq!(status_json["locked"], true);
    assert_eq!(status_json["panelOpen"], false);
    assert_eq!(status_json["activePanelId"], serde_json::Value::Null);
    assert_eq!(status_json["wallpaper_path"], "");
    assert_eq!(status_json["active_workspace_id"], 0);
    assert_eq!(status_json["workspaces"], serde_json::json!([]));
    assert_eq!(status_json["windows"], serde_json::json!([]));
    assert_eq!(status_json["active_window_address"], "");
    assert_eq!(status_json["last_settings_target"], serde_json::Value::Null);
    assert_eq!(
        status_json["display_status"],
        serde_json::json!({"mode": "idle", "detail": ""})
    );
    assert_eq!(status_json["island_activities"], serde_json::json!({}));
    assert_eq!(
        status_json["timer"],
        serde_json::json!({
            "state": "idle",
            "remaining_secs": 0,
            "total_secs": 0,
            "label": "",
            "dnd_managed": false,
        })
    );
    assert_eq!(status_json["clipboard_paused"], false);
    assert_eq!(status_json["plugins"], serde_json::json!([]));
    assert_eq!(
        status_json["render"]["gpuSurfaces"],
        serde_json::json!(["kaze-lockscreen:DP-1"])
    );
    assert_eq!(
        status_json["namespaces"],
        serde_json::json!(["kaze-lockscreen:DP-1"])
    );
    for secret in [
        "Confidential Payroll",
        "1:taxes",
        "0xbeef",
        "secret-plug",
        "corp-vpn",
        "Secret HR Call",
        "Private/bg.png",
        "demo.mp4",
        "widget:clock",
    ] {
        assert!(
            !status_reply.contains(secret),
            "locked status leaked '{secret}': {status_reply}"
        );
    }

    let lock_safe_ok_commands = [
        "session lock",
        "config-reload",
        "volume-up",
        "volume-down",
        "volume-mute",
        "volume-unmute",
        "volume-set 50",
        "volume-osd 50",
        "mic-mute",
        "mic-unmute",
        "mic-volume-up",
        "mic-volume-down",
        "mic-volume-set 40",
        "mic-volume-osd 40",
        "brightness-up",
        "brightness-down",
        "brightness-set 50",
        "brightness-osd 50",
        "keyboard-backlight-up",
        "keyboard-backlight-down",
        "keyboard-backlight-toggle",
        "keyboard-backlight-set 50",
        "keyboard-backlight-osd 50",
        "keyboard-layout-cycle",
        "osd-show volume 50",
        "media toggle",
        "dpms-on",
        "dpms-off",
        "notification-clear-active",
        "notification-dnd-set on",
        "notification-dnd-toggle",
        "notification-show Notice -- Still Allowed",
        "panel-close",
        "settings-close",
        "window-switcher close",
        "window-switcher hide",
        "desktop-widgets-exit",
        "lockscreen-widgets-exit",
        "display-status idle",
        "vm-status 0",
        "island-activity vm {}",
        "island-clear vm",
    ];
    for command in lock_safe_ok_commands {
        let reply = ipc.service().execute(command);
        assert_eq!(
            reply, "ok\n",
            "expected lock-safe command '{command}' to succeed, got: {reply}"
        );
    }

    assert_eq!(ipc.service().execute("volume-get"), "42%\n");
    assert_eq!(ipc.service().execute("mic-get"), "30%\n");
    assert_eq!(ipc.service().execute("bluetooth-status"), "on\n");
    assert_eq!(ipc.service().execute("nightlight-status"), "off\n");
    assert_eq!(ipc.service().execute("layout-status"), "island\n");
    assert_eq!(ipc.service().execute("notification-dnd-status"), "off\n");
    assert!(!ipc
        .service()
        .execute("theme-mode-get")
        .starts_with("error: "));
    assert!(!ipc
        .service()
        .execute("brightness-list-backlight-devices")
        .starts_with("error: "));

    ui.locked.store(false, std::sync::atomic::Ordering::Release);
    assert!(!ipc
        .service()
        .execute("config-get theme.mode")
        .starts_with("error: "));
    let net_json: serde_json::Value =
        serde_json::from_str(ipc.service().execute("network-status").trim())?;
    assert_eq!(net_json["ssid"], "PrivateCorpWifi");
    assert_eq!(ipc.service().execute("wifi-status"), "on\n");
    assert!(ipc
        .service()
        .execute("plugins-list")
        .contains("test/secret-plug"));
    assert_eq!(
        ipc.service().execute("workspace-alert-status"),
        "ws-secret\n"
    );
    assert_eq!(
        ipc.service().execute("wallpaper-get"),
        "/home/alice/Private/bg.png\n"
    );
    let timer_json: serde_json::Value =
        serde_json::from_str(ipc.service().execute("timer status").trim())?;
    assert_eq!(timer_json["label"], "Secret HR Call");
    let unlocked_status: serde_json::Value =
        serde_json::from_str(ipc.service().execute("status").trim())?;
    assert_eq!(unlocked_status["locked"], false);
    assert_eq!(
        unlocked_status["windows"][0]["title"],
        "Confidential Payroll"
    );
    assert_eq!(unlocked_status["workspaces"][0]["name"], "1:taxes");
    assert_eq!(unlocked_status["plugins"][0]["id"], "test/secret-plug");
    assert_eq!(unlocked_status["timer"]["label"], "Secret HR Call");
    assert_eq!(
        unlocked_status["wallpaper_path"],
        "/home/alice/Private/bg.png"
    );
    assert_eq!(ipc.service().execute("caffeine-disable"), "ok\n");
    assert!(!backends.borrow().idle.inhibited());

    ui.actions
        .lock()
        .map_err(|_| "action lock poisoned")?
        .clear();
    ui.snapshot_error
        .store(true, std::sync::atomic::Ordering::Release);
    for command in [
        "caffeine-toggle",
        "power-set performance",
        "bar-hide",
        "config-get theme.mode",
        "network-status",
        "plugins-list",
        "wallpaper-get",
        "timer status",
        "session shutdown",
    ] {
        let reply = ipc.service().execute(command);
        assert!(
            reply.starts_with("error: ") && reply.contains("locked"),
            "expected fail-closed lock error for '{command}', got: {reply}"
        );
    }
    assert!(!backends.borrow().idle.inhibited());
    assert!(ui
        .actions
        .lock()
        .map_err(|_| "action lock poisoned")?
        .is_empty());
    Ok(())
}

struct RealShellGuiHost(Arc<Mutex<ShellGuiState>>);

impl UiSurfaceHost for RealShellGuiHost {
    fn dispatch_action(&self, action: &str) -> Result<(), String> {
        self.0
            .lock()
            .map_err(|_| "shell GUI state lock poisoned".to_owned())?
            .handle_action(action)
    }

    fn status_snapshot(&self) -> Result<UiStatusSnapshot, String> {
        let state = self
            .0
            .lock()
            .map_err(|_| "shell GUI state lock poisoned".to_owned())?;
        Ok(UiStatusSnapshot {
            bar_visible: state.bar_visible,
            locked: state.locked,
            audio_volume: state.audio_volume,
            audio_muted: state.audio_muted,
            mic_volume: (state.control_center.mic_volume * 100.0).round() as u8,
            mic_muted: state.control_center.mic_muted,
            nightlight_active: state.nightlight_active,
            layout_preset: "island".to_owned(),
            ..UiStatusSnapshot::default()
        })
    }
}

#[test]
fn ipc_lockscreen_parity_with_real_shell_gui_state() -> Result<(), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let config_root = directory.path().join("config");
    let socket = directory.path().join("real-gui-lock.sock");
    let backends = std::rc::Rc::new(std::cell::RefCell::new(
        BackendServices::new_headless(config_root).map_err(std::io::Error::other)?,
    ));
    let mut initial_gui = ShellGuiState::new();
    initial_gui.set_brightness_displays(
        vec![kaze_system::brightness_service::BrightnessDisplay {
            id: "eDP-1".into(),
            label: "Built-in".into(),
            brightness: 0.5,
            controllable: true,
            physical_size: (0, 0),
            logical_size: (0, 0),
            scale: 1,
        }],
        Some("eDP-1".into()),
    );
    let gui = Arc::new(Mutex::new(initial_gui));
    let host: Arc<dyn UiSurfaceHost> = Arc::new(RealShellGuiHost(Arc::clone(&gui)));
    let ipc = ApplicationIpc::new(
        &socket,
        std::rc::Rc::clone(&backends),
        Some(host),
        Arc::new(AtomicBool::new(false)),
    )
    .map_err(std::io::Error::other)?;

    assert_eq!(ipc.service().execute("session lock"), "ok\n");
    assert!(gui.lock().map_err(|_| "gui lock poisoned")?.locked);

    let lock_safe = [
        "session lock",
        "config-reload",
        "volume-up",
        "volume-down",
        "volume-mute",
        "volume-unmute",
        "volume-set 50",
        "volume-osd 50",
        "mic-mute",
        "mic-unmute",
        "mic-volume-up",
        "mic-volume-down",
        "mic-volume-set 40",
        "mic-volume-osd 40",
        "brightness-up",
        "brightness-down",
        "brightness-set 50",
        "brightness-osd 50",
        "keyboard-backlight-up",
        "keyboard-backlight-down",
        "keyboard-backlight-toggle",
        "keyboard-backlight-set 50",
        "keyboard-backlight-osd 50",
        "keyboard-layout-cycle",
        "osd-show volume 50",
        "media toggle",
        "dpms-on",
        "dpms-off",
        "notification-clear-active",
        "notification-dnd-set on",
        "notification-dnd-toggle",
        "notification-show Notice -- Allowed",
        "panel-close",
        "settings-close",
        "window-switcher close",
        "window-switcher hide",
        "desktop-widgets-exit",
        "lockscreen-widgets-exit",
        "display-status idle",
        "vm-status 0",
        "island-activity vm {}",
        "island-clear vm",
    ];
    for command in lock_safe {
        let reply = ipc.service().execute(command);
        assert_eq!(
            reply, "ok\n",
            "real ShellGuiState rejected lock-safe IPC command '{command}': {reply}"
        );
    }

    let status_json: serde_json::Value =
        serde_json::from_str(ipc.service().execute("status").trim())?;
    assert_eq!(status_json["locked"], true);

    let gated = [
        "caffeine-toggle",
        "caffeine-enable",
        "caffeine-disable",
        "power-set performance",
        "power-cycle",
        "nightlight-toggle",
        "nightlight-force-toggle",
        "nightlight-enable",
        "nightlight-disable",
        "nightlight-set on",
        "dock-show",
        "dock-hide",
        "dock-toggle",
        "dock-reload",
        "bar-show",
        "bar-hide",
        "bar-toggle",
        "bar-peek on",
        "bar-auto-hide-set on",
        "bar-layer-set overlay",
        "bar-reserve-toggle",
        "desktop-widgets-show",
        "desktop-widgets-hide",
        "desktop-widgets-toggle",
        "osd-enable",
        "osd-disable",
        "osd-toggle",
        "workspace-alert-add 1",
        "workspace-alert-status",
        "island-toggle",
        "timer status",
        "wallpaper-get",
        "config-get theme.mode",
        "plugins-list",
        "network-status",
        "wifi-status",
        "clipboard-text",
        "notification-list",
        "window-switcher",
        "window-switcher hold",
    ];
    let bar_visible_before = gui.lock().map_err(|_| "gui lock poisoned")?.bar_visible;
    let nightlight_before = gui
        .lock()
        .map_err(|_| "gui lock poisoned")?
        .nightlight_active;
    for command in gated {
        let reply = ipc.service().execute(command);
        assert!(
            reply.starts_with("error: ") && reply.contains("locked"),
            "real ShellGuiState failed to refuse '{command}': {reply}"
        );
    }
    assert!(!backends.borrow().idle.inhibited());
    {
        let state = gui.lock().map_err(|_| "gui lock poisoned")?;
        assert!(state.locked);
        assert_eq!(state.bar_visible, bar_visible_before);
        assert_eq!(state.nightlight_active, nightlight_before);
    }
    Ok(())
}

struct ClipboardProbeHost {
    live_text: Mutex<String>,
    fail_copy: AtomicBool,
    clears: Mutex<usize>,
}

impl UiSurfaceHost for ClipboardProbeHost {
    fn dispatch_action(&self, _action: &str) -> Result<(), String> {
        Ok(())
    }

    fn status_snapshot(&self) -> Result<UiStatusSnapshot, String> {
        Ok(UiStatusSnapshot::default())
    }

    fn clipboard_request(
        &self,
        request: kaze_app::application_ui::ClipboardRequest,
    ) -> Result<String, String> {
        match request {
            kaze_app::application_ui::ClipboardRequest::Copy(text) => {
                if self.fail_copy.load(std::sync::atomic::Ordering::Acquire) {
                    Err("clipboard publication failed".into())
                } else {
                    if let Ok(mut guard) = self.live_text.lock() {
                        *guard = text;
                    }
                    Ok(String::new())
                }
            }
            kaze_app::application_ui::ClipboardRequest::Text => self
                .live_text
                .lock()
                .map(|guard| guard.clone())
                .map_err(|_| "lock poisoned".into()),
            kaze_app::application_ui::ClipboardRequest::Clear => {
                if let Ok(mut count) = self.clears.lock() {
                    *count += 1;
                }
                Ok(String::new())
            }
        }
    }
}

#[test]
fn ipc_enforces_clipboard_lock_and_notification_invoke_latest_contracts(
) -> Result<(), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let config_root = directory.path().join("config");
    std::fs::create_dir_all(&config_root)?;
    std::fs::write(
        config_root.join("config.toml"),
        "[lockscreen]\nenabled = false\n",
    )?;
    let socket = directory.path().join("contracts.sock");
    let backends = std::rc::Rc::new(std::cell::RefCell::new(
        BackendServices::new_headless(config_root).map_err(std::io::Error::other)?,
    ));
    let host = Arc::new(ClipboardProbeHost {
        live_text: Mutex::new("initial live selection".into()),
        fail_copy: AtomicBool::new(true),
        clears: Mutex::new(0),
    });
    let ipc = ApplicationIpc::new(
        &socket,
        std::rc::Rc::clone(&backends),
        Some(Arc::clone(&host) as Arc<dyn UiSurfaceHost>),
        Arc::new(AtomicBool::new(false)),
    )
    .map_err(std::io::Error::other)?;

    assert_eq!(
        ipc.service().execute("session lock"),
        "error: lockscreen disabled\n"
    );

    assert!(ipc
        .service()
        .execute("clipboard-copy")
        .starts_with("error:"));
    assert!(ipc
        .service()
        .execute("clipboard-copy hello")
        .starts_with("error:"));
    assert_eq!(
        ipc.service().execute("clipboard-text"),
        "initial live selection"
    );

    host.fail_copy
        .store(false, std::sync::atomic::Ordering::Release);
    assert_eq!(ipc.service().execute("clipboard-copy updated"), "ok\n");
    assert_eq!(ipc.service().execute("clipboard-text"), "updated");
    assert_eq!(ipc.service().execute("clipboard-clear"), "ok\n");
    assert_eq!(*host.clears.lock().map_err(|_| "lock poisoned")?, 1);
    assert_eq!(ipc.service().execute("clipboard-text"), "updated");

    let now = std::time::Instant::now();
    let older_id = backends.borrow_mut().notifications.add_or_replace(
        kaze_notification::NotificationRequest {
            app_name: "Mail".into(),
            summary: "Older".into(),
            actions: vec!["default".into(), "Open".into()],
            ..Default::default()
        },
        now,
        1,
    );
    let newer_id = backends.borrow_mut().notifications.add_or_replace(
        kaze_notification::NotificationRequest {
            app_name: "Chat".into(),
            summary: "Newer".into(),
            actions: vec!["reply".into(), "Reply".into()],
            ..Default::default()
        },
        now,
        2,
    );
    assert_eq!(ipc.service().execute("notification-invoke-latest"), "ok\n");
    let events = backends.borrow_mut().notifications.take_events();
    assert!(events.iter().any(|ev| matches!(
        ev,
        kaze_notification::notifications::NotificationEvent::Action { id, key, .. }
            if *id == older_id && key == "default"
    )));
    assert!(!events.iter().any(|ev| matches!(
        ev,
        kaze_notification::notifications::NotificationEvent::Action { id, .. }
            if *id == newer_id
    )));

    assert_eq!(ipc.service().execute("notification-invoke-latest"), "ok\n");
    let second_events = backends.borrow_mut().notifications.take_events();
    assert!(!second_events.iter().any(|ev| matches!(
        ev,
        kaze_notification::notifications::NotificationEvent::Action { .. }
    )));
    Ok(())
}
