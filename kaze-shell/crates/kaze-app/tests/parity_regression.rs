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
