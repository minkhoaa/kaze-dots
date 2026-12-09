#![deny(clippy::unwrap_used)]

use std::error::Error;
use std::process::ExitCode;
use std::time::Duration;

use kaze_app::{cli_dispatch::run_cli_args, Application};
use kaze_ipc::IpcClient;

#[test]
fn config_validate_reports_valid_syntax_and_type_errors() -> Result<(), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let valid = directory.path().join("valid.toml");
    let syntax = directory.path().join("syntax.toml");
    let wrong_type = directory.path().join("wrong-type.toml");
    std::fs::write(&valid, "[theme]\nmode = 'dark'\n")?;
    std::fs::write(&syntax, "[theme\nmode = 'dark'\n")?;
    std::fs::write(&wrong_type, "[include]\nfiles = 12\n")?;
    for (path, expected) in [
        (valid, ExitCode::SUCCESS),
        (syntax, ExitCode::from(1)),
        (wrong_type, ExitCode::from(1)),
    ] {
        assert_eq!(
            run_cli_args(&[
                "config".to_owned(),
                "validate".to_owned(),
                path.to_string_lossy().into_owned(),
            ]),
            expected
        );
    }
    Ok(())
}

#[test]
fn config_set_get_and_idle_inhibition_round_trip_over_live_ipc() -> Result<(), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let socket = directory.path().join("app.sock");
    let config_root = directory.path().join("config");
    let mut application = Application::new();
    application
        .start_ipc_headless_at(&socket, &config_root)
        .map_err(std::io::Error::other)?;
    let client_socket = socket.clone();
    struct ShutdownGuard {
        socket: std::path::PathBuf,
        sent: bool,
    }
    impl Drop for ShutdownGuard {
        fn drop(&mut self) {
            if !self.sent {
                let _ =
                    IpcClient::send_to(&self.socket, "session shutdown", Duration::from_secs(3));
            }
        }
    }
    let client = std::thread::spawn(move || -> Result<Vec<String>, String> {
        let mut guard = ShutdownGuard {
            socket: client_socket.clone(),
            sent: false,
        };
        let mut responses = Vec::new();
        for command in [
            "config-set theme.mode 'light'",
            "config-get theme.mode",
            "caffeine-toggle",
            "caffeine-toggle",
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
    assert_eq!(responses[0], "ok\n");
    assert_eq!(responses[1], "\"light\"\n");
    assert_eq!(responses[2], "ok\n");
    assert_eq!(responses[3], "ok\n");
    assert_eq!(responses[4], "ok\n");
    Ok(())
}
