//! Firefox starts the shell binary with the manifest path and add-on ID. Each
//! native port has its own host process and watches the same atomic snapshot.

use kaze_core::theme::write_atomic;
use kaze_core::{xdg_state_home, Config, PaletteColors, ResolvedPalette};
use notify::{Event, EventKind, RecursiveMode, Watcher};
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

pub const HOST_NAME: &str = "kaze_shell_theme";
pub const DEFAULT_EXTENSION_ID: &str = "kaze-shell-theme@kaze-shell";

const MANIFEST_NAME: &str = "kaze_shell_theme.json";
const DESCRIPTION: &str = "Kaze Shell live Firefox theme";
const SNAPSHOT_NAME: &str = "firefox-theme.json";
const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

fn manifest_path(home: &Path) -> PathBuf {
    home.join(".mozilla/native-messaging-hosts")
        .join(MANIFEST_NAME)
}

fn snapshot_path() -> Result<PathBuf, String> {
    Ok(xdg_state_home()?.join("kaze").join(SNAPSHOT_NAME))
}

pub fn is_browser_invocation(args: &[String]) -> bool {
    let [manifest, extension] = args else {
        return false;
    };
    let manifest = Path::new(manifest);
    manifest.is_absolute()
        && manifest
            .file_name()
            .is_some_and(|name| name == MANIFEST_NAME)
        && !extension.is_empty()
}

fn generated_manifest(value: &Value) -> bool {
    value["name"] == HOST_NAME && value["description"] == DESCRIPTION && value["type"] == "stdio"
}

pub fn authorize_browser_invocation(args: &[String]) -> Result<(), String> {
    let [path, extension] = args else {
        return Err("invalid Firefox invocation".into());
    };
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME is not set")?;
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    authorize_manifest(Path::new(path), extension, &home, &exe)
}

fn authorize_manifest(
    path: &Path,
    extension: &str,
    home: &Path,
    executable: &Path,
) -> Result<(), String> {
    if path != manifest_path(home) || !home.is_absolute() || extension.is_empty() {
        return Err("unrecognized Firefox native host manifest".into());
    }
    let manifest = read_json_file(path).map_err(|err| format!("read Firefox manifest: {err}"))?;
    if !generated_manifest(&manifest)
        || manifest["path"].as_str() != executable.to_str()
        || manifest["allowed_extensions"] != json!([extension])
    {
        return Err("unauthorized Firefox extension".into());
    }
    Ok(())
}

pub fn install_manifest(home: &Path, executable: &Path, extension_id: &str) -> Result<(), String> {
    let exe = executable
        .to_str()
        .filter(|_| executable.is_absolute())
        .ok_or("Firefox requires an absolute UTF-8 executable path")?;
    if !home.is_absolute() {
        return Err("Firefox manifest requires an absolute HOME".into());
    }
    if extension_id.is_empty() || extension_id.chars().any(char::is_whitespace) {
        return Err("Firefox extension ID must be nonempty and contain no whitespace".into());
    }
    let path = manifest_path(home);
    let desired = json!({
        "name": HOST_NAME,
        "description": DESCRIPTION,
        "path": exe,
        "type": "stdio",
        "allowed_extensions": [extension_id]
    });
    match read_json_file(&path) {
        Ok(existing) if existing == desired => return Ok(()),
        Ok(existing) if generated_manifest(&existing) => (),
        Err(err) if err.kind() == io::ErrorKind::NotFound => (),
        Ok(_) | Err(_) => {
            return Err(format!(
                "Firefox manifest already exists at {}",
                path.display()
            ));
        }
    }
    let mut content = serde_json::to_string_pretty(&desired).map_err(|err| err.to_string())?;
    content.push('\n');
    write_atomic(&path, &content)
}

