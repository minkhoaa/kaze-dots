use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

pub fn run_cli_args(args: &[String]) -> ExitCode {
    let Some(command) = args.first().map(String::as_str) else {
        return error("missing command");
    };
    match command {
        "--version" | "-v" => {
            println!("kaze-shell {}", crate::build_info::display_version());
            ExitCode::SUCCESS
        }
        "--help" | "-h" => {
            print!(
                "{}",
                kaze_cli::help::render_help(&kaze_cli::schema_root::root_command(), "kaze-shell")
            );
            ExitCode::SUCCESS
        }
        "completions" => {
            let Some(shell) = args.get(1).map(String::as_str) else {
                return completions_error("missing required argument <shell>");
            };
            if shell == "-h" || shell == "--help" {
                let root = kaze_cli::schema_root::root_command();
                if let Some(command) = root
                    .subcommands
                    .iter()
                    .find(|command| command.name == "completions")
                {
                    print!(
                        "{}",
                        kaze_cli::help::render_help(command, "kaze-shell completions")
                    );
                }
                return ExitCode::SUCCESS;
            }
            if shell == "--provider" && args.len() == 3 {
                return complete_plugins(&args[2]);
            }
            if shell.starts_with('-') {
                return completions_error(&format!("unknown argument: {shell}"));
            }
            if args.len() > 2 {
                return completions_error(&format!("unexpected argument: {}", args[2]));
            }
            let root = kaze_cli::schema_root::root_command();
            let output = match shell {
                "bash" => kaze_cli::completions::generate_bash(&root),
                "zsh" => kaze_cli::completions::generate_zsh(&root),
                "fish" => kaze_cli::completions::generate_fish(&root),
                value => {
                    return completions_error(&format!(
                        "invalid value '{value}' for <shell> (expected bash, fish, zsh)"
                    ));
                }
            };
            print!("{output}");
            ExitCode::SUCCESS
        }
        "msg" => run_msg_args(&args[1..]),
        "inspect" => {
            let argv = ["kaze-shell", "msg", "status"];
            exit_from_i32(kaze_ipc::cli::run_cli(&argv))
        }
        "capture" => {
            if args
                .get(1..)
                .is_some_and(|rest| rest.iter().any(|arg| arg == "-h" || arg == "--help"))
            {
                println!(
                    "Usage: kaze-shell capture [region|full|window|annotate [FILE]] [options...]"
                );
                return ExitCode::SUCCESS;
            }
            let mapped = map_capture_args(&args[1..]);
            let mut argv = Vec::with_capacity(mapped.len() + 2);
            argv.push("kaze-shell");
            argv.push("msg");
            argv.extend(mapped.iter().map(String::as_str));
            exit_from_i32(kaze_ipc::cli::run_cli(&argv))
        }
        "doctor" => run_doctor(&args[1..]),
        "greeter" => match crate::greeter_runtime::run_greeter(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => error(&message),
        },
        "greeter-sync" => run_greeter_sync(&args[1..]),
        "storage-key-init" => run_storage_key_init(&args[1..]),
        "theme" => run_theme(&args[1..]),
        "firefox-theme" => run_firefox(&args[1..]),
        "firefox-native-host" => run_firefox_native_host(),
        "config" => run_config(&args[1..]),
        "dmenu" => ExitCode::from(
            match kaze_launcher::dmenu_cli::run_cli(
                args[1..].iter().cloned(),
                io::stdin().lock(),
                io::stdout().lock(),
            ) {
                Ok(true) => 0,
                Ok(false) => 1,
                Err(err) => {
                    eprintln!("{err}");
                    1
                }
            },
        ),
        "plugins" => run_plugins(&args[1..]),
        "plugin" => run_plugin_cli(&args[1..]),
        "daemon" | "--daemon" | "--daemonize" | "-d" => ExitCode::SUCCESS,
        unknown if unknown.starts_with('-') => {
            eprintln!("error: unknown option: {unknown}");
            ExitCode::from(1)
        }
        unknown
            if args
                .iter()
                .take(2)
                .any(|arg| arg == kaze_theme::firefox_theme::manifest::EXTENSION_ID) =>
        {
            let _ = unknown;
            run_firefox_native_host()
        }
        unknown => {
            eprintln!("error: unknown command: {unknown}");
            eprintln!("Run 'kaze-shell --help' for usage.");
            ExitCode::from(1)
        }
    }
}

fn map_msg_alias(first: &str, rest: &[String]) -> Option<Vec<String>> {
    match first {
        "launcher-toggle" => Some(vec!["panel-toggle".into(), "launcher".into()]),
        "launcher-open" => {
            if rest.first().map(String::as_str) == Some("/wall") {
                let mut out = vec!["panel-open".into(), "wallpaper".into()];
                let ctx = rest[1..].join(" ");
                if !ctx.is_empty() {
                    out.push(ctx);
                }
                Some(out)
            } else {
                let mut out = vec!["panel-open".into(), "launcher".into()];
                let ctx = rest.join(" ");
                if !ctx.is_empty() {
                    out.push(ctx);
                }
                Some(out)
            }
        }
        "launcher-close" => Some(vec!["panel-close".into(), "launcher".into()]),
        "cc-close" => Some(vec!["panel-close".into(), "control-center".into()]),
        "cc-open" => {
            let mut out = vec!["panel-open".into(), "control-center".into()];
            out.extend(rest.iter().cloned());
            Some(out)
        }
        "cc-toggle" => {
            let mut out = vec!["panel-toggle".into(), "control-center".into()];
            out.extend(rest.iter().cloned());
            Some(out)
        }
        "clipboard-toggle" => Some(vec!["panel-toggle".into(), "clipboard".into()]),
        "overview-toggle" => Some(vec!["panel-toggle".into(), "overview".into()]),
        "keybinds-toggle" => Some(vec!["panel-toggle".into(), "keybinds".into()]),
        "calendar-toggle" => Some(vec!["panel-toggle".into(), "calendar".into()]),
        "theme-hub-toggle" => {
            let mut out = vec!["panel-toggle".into(), "theme-hub".into()];
            out.extend(rest.iter().cloned());
            Some(out)
        }
        "vm-hub-toggle" => {
            let mut out = vec!["panel-toggle".into(), "vm".into()];
            out.extend(rest.iter().cloned());
            Some(out)
        }
        "wallpaper-toggle" => {
            let mut out = vec!["panel-toggle".into(), "wallpaper".into()];
            out.extend(rest.iter().cloned());
            Some(out)
        }
        "session-menu-toggle" => Some(vec!["panel-toggle".into(), "session".into()]),
        "lock" => Some(vec!["session".into(), "lock".into()]),
        "notify-clear" => Some(vec!["notification-clear-active".into()]),
        "dnd-toggle" => Some(vec!["notification-dnd-toggle".into()]),
        "dnd-on" => Some(vec!["notification-dnd-set".into(), "on".into()]),
        "dnd-off" => Some(vec!["notification-dnd-set".into(), "off".into()]),
        "dnd-status" => Some(vec!["notification-dnd-status".into()]),
        "reload" => Some(vec!["config-reload".into()]),
        "color-picker" => Some(vec!["color-pick".into()]),
        "switcher-open" => {
            let mut out = vec!["window-switcher".into(), "hold".into()];
            if rest.iter().any(|arg| arg == "prev" || arg == "reverse") {
                out.push("reverse".into());
            }
            Some(out)
        }
        "capture" => Some(map_capture_args(rest)),
        "canvas-edit-toggle" => Some(vec!["desktop-widgets-toggle-edit".into()]),
        _ => None,
    }
}

