use std::io::{self, Cursor, Read};
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::time::Duration;

use serde_json::json;
use tempfile::tempdir;

use super::native_messaging::{write_message, StdinReader, MAX_MESSAGE_SIZE};
use super::*;

fn test_paths(root: &Path) -> FirefoxThemePaths {
    FirefoxThemePaths::from_roots(root, None, None, Some(root), root, root.join("css"), 123)
}

fn colors(path: &Path, label: &str) -> io::Result<()> {
    let colors: serde_json::Map<_, _> = (0..16)
        .map(|i| (format!("color{i}"), json!(format!("{label}{i}"))))
        .collect();
    write_json(
        path,
        &json!({"colors": colors, "wallpaper": "/wallpaper.png"}),
    )
}

#[test]
fn ordered_colors_and_sorted_string_only_fallback() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("colors.json");
    colors(&path, "color ")?;
    let result = load_colors(&path)?;
    assert_eq!(result.colors[2], "color 2");
    assert_eq!(result.colors[10], "color 10");
    assert_eq!(result.wallpaper, "/wallpaper.png");

    let mut fallback: serde_json::Map<_, _> = (0..16)
        .rev()
        .map(|i| (format!("alt{i:02}"), json!(i.to_string())))
        .collect();
    fallback.insert("alt00-not-a-string".into(), json!(42));
    write_json(&path, &json!({"colors": &fallback, "wallpaper": ""}))?;
    assert_eq!(
        load_colors(&path)?.colors,
        (0..16).map(|i| i.to_string()).collect::<Vec<_>>()
    );
    fallback.remove("alt00");
    write_json(&path, &json!({"colors": fallback, "wallpaper": ""}))?;
    assert!(load_colors(&path).is_err());
    Ok(())
}

#[test]
fn profile_precedence_and_css_lifecycle() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let paths = test_paths(dir.path());
    let legacy = paths.legacy_profiles.join("legacy");
    fs::create_dir_all(&legacy)?;
    fs::write(
        paths.legacy_profiles.join("profiles.ini"),
        "[Profile0]\nPath=legacy\n",
    )?;
    let chrome =
        || css::firefox_chrome_path(&paths.settings, &paths.xdg_profiles, &paths.legacy_profiles);
    assert_eq!(chrome()?, legacy.join("chrome"));

    let xdg = paths.xdg_profiles.join("xdg");
    fs::create_dir_all(&xdg)?;
    fs::write(
        paths.xdg_profiles.join("profiles.ini"),
        "[Profile0]\r\nPath=xdg\r\n[InstallABC]\r\nDefault=missing\r\n",
    )?;
    assert_eq!(chrome()?, xdg.join("chrome"));
    let chosen = paths.xdg_profiles.join("chosen");
    fs::create_dir(&chosen)?;
    fs::write(
        paths.xdg_profiles.join("profiles.ini"),
        "[Profile0]\nPath=xdg\n[InstallABC]\nDefault=chosen\n",
    )?;
    assert_eq!(chrome()?, chosen.join("chrome"));

    let custom = dir.path().join("custom");
    fs::create_dir(&custom)?;
    fs::write(
        custom.join("profiles.ini"),
        format!("[Profile0]\nPath={}\nIsRelative=0\n", legacy.display()),
    )?;
    settings::set(
        &paths.settings,
        "profile_path",
        custom.to_str().ok_or("non-UTF-8 fixture")?,
    )?;
    settings::set(&paths.settings, "theme_mode", "auto")?;
    let chrome = chrome()?;
    assert_eq!(chrome, legacy.join("chrome"));

    fs::create_dir(&paths.css_assets)?;
    fs::write(
        paths.css_assets.join("userChrome.css"),
        ":root {\n --pywalfox-font-size: 12px;\n}",
    )?;
    assert!(css::enable(&chrome, &paths.css_assets, "../escape").is_err());
    css::enable(&chrome, &paths.css_assets, "userChrome")?;
    css::set_font_size(&chrome, "userChrome.css", 19)?;
    assert_eq!(
        fs::read_to_string(chrome.join("userChrome.css"))?,
        ":root {\n  --pywalfox-font-size: 19px;\n}\n"
    );
    css::disable(&chrome, "userChrome")?;
    assert!(!chrome.join("userChrome.css").exists());
    Ok(())
}

#[test]
fn apply_preserves_foreign_manifest_and_refreshes_owned_manifest(
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let paths = test_paths(dir.path());
    colors(&paths.colors_json, "color ")?;
    let browser_host = dir.path().join("kaze-bin");
    fs::write(&browser_host, b"fixture")?;
    let original = json!({"description": "foreign", "path": "/another/host"});
    write_json(&paths.manifest, &original)?;
    let result = apply_firefox_theme(&paths, &paths.colors_json, &browser_host, "dark");
    assert!(result.success, "{}", result.error);
    assert!(result.warning.contains("/another/host"));
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&paths.manifest)?)?,
        original
    );
    assert_eq!(
        settings::get(&paths.settings, "theme_mode").as_deref(),
        Some("dark")
    );
    assert_eq!(fs::read(&paths.command)?, b"action:update");

    write_json(
        &paths.manifest,
        &json!({"description": "Kaze Shell Pywalfox native messaging host"}),
    )?;
    let result = apply_firefox_theme(&paths, &paths.colors_json, &browser_host, "auto");
    assert!(result.success, "{result:?}");
    assert!(result.warning.is_empty(), "{result:?}");
    let mut blocked = paths.clone();
    blocked.command = browser_host.join("command");
    let blocked_result = apply_firefox_theme(&blocked, &paths.colors_json, &browser_host, "auto");
    assert!(blocked_result.success, "{blocked_result:?}");
    assert!(blocked_result
        .warning
        .contains("Firefox theme host is not running"));
    assert_eq!(
        settings::get(&paths.settings, "theme_mode").as_deref(),
        Some("dark")
    );
    let installed: Value = serde_json::from_slice(&fs::read(&paths.manifest)?)?;
    assert_eq!(
        installed["allowed_extensions"],
        json!([manifest::EXTENSION_ID])
    );
    assert_eq!(installed["path"], json!(browser_host.canonicalize()?));
    assert_eq!(installed["type"], "stdio");
    manifest::uninstall(&paths.manifest)?;
    assert_eq!(
        manifest::inspect(&paths.manifest).ownership,
        manifest::Ownership::Missing
    );
    Ok(())
}