pub fn remove_manifest(home: &Path, executable: &Path) -> Result<(), String> {
    if !home.is_absolute() {
        return Err("Firefox manifest requires an absolute HOME".into());
    }
    let path = manifest_path(home);
    let owned = read_json_file(&path).is_ok_and(|value| {
        generated_manifest(&value) && value["path"].as_str() == executable.to_str()
    });
    if owned {
        match fs::remove_file(&path) {
            Ok(()) => (),
            Err(err) if err.kind() == io::ErrorKind::NotFound => (),
            Err(err) => return Err(format!("remove {}: {err}", path.display())),
        }
    }
    Ok(())
}

fn hex_color(value: &str, fallback: &'static str) -> String {
    let trimmed = value.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return format!("#{digits}");
    }
    fallback.to_owned()
}

fn as_firefox_theme(palette: &PaletteColors) -> Value {
    let surface = hex_color(&palette.surface, "#1f1f28");
    let container = hex_color(&palette.surface_container, "#2a2a37");
    let variant = hex_color(&palette.surface_variant, "#363646");
    let on_surface = hex_color(&palette.on_surface, "#dcd7ba");
    let on_container = hex_color(&palette.on_surface_container, "#dcd7ba");
    let on_variant = hex_color(&palette.on_surface_variant, "#9cabca");
    let accent = hex_color(&palette.primary, "#7e9cd8");
    let on_accent = hex_color(&palette.on_primary, "#16161d");
    let outline = hex_color(&palette.outline, "#54546d");
    json!({
        "colors": {
            "frame": surface,
            "frame_inactive": surface,
            "toolbar": container,
            "toolbar_text": on_container,
            "toolbar_top_separator": outline,
            "toolbar_field": variant,
            "toolbar_field_text": on_variant,
            "toolbar_field_border_focus": accent,
            "toolbar_field_highlight": accent,
            "toolbar_field_highlight_text": on_accent,
            "tab_selected": container,
            "tab_background_text": on_surface,
            "tab_text": on_container,
            "tab_line": accent,
            "ntp_background": surface,
            "ntp_text": on_surface,
            "popup": container,
            "popup_text": on_container,
            "popup_border": outline,
            "popup_highlight": accent,
            "popup_highlight_text": on_accent
        }
    })
}

pub fn publish_palette(colors: &PaletteColors) -> Result<(), String> {
    publish_snapshot(&snapshot_path()?, &as_firefox_theme(colors))
}

fn publish_snapshot(path: &Path, value: &Value) -> Result<(), String> {
    if read_json_file(path).is_ok_and(|current| current == *value) {
        return Ok(());
    }
    let content = serde_json::to_string(value).map_err(|err| err.to_string())?;
    write_atomic(path, &content)
}

fn read_json_file(path: &Path) -> io::Result<Value> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected a regular JSON file",
        ));
    }
    let mut body = Vec::new();
    file.take((MAX_MESSAGE_BYTES + 1) as u64)
        .read_to_end(&mut body)?;
    if body.len() > MAX_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized JSON file",
        ));
    }
    serde_json::from_slice(&body).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

fn read_message(input: &mut impl Read) -> io::Result<Option<Value>> {
    let mut header = [0; 4];
    loop {
        match input.read(&mut header[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    input.read_exact(&mut header[1..])?;
    let size = u32::from_le_bytes(header) as usize;
    if !(1..=MAX_MESSAGE_BYTES).contains(&size) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid Firefox frame length",
        ));
    }
    let mut body = vec![0; size];
    input.read_exact(&mut body)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

fn write_message(output: &mut impl Write, value: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(value)?;
    if body.len() > MAX_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized Firefox frame",
        ));
    }
    output.write_all(&(body.len() as u32).to_le_bytes())?;
    output.write_all(&body)?;
    output.flush()
}

enum HostEvent {
    Request,
    Refresh,
    End(io::Result<()>),
}