fn run_msg_args(msg_args: &[String]) -> ExitCode {
    let Some(first) = msg_args.first().map(String::as_str) else {
        let argv = ["kaze-shell", "msg"];
        return exit_from_i32(kaze_ipc::cli::run_cli(&argv));
    };
    let rest = &msg_args[1..];
    if first == "ping" {
        let Some(path) = kaze_ipc::resolve_socket_path() else {
            return error("XDG_RUNTIME_DIR is not set");
        };
        return match kaze_ipc::IpcClient::send_to(&path, "status", kaze_ipc::DEFAULT_IPC_TIMEOUT) {
            Ok(resp)
                if !resp.trim().is_empty()
                    && !kaze_ipc::ipc_client::response_indicates_error(&resp) =>
            {
                println!("pong");
                ExitCode::SUCCESS
            }
            Ok(resp) if resp.trim().is_empty() => error("empty IPC response"),
            Ok(resp) => {
                let trimmed = resp.trim();
                let cleaned = trimmed.strip_prefix("error:").map_or(trimmed, str::trim);
                error(cleaned)
            }
            Err(err) => error(&err.to_string()),
        };
    }
    let wants_help = rest
        .iter()
        .any(|arg| matches!(arg.as_str(), "-h" | "--help"));
    let mapped = map_msg_alias(first, rest);
    if let Some(mapped) = mapped {
        if wants_help {
            if let Some(cmd_name) = mapped.first() {
                let argv = ["kaze-shell", "msg", cmd_name.as_str(), "--help"];
                return exit_from_i32(kaze_ipc::cli::run_cli(&argv));
            }
        }
        let mut argv = Vec::with_capacity(mapped.len() + 2);
        argv.push("kaze-shell");
        argv.push("msg");
        argv.extend(mapped.iter().map(String::as_str));
        exit_from_i32(kaze_ipc::cli::run_cli(&argv))
    } else {
        let mut argv = Vec::with_capacity(msg_args.len() + 2);
        argv.push("kaze-shell");
        argv.push("msg");
        argv.extend(msg_args.iter().map(String::as_str));
        exit_from_i32(kaze_ipc::cli::run_cli(&argv))
    }
}

fn map_capture_args(rest: &[String]) -> Vec<String> {
    let Some((first, tail)) = rest.split_first() else {
        return vec!["screenshot-region".into()];
    };
    match first.as_str() {
        "full" | "fullscreen" | "output" => {
            let mut out = Vec::with_capacity(tail.len() + 1);
            out.push("screenshot-fullscreen".into());
            out.extend(tail.iter().cloned());
            out
        }
        "window" => {
            let mut out = Vec::with_capacity(tail.len() + 1);
            out.push("screenshot-window".into());
            out.extend(tail.iter().cloned());
            out
        }
        "region" => {
            let mut out = Vec::with_capacity(tail.len() + 1);
            out.push("screenshot-region".into());
            out.extend(tail.iter().cloned());
            out
        }
        "annotate" | "--annotate" => {
            let mut has_file = false;
            let mut idx = 0;
            while idx < tail.len() {
                let arg = tail[idx].as_str();
                if matches!(
                    arg,
                    "--directory"
                        | "--format"
                        | "--quality"
                        | "--filename"
                        | "--filename-pattern"
                        | "--save-only"
                        | "--delay"
                        | "--pipe-command"
                        | "--output"
                        | "--target"
                        | "-d"
                        | "-f"
                        | "-q"
                        | "-o"
                ) {
                    idx += 2;
                    continue;
                }
                if !arg.starts_with('-') {
                    has_file = true;
                    break;
                }
                idx += 1;
            }
            let mut out = Vec::with_capacity(tail.len() + 1);
            out.push(if has_file {
                "annotate".into()
            } else {
                "screenshot-annotate".into()
            });
            out.extend(tail.iter().cloned());
            out
        }
        other if other.starts_with("--annotate=") => {
            let path = &other["--annotate=".len()..];
            let mut out = Vec::with_capacity(tail.len() + 2);
            if path.is_empty() {
                out.push("screenshot-annotate".into());
            } else {
                out.push("annotate".into());
                out.push(path.to_owned());
            }
            out.extend(tail.iter().cloned());
            out
        }
        _ => {
            let mut out = Vec::with_capacity(rest.len() + 1);
            out.push("screenshot-region".into());
            out.extend(rest.iter().cloned());
            out
        }
    }
}

fn run_doctor(args: &[String]) -> ExitCode {
    let mut json_out = false;
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("Usage: kaze-shell doctor [--offline] [--json]");
                return ExitCode::SUCCESS;
            }
            "--offline" => {}
            "--json" => json_out = true,
            other => return error(&format!("unknown doctor argument: {other}")),
        }
    }
    let paths = kaze_config::config_service::ConfigPaths::from_environment();
    let (code, stdout, stderr) = run_doctor_with_paths(paths, json_out);
    if !stdout.is_empty() {
        print!("{stdout}");
    }
    if !stderr.is_empty() {
        eprint!("{stderr}");
    }
    code
}

