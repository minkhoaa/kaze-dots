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
        if let Some(mut source) = default_socket_path()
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
            resolve_installed_wallpaper(&mut source);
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
    resolve_installed_wallpaper(&mut source);
    kaze_greeter::export(target, source, derive.then_some(state.theme_mode))
}

fn resolve_installed_wallpaper(source: &mut SyncSource) {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    let Some(raw) = source.wallpaper.as_ref() else {
        return;
    };
    if let Some(resolved) = resolve_wallpaper_symlink_in_home(&home, raw) {
        source.wallpaper = Some(resolved);
    }
}

/// `scripts/apply.sh` deploys bundled wallpapers into `$HOME/Pictures/Wallpapers/*` as symlinks,
/// while `kaze_greeter::export` rejects symlinks with `O_NOFOLLOW`. Resolve only safe regular
/// image symlinks inside `$HOME/Pictures/Wallpapers` so `greeter-sync` works OOTB without
/// relaxing symlink guards on untrusted paths or `export()`.
fn resolve_wallpaper_symlink_in_home(home: &Path, path: &Path) -> Option<PathBuf> {
    let expanded = kaze_ext_wallpaper::expand_tilde(&path.to_string_lossy());
    if expanded
        .as_os_str()
        .as_encoded_bytes()
        .starts_with(b"color:")
    {
        return None;
    }
    let wall_dir = home.join("Pictures/Wallpapers");
    if expanded.parent() != Some(wall_dir.as_path()) {
        return None;
    }
    let meta = std::fs::symlink_metadata(&expanded).ok()?;
    if !meta.file_type().is_symlink() {
        return None;
    }
    let canon = std::fs::canonicalize(&expanded).ok()?;
    let target_meta = std::fs::symlink_metadata(&canon).ok()?;
    if !target_meta.is_file() || canon.starts_with("/etc") {
        return None;
    }
    if canon
        .components()
        .any(|c| matches!(c.as_os_str().to_str(), Some(".ssh" | ".gnupg")))
        || canon.starts_with(home.join(".local/state"))
        || std::env::var_os("XDG_STATE_HOME").is_some_and(|dir| canon.starts_with(dir))
    {
        return None;
    }
    let ext = canon
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp") {
        return None;
    }
    Some(canon)
}

#[cfg(test)]
mod tests {
    use super::resolve_wallpaper_symlink_in_home;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn resolves_only_safe_image_symlinks_under_home_wallpapers() {
        let root = std::env::temp_dir().join(format!("kaze-greeter-wall-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let home = root.join("home");
        let wall_dir = home.join("Pictures/Wallpapers");
        let repo_dir = home.join("kaze-dots/assets/wallpapers");
        let state_dir = home.join(".local/state/kaze");
        fs::create_dir_all(&wall_dir).expect("mkdir wall");
        fs::create_dir_all(&repo_dir).expect("mkdir repo");
        fs::create_dir_all(&state_dir).expect("mkdir state");

        let real_wall = repo_dir.join("05-kanagawa.jpg");
        fs::write(&real_wall, b"jpg").expect("write real");
        let link_wall = wall_dir.join("05-kanagawa.jpg");
        std::os::unix::fs::symlink(&real_wall, &link_wall).expect("symlink wall");

        let secret = state_dir.join("secret.jpg");
        fs::write(&secret, b"secret").expect("write secret");
        let bad_state = wall_dir.join("bad-state.jpg");
        std::os::unix::fs::symlink(&secret, &bad_state).expect("symlink state");

        let bad_etc = wall_dir.join("passwd.png");
        std::os::unix::fs::symlink("/etc/passwd", &bad_etc).expect("symlink etc");

        assert_eq!(
            resolve_wallpaper_symlink_in_home(&home, &link_wall),
            Some(fs::canonicalize(&real_wall).expect("canon"))
        );
        assert_eq!(resolve_wallpaper_symlink_in_home(&home, &bad_state), None);
        assert_eq!(resolve_wallpaper_symlink_in_home(&home, &bad_etc), None);
        assert_eq!(
            resolve_wallpaper_symlink_in_home(&home, &PathBuf::from("/tmp/other.jpg")),
            None
        );

        let _ = fs::remove_dir_all(&root);
    }
}
