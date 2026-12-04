use crate::live_features::LiveFeatures;
use kaze_config::config_types::{Config, ThemeMode};
use kaze_render::codecs::image_codec::load_scaled_image_texture;
use kaze_render::core::Texture;
use kaze_shell_session::greeter::{GreeterAction, GreeterView};
use kaze_shell_session::parity_session::{render_greeter_parity, GreeterParity};
use kaze_shell_wayland::layer_spec::{Anchor, KeyboardMode, LayerRole, SurfaceSpec};
use kaze_shell_wayland::WaylandPresenter;
use kaze_ui::geometry::Point;
use kaze_ui::input::{InputEvent, TextEvent};
use kaze_ui::{HitRegion, Palette};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionEntry {
    pub name: String,
    pub command: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GreeterCache {
    pub theme_mode: Option<String>,
    pub theme_builtin: Option<String>,
    pub wallpaper_path: Option<String>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum GreetdRequest<'a> {
    CreateSession {
        username: &'a str,
    },
    PostAuthMessageResponse {
        response: Option<&'a str>,
    },
    StartSession {
        cmd: &'a [String],
        env: &'a [String],
    },
    CancelSession,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum GreetdResponse {
    Success,
    Error {
        error_type: String,
        description: String,
    },
    AuthMessage {
        auth_message_type: String,
        auth_message: String,
    },
}

fn send_greetd_request(
    stream: &mut UnixStream,
    request: &GreetdRequest<'_>,
) -> Result<GreetdResponse, String> {
    let payload = serde_json::to_vec(request).map_err(|err| err.to_string())?;
    let len =
        u32::try_from(payload.len()).map_err(|_| "greetd request payload too large".to_owned())?;
    stream
        .write_all(&len.to_ne_bytes())
        .map_err(|err| format!("greetd write len failed: {err}"))?;
    stream
        .write_all(&payload)
        .map_err(|err| format!("greetd write payload failed: {err}"))?;
    stream
        .flush()
        .map_err(|err| format!("greetd flush failed: {err}"))?;

    let mut len_buf = [0u8; 4];
    stream
        .read_exact(&mut len_buf)
        .map_err(|err| format!("greetd read len failed: {err}"))?;
    let resp_len = u32::from_ne_bytes(len_buf) as usize;
    if resp_len > 1024 * 1024 {
        return Err("greetd response too large".to_owned());
    }
    let mut resp_buf = vec![0u8; resp_len];
    stream
        .read_exact(&mut resp_buf)
        .map_err(|err| format!("greetd read payload failed: {err}"))?;
    serde_json::from_slice(&resp_buf).map_err(|err| format!("greetd invalid response: {err}"))
}

pub fn authenticate_greetd(
    socket_path: &Path,
    username: &str,
    password: &str,
    cmd: &[String],
) -> Result<(), String> {
    let mut stream = UnixStream::connect(socket_path)
        .map_err(|err| format!("greetd socket unavailable: {err}"))?;
    let mut response =
        send_greetd_request(&mut stream, &GreetdRequest::CreateSession { username })?;
    let mut password_sent = false;
    loop {
        match response {
            GreetdResponse::Success => {
                let start = send_greetd_request(
                    &mut stream,
                    &GreetdRequest::StartSession { cmd, env: &[] },
                )?;
                return match start {
                    GreetdResponse::Success => Ok(()),
                    GreetdResponse::Error { description, .. } => {
                        let _ = send_greetd_request(&mut stream, &GreetdRequest::CancelSession);
                        Err(description)
                    }
                    GreetdResponse::AuthMessage { auth_message, .. } => {
                        let _ = send_greetd_request(&mut stream, &GreetdRequest::CancelSession);
                        Err(auth_message)
                    }
                };
            }
            GreetdResponse::AuthMessage {
                auth_message_type,
                auth_message,
            } => {
                let answer = match auth_message_type.as_str() {
                    "secret" => {
                        if password_sent {
                            let _ = send_greetd_request(&mut stream, &GreetdRequest::CancelSession);
                            return Err("Authentication failed".to_owned());
                        }
                        password_sent = true;
                        Some(password)
                    }
                    "visible" => Some(""),
                    "info" | "error" => None,
                    _ => {
                        let _ = send_greetd_request(&mut stream, &GreetdRequest::CancelSession);
                        return Err(auth_message);
                    }
                };
                response = send_greetd_request(
                    &mut stream,
                    &GreetdRequest::PostAuthMessageResponse { response: answer },
                )?;
            }
            GreetdResponse::Error {
                error_type,
                description,
            } => {
                let _ = send_greetd_request(&mut stream, &GreetdRequest::CancelSession);
                return Err(if description.is_empty() {
                    error_type
                } else {
                    description
                });
            }
        }
    }
}

pub fn load_greeter_cache(cache_dir: &Path) -> GreeterCache {
    let raw = match std::fs::read_to_string(cache_dir.join("greeter.toml")) {
        Ok(raw) => raw,
        Err(_) => return GreeterCache::default(),
    };
    let Ok(table) = toml::from_str::<toml::Table>(&raw) else {
        return GreeterCache::default();
    };
    let theme = table.get("theme").and_then(toml::Value::as_table);
    let wallpaper = table.get("wallpaper").and_then(toml::Value::as_table);
    GreeterCache {
        theme_mode: theme
            .and_then(|t| t.get("mode"))
            .and_then(toml::Value::as_str)
            .map(ToOwned::to_owned),
        theme_builtin: theme
            .and_then(|t| t.get("builtin"))
            .and_then(toml::Value::as_str)
            .map(ToOwned::to_owned),
        wallpaper_path: wallpaper
            .and_then(|t| t.get("path"))
            .and_then(toml::Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(ToOwned::to_owned),
    }
}

pub fn parse_passwd_users(passwd_content: &str) -> Vec<String> {
    let mut users = Vec::new();
    for line in passwd_content.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() < 7 {
            continue;
        }
        let Ok(uid) = parts[2].parse::<u32>() else {
            continue;
        };
        let shell = parts[6].trim();
        let blocked = shell.is_empty()
            || shell.ends_with("/nologin")
            || shell.ends_with("/false")
            || shell == "/bin/sync";
        if (1000..65534).contains(&uid) && !blocked && !parts[0].is_empty() {
            users.push(parts[0].to_owned());
        }
    }
    users.sort();
    users.dedup();
    users
}

pub fn parse_desktop_session(content: &str) -> Option<SessionEntry> {
    let mut in_entry = false;
    let mut name = None;
    let mut exec = None;
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(val) = line.strip_prefix("Name=") {
            if name.is_none() && !val.trim().is_empty() {
                name = Some(val.trim().to_owned());
            }
        } else if let Some(val) = line.strip_prefix("Exec=") {
            let parts: Vec<String> = val
                .split_whitespace()
                .filter(|tok| !tok.starts_with('%'))
                .map(ToOwned::to_owned)
                .collect();
            if !parts.is_empty() {
                exec = Some(parts);
            }
        }
    }
    Some(SessionEntry {
        name: name?,
        command: exec?,
    })
}

fn discover_users() -> Vec<String> {
    let users = std::fs::read_to_string("/etc/passwd")
        .map(|raw| parse_passwd_users(&raw))
        .unwrap_or_default();
    if users.is_empty() {
        vec!["user".to_owned()]
    } else {
        users
    }
}

fn discover_sessions() -> Vec<SessionEntry> {
    let mut entries = Vec::new();
    for dir in ["/usr/share/wayland-sessions", "/usr/share/xsessions"] {
        let Ok(read) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = read
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "desktop"))
            .collect();
        paths.sort();
        for path in paths {
            if let Ok(raw) = std::fs::read_to_string(&path) {
                if let Some(entry) = parse_desktop_session(&raw) {
                    if !entries
                        .iter()
                        .any(|existing: &SessionEntry| existing.name == entry.name)
                    {
                        entries.push(entry);
                    }
                }
            }
        }
    }
    if let Some(pos) = entries
        .iter()
        .position(|entry| entry.name.to_ascii_lowercase().contains("hyprland"))
    {
        let hypr = entries.remove(pos);
        entries.insert(0, hypr);
    }
    if entries.is_empty() {
        entries.push(SessionEntry {
            name: "Hyprland".to_owned(),
            command: vec!["start-hyprland".to_owned()],
        });
    }
    entries
}