fn run_doctor_with_paths(
    paths: kaze_config::config_service::ConfigPaths,
    json_out: bool,
) -> (ExitCode, String, String) {
    let config_dir = paths.config_dir.to_string_lossy().into_owned();
    let config_exists = paths.config_dir.join("config.toml").is_file();
    match kaze_config::ConfigService::new_readonly(paths) {
        Ok(service) => {
            if let Some(problem) = service.problem() {
                if json_out {
                    let payload = serde_json::json!({
                        "ok": false,
                        "config_dir": config_dir,
                        "config_exists": config_exists,
                        "problem": problem.message,
                    });
                    return (ExitCode::from(1), format!("{payload}\n"), String::new());
                }
                return (
                    ExitCode::from(2),
                    String::new(),
                    format!("error: {}\n", problem.message),
                );
            }
            if json_out {
                let cfg = service.config();
                let theme_mode = match cfg.theme.mode {
                    kaze_config::config_types::ThemeMode::Light => "light",
                    kaze_config::config_types::ThemeMode::Auto => "auto",
                    kaze_config::config_types::ThemeMode::Dark => "dark",
                };
                let payload = serde_json::json!({
                    "ok": true,
                    "config_dir": config_dir,
                    "config_exists": config_exists,
                    "problem": serde_json::Value::Null,
                    "theme_mode": theme_mode,
                    "theme_builtin": cfg.theme.builtin_palette,
                    "bars": cfg.bars.len(),
                    "dock_enabled": cfg.dock.enabled,
                });
                return (ExitCode::SUCCESS, format!("{payload}\n"), String::new());
            }
            (
                ExitCode::SUCCESS,
                "kaze-shell doctor: ok\n".to_owned(),
                String::new(),
            )
        }
        Err(message) => {
            let msg = message.to_string();
            if json_out {
                let payload = serde_json::json!({
                    "ok": false,
                    "config_dir": config_dir,
                    "config_exists": config_exists,
                    "problem": msg,
                });
                return (ExitCode::from(1), format!("{payload}\n"), String::new());
            }
            (ExitCode::from(2), String::new(), format!("error: {msg}\n"))
        }
    }
}

fn run_storage_key_init(args: &[String]) -> ExitCode {
    let mut custom_path: Option<PathBuf> = None;
    let mut from_keyring = false;
    let mut idx = 0;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if arg == "--path" || arg == "-p" {
            let Some(val) = args.get(idx + 1).filter(|v| !v.trim().is_empty()) else {
                return error("storage-key-init requires a path after --path");
            };
            custom_path = Some(kaze_config::expand_config_path(val.trim()));
            idx += 2;
        } else if let Some(val) = arg.strip_prefix("--path=") {
            if val.trim().is_empty() {
                return error("storage-key-init requires a path after --path=");
            }
            custom_path = Some(kaze_config::expand_config_path(val.trim()));
            idx += 1;
        } else if arg == "--from-keyring" {
            from_keyring = true;
            idx += 1;
        } else if arg == "-h" || arg == "--help" {
            println!("Usage: kaze-shell storage-key-init [--path <file>] [--from-keyring]");
            return ExitCode::SUCCESS;
        } else {
            return error(&format!("unknown storage-key-init argument: {arg}"));
        }
    }
    let paths = kaze_config::ConfigPaths::from_environment();
    let state_dir = paths
        .state_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| paths.config_dir.join("state"), PathBuf::from);
    let target = custom_path.unwrap_or_else(|| state_dir.join("storage.key"));
    match init_storage_key_file_at(&target, &state_dir, from_keyring) {
        Ok(created) => {
            if created {
                println!(
                    "[OK] storage-key-init: wrote {} (mode 0600)",
                    target.display()
                );
            } else {
                println!(
                    "[OK] storage-key-init: existing key at {} ({})",
                    target.display(),
                    if from_keyring {
                        "matches keyring"
                    } else {
                        "format validated only; encrypted state not verified"
                    }
                );
            }
            println!("[storage]");
            println!("key_source = \"file\"");
            println!("key_file = \"{}\"", target.display());
            ExitCode::SUCCESS
        }
        Err(message) => error(&message),
    }
}

pub fn init_storage_key_file_at(
    target: &std::path::Path,
    state_dir: &std::path::Path,
    from_keyring: bool,
) -> Result<bool, String> {
    init_storage_key_with_lookup(target, state_dir, from_keyring, || {
        kaze_security::lookup_master_key_sync(&kaze_security::SecretToolBackend::default())
    })
}

fn init_storage_key_with_lookup(
    target: &std::path::Path,
    state_dir: &std::path::Path,
    from_keyring: bool,
    lookup: impl FnOnce() -> Result<kaze_security::SecureKey, kaze_security::StorageKeyState>,
) -> Result<bool, String> {
    if !target.is_absolute() {
        return Err("storage key path must be absolute".to_owned());
    }
    if !kaze_security::initialize_security_primitives() {
        return Err("failed to initialize cryptographic primitives".to_owned());
    }
    let lookup = || {
        lookup().map_err(|state| format!("could not read existing storage master key from Secret Service ({state:?}); unlock your keyring first"))
    };
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if meta.file_type().is_symlink() {
            return Err(format!(
                "refusing symlink at storage key path {}",
                target.display()
            ));
        }
        let target_str = target.to_str().ok_or("invalid storage key path")?;
        let existing = kaze_security::storage_key_provider::read_key_file(target_str).map_err(|state| format!(
            "existing file at {} is not a valid 64-char hex storage key ({state:?}); refusing to overwrite",
            target.display()
        ))?;
        if from_keyring && !kaze_security::constant_time_eq(existing.bytes(), lookup()?.bytes()) {
            return Err(
                "existing storage key does not match the keyring; refusing to overwrite".to_owned(),
            );
        }
        return Ok(false);
    }
    let has_encrypted_state = state_dir.join("clipboard-history.enc").is_file()
        || state_dir.join("notification-history.enc").is_file()
        || state_dir.join("calendar-cache.enc").is_file();
    let key = if from_keyring || has_encrypted_state {
        lookup()?
    } else {
        kaze_security::SecureKey::generate()
            .ok_or_else(|| "failed to generate storage key".to_owned())?
    };
    kaze_security::write_key_file(target, &key)
        .map_err(|err| format!("failed to write storage key {}: {err}", target.display()))?;
    Ok(true)
}