struct Fragments<'a> {
    bytes: &'a [u8],
    paused: bool,
}

impl Read for Fragments<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.paused = !self.paused;
        if self.paused {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let len = buf.len().min(self.bytes.len()).min(2);
        self.bytes.read(&mut buf[..len])
    }
}

#[test]
fn native_frames_span_reads_and_recover_after_malformed_json() -> io::Result<()> {
    let valid = json!({"action": "debug:version"});
    let mut data = vec![1, 0, 0, 0, b'?'];
    write_message(&mut data, &valid)?;
    let mut input = Fragments {
        bytes: &data,
        paused: false,
    };
    let mut reader = StdinReader::default();
    let mut messages = Vec::new();
    for _ in 0..=data.len() * 2 {
        if let Some(message) = reader.try_read(&mut input)? {
            messages.push(message);
        }
        if reader.eof() {
            break;
        }
    }
    assert_eq!(messages, [json!({"action": "action:invalid"}), valid]);
    assert!(reader.eof());
    let mut reader = StdinReader::default();
    let len = ((MAX_MESSAGE_SIZE + 1) as u32).to_le_bytes();
    let failure = reader.try_read(&mut Cursor::new(len));
    assert!(matches!(failure, Err(error) if error.kind() == io::ErrorKind::InvalidData));
    Ok(())
}

fn receive(browser: &mut UnixStream) -> io::Result<Value> {
    StdinReader::default()
        .try_read(browser)?
        .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))
}

fn receive_matching(browser: &mut UnixStream, expected: &Value) -> io::Result<()> {
    for _ in 0..8 {
        if receive(browser)? == *expected {
            return Ok(());
        }
    }
    Err(io::Error::other(format!("did not receive {expected}")))
}

#[test]
fn legacy_socket_updates_primary_and_secondary_hosts() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let paths = test_paths(dir.path());
    colors(&paths.colors_json, "color ")?;
    std::thread::scope(|scope| -> io::Result<()> {
        let start = || -> io::Result<UnixStream> {
            let (mut browser, mut input) = UnixStream::pair()?;
            let mut out = input.try_clone()?;
            input.set_nonblocking(true)?;
            browser.set_read_timeout(Some(Duration::from_secs(2)))?;
            let paths = &paths;
            scope.spawn(move || host::run_host(paths, &mut input, &mut out));
            write_message(&mut browser, &json!({"action": "debug:version"}))?;
            assert_eq!(
                receive(&mut browser)?,
                json!({"action": "debug:version", "success": true, "data": HOST_VERSION})
            );
            Ok(browser)
        };
        let mut primary = start()?;
        let mut secondary = start()?;
        let sender = UnixDatagram::unbound()?;
        sender.send_to(b"theme:mode:dark", &paths.socket)?;
        let dark = json!({"action": "theme:mode", "success": true, "data": "dark"});
        receive_matching(&mut primary, &dark)?;
        receive_matching(&mut secondary, &dark)?;

        settings::set(&paths.settings, "theme_mode", "light")?;
        publish_command(&paths, Command::Update)?;
        let light = json!({"action": "theme:mode", "success": true, "data": "light"});
        let payload = json!({"action": "action:colors", "success": true, "data": load_colors(&paths.colors_json).map_err(io::Error::other)?});
        for browser in [&mut primary, &mut secondary] {
            receive_matching(browser, &light)?;
            receive_matching(browser, &payload)?;
        }
        Ok(())
    })?;
    assert!(!paths.socket.exists());
    Ok(())
}

#[test]
fn recognizes_only_native_launch_argument_slots() {
    assert!(is_firefox_native_messaging_launch(&[
        "kaze-shell",
        manifest::EXTENSION_ID
    ]));
    assert!(is_firefox_native_messaging_launch(&[
        "kaze-shell",
        "/path/to/browser",
        manifest::EXTENSION_ID
    ]));
    assert!(!is_firefox_native_messaging_launch(&[
        "kaze-shell",
        "firefox-theme",
        "help",
        manifest::EXTENSION_ID
    ]));
}

#[test]
fn rejects_fifo_inputs_without_blocking() -> io::Result<()> {
    let dir = tempdir()?;
    let fifo = dir.path().join("pipe");
    let c_fifo = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).expect("cstr");
    assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);

    assert!(load_colors(&fifo).is_err());
    assert!(settings::get(&fifo, "theme_mode").is_none());
    assert_eq!(
        manifest::inspect(&fifo).ownership,
        manifest::Ownership::Foreign
    );
    Ok(())
}