fn current_clock_and_date() -> (String, String, u64) {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let secs = (now_ms / 1000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::localtime_r(&secs, &mut tm);
    }
    let clock = format!("{:02}:{:02}", tm.tm_hour, tm.tm_min);
    let weekdays = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    let months = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let wday = weekdays
        .get(tm.tm_wday as usize)
        .copied()
        .unwrap_or("Today");
    let mon = months.get(tm.tm_mon as usize).copied().unwrap_or("");
    let date = format!("{wday}, {mon} {}", tm.tm_mday);
    (clock, date, now_ms)
}

fn hit_at(hits: &[HitRegion], x: f32, y: f32) -> Option<&str> {
    let pt = Point { x, y };
    hits.iter()
        .rev()
        .find_map(|hit| hit.rect.contains(pt).then_some(hit.id.as_str()))
}

fn run_power_action(action: &str) {
    let _ = Command::new("systemctl").arg(action).spawn();
}

pub fn run_greeter(args: &[String]) -> Result<(), String> {
    let mut cache_dir = PathBuf::from("/var/cache/kaze-greeter");
    let mut idx = 0;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if arg == "-h" || arg == "--help" {
            println!("Usage: kaze-shell greeter [--cache <dir>]");
            return Ok(());
        } else if arg == "--cache" || arg == "-c" {
            let Some(val) = args.get(idx + 1) else {
                return Err("greeter requires a path after --cache".to_owned());
            };
            cache_dir = PathBuf::from(val);
            idx += 2;
        } else if let Some(val) = arg.strip_prefix("--cache=") {
            cache_dir = PathBuf::from(val);
            idx += 1;
        } else {
            return Err(format!("unknown greeter argument: {arg}"));
        }
    }

    if std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty()) {
        return Err("WAYLAND_DISPLAY is not set".to_owned());
    }

    let cache = load_greeter_cache(&cache_dir);
    let mut config = Config::default();
    if let Some(mode) = cache.theme_mode.as_deref() {
        config.theme.mode = match mode {
            "light" => ThemeMode::Light,
            "auto" => ThemeMode::Auto,
            _ => ThemeMode::Dark,
        };
    }
    if let Some(builtin) = cache.theme_builtin {
        config.theme.builtin_palette = builtin;
    }
    let style = LiveFeatures::resolve_theme_style(&config);
    let palette = Palette::from_theme_style(&style);

    let sessions = discover_sessions();
    let mut view = GreeterView::default();
    view.users = discover_users();
    view.sessions = sessions.iter().map(|s| s.name.clone()).collect();

    let mut presenter = WaylandPresenter::connect()?;
    let (mut width, mut height) = presenter
        .outputs()
        .into_iter()
        .find(|o| o.width > 0 && o.height > 0)
        .map_or((1920, 1080), |o| (o.width, o.height));

    let wallpaper: Option<Texture> = cache
        .wallpaper_path
        .as_deref()
        .and_then(|path| load_scaled_image_texture(path, width, height));

    let mut status_error: Option<String> = None;
    let mut authenticating = false;
    let mut last_clock = String::new();
    let mut dirty = true;
    let mut hits: Vec<HitRegion> = Vec::new();
    let mut logged_in = false;

    while !logged_in {
        let (clock, date, now_ms) = current_clock_and_date();
        if clock != last_clock {
            last_clock = clock.clone();
            dirty = true;
        }
        if dirty {
            let (scene, next_hits) = render_greeter_parity(
                &GreeterParity {
                    width,
                    height,
                    wallpaper: wallpaper.as_ref(),
                    username: view.current_user(),
                    session_name: view.current_session(),
                    clock: &clock,
                    date: &date,
                    password_chars: view.password_len(),
                    authenticating,
                    status_error: status_error.as_deref(),
                    now_ms,
                },
                &palette,
            );
            hits = next_hits;
            presenter.upsert_surface(
                SurfaceSpec {
                    id: "kaze-greeter".to_owned(),
                    namespace: "kaze-greeter".to_owned(),
                    role: LayerRole::Overlay,
                    anchor: Anchor::TOP | Anchor::LEFT,
                    width,
                    height,
                    exclusive_zone: -1,
                    margins: (0, 0, 0, 0),
                    keyboard_mode: KeyboardMode::Exclusive,
                },
                &scene,
            )?;
            presenter.flush()?;
            dirty = false;
        }

        let mut pfd = libc::pollfd {
            fd: presenter.wayland_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pfd, 1, 15_000) };
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err.to_string());
        }
        if pfd.revents == 0 {
            continue;
        }
        presenter.read_and_dispatch()?;
        if presenter.outputs_changed() {
            if let Some((w, h)) = presenter
                .outputs()
                .into_iter()
                .find(|o| o.width > 0 && o.height > 0)
                .map(|o| (o.width, o.height))
            {
                width = w;
                height = h;
                dirty = true;
            }
        }

        let mut submit_now = false;
        for (_, event) in presenter.drain_input_events() {
            match event {
                InputEvent::TextInput(TextEvent::Commit(text) | TextEvent::Paste(text)) => {
                    if !authenticating {
                        view.push_password_str(&text);
                        status_error = None;
                        dirty = true;
                    }
                }
                InputEvent::KeyPress { key, modifiers } => {
                    if authenticating {
                        continue;
                    }
                    match key.as_str() {
                        "Return" | "KP_Enter" => submit_now = true,
                        "BackSpace" => {
                            view.pop_password_char();
                            dirty = true;
                        }
                        "Escape" => {
                            view.clear();
                            status_error = None;
                            dirty = true;
                        }
                        "Tab" | "ISO_Left_Tab" => {
                            if modifiers.shift || key == "ISO_Left_Tab" {
                                view.cycle_user(1);
                            } else {
                                view.cycle_session(1);
                            }
                            dirty = true;
                        }
                        "Up" => {
                            view.cycle_user(-1);
                            dirty = true;
                        }
                        "Down" => {
                            view.cycle_user(1);
                            dirty = true;
                        }
                        _ => {}
                    }
                }
                InputEvent::Press {
                    position,
                    button: 0x110,
                } => {
                    if authenticating {
                        continue;
                    }
                    match hit_at(&hits, position.x, position.y) {
                        Some("user:prev") => {
                            view.cycle_user(-1);
                            dirty = true;
                        }
                        Some("user:next") => {
                            view.cycle_user(1);
                            dirty = true;
                        }
                        Some("session:prev") => {
                            view.cycle_session(-1);
                            dirty = true;
                        }
                        Some("session:next") => {
                            view.cycle_session(1);
                            dirty = true;
                        }
                        Some("submit") => submit_now = true,
                        Some("power:suspend") => run_power_action("suspend"),
                        Some("power:reboot") => run_power_action("reboot"),
                        Some("power:poweroff") => run_power_action("poweroff"),
                        _ => {}
                    }
                }
                _ => {}
            }
        }

        if submit_now {
            if let Some(GreeterAction::Login { user, password, .. }) = view.submit() {
                let cmd = sessions
                    .get(view.selected_session_index())
                    .map(|s| s.command.clone())
                    .unwrap_or_else(|| vec!["start-hyprland".to_owned()]);
                authenticating = true;
                match std::env::var_os("GREETD_SOCK") {
                    Some(sock) if !sock.is_empty() => {
                        match authenticate_greetd(Path::new(&sock), &user, &password, &cmd) {
                            Ok(()) => logged_in = true,
                            Err(err) => {
                                status_error = Some(err);
                                authenticating = false;
                                dirty = true;
                            }
                        }
                    }
                    _ => {
                        status_error = Some("GREETD_SOCK is not set".to_owned());
                        authenticating = false;
                        dirty = true;
                    }
                }
            }
        }
    }

    presenter.remove_surface("kaze-greeter");
    let _ = presenter.flush();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        authenticate_greetd, load_greeter_cache, parse_desktop_session, parse_passwd_users,
    };
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    use std::thread;

    fn read_msg(stream: &mut std::os::unix::net::UnixStream) -> serde_json::Value {
        let mut len = [0u8; 4];
        stream.read_exact(&mut len).expect("read len");
        let n = u32::from_ne_bytes(len) as usize;
        let mut buf = vec![0u8; n];
        stream.read_exact(&mut buf).expect("read payload");
        serde_json::from_slice(&buf).expect("parse json")
    }

    fn write_msg(stream: &mut std::os::unix::net::UnixStream, value: &serde_json::Value) {
        let bytes = serde_json::to_vec(value).expect("encode json");
        let len = (bytes.len() as u32).to_ne_bytes();
        stream.write_all(&len).expect("write len");
        stream.write_all(&bytes).expect("write payload");
    }

    #[test]
    fn greetd_ipc_roundtrip_authenticates_and_starts_session() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock_path = dir.path().join("greetd.sock");
        let listener = UnixListener::bind(&sock_path).expect("bind unix sock");

        let server = thread::spawn(move || {
            let (mut conn, _) = listener.accept().expect("accept");
            let req1 = read_msg(&mut conn);
            assert_eq!(req1["type"], "create_session");
            assert_eq!(req1["username"], "bench");
            write_msg(
                &mut conn,
                &serde_json::json!({
                    "type": "auth_message",
                    "auth_message_type": "secret",
                    "auth_message": "Password:"
                }),
            );
            let req2 = read_msg(&mut conn);
            assert_eq!(req2["type"], "post_auth_message_response");
            assert_eq!(req2["response"], "s3cr3t");
            write_msg(&mut conn, &serde_json::json!({ "type": "success" }));
            let req3 = read_msg(&mut conn);
            assert_eq!(req3["type"], "start_session");
            assert_eq!(req3["cmd"], serde_json::json!(["start-hyprland"]));
            write_msg(&mut conn, &serde_json::json!({ "type": "success" }));
        });

        let result = authenticate_greetd(
            &sock_path,
            "bench",
            "s3cr3t",
            &["start-hyprland".to_owned()],
        );
        assert!(result.is_ok(), "expected ok, got {result:?}");
        server.join().expect("server thread");
    }

    #[test]
    fn parses_passwd_sessions_and_cache() {
        let users = parse_passwd_users(
            "root:x:0:0::/root:/bin/bash\nbench:x:1000:1000::/home/bench:/usr/bin/zsh\nnobody:x:65534:65534::/:/usr/bin/nologin\n",
        );
        assert_eq!(users, vec!["bench"]);

        let session = parse_desktop_session(
            "[Desktop Entry]\nName=Hyprland\nExec=start-hyprland %u\nType=Application\n",
        )
        .expect("session");
        assert_eq!(session.name, "Hyprland");
        assert_eq!(session.command, vec!["start-hyprland"]);

        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("greeter.toml"),
            "[theme]\nmode = \"dark\"\nbuiltin = \"Kanagawa\"\n[wallpaper]\npath = \"/tmp/w.jpg\"\n",
        )
        .expect("write");
        let cache = load_greeter_cache(dir.path());
        assert_eq!(cache.theme_mode.as_deref(), Some("dark"));
        assert_eq!(cache.theme_builtin.as_deref(), Some("Kanagawa"));
        assert_eq!(cache.wallpaper_path.as_deref(), Some("/tmp/w.jpg"));
    }
}