fn run_greeter_sync(args: &[String]) -> ExitCode {
    let mut target = PathBuf::from("/var/cache/kaze-greeter");
    let mut idx = 0;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if arg == "--target" || arg == "-t" {
            let Some(val) = args.get(idx + 1).filter(|v| !v.trim().is_empty()) else {
                return error("greeter-sync requires a path after --target");
            };
            target = PathBuf::from(val);
            idx += 2;
        } else if let Some(val) = arg.strip_prefix("--target=") {
            if val.trim().is_empty() {
                return error("greeter-sync requires a path after --target=");
            }
            target = PathBuf::from(val);
            idx += 1;
        } else if arg == "-h" || arg == "--help" {
            println!("Usage: kaze-shell greeter-sync [--target <dir>]");
            return ExitCode::SUCCESS;
        } else {
            return error(&format!("unknown greeter-sync argument: {arg}"));
        }
    }
    match sync_greeter_to(&target) {
        Ok(out_path) => {
            println!("[OK] greeter-sync: wrote {}", out_path.display());
            ExitCode::SUCCESS
        }
        Err(message) => error(&message),
    }
}

fn sanitize_greeter_radius_scale(scale: f32) -> f64 {
    if scale.is_finite() {
        let clamped = scale.clamp(0.0, 2.0);
        (f64::from(clamped) * 1000.0).round() / 1000.0
    } else {
        1.0
    }
}

pub fn sync_greeter_to(target: &std::path::Path) -> Result<PathBuf, String> {
    let paths = kaze_config::config_service::ConfigPaths::from_environment();
    sync_greeter_to_with_paths(target, &paths)
}

pub fn sync_greeter_to_with_paths(
    target: &std::path::Path,
    paths: &kaze_config::config_service::ConfigPaths,
) -> Result<PathBuf, String> {
    let defaults = kaze_config::config_types::Config::default();
    let (
        theme_mode,
        theme_builtin,
        raw_wallpaper,
        corner_radius_scale,
        button_borders,
        card_borders,
        input_borders,
        popup_borders,
        panel_borders,
    ) = if let Ok(service) = kaze_config::ConfigService::new_readonly(paths.clone()) {
        let cfg = service.config();
        let mode = match cfg.theme.mode {
            kaze_config::config_types::ThemeMode::Light => "light",
            kaze_config::config_types::ThemeMode::Auto => "auto",
            kaze_config::config_types::ThemeMode::Dark => "dark",
        }
        .to_owned();
        let builtin = cfg.theme.builtin_palette.clone();
        let wp = service.wallpaper().default_wallpaper_path(None).to_owned();
        (
            mode,
            builtin,
            wp,
            sanitize_greeter_radius_scale(cfg.shell.corner_radius_scale),
            cfg.shell.button_borders,
            cfg.shell.card_borders,
            cfg.shell.input_borders,
            cfg.shell.popup_borders,
            cfg.shell.panel.borders,
        )
    } else {
        let table = std::fs::read_to_string(paths.config_dir.join("config.toml"))
            .ok()
            .and_then(|raw| toml::from_str::<toml::Table>(&raw).ok());
        let theme_mode = table
            .as_ref()
            .and_then(|t| t.get("theme"))
            .and_then(toml::Value::as_table)
            .and_then(|t| t.get("mode"))
            .and_then(toml::Value::as_str)
            .unwrap_or("dark")
            .to_owned();
        let theme_builtin = table
            .as_ref()
            .and_then(|t| t.get("theme"))
            .and_then(toml::Value::as_table)
            .and_then(|t| t.get("builtin"))
            .and_then(toml::Value::as_str)
            .unwrap_or("Kaze Shell")
            .to_owned();
        let wallpaper_path = table
            .as_ref()
            .and_then(|t| t.get("wallpaper"))
            .and_then(toml::Value::as_table)
            .and_then(|t| t.get("default"))
            .and_then(toml::Value::as_table)
            .and_then(|t| t.get("path"))
            .and_then(toml::Value::as_str)
            .unwrap_or("")
            .to_owned();
        let shell = table
            .as_ref()
            .and_then(|t| t.get("shell"))
            .and_then(toml::Value::as_table);
        let panel = shell
            .and_then(|s| s.get("panel"))
            .and_then(toml::Value::as_table);
        let radius_scale = shell
            .and_then(|s| s.get("corner_radius_scale"))
            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
            .map(|v| v as f32)
            .filter(|v| v.is_finite())
            .unwrap_or(defaults.shell.corner_radius_scale);
        let button_borders = shell
            .and_then(|s| s.get("button_borders"))
            .and_then(toml::Value::as_bool)
            .unwrap_or(defaults.shell.button_borders);
        let card_borders = shell
            .and_then(|s| s.get("card_borders"))
            .and_then(toml::Value::as_bool)
            .unwrap_or(defaults.shell.card_borders);
        let input_borders = shell
            .and_then(|s| s.get("input_borders"))
            .and_then(toml::Value::as_bool)
            .unwrap_or(defaults.shell.input_borders);
        let popup_borders = shell
            .and_then(|s| s.get("popup_borders"))
            .and_then(toml::Value::as_bool)
            .unwrap_or(defaults.shell.popup_borders);
        let panel_borders = panel
            .and_then(|p| p.get("borders"))
            .and_then(toml::Value::as_bool)
            .unwrap_or(defaults.shell.panel.borders);
        (
            theme_mode,
            theme_builtin,
            wallpaper_path,
            sanitize_greeter_radius_scale(radius_scale),
            button_borders,
            card_borders,
            input_borders,
            popup_borders,
            panel_borders,
        )
    };
    std::fs::create_dir_all(target)
        .map_err(|err| format!("failed to create {}: {err}", target.display()))?;
    let staged_wallpaper =
        if !raw_wallpaper.trim().is_empty() && std::path::Path::new(&raw_wallpaper).is_file() {
            let ext = std::path::Path::new(&raw_wallpaper)
                .extension()
                .and_then(|e| e.to_str())
                .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
                .unwrap_or("img");
            let dest = target.join(format!("wallpaper.{ext}"));
            if let Ok(bytes) = std::fs::read(&raw_wallpaper) {
                if write_public_file_atomic(&dest, &bytes).is_ok() {
                    dest.to_string_lossy().into_owned()
                } else {
                    raw_wallpaper
                }
            } else {
                raw_wallpaper
            }
        } else {
            raw_wallpaper
        };
    let out_path = target.join("greeter.toml");
    let mut theme_table = toml::Table::new();
    theme_table.insert("mode".to_owned(), toml::Value::String(theme_mode));
    theme_table.insert("builtin".to_owned(), toml::Value::String(theme_builtin));
    let mut wp_table = toml::Table::new();
    wp_table.insert("path".to_owned(), toml::Value::String(staged_wallpaper));
    let mut panel_table = toml::Table::new();
    panel_table.insert("borders".to_owned(), toml::Value::Boolean(panel_borders));
    let mut shell_table = toml::Table::new();
    shell_table.insert(
        "corner_radius_scale".to_owned(),
        toml::Value::Float(corner_radius_scale),
    );
    shell_table.insert(
        "button_borders".to_owned(),
        toml::Value::Boolean(button_borders),
    );
    shell_table.insert(
        "card_borders".to_owned(),
        toml::Value::Boolean(card_borders),
    );
    shell_table.insert(
        "input_borders".to_owned(),
        toml::Value::Boolean(input_borders),
    );
    shell_table.insert(
        "popup_borders".to_owned(),
        toml::Value::Boolean(popup_borders),
    );
    shell_table.insert("panel".to_owned(), toml::Value::Table(panel_table));
    let mut root = toml::Table::new();
    root.insert("theme".to_owned(), toml::Value::Table(theme_table));
    root.insert("wallpaper".to_owned(), toml::Value::Table(wp_table));
    root.insert("shell".to_owned(), toml::Value::Table(shell_table));
    let body = toml::to_string(&root)
        .map_err(|err| format!("failed to serialize greeter config: {err}"))?;
    write_public_file_atomic(&out_path, body.as_bytes())
        .map_err(|err| format!("failed to write {}: {err}", out_path.display()))?;
    Ok(out_path)
}

