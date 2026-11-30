use std::process::Command;

#[test]
fn ipc_help_is_available_without_a_runtime_directory() {
    for args in [vec!["--help"], vec!["msg", "--help"]] {
        let help = Command::new(env!("CARGO_BIN_EXE_kaze-shell"))
            .env_clear()
            .args(args)
            .output()
            .expect("run kaze-shell help");
        assert!(help.status.success());
        let text = String::from_utf8(help.stdout).expect("UTF-8 help");
        assert!(text.contains("IPC Commands"));
        assert!(text.contains("locale-status"));
        assert!(!text.contains("locale-set"));
        assert!(text.is_ascii());
        assert!(text.contains("clipboard-clear [--all]"));
    }
}
