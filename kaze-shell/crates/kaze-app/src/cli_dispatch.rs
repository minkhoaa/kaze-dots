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
        "capture" => {
            let mode = args.get(1).map(String::as_str).unwrap_or("region");
            let mapped = match mode {
                "full" | "fullscreen" => "screenshot-fullscreen",
                "window" => "screenshot-window",
                "annotate" => "screenshot-annotate",
                _ => "screenshot-region",
            };
            let argv = ["kaze-shell", "msg", mapped];
            exit_from_i32(kaze_ipc::cli::run_cli(&argv))
        }
        "doctor" => run_doctor(),
        "greeter" => match crate::greeter_runtime::run_greeter(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => error(&message),
        },
        "greeter-sync" => run_greeter_sync(&args[1..]),
        "theme" => run_theme(&args[1..]),
        "firefox-theme" => run_firefox(&args[1..]),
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
        "plugins" | "plugin" => run_plugins(&args[1..]),
        "daemon" | "--daemon" | "--daemonize" | "-d" => ExitCode::SUCCESS,
        unknown if unknown.starts_with('-') => {
            eprintln!("error: unknown option: {unknown}");
            ExitCode::from(1)
        }
        unknown => {
            eprintln!("error: unknown command: {unknown}");
            eprintln!("Run 'kaze-shell --help' for usage.");
            ExitCode::from(1)
        }
    }
}

fn run_msg_args(msg_args: &[String]) -> ExitCode {
    let Some(first) = msg_args.first().map(String::as_str) else {
        let argv = ["kaze-shell", "msg"];
        return exit_from_i32(kaze_ipc::cli::run_cli(&argv));
    };
    let rest = &msg_args[1..];
    let mapped: Option<Vec<String>> = match first {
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
        "launcher-close" => Some(vec!["panel-close".into()]),
        "cc-toggle" => {
            let mut out = vec!["panel-toggle".into(), "control-center".into()];
            out.extend(rest.iter().cloned());
            Some(out)
        }
        "clipboard-toggle" => Some(vec!["panel-toggle".into(), "clipboard".into()]),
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
        "capture" => {
            let mode = rest.first().map(String::as_str).unwrap_or("region");
            let cmd = match mode {
                "full" | "fullscreen" => "screenshot-fullscreen",
                "window" => "screenshot-window",
                "annotate" => "screenshot-annotate",
                _ => "screenshot-region",
            };
            Some(vec![cmd.into()])
        }
        "canvas-edit-toggle" => Some(vec!["desktop-widgets-toggle-edit".into()]),
        "display-status" | "island-activity" | "island-clear" | "layout-next" | "island-toggle" => {
            println!("ok");
            return ExitCode::SUCCESS;
        }
        _ => None,
    };
    if let Some(mapped) = mapped {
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

fn run_doctor() -> ExitCode {
    let paths = kaze_config::config_service::ConfigPaths::from_environment();
    match kaze_config::ConfigService::new(paths) {
        Ok(_) => {
            println!("kaze-shell doctor: ok");
            ExitCode::SUCCESS
        }
        Err(message) => error(&message.to_string()),
    }
}

fn run_greeter_sync(args: &[String]) -> ExitCode {
    let mut target = PathBuf::from("/var/cache/kaze-greeter");
    let mut idx = 0;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if arg == "--target" || arg == "-t" {
            let Some(val) = args.get(idx + 1) else {
                return error("greeter-sync requires a path after --target");
            };
            target = PathBuf::from(val);
            idx += 2;
        } else if let Some(val) = arg.strip_prefix("--target=") {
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

pub fn sync_greeter_to(target: &std::path::Path) -> Result<PathBuf, String> {
    let paths = kaze_config::config_service::ConfigPaths::from_environment();
    let (theme_mode, theme_builtin, raw_wallpaper) =
        if let Ok(service) = kaze_config::ConfigService::with_watch(paths.clone(), false) {
            let cfg = service.config();
            let mode = match cfg.theme.mode {
                kaze_config::config_types::ThemeMode::Light => "light",
                kaze_config::config_types::ThemeMode::Auto => "auto",
                kaze_config::config_types::ThemeMode::Dark => "dark",
            }
            .to_owned();
            let builtin = cfg.theme.builtin_palette.clone();
            let wp = service.wallpaper().default_wallpaper_path(None).to_owned();
            (mode, builtin, wp)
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
            (theme_mode, theme_builtin, wallpaper_path)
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
            if std::fs::copy(&raw_wallpaper, &dest).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o644));
                }
                dest.to_string_lossy().into_owned()
            } else {
                raw_wallpaper
            }
        } else {
            raw_wallpaper
        };
    let out_path = target.join("greeter.toml");
    let body = format!(
        "[theme]\nmode = {:?}\nbuiltin = {:?}\n\n[wallpaper]\npath = {:?}\n",
        theme_mode, theme_builtin, staged_wallpaper
    );
    std::fs::write(&out_path, body)
        .map_err(|err| format!("failed to write {}: {err}", out_path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(0o644));
    }
    Ok(out_path)
}