fn write_public_file_atomic(dest: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static GREETER_TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("greeter");
    let pid = std::process::id();
    let mut last_err = None;
    for _ in 0..16 {
        let seq = GREETER_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{name}.kaze-tmp-{pid}-{seq}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(err);
                }
                drop(file);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644));
                }
                if let Err(err) = std::fs::rename(&tmp, dest) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(err);
                }
                return Ok(());
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = Some(err);
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::new(std::io::ErrorKind::AlreadyExists, "tmp")))
}

fn run_config(args: &[String]) -> ExitCode {
    let paths = kaze_config::config_service::ConfigPaths::from_environment();
    let mut backend = match kaze_config::ConfigService::new_readonly(paths) {
        Ok(service) => ConfigCliBackend { service },
        Err(message) => return error(&message.to_string()),
    };
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = kaze_config::cli::run_cli("kaze-shell", &argv, &mut backend);
    print!("{}", output.stdout);
    eprint!("{}", output.stderr);
    exit_from_i32(output.code)
}

struct ConfigCliBackend {
    service: kaze_config::ConfigService,
}

fn plugin_credentials(
    registry: &kaze_scripting::plugin_registry::PluginRegistry,
    id: &str,
) -> Result<kaze_config::config_credentials::PluginCredentials, String> {
    use kaze_config::config_credentials::{
        CredentialEntryKind, EntryCredentials, PluginCredentials,
    };
    use kaze_scripting::plugin_manifest::{parse_manifest, ManifestField, PluginEntryKind};
    let invalid =
        || format!("cannot redact credentials: missing or invalid plugin manifest for {id}");
    let plugin = registry.find_plugin(id).ok_or_else(invalid)?;
    let text = kaze_scripting::plugin_source_paths::read_bounded_text(
        &plugin.dir.join("plugin.toml"),
        1024 * 1024,
    )
    .map_err(|_| invalid())?;
    let (manifest, issues) = parse_manifest(&text).map_err(|_| invalid())?;
    if manifest.id != id || !issues.is_empty() {
        return Err(invalid());
    }
    let secrets = |fields: Vec<ManifestField>| {
        fields
            .into_iter()
            .filter(|field| field.secret)
            .map(|field| field.key)
            .collect()
    };
    let mut credentials = PluginCredentials {
        secret_keys: secrets(manifest.settings),
        ..Default::default()
    };
    for entry in manifest.entries {
        let kind = match entry.kind {
            PluginEntryKind::Panel => CredentialEntryKind::Panel,
            PluginEntryKind::Widget => CredentialEntryKind::Widget,
            PluginEntryKind::DesktopWidget => CredentialEntryKind::DesktopWidget,
            _ => continue,
        };
        credentials.entries.insert(
            entry.id,
            EntryCredentials {
                kind,
                secret_keys: secrets(entry.settings),
            },
        );
    }
    Ok(credentials)
}

impl kaze_config::cli::CliBackend for ConfigCliBackend {
    fn path_kind(&mut self, path: &std::path::Path) -> Result<kaze_config::cli::PathKind, String> {
        Ok(match std::fs::metadata(path) {
            Ok(metadata) if metadata.is_file() => kaze_config::cli::PathKind::File,
            Ok(metadata) if metadata.is_dir() => kaze_config::cli::PathKind::Directory,
            Ok(_) => kaze_config::cli::PathKind::Other,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                kaze_config::cli::PathKind::Missing
            }
            Err(error) => return Err(error.to_string()),
        })
    }

    fn validate(
        &mut self,
        target: kaze_config::cli::ValidationTarget<'_>,
    ) -> kaze_config::schema::Diagnostics {
        match target {
            kaze_config::cli::ValidationTarget::Active => {
                let paths = self.service.paths();
                kaze_config::config_validate::validate_config_sources(
                    &paths.config_dir,
                    &paths.system_dirs,
                    &paths.settings_path,
                )
            }
            kaze_config::cli::ValidationTarget::File(path) => {
                kaze_config::config_validate::validate_config_file(path)
            }
            kaze_config::cli::ValidationTarget::Directory(path) => {
                kaze_config::config_validate::validate_config_sources(
                    path,
                    &[],
                    std::path::Path::new(""),
                )
            }
        }
    }

    fn export(
        &mut self,
        mode: kaze_config::cli::ExportMode,
        credentials: kaze_config::config_credentials::CredentialExportMode,
    ) -> Result<toml::Table, String> {
        let mut table = kaze_config::config_service::load_config_table_from_sources(
            self.service.paths(),
            mode == kaze_config::cli::ExportMode::Full,
        )
        .map_err(|error| error.to_string())?;
        let paths = kaze_scripting::plugin_source_paths::PluginPaths::default();
        let mut registry = kaze_scripting::plugin_registry::PluginRegistry::default();
        registry.set_sources(
            self.service
                .config()
                .plugins
                .sources
                .iter()
                .filter(|source| source.enabled)
                .filter_map(|source| paths.registry_root(source))
                .chain(std::iter::once(paths.local.clone()))
                .collect(),
        );
        kaze_config::config_credentials::redact_configured_credentials(
            &mut table,
            credentials,
            |id| {
                registry.ensure_scanned();
                plugin_credentials(&registry, id)
            },
        )?;
        Ok(table)
    }

    fn settings_sections(&mut self) -> Result<Vec<kaze_config::cli::SettingsSection>, String> {
        use kaze_config::cli::SettingsSection;
        use kaze_shell_session::parity_session::{setting_controls, SETTINGS_TABS};
        let mut sections: Vec<_> = SETTINGS_TABS
            .iter()
            .map(|(name, _)| SettingsSection {
                id: (*name).to_owned(),
                controls: Vec::new(),
            })
            .collect();
        for (tab, control) in setting_controls(self.service.config()) {
            sections[tab].controls.push(control);
        }
        Ok(sections)
    }
    fn current_dir(&mut self) -> Result<PathBuf, String> {
        std::env::current_dir().map_err(|error| error.to_string())
    }
    fn read_text(&mut self, path: &std::path::Path) -> Result<String, String> {
        std::fs::read_to_string(path).map_err(|error| error.to_string())
    }
    fn create_dir_all(&mut self, path: &std::path::Path) -> Result<(), String> {
        std::fs::create_dir_all(path).map_err(|error| error.to_string())
    }
    fn remove_tree_if_exists(&mut self, path: &std::path::Path) -> Result<(), String> {
        if path.exists() {
            std::fs::remove_dir_all(path).map_err(|error| error.to_string())
        } else {
            Ok(())
        }
    }
    fn write_text(&mut self, path: &std::path::Path, content: &str) -> Result<(), String> {
        std::fs::write(path, content).map_err(|error| error.to_string())
    }
}

