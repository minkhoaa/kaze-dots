#![deny(clippy::unwrap_used)]

use std::process::{Command, Output};

fn run_cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kaze-shell"))
        .args(args)
        .env("NO_COLOR", "1")
        .env("LC_ALL", "C.UTF-8")
        .output()
        .expect("failed to start kaze-shell")
}

#[test]
fn daemon_flags_report_headless_exit_and_child_startup_failure() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    for flag in ["daemon", "--daemon", "-d", "--daemonize"] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kaze-shell"));
        cmd.arg(flag)
            .env("XDG_RUNTIME_DIR", dir.path())
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET");
        let output = cmd.output()?;
        assert!(output.status.success(), "{flag}: {output:?}");
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("headless"));
        let output = cmd.env("WAYLAND_DISPLAY", "missing-display").output()?;
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("error:"));
    }
    Ok(())
}

#[test]
fn completion_providers_filter_local_manifests_without_a_daemon() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let config = root.path().join("kaze-shell");
    for name in ["one", "two"] {
        let plugin = config.join("plugins").join(name);
        std::fs::create_dir_all(&plugin)?;
        std::fs::write(plugin.join("plugin.toml"), format!("id = 'test/{name}'\nname = '{name}'\nversion = '1.0.0'\nplugin_api = 60\n[[widget]]\nid = 'bar'\nentry = 'main.luau'\n"))?;
    }
    std::fs::write(
        config.join("config.toml"),
        "[plugins]\nenabled = ['test/one']\n",
    )?;
    for (provider, expected) in [
        ("plugins_enabled", "test/one"),
        ("plugins_disabled", "test/two"),
        ("plugin_prefix", "test/one:"),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_kaze-shell"))
            .args(["completions", "--provider", provider])
            .env("KAZE_SHELL_DATA_HOME", root.path())
            .env("KAZE_SHELL_CONFIG_HOME", root.path())
            .env("KAZE_SHELL_STATE_HOME", root.path())
            .env("XDG_RUNTIME_DIR", root.path())
            .output()?;
        assert!(result.status.success(), "{result:?}");
        assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), expected);
    }
    Ok(())
}

#[test]
fn parity_cli_regressions() {
    for args in [&["not-a-command"][..], &[""][..]] {
        let output = run_cli(args);
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Run 'kaze-shell --help' for usage.")
        );
    }
    let output = run_cli(&["completions", "tcsh"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("Run 'kaze-shell completions --help' for usage."));

    let output = run_cli(&["--help"]);
    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("Usage: kaze-shell <command> [options]")
    );

    let output = run_cli(&["completions", "--help"]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("Usage: kaze-shell completions"));

    let output = run_cli(&["theme", "--help"]);
    assert!(output.status.success());
    assert!(output.stderr.is_empty());

    let output = run_cli(&["theme", "--list-templates", "--help"]);
    assert!(output.status.success());
    assert!(output.stderr.is_empty());

    let output = run_cli(&["theme", "--bogus"]);
    assert!(!output.status.success());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("asset"));
}