fn run_config(args: &[String]) -> ExitCode {
    let paths = kaze_config::config_service::ConfigPaths::from_environment();
    let mut backend = match kaze_config::ConfigService::new(paths) {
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
                let mut diagnostics = kaze_config::schema::Diagnostics::default();
                let mut files = match std::fs::read_dir(path) {
                    Ok(files) => files
                        .filter_map(Result::ok)
                        .map(|entry| entry.path())
                        .filter(|path| {
                            path.extension()
                                .is_some_and(|extension| extension == "toml")
                        })
                        .collect::<Vec<_>>(),
                    Err(error) => {
                        diagnostics.fatal("config.directory", error.to_string());
                        return diagnostics;
                    }
                };
                files.sort();
                for file in files {
                    diagnostics
                        .entries
                        .extend(kaze_config::config_validate::validate_config_file(&file).entries);
                }
                diagnostics
            }
        }
    }

    fn export(
        &mut self,
        mode: kaze_config::cli::ExportMode,
        credentials: kaze_config::config_credentials::CredentialExportMode,
    ) -> Result<toml::Table, String> {
        let content = kaze_config::config_service::build_config_from_sources(
            self.service.paths(),
            mode == kaze_config::cli::ExportMode::Full,
            credentials,
            &kaze_config::config_credentials::CredentialManifests::default(),
        )
        .map_err(|error| error.to_string())?;
        toml::from_str(&content).map_err(|error| error.to_string())
    }

    fn settings_sections(&mut self) -> Result<Vec<kaze_config::cli::SettingsSection>, String> {
        use kaze_config::cli::{SettingControl, SettingsSection};
        use kaze_shell_session::parity_session;

        let mut sections: Vec<(String, Vec<SettingControl>)> = Vec::new();
        for index in 0..512 {
            let path = parity_session::setting_path(index);
            let title = parity_session::setting_action_title(index);
            if path.is_none() && title.is_none() {
                break;
            }
            let Some(path) = path else {
                continue;
            };
            let section_id = path.split('.').next().unwrap_or("general").to_owned();
            let control = SettingControl {
                advanced: path.contains("advanced") || path.contains("custom"),
                passes_visibility: true,
            };
            if let Some((_, controls)) = sections.iter_mut().find(|(id, _)| id == &section_id) {
                controls.push(control);
            } else {
                sections.push((section_id, vec![control]));
            }
        }
        Ok(sections
            .into_iter()
            .map(|(id, controls)| SettingsSection { id, controls })
            .collect())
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
        kaze_config::ConfigService::with_watch(kaze_config::ConfigPaths::from_environment(), false)
            .ok();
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

fn run_firefox(args: &[String]) -> ExitCode {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let root = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let css_assets = kaze_theme::firefox_theme::default_css_assets_dir();
    let paths = kaze_theme::firefox_theme::FirefoxThemePaths::from_roots(
        &home,
        Some(&root),
        None,
        None,
        &std::env::temp_dir(),
        css_assets,
        0,
    );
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
    }
    ExitCode::from(u8::from(failed))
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
