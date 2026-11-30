#![deny(clippy::unwrap_used)]

mod daemon;
mod greeter;
mod plugins;

use kaze_core::Config;
use kaze_ipc::{default_socket_path, send_request, send_request_with_timeout, IpcRequest};
use std::env;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};

fn print_usage() {
    println!(
        "kaze-shell {}\n\n\
Usage:\n\
  kaze-shell daemon [--config PATH]\n\
  kaze-shell firefox-native-host\n\
  kaze-shell theme <list|set|apply|undo> [args...]\n\
  kaze-shell plugin <list|install|enable|disable|reload|remove> [args...]\n\
  kaze-shell lock-worker [OPTIONS]\n\
  kaze-shell greeter\n\
  kaze-shell greeter-sync [--target DIR]\n\
  kaze-shell dmenu [-p|--prompt TEXT]\n\
  kaze-shell switcher [options]\n\
  kaze-shell msg <command> [args...]\n\
  kaze-shell inspect\n\
  kaze-shell doctor [--offline] [--config PATH]\n\
  kaze-shell config validate [--strict] [--json] [PATH]\n\
  kaze-shell capture [full|output|region|window|--annotate] [args...]\n\
  kaze-shell annotate [FILE] [--output PATH] [--blur X,Y,W,H] [--backdrop PAD]\n\
  kaze-shell --help | --version\n\n\
IPC Commands (via `kaze-shell msg`):\n\
  ping                              Check daemon liveness\n\
  bar-hide [bar] [monitor]          Hide bar globally or on a specific output\n\
  bar-show [bar] [monitor]          Show bar globally or on a specific output\n\
  bar-peek [on|off]                 Temporarily reveal Ghost-mode bar with spring animation\n\
  layout-set <omarchy|island|swiss|ghost>  Switch active layout preset live\n\
  layout-next                       Cycle to the next layout preset\n\
  layout-list | layout-status       List available presets or print active preset\n\
  workspace-switch <id>             Activate a workspace listed by inspect\n\
  window-focus <id> | window-close <id>\n\
  island-toggle                     Expand or collapse Dynamic Island\n\
  island-activity <id> <json>       Update a Dynamic Island Live Activity (display|record|<id>)\n\
  island-clear <id|all>             Clear a Dynamic Island Live Activity\n\
  island-style <floating|notch>     Switch Dynamic Island geometry style\n\
  cc-toggle | cc-open [tab] | cc-close  Toggle, open, or close Control Center\n\
  clipboard-toggle                  Toggle Clipboard History overlay (cliphist)\n\
  clipboard-clear [--all]           Clear history, keeping pinned entries unless --all\n\
  tray-list | tray-open-menu [id]   Inspect SNI tray items or open DBusMenu popup\n\
  wallpaper-set <path|color:#RRGGBB>              Set wallpaper & extract dynamic Dark/Light theme\n\
  wallpaper-next | wallpaper-clear  Cycle or clear wallpaper background\n\
  wallpaper-transition <fx> | overview-backdrop <on|off|toggle>\n\
  nightlight-toggle | nightlight-set <on|off|K>\n\
  caffeine-toggle | caffeine-set <on|off>
  inhibit                           Toggle idle/sleep caffeine inhibitor
  lock | unlock-status              Lock session via ext-session-lock-v1 or inspect lock state
  session-menu-toggle               Toggle native power/session menu overlay
  capture <full|output|region|window> [--save-only PATH] [--geom-only]
  annotate [FILE] [--output PATH] | annotate-close
  color-picker [hex|rgb|hsl|oklch]  Pick the pixel at the pointer with a click or Enter\n\
  theme-mode-toggle                 Toggle Dark/Light mode & regenerate templates\n\
  theme-list | theme-set <name|dynamic> | theme-apply | theme-undo <id>\n\
  display-status <mode> [detail]    Update Display Slot dot (idle|present|virtual-share|virtual-control|recording)\n\
  volume-up [step]                  Raise default sink volume (default 5%)\n\
  volume-down [step]                Lower default sink volume (default 5%)\n\
  volume-mute                       Toggle default sink mute\n\
  mic-mute                          Toggle default source mic mute\n\
  brightness-up [step]              Raise screen brightness (default 5%)\n\
  brightness-down [step]            Lower screen brightness (default 5%)\n\
  media <play-pause|next|prev|stop> Control active MPRIS player\n\
  dnd-status | dnd-on | dnd-off | dnd-toggle\n\
  notify-clear                      Dismiss active notification popups & unread badge\n\
  osd-show [volume|mic|brightness|keyboard-layout|lock-keys] | osd-hide\n\
  launcher-toggle | launcher-close  Toggle or close the App Launcher / dmenu overlay\n\
  launcher-open [query]             Open launcher, optionally with a search query\n\
  {}\n\
  switcher | kaze-switcher          Aliases for switcher-open\n\
  switcher-filter [TEXT] | switcher-next | switcher-prev\n\
  switcher-commit | switcher-cancel | switcher-close-selected\n\
  offline-mode-status | offline-mode-toggle | offline-mode-set <on|off>\n\
  locale-status                 Read the shell language (English)\n\
  settings-open [section[:target]]  Open desktop settings at the specified page\n\
  settings-toggle                   Open or close desktop settings\n\
  config-set <key> <value>          Write Layer-2 override in settings.toml\n\
  config-unset <key>                Remove Layer-2 override from settings.toml\n\
  reload                            Reload config.toml + settings.toml without restarting\n\
  inspect | status                  Print daemon JSON diagnostics",
        env!("CARGO_PKG_VERSION"),
        kaze_ext_switcher::USAGE,
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(subcmd) = args.first().map(String::as_str) else {
        print_usage();
        return ExitCode::from(2);
    };

    if kaze_ext_theming::firefox::is_browser_invocation(&args) {
        if let Err(err) = kaze_ext_theming::firefox::authorize_browser_invocation(&args) {
            eprintln!("kaze-shell firefox-native-host: {err}");
            return ExitCode::FAILURE;
        }
        return run_firefox_host();
    }

    match subcmd {
        "-h" | "--help" | "help" => {
            print_usage();
            ExitCode::SUCCESS
        }
        "-V" | "--version" | "version" => {
            println!("kaze-shell {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "firefox-native-host" if args.len() == 1 => run_firefox_host(),
        "theme" => run_theme_cmd(&args[1..]),
        "plugin" => plugins::run(&args[1..]),
        "greeter" => greeter::run(&args[1..], false),
        "greeter-sync" => greeter::run(&args[1..], true),
        "daemon" => run_daemon_cmd(&args[1..]),
        "lock-worker" => run_lock_worker_cmd(&args[1..]),
        "polkit-pam-worker" if args.len() == 2 => {
            if kaze_lock::pam::run_private_polkit_pam_worker(&args[1]) {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        "dmenu" => run_dmenu_cmd(&args[1..]),
        "switcher" | "kaze-switcher" => run_msg_cmd(&args),
        "msg" => run_msg_cmd(&args[1..]),
        "inspect" => run_inspect_cmd(&args[1..]),
        "doctor" => run_doctor_cmd(&args[1..]),
        "config" => run_config_cmd(&args[1..]),
        "capture" => run_capture_cmd(&args[1..]),
        "annotate" => run_annotate_cmd(&args[1..]),
        other => {
            eprintln!("kaze-shell: unknown subcommand '{other}'");
            print_usage();
            ExitCode::from(2)
        }
    }
}

fn run_firefox_host() -> ExitCode {
    match kaze_ext_theming::firefox::run_native_host() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("kaze-shell firefox-native-host: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_theme_cmd(args: &[String]) -> ExitCode {
    let Some(action @ ("list" | "set" | "apply" | "undo")) = args.first().map(String::as_str)
    else {
        eprintln!("Usage: kaze-shell theme <list|set|apply|undo> [args...]");
        return ExitCode::from(2);
    };
    let mut request = vec![format!("theme-{action}")];
    request.extend_from_slice(&args[1..]);
    run_msg_cmd(&request)
}

fn run_inspect_cmd(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: kaze-shell inspect");
        return ExitCode::SUCCESS;
    }
    if !args.is_empty() {
        eprintln!("kaze-shell inspect: unexpected argument '{}'", args[0]);
        return ExitCode::from(2);
    }
    let sock = match default_socket_path() {
        Ok(p) => p,
        Err(err) => {
            eprintln!("kaze-shell inspect: {err}");
            return ExitCode::FAILURE;
        }
    };
    let req = IpcRequest {
        cmd: "inspect".to_string(),
        args: Vec::new(),
    };
    match send_request(&sock, &req) {
        Ok(resp) if resp.ok => {
            if let Some(data) = resp.data {
                if let Ok(pretty) = serde_json::to_string_pretty(&data) {
                    println!("{pretty}");
                    return ExitCode::SUCCESS;
                }
            }
            eprintln!("kaze-shell inspect: daemon returned empty payload");
            ExitCode::FAILURE
        }
        Ok(resp) => {
            eprintln!("kaze-shell inspect: {}", resp.message);
            ExitCode::FAILURE
        }
        Err(err) => {
            eprintln!("kaze-shell inspect: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_doctor_cmd(args: &[String]) -> ExitCode {
    let mut offline = false;
    let mut config_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                println!("Usage: kaze-shell doctor [--offline] [--config PATH]");
                return ExitCode::SUCCESS;
            }
            "--offline" => offline = true,
            "--config" => {
                i += 1;
                let Some(p) = args.get(i) else {
                    eprintln!("kaze-shell doctor: --config requires a path");
                    return ExitCode::from(2);
                };
                config_path = Some(PathBuf::from(p));
            }
            other => {
                eprintln!("kaze-shell doctor: unknown option '{other}'");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let mut fails = 0u32;

    // 1. Validate config.toml
    let cfg_path = match config_path {
        Some(p) => Ok(p),
        None => Config::default_path(),
    };
    let loaded_cfg = match cfg_path {
        Ok(path) => match Config::load_layered(&path, Config::settings_path().ok().as_deref()) {
            Ok(cfg) => {
                println!("[OK]   config: {}", path.display());
                for issue in Config::validate_file(&path).warnings {
                    println!("[WARN] config: {}: {}", issue.path, issue.message);
                }
                Some(cfg)
            }
            Err(err) => {
                println!("[FAIL] config: {err}");
                fails += 1;
                None
            }
        },
        Err(err) => {
            println!("[FAIL] config: {err}");
            fails += 1;
            None
        }
    };

    // 2. Check configured font availability
    let (font_hint, sans_hint, clock_hint) =
        loaded_cfg
            .as_ref()
            .map_or(("CaskaydiaCove Nerd Font", "Rubik", "Rubik"), |c| {
                (
                    c.bar.font.as_str(),
                    c.theme.font.as_str(),
                    c.theme.clock_font.as_str(),
                )
            });
    for (label, hint) in [
        ("font", font_hint),
        ("theme.font", sans_hint),
        ("theme.clock_font", clock_hint),
    ] {
        let font_ok = Command::new("fc-match")
            .args(["-f", "%{file}", hint])
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|out| out.status.success() && !out.stdout.is_empty());
        if font_ok {
            println!("[OK]   {label}: '{hint}' resolved via fontconfig");
        } else {
            println!("[WARN] {label}: '{hint}' could not be verified via fc-match");
        }
    }

    if loaded_cfg.as_ref().is_some_and(|cfg| cfg.greeter.enabled) {
        match kaze_greeter::verify(std::path::Path::new(kaze_core::greeter::CACHE_DIR)) {
            Ok(()) => println!("[OK]   greeter-sync: public bundle ready"),
            Err(err) => println!("[WARN] greeter-sync: {err}; run greeter-sync"),
        }
    }

    if offline {
        println!("[OK]   runtime: skipped live IPC/D-Bus checks (--offline)");
        return if fails == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    // 3. Check IPC socket presence, permissions & connectivity
    let sock = match default_socket_path() {
        Ok(p) => Some(p),
        Err(err) => {
            println!("[FAIL] socket: {err}");
            fails += 1;
            None
        }
    };

    if let Some(ref sock_path) = sock {
        match fs::metadata(sock_path) {
            Ok(meta) if meta.file_type().is_socket() => {
                let mode = meta.permissions().mode() & 0o777;
                if mode & 0o077 == 0 {
                    println!("[OK]   socket: {} (mode {:04o})", sock_path.display(), mode);
                } else {
                    println!(
                        "[FAIL] socket: {} has overly permissive mode {:04o} (expected 0600)",
                        sock_path.display(),
                        mode
                    );
                    fails += 1;
                }
            }
            Ok(_) => {
                println!(
                    "[FAIL] socket: {} is not a UNIX socket",
                    sock_path.display()
                );
                fails += 1;
            }
            Err(err) => {
                println!("[FAIL] socket: {} unreachable ({err})", sock_path.display());
                fails += 1;
            }
        }

        // 4. Query daemon inspect JSON & verify D-Bus ownership + Hyprland + zero orphan noctalia
        let req = IpcRequest {
            cmd: "inspect".to_string(),
            args: Vec::new(),
        };
        match send_request(sock_path, &req) {
            Ok(resp) if resp.ok => {
                if let Some(data) = resp.data {
                    let pid = data["pid"].as_u64().unwrap_or(0);
                    let preset = data["layout_preset"].as_str().unwrap_or("unknown");
                    let surfaces = data["surface_count"].as_u64().unwrap_or(0);
                    let compositor = &data["compositor"];
                    let detected = compositor["detected"].as_str().unwrap_or("hyprland");
                    let socket = compositor["socket_connected"]
                        .as_bool()
                        .or_else(|| data["hypr_connected"].as_bool())
                        .unwrap_or(false);
                    let notif_ok = data["notifications_bus_owned"].as_bool().unwrap_or(false);
                    let tray_ok = data["tray_bus_owned"].as_bool().unwrap_or(false);

                    println!("[OK]   daemon: pid={pid} preset={preset} surfaces={surfaces}");
                    println!("[OK]   compositor.detected: {detected}");
                    if let Some(caps) = compositor["capabilities"].as_object() {
                        let enabled: Vec<_> = caps
                            .iter()
                            .filter(|(_, value)| value.as_bool() == Some(true))
                            .map(|(name, _)| name.as_str())
                            .collect();
                        println!("[OK]   compositor.capabilities: {}", enabled.join(", "));
                    }
                    if socket {
                        println!("[OK]   {detected}: IPC connected");
                    } else if detected == "hyprland" {
                        println!("[FAIL] hyprland: IPC disconnected");
                        fails += 1;
                    } else {
                        println!("[OK]   {detected}: Wayland fallback");
                    }
                    if let Some(plugins) = data["plugins"].as_array() {
                        for plugin in plugins {
                            if plugin["state"] == "faulted" {
                                let id = plugin["id"].as_str().unwrap_or("unknown");
                                let reason = plugin["reason"].as_str().unwrap_or("unknown reason");
                                println!("[WARN] plugin {id} Faulted: {reason}");
                            }
                        }
                    }
                    if notif_ok {
                        println!("[OK]   dbus: owns org.freedesktop.Notifications");
                    } else {
                        println!("[FAIL] dbus: does not own org.freedesktop.Notifications");
                        fails += 1;
                    }
                    if tray_ok {
                        println!("[OK]   dbus: owns org.kde.StatusNotifierWatcher");
                    } else {
                        println!("[FAIL] dbus: does not own org.kde.StatusNotifierWatcher");
                        fails += 1;
                    }
                } else {
                    println!("[FAIL] daemon: inspect returned empty data");
                    fails += 1;
                }
            }
            Ok(resp) => {
                println!("[FAIL] daemon: inspect error: {}", resp.message);
                fails += 1;
            }
            Err(err) => {
                println!("[FAIL] daemon: IPC query failed: {err}");
                fails += 1;
            }
        }
    }

    // 5. Ensure 0 orphan `noctalia` processes for current UID
    let orphan_noctalia = count_own_processes("noctalia");
    if orphan_noctalia == 0 {
        println!("[OK]   standalone: 0 orphan noctalia processes");
    } else {
        println!("[FAIL] standalone: found {orphan_noctalia} orphan noctalia process(es)");
        fails += 1;
    }

    if fails == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn count_own_processes(target_comm: &str) -> usize {
    // SAFETY: `getuid` has no preconditions and always succeeds.
    let my_uid = unsafe { libc::getuid() };
    let Ok(entries) = fs::read_dir("/proc") else {
        return 0;
    };
    let mut count = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid_str) = name.to_str() else {
            continue;
        };
        if pid_str.parse::<u32>().is_err() {
            continue;
        }
        let proc_dir = entry.path();
        let Ok(comm) = fs::read_to_string(proc_dir.join("comm")) else {
            continue;
        };
        if comm.trim() != target_comm {
            continue;
        }
        let Ok(status) = fs::read_to_string(proc_dir.join("status")) else {
            continue;
        };
        let owned = status
            .lines()
            .find(|l| l.starts_with("Uid:"))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|u| u.parse::<libc::uid_t>().ok())
            == Some(my_uid);
        if owned {
            count += 1;
        }
    }
    count
}

fn run_dmenu_cmd(args: &[String]) -> ExitCode {
    let mut prompt = String::from("Select > ");
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                println!("Usage: kaze-shell dmenu [-p|--prompt TEXT]");
                return ExitCode::SUCCESS;
            }
            "-p" | "--prompt" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("kaze-shell dmenu: {} requires a prompt string", args[i - 1]);
                    return ExitCode::from(2);
                };
                prompt = val.clone();
            }
            arg if arg.starts_with("--prompt=") => {
                prompt = arg.trim_start_matches("--prompt=").to_string();
            }
            other => {
                eprintln!("kaze-shell dmenu: unknown option '{other}'");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let mut payload = String::new();
    // Cap stdin payload slightly under IPC's 2 MiB JSON line cap to preserve framing safety.
    let mut handle = io::stdin().take(1_900_000);
    if let Err(err) = handle.read_to_string(&mut payload) {
        eprintln!("kaze-shell dmenu: failed reading stdin: {err}");
        return ExitCode::FAILURE;
    }

    let sock = match default_socket_path() {
        Ok(p) => p,
        Err(err) => {
            eprintln!("kaze-shell dmenu: {err}");
            return ExitCode::FAILURE;
        }
    };

    let req = IpcRequest {
        cmd: "dmenu-open".to_string(),
        args: vec![prompt, payload],
    };

    match send_request_with_timeout(&sock, &req, None) {
        Ok(resp) if resp.ok => {
            println!("{}", resp.message);
            ExitCode::SUCCESS
        }
        Ok(resp) => {
            if resp.message != "cancelled" && !resp.message.is_empty() {
                eprintln!("kaze-shell dmenu: {}", resp.message);
            }
            ExitCode::FAILURE
        }
        Err(err) => {
            eprintln!("kaze-shell dmenu: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_daemon_cmd(args: &[String]) -> ExitCode {
    let mut config_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--config" => {
                i += 1;
                let Some(p) = args.get(i) else {
                    eprintln!("kaze-shell daemon: --config requires a path");
                    return ExitCode::from(2);
                };
                config_path = Some(PathBuf::from(p));
            }
            other => {
                eprintln!("kaze-shell daemon: unknown option '{other}'");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let path = match config_path {
        Some(p) => p,
        None => match Config::default_path() {
            Ok(p) => p,
            Err(err) => {
                eprintln!("kaze-shell daemon: {err}");
                return ExitCode::FAILURE;
            }
        },
    };
    match daemon::run(path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("kaze-shell daemon: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_msg_cmd(args: &[String]) -> ExitCode {
    let Some((cmd, rest)) = args.split_first() else {
        eprintln!("kaze-shell msg: missing command (try `kaze-shell msg --help`)");
        return ExitCode::from(2);
    };
    if matches!(cmd.as_str(), "-h" | "--help" | "help") {
        print_usage();
        return ExitCode::SUCCESS;
    }

    if matches!(cmd.as_str(), "switcher" | "kaze-switcher" | "switcher-open")
        && rest
            .iter()
            .any(|arg| matches!(arg.as_str(), "-h" | "--help"))
    {
        println!("Usage: kaze-shell msg {}", kaze_ext_switcher::USAGE);
        return ExitCode::SUCCESS;
    }

    let sock = match default_socket_path() {
        Ok(p) => p,
        Err(err) => {
            eprintln!("kaze-shell msg: {err}");
            return ExitCode::FAILURE;
        }
    };

    let req = IpcRequest {
        cmd: cmd.clone(),
        args: rest.to_vec(),
    };

    let send_res = if cmd == "capture" && rest.iter().any(|a| a == "--geom-only") {
        send_request_with_timeout(&sock, &req, None)
    } else if matches!(
        cmd.as_str(),
        "templates-apply" | "theme-apply" | "theme-undo"
    ) {
        send_request_with_timeout(&sock, &req, Some(std::time::Duration::from_secs(120)))
    } else if cmd == "capture" && rest.iter().any(|a| a == "--save-only") {
        send_request_with_timeout(&sock, &req, Some(std::time::Duration::from_secs(10)))
    } else {
        send_request(&sock, &req)
    };

    match send_res {
        Ok(resp) => {
            if let Some(data) = resp.data {
                if let Ok(pretty) = serde_json::to_string_pretty(&data) {
                    println!("{pretty}");
                }
            } else if !resp.message.is_empty() {
                if resp.ok {
                    println!("{}", resp.message);
                } else {
                    eprintln!("kaze-shell msg: {}", resp.message);
                }
            }
            if resp.ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(err) => {
            eprintln!("kaze-shell msg: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_config_cmd(args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("validate") => {
            let mut strict = false;
            let mut json_out = false;
            let mut path_arg: Option<PathBuf> = None;
            for a in &args[1..] {
                match a.as_str() {
                    "-h" | "--help" => {
                        println!("Usage: kaze-shell config validate [--strict] [--json] [PATH]");
                        return ExitCode::SUCCESS;
                    }
                    "--strict" => strict = true,
                    "--json" => json_out = true,
                    s if s.starts_with('-') => {
                        eprintln!("kaze-shell config validate: unknown option '{s}'");
                        return ExitCode::from(2);
                    }
                    s => {
                        if path_arg.is_some() {
                            eprintln!(
                                "Usage: kaze-shell config validate [--strict] [--json] [PATH]"
                            );
                            return ExitCode::from(2);
                        }
                        path_arg = Some(PathBuf::from(s));
                    }
                }
            }
            let path = match path_arg {
                Some(p) => p,
                None => match Config::default_path() {
                    Ok(p) => p,
                    Err(err) => {
                        eprintln!("kaze-shell config validate: {err}");
                        return ExitCode::FAILURE;
                    }
                },
            };
            let report = Config::validate_file(&path);
            let strict_fail = report.has_errors() || (strict && report.has_warnings());
            if json_out {
                let mut payload = serde_json::to_value(&report).unwrap_or_default();
                if let Some(obj) = payload.as_object_mut() {
                    obj.insert("strict".into(), serde_json::Value::Bool(strict));
                    obj.insert("ok".into(), serde_json::Value::Bool(!strict_fail));
                }
                if let Ok(s) = serde_json::to_string_pretty(&payload) {
                    println!("{s}");
                }
            } else {
                for w in &report.warnings {
                    eprintln!(
                        "kaze-shell config validate: warning: {}: {}",
                        w.path, w.message
                    );
                }
                for e in &report.errors {
                    if e.path.is_empty() {
                        eprintln!("kaze-shell config validate: error: {}", e.message);
                    } else {
                        eprintln!(
                            "kaze-shell config validate: error: {}: {}",
                            e.path, e.message
                        );
                    }
                }
                if !strict_fail {
                    println!("OK: {}", path.display());
                }
            }
            if strict_fail {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        _ => {
            eprintln!("Usage: kaze-shell config validate [--strict] [--json] [PATH]");
            ExitCode::from(2)
        }
    }
}

fn run_lock_worker_cmd(args: &[String]) -> ExitCode {
    let mut cfg = kaze_lock::LockWorkerConfig::default();
    let mut config_path = None;
    let mut canvas_mode = None;
    let mut i = 0usize;
    while i < args.len() {
        let next_val = |idx: usize, flag: &str| -> Result<String, ExitCode> {
            args.get(idx + 1).cloned().ok_or_else(|| {
                eprintln!("kaze-shell lock-worker: {flag} expects a value");
                ExitCode::from(2)
            })
        };
        match args[i].as_str() {
            "-h" | "--help" => {
                println!(
                    "Usage: kaze-shell lock-worker [--config PATH] [--ipc-fd FD] [--pam-service SVC] [--grace-secs N] [--no-fprintd] [--no-media-keys] [--no-blur] [--bg HEX] [--wallpaper PATH] [--username USER] [--real-name NAME] [--avatar PATH] [--font FONT] [--sans-font FONT] [--clock-font FONT] [--font-scale SCALE] [--high-contrast]"
                );
                return ExitCode::SUCCESS;
            }
            "--config" => match next_val(i, "--config") {
                Ok(path) => config_path = Some(PathBuf::from(path)),
                Err(code) => return code,
            },
            "--canvas-primary" => match next_val(i, "--canvas-primary") {
                Ok(output) => cfg.canvas_primary = Some(output),
                Err(code) => return code,
            },
            "--canvas-monitor-id" => {
                let (Ok(output), Ok(id)) = (
                    next_val(i, "--canvas-monitor-id"),
                    next_val(i + 1, "--canvas-monitor-id"),
                ) else {
                    return ExitCode::from(2);
                };
                cfg.canvas_monitor_ids.insert(output, id);
                i += 1;
            }
            "--canvas-theme-mode" => {
                canvas_mode = match args.get(i + 1).map(String::as_str) {
                    Some("dark") => Some(kaze_core::ThemeMode::Dark),
                    Some("light") => Some(kaze_core::ThemeMode::Light),
                    _ => return ExitCode::from(2),
                };
            }
            "--ipc-fd" => {
                use std::os::fd::{FromRawFd, OwnedFd};
                use std::os::unix::net::UnixStream;

                let fd = next_val(i, "--ipc-fd")
                    .ok()
                    .and_then(|v| v.parse::<i32>().ok());
                let Some(fd) = fd.filter(|&fd| fd > 2 && cfg.ipc.is_none()) else {
                    eprintln!("kaze-shell lock-worker: invalid --ipc-fd");
                    return ExitCode::from(2);
                };
                // SAFETY: the daemon passes an inherited socket exclusively owned by the worker.
                cfg.ipc = unsafe {
                    let flags = libc::fcntl(fd, libc::F_GETFD);
                    (flags >= 0 && libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) == 0)
                        .then(|| UnixStream::from(OwnedFd::from_raw_fd(fd)))
                };
                if cfg.ipc.is_none() {
                    eprintln!("kaze-shell lock-worker: --ipc-fd is not open");
                    return ExitCode::from(2);
                }
            }
            "--pam-service" => match next_val(i, "--pam-service") {
                Ok(v) => cfg.pam_service = v,
                Err(code) => return code,
            },
            "--grace-secs" => match next_val(i, "--grace-secs") {
                Ok(v) => match v.parse::<u64>() {
                    Ok(n) => cfg.grace_secs = n,
                    Err(_) => return ExitCode::from(2),
                },
                Err(code) => return code,
            },
            "--bg" => match next_val(i, "--bg") {
                Ok(v) => cfg.background_color = v,
                Err(code) => return code,
            },
            "--wallpaper" => match next_val(i, "--wallpaper") {
                Ok(v) => cfg.wallpaper_path = Some(PathBuf::from(v)),
                Err(code) => return code,
            },
            "--username" => match next_val(i, "--username") {
                Ok(v) => cfg.username = v,
                Err(code) => return code,
            },
            "--real-name" => match next_val(i, "--real-name") {
                Ok(v) => cfg.real_name = v,
                Err(code) => return code,
            },
            "--avatar" => match next_val(i, "--avatar") {
                Ok(v) => cfg.avatar_path = Some(PathBuf::from(v)),
                Err(code) => return code,
            },
            "--font" => match next_val(i, "--font") {
                Ok(v) => cfg.font = v,
                Err(code) => return code,
            },
            "--sans-font" => match next_val(i, "--sans-font") {
                Ok(v) => cfg.sans_font = v,
                Err(code) => return code,
            },
            "--clock-font" => match next_val(i, "--clock-font") {
                Ok(v) => cfg.clock_font = v,
                Err(code) => return code,
            },
            "--font-scale" => match next_val(i, "--font-scale") {
                Ok(v) => match v.parse::<f32>() {
                    Ok(s) => cfg.font_scale = s,
                    Err(_) => return ExitCode::from(2),
                },
                Err(code) => return code,
            },
            "--locale" => {
                if let Err(code) = next_val(i, "--locale") {
                    return code;
                }
            }
            "--no-fprintd" => {
                cfg.fprintd = false;
                i += 1;
                continue;
            }
            "--no-media-keys" => {
                cfg.media_keys = false;
                i += 1;
                continue;
            }
            "--no-blur" => {
                cfg.blur = false;
                i += 1;
                continue;
            }
            "--high-contrast" => {
                cfg.high_contrast = true;
                i += 1;
                continue;
            }
            other => {
                eprintln!("kaze-shell lock-worker: unknown option '{other}'");
                return ExitCode::from(2);
            }
        }
        i += 2;
    }

    if let Some(path) = config_path.or_else(|| Config::default_path().ok()) {
        match Config::load_layered(&path, Config::settings_path().ok().as_deref()) {
            Ok(loaded) if loaded.canvas.enabled && loaded.canvas.show_lockscreen_widgets => {
                cfg.canvas_theme = loaded.theme;
                if let Some(mode) = canvas_mode {
                    cfg.canvas_theme.mode = mode;
                }
                cfg.canvas_widgets = loaded
                    .canvas
                    .widgets
                    .into_iter()
                    .filter(|w| w.layer == kaze_core::CanvasLayer::Lockscreen)
                    .collect();
            }
            Ok(_) => {}
            Err(err) => eprintln!("kaze-shell lock-worker: skipping canvas widgets: {err}"),
        }
    }

    match kaze_lock::run_lock_worker(cfg) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("kaze-shell lock-worker: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_capture_cmd(args: &[String]) -> ExitCode {
    match args.split_first() {
        Some((option, _)) if matches!(option.as_str(), "-h" | "--help") => {
            println!("Usage: kaze-capture [full|output|region|window] [--save-only PATH | --geom-only]\n       kaze-capture --annotate [FILE] [--output PATH]");
            ExitCode::SUCCESS
        }
        Some((option, rest)) if option == "--annotate" => run_annotate_cmd(rest),
        None => run_msg_cmd(&["capture".into(), "region".into()]),
        _ => {
            let mut request = vec!["capture".into()];
            request.extend_from_slice(args);
            if let Some(idx) = request.iter().position(|a| a == "--save-only") {
                if let Some(path) = request.get_mut(idx + 1) {
                    *path = match capture_path(path) {
                        Ok(path) => path,
                        Err(err) => {
                            eprintln!("kaze-capture: {err}");
                            return ExitCode::FAILURE;
                        }
                    };
                }
            }
            run_msg_cmd(&request)
        }
    }
}

fn capture_path(path: &str) -> Result<String, String> {
    std::path::absolute(path)
        .map_err(|err| err.to_string())?
        .into_os_string()
        .into_string()
        .map_err(|_| "absolute path is not UTF-8".into())
}

fn annotate_error(err: &str) -> ExitCode {
    eprintln!("kaze-shell annotate: {err}");
    ExitCode::FAILURE
}

fn run_annotate_cmd(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "Usage: kaze-shell annotate [FILE] [--output PATH] [--blur X,Y,W,H] [--backdrop PAD]\nWithout --blur or --backdrop, open the interactive editor."
        );
        return ExitCode::SUCCESS;
    }
    if !args.iter().any(|a| a == "--blur" || a == "--backdrop") {
        let mut request = vec!["annotate".into()];
        let mut rest = args;
        if let Some((file, options)) = args
            .split_first()
            .filter(|(file, _)| !file.starts_with('-'))
        {
            match capture_path(file) {
                Ok(path) => request.push(path),
                Err(err) => return annotate_error(&err),
            }
            rest = options;
        }
        match rest {
            [] => {}
            [opt, path] if matches!(opt.as_str(), "--output" | "-o") => match capture_path(path) {
                Ok(path) => request.extend([opt.clone(), path]),
                Err(err) => return annotate_error(&err),
            },
            _ => return annotate_error("usage: annotate [FILE] [--output PATH]"),
        }
        return run_msg_cmd(&request);
    }
    match kaze_ext_capture::editor::run_annotate_cli(args) {
        Ok(msg) => {
            println!("{msg}");
            ExitCode::SUCCESS
        }
        Err(err) => annotate_error(&err),
    }
}
