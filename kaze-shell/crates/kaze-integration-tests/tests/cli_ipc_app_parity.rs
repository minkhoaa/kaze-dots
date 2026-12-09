#![deny(clippy::unwrap_used)]

use std::error::Error;
use std::time::Duration;

use kaze_app::{cli_dispatch::run_cli_args, Application};
use kaze_cli::completions::{generate_bash, generate_fish, generate_zsh};
use kaze_cli::help::render_help;
use kaze_cli::parse::parse_args;
use kaze_cli::schema::{validate_command, Command, Flag, Positional};
use kaze_cli::schema_root::root_command;
use kaze_ipc::IpcClient;

struct ShutdownGuard {
    socket: std::path::PathBuf,
    sent: bool,
}

impl Drop for ShutdownGuard {
    fn drop(&mut self) {
        if !self.sent {
            let _ = IpcClient::send_to(&self.socket, "session shutdown", Duration::from_secs(3));
        }
    }
}

#[test]
fn cli_schemas_help_completions_and_argument_parsing_are_consistent() {
    let root = root_command();
    assert!(validate_command(&root));
    for name in [
        "msg",
        "config",
        "theme",
        "dmenu",
        "plugins",
        "firefox-theme",
        "completions",
    ] {
        assert!(root.subcommands.iter().any(|command| command.name == name));
    }
    let help = render_help(&root, "kaze-shell");
    assert!(help.contains("Usage: kaze-shell <command>"));
    for generated in [
        generate_bash(&root),
        generate_zsh(&root),
        generate_fish(&root),
    ] {
        assert!(generated.contains("kaze-shell"));
    }
    let command = Command {
        flags: vec![Flag {
            long_name: "--mode",
            value_name: "<mode>",
            choices: &["dark", "light"],
            ..Default::default()
        }],
        positionals: vec![Positional {
            name: "text",
            required: true,
            join_remaining: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let parsed = parse_args(&command, &["--mode=dark", "hello", "world"]);
    assert!(parsed.is_ok());
    if let Ok(parsed) = parsed {
        assert_eq!(parsed.value("--mode"), "dark");
        assert_eq!(parsed.joined_remaining, "hello world");
    }
}

#[test]
fn cli_dispatch_and_real_ipc_server_share_command_behavior() -> Result<(), Box<dyn Error>> {
    assert_eq!(
        run_cli_args(&["--version".to_owned()]),
        std::process::ExitCode::SUCCESS
    );
    assert_eq!(
        run_cli_args(&["plugins".to_owned(), "--help".to_owned()]),
        std::process::ExitCode::SUCCESS
    );
    for shell in ["bash", "zsh", "fish"] {
        assert_eq!(
            run_cli_args(&["completions".to_owned(), shell.to_owned()]),
            std::process::ExitCode::SUCCESS
        );
    }
    let directory = tempfile::tempdir()?;
    let socket = directory.path().join("app.sock");
    let config_root = directory.path().join("config");
    let mut application = Application::new();
    application
        .start_ipc_headless_at(&socket, &config_root)
        .map_err(std::io::Error::other)?;
    let client_socket = socket.clone();
    let client = std::thread::spawn(move || -> Result<Vec<String>, String> {
        let mut guard = ShutdownGuard {
            socket: client_socket.clone(),
            sent: false,
        };
        let mut responses = Vec::new();
        for command in [
            "status",
            "notification-dnd-status",
            "notification-dnd-toggle",
            "notification-dnd-status",
        ] {
            responses.push(
                IpcClient::send_to(&client_socket, command, Duration::from_secs(3))
                    .map_err(|error| error.to_string())?,
            );
        }
        let shutdown =
            IpcClient::send_to(&client_socket, "session shutdown", Duration::from_secs(3))
                .map_err(|error| error.to_string())?;
        guard.sent = true;
        responses.push(shutdown);
        Ok(responses)
    });
    application.run()?;
    let responses = client
        .join()
        .map_err(|_| "IPC client thread panicked")?
        .map_err(std::io::Error::other)?;
    assert_eq!(responses[0], "error: UI status unavailable\n");
    assert_eq!(responses[1], "off\n");
    assert_eq!(responses[2], "ok\n");
    assert_eq!(responses[3], "on\n");
    assert_eq!(responses[4], "ok\n");
    Ok(())
}

#[test]
fn ipc_shutdown_guard_unblocks_server_when_client_panics() -> Result<(), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let socket = directory.path().join("panic-guard.sock");
    let config_root = directory.path().join("config");
    let mut application = Application::new();
    application
        .start_ipc_headless_at(&socket, &config_root)
        .map_err(std::io::Error::other)?;
    let client_socket = socket.clone();
    let client = std::thread::spawn(move || {
        let _guard = ShutdownGuard {
            socket: client_socket,
            sent: false,
        };
        panic!("simulated client failure");
    });
    application.run()?;
    assert!(client.join().is_err());
    Ok(())
}
