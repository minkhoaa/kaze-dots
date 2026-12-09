pub mod css;
mod host;
pub mod manifest;
pub mod native_messaging;
pub mod settings;

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kaze_core::util::file_utils::read_regular_file_bounded;
use serde::Serialize;
use serde_json::Value;

pub use host::run_firefox_native_messaging_host;

pub const FIREFOX_THEME_POST_ACTION: &str = "firefox-theme";
pub const HOST_VERSION: &str = "kaze-2.9.0-compat";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirefoxThemePaths {
    pub colors_json: PathBuf,
    pub command: PathBuf,
    pub socket: PathBuf,
    pub manifest: PathBuf,
    pub settings: PathBuf,
    pub xdg_profiles: PathBuf,
    pub legacy_profiles: PathBuf,
    pub css_assets: PathBuf,
}

pub fn default_css_assets_dir() -> PathBuf {
    kaze_core::core::resource_paths::asset_path("firefox-theme")
}

impl FirefoxThemePaths {
    pub fn from_env() -> Self {
        let home = std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let cache_home = std::env::var_os("XDG_CACHE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let uid = unsafe { libc::getuid() };
        Self::from_roots(
            &home,
            config_home.as_deref(),
            cache_home.as_deref(),
            runtime_dir.as_deref(),
            &std::env::temp_dir(),
            default_css_assets_dir(),
            uid,
        )
    }

    pub fn from_roots(
        home: &Path,
        config_home: Option<&Path>,
        cache_home: Option<&Path>,
        runtime_dir: Option<&Path>,
        temp_dir: &Path,
        css_assets: PathBuf,
        uid: u32,
    ) -> Self {
        let config = config_home.map_or_else(|| home.join(".config"), Path::to_path_buf);
        let cache = cache_home.map_or_else(|| home.join(".cache"), Path::to_path_buf);
        let command_dir = runtime_dir.map_or_else(
            || temp_dir.join(format!("kaze-firefox-theme-{uid}")),
            |runtime| runtime.join("kaze-shell/firefox-theme"),
        );
        let css_assets = if css_assets.as_os_str().is_empty() {
            default_css_assets_dir()
        } else {
            css_assets
        };
        Self {
            colors_json: cache.join("wal/colors.json"),
            command: command_dir.join("command"),
            socket: temp_dir.join(format!("pywalfox_socket_{uid}")),
            manifest: home.join(".mozilla/native-messaging-hosts/pywalfox.json"),
            settings: config.join("pywalfox/config.json"),
            xdg_profiles: config.join("firefox"),
            legacy_profiles: home.join(".mozilla/firefox"),
            css_assets,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ColorsPayload {
    pub colors: Vec<String>,
    pub wallpaper: String,
}

pub fn load_colors(path: &Path) -> Result<ColorsPayload, String> {
    let source = read_regular_file_bounded(path, 4 * 1024 * 1024, false)
        .map_err(|_| format!("Could not read colors from: {}", path.display()))?;
    let root: Value = serde_json::from_slice(&source)
        .map_err(|error| format!("Failed to read colors: {error}"))?;
    let colors = root
        .get("colors")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{} does not contain any color values", path.display()))?;
    let wallpaper = root
        .get("wallpaper")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{} does not contain a wallpaper path", path.display()))?;
    let ordered: Option<Vec<_>> = (0..16)
        .map(|index| colors.get(&format!("color{index}"))?.as_str())
        .collect();
    let ordered = ordered.unwrap_or_else(|| {
        let mut entries: Vec<_> = colors
            .iter()
            .filter_map(|(key, value)| Some((key, value.as_str()?)))
            .collect();
        entries.sort_unstable_by_key(|(key, _)| *key);
        entries.into_iter().map(|(_, value)| value).collect()
    });
    if ordered.len() < 16 {
        return Err(format!(
            "{} containing the generated Pywal colors is invalid",
            path.display()
        ));
    }
    Ok(ColorsPayload {
        colors: ordered.into_iter().map(str::to_owned).collect(),
        wallpaper: wallpaper.into(),
    })
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[must_use]
pub struct FirefoxThemeApplyResult {
    pub success: bool,
    pub error: String,
    pub warning: String,
}

pub fn apply_firefox_theme(
    paths: &FirefoxThemePaths,
    colors_json: &Path,
    host_executable: &Path,
    mode: &str,
) -> FirefoxThemeApplyResult {
    let mut result = FirefoxThemeApplyResult::default();
    if colors_json.as_os_str().is_empty() {
        result.error = "colors.json path is empty".into();
        return result;
    }
    if !colors_json.is_file() {
        result.error = format!("colors.json not found: {}", colors_json.display());
        return result;
    }
    if let Err(error) = load_colors(colors_json) {
        result.error = error;
        return result;
    }
    let inspection = manifest::inspect(&paths.manifest);
    if inspection.ownership == manifest::Ownership::Foreign {
        result.warning = match inspection.host_path {
            Some(path) => format!(
                "leaving existing native messaging host at {}",
                path.display()
            ),
            None => format!(
                "leaving existing native messaging manifest at {}",
                paths.manifest.display()
            ),
        };
    } else if let Err(error) = manifest::install(&paths.manifest, host_executable) {
        result.error = error;
        return result;
    }
    if let Some(command @ (Command::Dark | Command::Light)) = Command::from_mode(mode) {
        apply_command(paths, command, &mut result.warning);
    }
    apply_command(paths, Command::Update, &mut result.warning);
    result.success = true;
    result
}

fn apply_command(paths: &FirefoxThemePaths, command: Command, warning: &mut String) {
    let result = persist_mode(paths, command);
    if let Err(error) = result {
        if warning.is_empty() {
            *warning = format!("failed to persist Firefox theme mode: {error}");
        }
    }
    if !notify_running_hosts(paths, command) && warning.is_empty() {
        *warning =
            "Firefox theme host is not running; colors will apply when the extension connects"
                .into();
    }
}

pub fn is_firefox_native_messaging_launch(args: &[impl AsRef<OsStr>]) -> bool {
    args.iter()
        .take(3)
        .any(|arg| arg.as_ref() == manifest::EXTENSION_ID)
}

pub fn run_firefox_theme_cli(
    paths: &FirefoxThemePaths,
    host_executable: &Path,
    args: &[impl AsRef<OsStr>],
) -> i32 {
    const USAGE: &str =
        "Usage: kaze-shell firefox-theme <install|uninstall|update|dark|light|auto|host|start|help>";
    let [action] = args else {
        eprintln!("{USAGE}");
        return 1;
    };
    let result = match action.as_ref().to_str() {
        Some("help" | "--help" | "-h") => {
            println!("{USAGE}\n\nManage Firefox theme integration with the Pywalfox extension.");
            Ok(())
        }
        Some("host" | "start") => run_firefox_native_messaging_host(paths)
            .map_err(|error| format!("Firefox theme host failed: {error}")),
        Some("install") => manifest::install(&paths.manifest, host_executable)
            .map_err(|error| format!("install failed: {error}"))
            .map(|()| println!(
                "Installed native messaging host manifest:\n  {}\n  path = {}\nRestart Firefox if it was already running.",
                paths.manifest.display(), host_executable.display()
            )),
        Some("uninstall") => manifest::uninstall(&paths.manifest)
            .map_err(|error| format!("uninstall failed to remove {}: {error}", paths.manifest.display()))
            .map(|()| println!("Removed {}", paths.manifest.display())),
        Some("update") => send_host_command(paths, Command::Update),
        Some(mode) if Command::from_mode(mode).is_some() => match Command::from_mode(mode) {
            Some(command) => send_host_command(paths, command),
            None => unreachable!(),
        },
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Command {
    Update,
    Dark,
    Light,
    Auto,
}

impl Command {
    fn from_mode(mode: &str) -> Option<Self> {
        match mode {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }

    fn from_wire(wire: &[u8]) -> Option<Self> {
        match wire {
            b"action:update" => Some(Self::Update),
            b"theme:mode:dark" => Some(Self::Dark),
            b"theme:mode:light" => Some(Self::Light),
            b"theme:mode:auto" => Some(Self::Auto),
            _ => None,
        }
    }

    fn wire(self) -> &'static [u8] {
        match self {
            Self::Update => b"action:update",
            Self::Dark => b"theme:mode:dark",
            Self::Light => b"theme:mode:light",
            Self::Auto => b"theme:mode:auto",
        }
    }

    fn mode(self) -> Option<&'static str> {
        match self {
            Self::Update => None,
            Self::Dark => Some("dark"),
            Self::Light => Some("light"),
            Self::Auto => Some("auto"),
        }
    }
}

fn persist_mode(paths: &FirefoxThemePaths, command: Command) -> io::Result<()> {
    if let Some(mode) = command.mode() {
        settings::set(&paths.settings, "theme_mode", mode)?;
    }
    Ok(())
}

fn publish_command(paths: &FirefoxThemePaths, command: Command) -> io::Result<()> {
    atomic_write(&paths.command, |out| out.write_all(command.wire()))
}

fn notify_running_hosts(paths: &FirefoxThemePaths, command: Command) -> bool {
    let published = publish_command(paths, command).is_ok();
    let sent = UnixDatagram::unbound().and_then(|socket| {
        socket.set_nonblocking(true)?;
        socket.send_to(command.wire(), &paths.socket)
    });
    published || sent.is_ok_and(|count| count == command.wire().len())
}

fn send_host_command(paths: &FirefoxThemePaths, command: Command) -> Result<(), String> {
    persist_mode(paths, command)
        .map_err(|error| format!("failed to persist Firefox theme mode: {error}"))?;
    if notify_running_hosts(paths, command) {
        Ok(())
    } else {
        Err("failed to notify Firefox theme hosts (no command file write and no socket)".into())
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    atomic_write(path, |out| {
        serde_json::to_writer_pretty(&mut *out, value)?;
        out.write_all(b"\n")
    })
}

fn atomic_write(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "path has no parent directory")
        })?;
    fs::create_dir_all(parent)?;
    let (temp, mut file) = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(".firefox-theme-{}-{id}.tmp", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_CLOEXEC)
            .open(&temp)
        {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error),
        }
    };
    let result = write(&mut file).and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests;