fn watch_snapshot(
    path: &Path,
    events: mpsc::SyncSender<HostEvent>,
) -> Result<notify::RecommendedWatcher, String> {
    let dir = path
        .parent()
        .ok_or("Firefox snapshot directory is missing")?;
    fs::create_dir_all(dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
    let snapshot = path.to_owned();
    let mut watch = notify::recommended_watcher(move |result: notify::Result<Event>| {
        if let Ok(event) = result {
            if event.need_rescan()
                || (!matches!(event.kind, EventKind::Access(_))
                    && event.paths.iter().any(|path| path == &snapshot))
            {
                // Any queued request or refresh reads the latest atomic snapshot.
                let _ = events.try_send(HostEvent::Refresh);
            }
        }
    })
    .map_err(|err| format!("create Firefox theme watcher: {err}"))?;
    watch
        .watch(dir, RecursiveMode::NonRecursive)
        .map_err(|err| format!("watch {}: {err}", dir.display()))?;
    Ok(watch)
}

fn run_session(
    path: &Path,
    mut input: impl Read + Send + 'static,
    mut output: impl Write,
    fallback: impl FnOnce() -> Value,
) -> Result<(), String> {
    let (sender, events) = mpsc::sync_channel(4);
    let _watch = watch_snapshot(path, sender.clone())?;
    let _reader = thread::Builder::new()
        .name("firefox-stdin".into())
        .spawn(move || loop {
            let event = match read_message(&mut input) {
                Ok(Some(_)) => HostEvent::Request,
                Ok(None) => HostEvent::End(Ok(())),
                Err(err) => HostEvent::End(Err(err)),
            };
            let done = matches!(event, HostEvent::End(_));
            if sender.send(event).is_err() || done {
                break;
            }
        })
        .map_err(|err| format!("start Firefox input reader: {err}"))?;
    // The pipe itself subscribes, even if the extension never sends a get-theme message.
    let mut current = read_json_file(path).unwrap_or_else(|_| fallback());
    let mut send = |value: &Value| match write_message(&mut output, value) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(false),
        Err(err) => Err(format!("write Firefox message: {err}")),
    };
    if !send(&current)? {
        return Ok(());
    }
    for event in events {
        if let HostEvent::End(result) = event {
            return result.map_err(|err| format!("read Firefox message: {err}"));
        }
        if let Ok(next) = read_json_file(path) {
            // An immediate get-theme after connect must not leave a duplicate queued frame.
            if next != current {
                if !send(&next)? {
                    break;
                }
                current = next;
            }
        }
    }
    Ok(())
}

