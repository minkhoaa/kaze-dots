#![deny(clippy::unwrap_used)]

use std::error::Error;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kaze_app::{
    application_ipc::ApplicationIpc,
    application_services::BackendServices,
    application_ui::{UiStatusSnapshot, UiSurfaceHost},
    cli_dispatch::run_cli_args,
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
        backends,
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
            r#"notification-show {"summary":"Hello JSON","body":"Body JSON","appName":"Probe"}"#,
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
    assert!(actions
        .iter()
        .any(|action| action.contains("Hello JSON\tBody JSON")));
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
        backends,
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