fn run_theme(args: &[String]) -> ExitCode {
    if matches!(args, [flag] if flag == "-h" || flag == "--help") {
        let root = kaze_cli::schema_root::root_command();
        if let Some(command) = root
            .subcommands
            .iter()
            .find(|command| command.name == "theme")
        {
            print!(
                "{}",
                kaze_cli::help::render_help(command, "kaze-shell theme")
            );
        }
        return ExitCode::SUCCESS;
    }
    let cfg_service =
        kaze_config::ConfigService::new_readonly(kaze_config::ConfigPaths::from_environment()).ok();
    let config_table = cfg_service
        .as_ref()
        .and_then(|s| toml::Value::try_from(s.config()).ok())
        .and_then(|v| v.as_table().cloned())
        .unwrap_or_default();
    let paths = kaze_theme::cli::CliPaths {
        builtin_templates: kaze_core::core::resource_paths::asset_path("templates/builtin.toml"),
        community_cache: kaze_theme::community_templates::community_templates_cache_dir(),
        config: config_table,
    };
    exit_from_i32(kaze_theme::cli::run_cli(
        args,
        &paths,
        io::stdout().lock(),
        io::stderr().lock(),
    ))
}

fn run_firefox_native_host() -> ExitCode {
    let paths = kaze_theme::firefox_theme::FirefoxThemePaths::from_env();
    ExitCode::from(
        kaze_theme::firefox_theme::run_firefox_native_messaging_host(&paths).map_or(1, |_| 0),
    )
}

fn run_firefox(args: &[String]) -> ExitCode {
    let paths = kaze_theme::firefox_theme::FirefoxThemePaths::from_env();
    let host = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("kaze-shell"));
    let values: Vec<OsString> = args.iter().cloned().map(OsString::from).collect();
    if kaze_theme::firefox_theme::is_firefox_native_messaging_launch(&values) {
        return ExitCode::from(
            kaze_theme::firefox_theme::run_firefox_native_messaging_host(&paths).map_or(1, |_| 0),
        );
    }
    exit_from_i32(kaze_theme::firefox_theme::run_firefox_theme_cli(
        &paths, &host, &values,
    ))
}

fn run_plugin_cli(args: &[String]) -> ExitCode {
    let Some(first) = args.first().map(String::as_str) else {
        return run_plugins(args);
    };
    match first {
        "-h" | "--help" | "lint" => run_plugins(args),
        "list" | "enable" | "disable" | "reload" | "update" | "source" => {
            let mut msg = Vec::with_capacity(args.len() + 1);
            msg.push("plugins".to_owned());
            msg.extend(args.iter().cloned());
            run_msg_args(&msg)
        }
        _ => {
            let mut msg = Vec::with_capacity(args.len() + 1);
            msg.push("plugin".to_owned());
            msg.extend(args.iter().cloned());
            run_msg_args(&msg)
        }
    }
}

fn run_plugins(args: &[String]) -> ExitCode {
    let print_help = || -> ExitCode {
        let root = kaze_cli::schema_root::root_command();
        if let Some(command) = root
            .subcommands
            .iter()
            .find(|command| command.name == "plugins")
        {
            print!(
                "{}",
                kaze_cli::help::render_help(command, "kaze-shell plugins")
            );
            return ExitCode::SUCCESS;
        }
        ExitCode::SUCCESS
    };
    if args.is_empty() || matches!(args, [flag] if flag == "-h" || flag == "--help") {
        return print_help();
    }
    if matches!(
        args.first().map(String::as_str),
        Some("list" | "enable" | "disable" | "reload" | "update" | "source")
    ) {
        let mut msg = Vec::with_capacity(args.len() + 1);
        msg.push("plugins".to_owned());
        msg.extend(args.iter().cloned());
        return run_msg_args(&msg);
    }
    let slice = match args.first().map(String::as_str) {
        Some("lint") => {
            let rest = &args[1..];
            if rest.is_empty() || rest.iter().any(|arg| arg == "-h" || arg == "--help") {
                let root = kaze_cli::schema_root::root_command();
                if let Some(command) = root
                    .subcommands
                    .iter()
                    .find(|command| command.name == "plugins")
                    .and_then(|command| kaze_cli::schema::find_subcommand(command, "lint"))
                {
                    print!(
                        "{}",
                        kaze_cli::help::render_help(command, "kaze-shell plugins lint")
                    );
                    return ExitCode::SUCCESS;
                }
                return print_help();
            }
            rest
        }
        Some(other) if other.starts_with('-') => {
            eprintln!("error: unknown plugins option: {other}");
            return ExitCode::from(1);
        }
        _ => args,
    };
    let paths: Vec<PathBuf> = slice.iter().map(PathBuf::from).collect();
    let reports = kaze_scripting::plugin_lint::lint_paths(&paths);
    let mut failed = false;
    for report in reports {
        if !report.ok() {
            failed = true;
        }
        println!(
            "{}: {}",
            report.manifest_path.display(),
            if report.ok() { "ok" } else { "failed" }
        );
        if let Some(err) = &report.error {
            eprintln!("  error: {err}");
        }
        for finding in &report.findings {
            let level = if finding.is_error() {
                "error"
            } else {
                "warning"
            };
            let loc = if finding.file.as_os_str().is_empty() {
                report.manifest_path.display().to_string()
            } else if finding.line > 0 {
                format!("{}:{}", finding.file.display(), finding.line)
            } else {
                finding.file.display().to_string()
            };
            let kind = match finding.kind {
                kaze_scripting::plugin_lint::FindingKind::ReadUndeclared => "undeclared-read",
                kaze_scripting::plugin_lint::FindingKind::ObsoleteConfigAccessor => {
                    "obsolete-accessor"
                }
                kaze_scripting::plugin_lint::FindingKind::DeclaredUnread => "declared-unread",
                kaze_scripting::plugin_lint::FindingKind::MissingEntryFile => "missing-entry-file",
                kaze_scripting::plugin_lint::FindingKind::ManifestProblem => "manifest-problem",
            };
            if let Some(suggestion) = &finding.suggestion {
                eprintln!("  {level} [{kind}] {loc}: {} ({suggestion})", finding.key);
            } else {
                eprintln!("  {level} [{kind}] {loc}: {}", finding.key);
            }
        }
    }
    ExitCode::from(u8::from(failed))
}