pub fn run_native_host() -> Result<(), String> {
    run_session(&snapshot_path()?, io::stdin(), io::stdout().lock(), || {
        let config = Config::default_path()
            .and_then(|path| Config::load_layered(&path, Config::settings_path().ok().as_deref()))
            .unwrap_or_default();
        let palette =
            ResolvedPalette::load(&config.theme.palette, config.theme.palettes_dir.as_deref());
        as_firefox_theme(palette.for_mode(config.theme.mode))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    static TEST_ID: AtomicU64 = AtomicU64::new(0);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let id = TEST_ID.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("kaze-firefox-{}-{id}", std::process::id()));
            fs::create_dir(&path).expect("create test directory");
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn frames_are_le_and_count_utf8_bytes() {
        let message = json!("\u{1ecf}");
        let mut bytes = Vec::new();
        write_message(&mut bytes, &message).expect("write framed JSON");
        assert_eq!(bytes[..4], [5, 0, 0, 0]);
        assert_eq!(
            read_message(&mut bytes.as_slice()).expect("decode framed JSON"),
            Some(message)
        );
        assert_eq!(read_message(&mut &[][..]).expect("clean EOF"), None);
    }

    #[test]
    fn rejects_oversized_truncated_and_invalid_requests() {
        let oversized = ((MAX_MESSAGE_BYTES + 1) as u32).to_le_bytes();
        for mut bytes in [
            oversized.as_slice(),
            &[2],
            &[2, 0, 0, 0, b'{'],
            &[2, 0, 0, 0, b'!', b'!'],
            &[0, 0, 0, 0],
        ] {
            assert!(read_message(&mut bytes).is_err());
        }
    }

    #[test]
    fn manifest_points_to_the_same_binary_and_limits_add_on_id() {
        let home = TestDirectory::new();
        let binary = home.0.join("bin/kaze-shell");
        install_manifest(&home.0, &binary, DEFAULT_EXTENSION_ID).expect("install test manifest");
        let path = manifest_path(&home.0);
        let manifest = read_json_file(&path).expect("load test manifest");
        assert_eq!(manifest["name"], "kaze_shell_theme");
        assert_eq!(manifest["type"], "stdio");
        assert_eq!(manifest["path"].as_str(), binary.to_str());
        assert_eq!(
            manifest["allowed_extensions"],
            json!([DEFAULT_EXTENSION_ID])
        );
        assert!(is_browser_invocation(&[
            path.display().to_string(),
            DEFAULT_EXTENSION_ID.into()
        ]));
        assert!(!is_browser_invocation(&[
            MANIFEST_NAME.into(),
            DEFAULT_EXTENSION_ID.into()
        ]));
        assert!(authorize_manifest(&path, DEFAULT_EXTENSION_ID, &home.0, &binary).is_ok());
        assert!(authorize_manifest(&path, "unknown@example.org", &home.0, &binary).is_err());
        assert!(
            authorize_manifest(&path, DEFAULT_EXTENSION_ID, &home.0, Path::new("/other")).is_err()
        );

        install_manifest(&home.0, &binary, "custom@example.org").expect("update test manifest");
        assert!(authorize_manifest(&path, DEFAULT_EXTENSION_ID, &home.0, &binary).is_err());
        assert!(authorize_manifest(&path, "custom@example.org", &home.0, &binary).is_ok());
        remove_manifest(&home.0, &binary).expect("remove generated manifest");
        assert!(!path.exists());

        fs::write(&path, "{}").expect("write user manifest");
        assert!(install_manifest(&home.0, &binary, DEFAULT_EXTENSION_ID).is_err());
        remove_manifest(&home.0, &binary).expect("leave user manifest");
        assert_eq!(fs::read_to_string(path).expect("user manifest"), "{}");
    }

    #[test]
    fn sends_current_theme_and_pushes_atomic_changes_without_another_request() {
        let dir = TestDirectory::new();
        let path = dir.0.join(SNAPSHOT_NAME);
        let worker_path = path.clone();
        let (host_input, browser_input) = io::pipe().expect("create host input pipe");
        let (mut browser_output, host_output) = io::pipe().expect("create host output pipe");
        let (sender, messages) = mpsc::channel();
        let reader = thread::spawn(move || loop {
            let message = read_message(&mut browser_output);
            let done = !matches!(message, Ok(Some(_)));
            if sender.send(message).is_err() || done {
                break;
            }
        });
        let worker = thread::spawn(move || {
            run_session(&worker_path, host_input, host_output, || {
                as_firefox_theme(&PaletteColors::kanagawa_dark())
            })
        });
        let receive = || {
            messages
                .recv_timeout(Duration::from_secs(3))
                .expect("receive host response within 3s")
                .expect("read framed host response")
        };

        let initial = receive().expect("receive initial theme with no request");
        for role in [
            "frame",
            "toolbar",
            "tab_selected",
            "ntp_background",
            "popup",
        ] {
            assert!(initial["colors"][role].is_string(), "missing role {role}");
        }

        let updated = as_firefox_theme(&PaletteColors::kanagawa_light());
        assert_ne!(updated, initial);
        publish_snapshot(&path, &updated).expect("publish updated snapshot");
        assert_eq!(receive(), Some(updated));

        drop(browser_input);
        worker
            .join()
            .expect("join native host")
            .expect("native host exited cleanly");
        reader.join().expect("join browser output reader");
    }
}
