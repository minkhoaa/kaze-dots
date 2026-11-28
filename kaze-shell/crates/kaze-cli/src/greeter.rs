use kaze_core::{
    greeter::CACHE_DIR,
    layout::{layout_state_path, load_persisted_preset},
    AppState, Config,
};
use kaze_greeter::SyncSource;
use kaze_ipc::{default_socket_path, send_request, IpcRequest};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub fn run(args: &[String], sync: bool) -> ExitCode {
    let command = if sync { "greeter-sync" } else { "greeter" };
    match inner(args, sync) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("kaze-shell {command}: {error}");
            ExitCode::FAILURE
        }
    }
}

fn inner(args: &[String], sync: bool) -> Result<(), String> {
    let mut target = PathBuf::from(CACHE_DIR);
    let mut sessions = PathBuf::from("/usr/share/wayland-sessions");
    let mut config = None;
    let mut rest = args.iter().map(String::as_str);
    while let Some(arg) = rest.next() {
        match arg {
            "--target" if sync => {
                target = PathBuf::from(rest.next().ok_or("--target requires a directory")?)
            }
            "--config" if sync => {
                config = Some(PathBuf::from(
                    rest.next().ok_or("--config requires a file")?,
                ))
            }
            "--cache" if !sync => {
                target = PathBuf::from(rest.next().ok_or("--cache requires a directory")?)
            }
            "--sessions" if !sync => {
                sessions = PathBuf::from(rest.next().ok_or("--sessions requires a directory")?)
            }
            "-h" | "--help" => {
                println!(
                    "{}",
                    if sync {
                        "Usage: kaze-shell greeter-sync [--target DIR] [--config FILE]"
                    } else {
                        "Usage: kaze-shell greeter [--cache DIR] [--sessions DIR]"
                    }
                );
                return Ok(());
            }
            _ => return Err(format!("unknown argument {arg:?}")),
        }
    }
    if !sync {
        return kaze_greeter::run(&target, &sessions);
    }
    sync_public(&target, config.as_deref())?;
    println!("synced public greeter assets to {}", target.display());
    Ok(())
}

fn sync_public(target: &Path, config: Option<&Path>) -> Result<(), String> {
    if config.is_none() {
        if let Some(source) = default_socket_path()
            .ok()
            .and_then(|sock| {
                send_request(
                    &sock,
                    &IpcRequest {
                        cmd: "greeter-source".into(),
                        args: Vec::new(),
                    },
                )
                .ok()
            })
            .filter(|response| response.ok)
            .and_then(|response| response.data)
            .and_then(|data| serde_json::from_value::<SyncSource>(data).ok())
        {
            return kaze_greeter::export(target, source, None);
        }
    }
    let loaded = match config {
        Some(path) => Config::load_from_path(path)?,
        None => Config::load_layered(
            &Config::default_path()?,
            Config::settings_path().ok().as_deref(),
        )?,
    };
    let mut state = AppState::new(loaded);
    if config.is_none() {
        if let Some(saved) = layout_state_path()
            .ok()
            .and_then(|path| load_persisted_preset(&path))
        {
            state.layout_preset = saved;
        }
    }
    let derive = state.config.wallpaper.dynamic_palette
        || state.config.theme.palette.eq_ignore_ascii_case("dynamic");
    let mut source = SyncSource::from_state(&state);
    if source.avatar.is_none() {
        source.avatar = std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(".face"))
            .filter(|path| path.is_file());
    }
    kaze_greeter::export(target, source, derive.then_some(state.theme_mode))
}
