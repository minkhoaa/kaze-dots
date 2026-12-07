use std::process::ExitCode;

fn configure_allocator() {
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 128 * 1024);
    }
}

fn main() -> ExitCode {
    configure_allocator();
    kaze_app::shell_identity::shell_application_identity();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return run_daemon();
    }
    if matches!(
        args.first().map(String::as_str),
        Some("daemon" | "--daemon" | "--daemonize" | "-d")
    ) {
        return match args.get(1..) {
            None | Some([]) => run_daemon(),
            Some([flag]) if matches!(flag.as_str(), "-h" | "--help") => {
                println!("Usage: kaze-shell [daemon]");
                ExitCode::SUCCESS
            }
            Some([flag, ..]) => error(&format!("unknown daemon option: {flag}")),
        };
    }
    if args.first().map(String::as_str) == Some("greeter") {
        return match kaze_app::greeter_runtime::run_greeter(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => error(&message),
        };
    }
    kaze_app::cli_dispatch::run_cli_args(&args)
}

fn run_daemon() -> ExitCode {
    let mut lock = kaze_app::SingleInstanceLock::new();
    match lock.try_acquire() {
        Ok(true) => {
            if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
                match kaze_app::shell_gui::run_live_wayland_shell() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(message) => error(&message),
                }
            } else {
                eprintln!("kaze-shell: WAYLAND_DISPLAY is not set; exiting headless");
                ExitCode::SUCCESS
            }
        }
        Ok(false) => error("kaze-shell is already running"),
        Err(error_value) => error(&format!("could not acquire instance lock: {error_value}")),
    }
}

fn error(message: &str) -> ExitCode {
    eprintln!("error: {message}");
    ExitCode::from(2)
}