fn complete_plugins(provider: &str) -> ExitCode {
    use kaze_scripting::{plugin_catalog::CatalogAccess, plugin_manager::PluginManager};
    let (enabled, suffix) = match provider {
        "plugins_disabled" => (false, ""),
        "plugins_enabled" => (true, ""),
        "plugin_prefix" => (true, ":"),
        _ => return completions_error("unknown plugin provider"),
    };
    let paths = kaze_config::ConfigPaths::from_environment();
    let Ok(service) = kaze_config::ConfigService::new_readonly(paths) else {
        return ExitCode::FAILURE;
    };
    let manager = PluginManager::new(Default::default(), service.config().plugins.clone());
    for plugin in manager.list(CatalogAccess::LocalOnly).0 {
        if plugin.enabled == enabled && kaze_config::config_types::is_valid_plugin_id(&plugin.id) {
            println!("{}{suffix}", plugin.id);
        }
    }
    ExitCode::SUCCESS
}

fn completions_error(message: &str) -> ExitCode {
    eprintln!("error: {message}");
    eprintln!("Run 'kaze-shell completions --help' for usage.");
    ExitCode::from(1)
}

fn exit_from_i32(code: i32) -> ExitCode {
    ExitCode::from(code.clamp(0, u8::MAX as i32) as u8)
}

fn error(message: &str) -> ExitCode {
    eprintln!("error: {message}");
    ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use super::{map_capture_args, map_msg_alias, run_cli_args, run_doctor_with_paths};
    use std::process::ExitCode;

    #[test]
    fn settings_count_uses_registry_visibility_and_advanced_metadata(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use kaze_config::{cli::CliBackend, config_service::ConfigPaths, ConfigService};
        let dir = tempfile::tempdir()?;
        let mut paths = ConfigPaths::new(dir.path(), dir.path().join("state"));
        paths.system_dirs.clear();
        let mut backend = super::ConfigCliBackend {
            service: ConfigService::new_readonly(paths)?,
        };
        let builtin = backend.settings_sections()?;
        let controls = &builtin[0].controls;
        assert!(controls.iter().any(|control| control.advanced));
        assert!(controls.iter().any(|control| !control.passes_visibility));
        std::fs::write(
            dir.path().join("config.toml"),
            "[theme]\nsource = 'wallpaper'\n",
        )?;
        backend.service.force_reload();
        let wallpaper = backend.settings_sections()?;
        assert_ne!(controls, &wallpaper[0].controls);
        assert_eq!(controls.len(), wallpaper[0].controls.len());
        Ok(())
    }

    #[test]
    fn maps_panel_and_session_compat_aliases() {
        assert_eq!(
            map_msg_alias("cc-open", &[]),
            Some(vec!["panel-open".into(), "control-center".into()])
        );
        assert_eq!(
            map_msg_alias("cc-close", &[]),
            Some(vec!["panel-close".into(), "control-center".into()])
        );
        assert_eq!(
            map_msg_alias("overview-toggle", &[]),
            Some(vec!["panel-toggle".into(), "overview".into()])
        );
        assert_eq!(
            map_msg_alias("keybinds-toggle", &[]),
            Some(vec!["panel-toggle".into(), "keybinds".into()])
        );
        assert_eq!(
            map_msg_alias("calendar-toggle", &[]),
            Some(vec!["panel-toggle".into(), "calendar".into()])
        );
        assert_eq!(
            map_msg_alias("theme-hub-toggle", &["palettes".into()]),
            Some(vec![
                "panel-toggle".into(),
                "theme-hub".into(),
                "palettes".into()
            ])
        );
        assert_eq!(
            map_msg_alias("vm-hub-toggle", &["create".into()]),
            Some(vec!["panel-toggle".into(), "vm".into(), "create".into()])
        );
        assert_eq!(
            map_msg_alias("wallpaper-toggle", &["favorites".into()]),
            Some(vec![
                "panel-toggle".into(),
                "wallpaper".into(),
                "favorites".into()
            ])
        );
        assert_eq!(
            map_msg_alias("lock", &[]),
            Some(vec!["session".into(), "lock".into()])
        );
        assert_eq!(map_msg_alias("status", &[]), None);
        assert_eq!(
            map_capture_args(&["region".into(), "--geom-only".into()]),
            vec!["screenshot-region", "--geom-only"]
        );
        assert_eq!(
            map_capture_args(&["--annotate".into(), "/tmp/foo.png".into()]),
            vec!["annotate", "/tmp/foo.png"]
        );
        assert_eq!(
            map_capture_args(&["full".into(), "--save-only".into(), "/tmp/out.png".into()]),
            vec!["screenshot-fullscreen", "--save-only", "/tmp/out.png"]
        );
        assert_eq!(
            run_cli_args(&["capture".into(), "--help".into()]),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run_cli_args(&["capture".into(), "-h".into()]),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run_cli_args(&["doctor".into(), "--help".into()]),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run_cli_args(&["doctor".into(), "--bogus".into()]),
            ExitCode::from(2)
        );
        assert_eq!(
            run_cli_args(&["greeter-sync".into(), "--target=".into()]),
            ExitCode::from(2)
        );
    }

    #[test]
    fn directory_validation_merges_overrides_without_sidecar() -> std::io::Result<()> {
        use kaze_config::cli::{CliBackend, ValidationTarget};
        let root = tempfile::tempdir()?;
        let paths = kaze_config::config_service::ConfigPaths::new(
            root.path().join("active"),
            root.path().join("state"),
        );
        let service = kaze_config::ConfigService::new_readonly(paths).expect("readonly");
        let mut backend = super::ConfigCliBackend { service };
        std::fs::write(root.path().join("a.toml"), "[osd]\nenabled = 'bad'")?;
        let validate = |b: &mut super::ConfigCliBackend| {
            b.validate(ValidationTarget::Directory(root.path())).entries
        };
        assert!(validate(&mut backend)
            .iter()
            .any(|d| d.path == "osd.enabled"));
        std::fs::write(root.path().join("b.toml"), "[osd]\nenabled = true")?;
        assert!(!validate(&mut backend)
            .iter()
            .any(|d| d.path == "osd.enabled"));
        assert!(!root.path().join("state").exists());
        Ok(())
    }

    #[test]
    fn doctor_json_reports_valid_and_malformed_configs_isolated() {
        let base = std::env::temp_dir().join(format!(
            "kaze-doctor-json-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let ok_dir = base.join("ok");
        let bad_dir = base.join("bad");
        std::fs::create_dir_all(&ok_dir).expect("create ok dir");
        std::fs::create_dir_all(&bad_dir).expect("create bad dir");
        std::fs::write(ok_dir.join("config.toml"), "[theme]\nmode = \"dark\"\n")
            .expect("write ok config");
        std::fs::write(bad_dir.join("config.toml"), "[theme\nbroken = [")
            .expect("write bad config");

        let ok_paths = kaze_config::config_service::ConfigPaths {
            config_dir: ok_dir.clone(),
            system_dirs: Vec::new(),
            settings_path: ok_dir.join("settings.json"),
            state_path: ok_dir.join("state.json"),
            setup_marker: ok_dir.join(".setup-complete"),
        };
        let (code_ok, out_ok, err_ok) = run_doctor_with_paths(ok_paths, true);
        assert_eq!(code_ok, ExitCode::SUCCESS);
        assert!(err_ok.is_empty());
        let val_ok: serde_json::Value =
            serde_json::from_str(&out_ok).expect("valid ok doctor json");
        assert_eq!(val_ok["ok"], serde_json::Value::Bool(true));
        assert_eq!(val_ok["config_exists"], serde_json::Value::Bool(true));
        assert!(val_ok["problem"].is_null());
        assert_eq!(val_ok["theme_mode"], "dark");
        assert!(val_ok["theme_builtin"].is_string());
        assert!(val_ok["bars"].is_u64());
        assert!(val_ok["dock_enabled"].is_boolean());

        let bad_paths = kaze_config::config_service::ConfigPaths {
            config_dir: bad_dir.clone(),
            system_dirs: Vec::new(),
            settings_path: bad_dir.join("settings.json"),
            state_path: bad_dir.join("state.json"),
            setup_marker: bad_dir.join(".setup-complete"),
        };
        let (code_bad, out_bad, err_bad) = run_doctor_with_paths(bad_paths, true);
        assert_eq!(code_bad, ExitCode::from(1));
        assert!(err_bad.is_empty());
        let val_bad: serde_json::Value =
            serde_json::from_str(&out_bad).expect("valid bad doctor json");
        assert_eq!(val_bad["ok"], serde_json::Value::Bool(false));
        assert_eq!(val_bad["config_exists"], serde_json::Value::Bool(true));
        assert!(val_bad["problem"].as_str().is_some_and(|s| !s.is_empty()));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn keyring_import_verifies_an_existing_file_without_overwriting_it() -> std::io::Result<()> {
        assert!(kaze_security::initialize_security_primitives());
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("existing.key");
        let original = kaze_security::SecureKey::generate().expect("key");
        kaze_security::write_key_file(&path, &original)?;
        let bytes = std::fs::read(&path)?;
        assert_eq!(
            super::init_storage_key_with_lookup(&path, dir.path(), true, || Ok(original)),
            Ok(false)
        );
        let mismatch = super::init_storage_key_with_lookup(&path, dir.path(), true, || {
            Ok(kaze_security::SecureKey::generate().expect("other key"))
        });
        assert!(mismatch.expect_err("mismatch").contains("does not match"));
        assert_eq!(std::fs::read(&path)?, bytes);
        std::fs::write(dir.path().join("notification-history.enc"), b"existing")?;
        let missing = dir.path().join("missing.key");
        assert!(
            super::init_storage_key_with_lookup(&missing, dir.path(), false, || Err(
                kaze_security::StorageKeyState::MissingKey
            ))
            .is_err()
        );
        assert!(!missing.exists());
        Ok(())
    }

    #[test]
    fn storage_key_init_creates_private_key_and_refuses_overwrite_or_symlink() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).expect("state dir");
        let key_path = state_dir.join("storage.key");

        let created =
            super::init_storage_key_file_at(&key_path, &state_dir, false).expect("create key");
        assert!(created);
        let mode = std::fs::metadata(&key_path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        let original = std::fs::read(&key_path).expect("read key");

        let second =
            super::init_storage_key_file_at(&key_path, &state_dir, false).expect("reuse key");
        assert!(!second);
        assert_eq!(std::fs::read(&key_path).expect("re-read key"), original);

        let corrupt_path = state_dir.join("corrupt.key");
        std::fs::write(&corrupt_path, "not-a-hex-key").expect("write corrupt");
        assert!(super::init_storage_key_file_at(&corrupt_path, &state_dir, false).is_err());
        assert_eq!(
            std::fs::read_to_string(&corrupt_path).expect("corrupt untouched"),
            "not-a-hex-key"
        );

        let symlink_path = state_dir.join("link.key");
        std::os::unix::fs::symlink(&corrupt_path, &symlink_path).expect("symlink");
        assert!(super::init_storage_key_file_at(&symlink_path, &state_dir, false).is_err());
    }
}
