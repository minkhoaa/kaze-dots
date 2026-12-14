use crate::live_features::LiveFeatures;
use kaze_config::config_types::{Config, ThemeMode};
use kaze_render::codecs::image_codec::{
    load_scaled_image_texture, load_scaled_image_texture_sync, set_async_image_wakeup,
};
use kaze_render::core::Texture;
use kaze_render::Scene;
use kaze_shell_session::greeter::{GreeterAction, GreeterView};
use kaze_shell_session::parity_session::{
    control_theme_from_config, render_greeter_parity_with_theme, GreeterParity,
};
use kaze_shell_wayland::layer_spec::{Anchor, KeyboardMode, LayerRole, SurfaceSpec};
use kaze_shell_wayland::WaylandPresenter;
use kaze_ui::geometry::Point;
use kaze_ui::input::{InputEvent, TextEvent};
use kaze_ui::{HitRegion, Palette};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{mpsc, Arc};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionEntry {
    pub name: String,
    pub command: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GreeterCache {
    pub theme_mode: Option<String>,
    pub theme_builtin: Option<String>,
    pub wallpaper_path: Option<String>,
    pub corner_radius_scale: Option<f32>,
    pub button_borders: Option<bool>,
    pub card_borders: Option<bool>,
    pub input_borders: Option<bool>,
    pub popup_borders: Option<bool>,
    pub panel_borders: Option<bool>,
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

const MAX_GREETD_SECRET_BYTES: usize = 64 * 1024;

fn greetd_request_buffer(request: &GreetdRequest<'_>) -> Result<Zeroizing<Vec<u8>>, String> {
    let secret_len = match request {
        GreetdRequest::PostAuthMessageResponse {
            response: Some(secret),
        } => secret.len(),
        _ => 0,
    };
    if secret_len > MAX_GREETD_SECRET_BYTES {
        return Err("greetd response secret too large".to_owned());
    }
    Ok(Zeroizing::new(Vec::with_capacity(256 + secret_len * 6)))
}

fn send_greetd_request(
    stream: &mut UnixStream,
    request: &GreetdRequest<'_>,
) -> Result<GreetdResponse, String> {
    let mut payload = greetd_request_buffer(request)?;
    serde_json::to_writer(&mut *payload, request).map_err(|err| err.to_string())?;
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
    drop(payload);

    let mut len_buf = [0u8; 4];
    stream
        .read_exact(&mut len_buf)
        .map_err(|err| format!("greetd read len failed: {err}"))?;
    let resp_len = u32::from_ne_bytes(len_buf) as usize;
    if resp_len > 1024 * 1024 {
        return Err("greetd response too large".to_owned());
    }
    let mut resp_buf = Zeroizing::new(vec![0u8; resp_len]);
    stream
        .read_exact(&mut resp_buf)
        .map_err(|err| format!("greetd read payload failed: {err}"))?;
    serde_json::from_slice(&resp_buf).map_err(|err| format!("greetd invalid response: {err}"))
}

const MAX_GREETD_ROUNDS: usize = 16;

struct GreeterImageWakeupGuard;

impl Drop for GreeterImageWakeupGuard {
    fn drop(&mut self) {
        set_async_image_wakeup(None);
    }
}

fn ms_until_next_minute(now_ms: u64) -> i32 {
    let rem = 60_000 - (now_ms % 60_000);
    rem.clamp(1, 60_000) as i32
}

pub fn authenticate_greetd(
    socket_path: &Path,
    username: &str,
    password: &str,
    cmd: &[String],
) -> Result<(), String> {
    authenticate_greetd_with_timeout(
        socket_path,
        username,
        password,
        cmd,
        std::time::Duration::from_secs(10),
    )
}

pub fn authenticate_greetd_with_timeout(
    socket_path: &Path,
    username: &str,
    password: &str,
    cmd: &[String],
    timeout: std::time::Duration,
) -> Result<(), String> {
    let mut stream = UnixStream::connect(socket_path)
        .map_err(|err| format!("greetd socket unavailable: {err}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout.min(std::time::Duration::from_secs(5))));
    let mut response =
        send_greetd_request(&mut stream, &GreetdRequest::CreateSession { username })?;
    let mut password_sent = false;
    let mut rounds = 0usize;
    loop {
        if rounds >= MAX_GREETD_ROUNDS {
            let _ = send_greetd_request(&mut stream, &GreetdRequest::CancelSession);
            return Err("greetd authentication exceeded round limit".to_owned());
        }
        rounds += 1;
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
    let shell = table.get("shell").and_then(toml::Value::as_table);
    let panel = shell
        .and_then(|s| s.get("panel"))
        .and_then(toml::Value::as_table);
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
        corner_radius_scale: shell
            .and_then(|s| s.get("corner_radius_scale"))
            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
            .map(|v| v as f32)
            .filter(|v| v.is_finite()),
        button_borders: shell
            .and_then(|s| s.get("button_borders"))
            .and_then(toml::Value::as_bool),
        card_borders: shell
            .and_then(|s| s.get("card_borders"))
            .and_then(toml::Value::as_bool),
        input_borders: shell
            .and_then(|s| s.get("input_borders"))
            .and_then(toml::Value::as_bool),
        popup_borders: shell
            .and_then(|s| s.get("popup_borders"))
            .and_then(toml::Value::as_bool),
        panel_borders: panel
            .and_then(|p| p.get("borders"))
            .and_then(toml::Value::as_bool),
    }
}

pub fn greeter_config_from_cache(cache: &GreeterCache) -> Config {
    let mut config = Config::default();
    if let Some(mode) = cache.theme_mode.as_deref() {
        config.theme.mode = match mode {
            "light" => ThemeMode::Light,
            "auto" => ThemeMode::Auto,
            _ => ThemeMode::Dark,
        };
    }
    if let Some(builtin) = cache.theme_builtin.as_deref() {
        config.theme.builtin_palette = builtin.to_owned();
    }
    if let Some(scale) = cache.corner_radius_scale.filter(|v| v.is_finite()) {
        config.shell.corner_radius_scale = scale.clamp(0.0, 2.0);
    }
    if let Some(v) = cache.button_borders {
        config.shell.button_borders = v;
    }
    if let Some(v) = cache.card_borders {
        config.shell.card_borders = v;
    }
    if let Some(v) = cache.input_borders {
        config.shell.input_borders = v;
    }
    if let Some(v) = cache.popup_borders {
        config.shell.popup_borders = v;
    }
    if let Some(v) = cache.panel_borders {
        config.shell.panel.borders = v;
    }
    config
}

pub fn render_greeter_surface(
    config: &Config,
    palette: &Palette,
    state: &GreeterParity<'_>,
) -> (Scene, Vec<HitRegion>) {
    let control_theme = control_theme_from_config(config);
    render_greeter_parity_with_theme(state, palette, control_theme)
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
    let mut hidden = false;
    let mut no_display = false;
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
        if let Some(val) = line.strip_prefix("Hidden=") {
            if val.trim().eq_ignore_ascii_case("true") {
                hidden = true;
            }
        } else if let Some(val) = line.strip_prefix("NoDisplay=") {
            if val.trim().eq_ignore_ascii_case("true") {
                no_display = true;
            }
        } else if let Some(val) = line.strip_prefix("Name=") {
            if name.is_none() && !val.trim().is_empty() {
                name = Some(val.trim().to_owned());
            }
        } else if let Some(val) = line.strip_prefix("Exec=") {
            let parts: Vec<String> = tokenize_session_exec(val)
                .into_iter()
                .filter(|tok| !tok.starts_with('%'))
                .collect();
            if !parts.is_empty() {
                exec = Some(parts);
            }
        }
    }
    if hidden || no_display {
        return None;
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

fn discover_sessions(custom_dir: Option<&Path>) -> Vec<SessionEntry> {
    let mut entries = Vec::new();
    let dirs: Vec<PathBuf> = match custom_dir {
        Some(dir) => vec![dir.to_path_buf()],
        None => vec![
            PathBuf::from("/usr/share/wayland-sessions"),
            PathBuf::from("/usr/share/xsessions"),
        ],
    };
    for dir in dirs {
        let Ok(read) = std::fs::read_dir(&dir) else {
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

fn tokenize_session_exec(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
            continue;
        }
        if in_double {
            if ch == '\\' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            } else if ch == '"' {
                in_double = false;
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\'' => {
                in_single = true;
                in_token = true;
            }
            '"' => {
                in_double = true;
                in_token = true;
            }
            '\\' => {
                in_token = true;
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            c if c.is_whitespace() => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            c => {
                in_token = true;
                current.push(c);
            }
        }
    }
    if in_token {
        tokens.push(current);
    }
    tokens
}

fn run_power_action(action: &str) {
    if let Ok(mut child) = Command::new("systemctl").arg(action).spawn() {
        let _ = std::thread::Builder::new()
            .name("kaze-reap".to_owned())
            .spawn(move || {
                let _ = child.wait();
            });
    }
}

pub fn run_greeter(args: &[String]) -> Result<(), String> {
    let mut cache_dir = PathBuf::from("/var/cache/kaze-greeter");
    let mut sessions_dir: Option<PathBuf> = None;
    let mut idx = 0;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if arg == "-h" || arg == "--help" {
            println!("Usage: kaze-shell greeter [--cache <dir>] [--sessions <dir>]");
            return Ok(());
        } else if arg == "--cache" || arg == "-c" {
            let Some(val) = args.get(idx + 1).filter(|v| !v.trim().is_empty()) else {
                return Err("greeter requires a path after --cache".to_owned());
            };
            cache_dir = PathBuf::from(val);
            idx += 2;
        } else if let Some(val) = arg.strip_prefix("--cache=") {
            if val.trim().is_empty() {
                return Err("greeter requires a path after --cache=".to_owned());
            }
            cache_dir = PathBuf::from(val);
            idx += 1;
        } else if arg == "--sessions" {
            let Some(val) = args.get(idx + 1).filter(|v| !v.trim().is_empty()) else {
                return Err("greeter requires a path after --sessions".to_owned());
            };
            sessions_dir = Some(PathBuf::from(val));
            idx += 2;
        } else if let Some(val) = arg.strip_prefix("--sessions=") {
            if val.trim().is_empty() {
                return Err("greeter requires a path after --sessions=".to_owned());
            }
            sessions_dir = Some(PathBuf::from(val));
            idx += 1;
        } else {
            return Err(format!("unknown greeter argument: {arg}"));
        }
    }

    if std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty()) {
        return Err("WAYLAND_DISPLAY is not set".to_owned());
    }

    let cache = load_greeter_cache(&cache_dir);
    let config = greeter_config_from_cache(&cache);
    let style = LiveFeatures::resolve_theme_style(&config);
    let palette = Palette::from_theme_style(&style);

    let sessions = discover_sessions(sessions_dir.as_deref());
    let mut view = GreeterView::default();
    view.users = discover_users();
    view.sessions = sessions.iter().map(|s| s.name.clone()).collect();

    let mut presenter = WaylandPresenter::connect()?;
    presenter.set_render_backend_config(kaze_shell_wayland::RenderBackendMode::parse(
        &config.shell.render_backend,
    ));
    let mut outputs: Vec<(String, u32, u32, f32)> = presenter
        .outputs()
        .into_iter()
        .filter(|o| o.width > 0 && o.height > 0)
        .map(|o| (o.name, o.width, o.height, (o.scale.max(1) as f32)))
        .collect();
    if outputs.is_empty() {
        outputs.push((String::new(), 1920, 1080, 1.0));
    }
    let mut primary_scale = presenter.primary_scale().max(1.0);

    let (img_wake_r, img_wake_w) = {
        let mut fds = [-1; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) } == 0 {
            unsafe {
                (
                    Some(OwnedFd::from_raw_fd(fds[0])),
                    Some(Arc::new(OwnedFd::from_raw_fd(fds[1]))),
                )
            }
        } else {
            (None, None)
        }
    };
    let _img_wake_guard = GreeterImageWakeupGuard;
    if let Some(fd) = img_wake_w.as_ref().map(Arc::clone) {
        set_async_image_wakeup(Some(Arc::new(move || {
            let byte = [1_u8];
            let _ = unsafe { libc::write(fd.as_raw_fd(), byte.as_ptr().cast(), 1) };
        })));
    }
    let has_img_wakeup = img_wake_r.is_some();

    let mut wallpapers: HashMap<(u32, u32), Option<Texture>> = HashMap::new();
    let load_wp = |w: u32, h: u32, scale: f32, map: &mut HashMap<(u32, u32), Option<Texture>>| {
        if let Some(path) = cache.wallpaper_path.as_deref() {
            let pw = ((w as f32) * scale.clamp(1.0, 4.0)).round().max(1.0) as u32;
            let ph = ((h as f32) * scale.clamp(1.0, 4.0)).round().max(1.0) as u32;
            let tex = if has_img_wakeup {
                load_scaled_image_texture(path, pw, ph)
            } else {
                load_scaled_image_texture_sync(path, pw, ph)
            };
            if tex.is_some() {
                map.insert((pw, ph), tex);
            }
        }
    };
    for &(_, w, h, s) in &outputs {
        load_wp(w, h, s.max(primary_scale), &mut wallpapers);
    }

    let (auth_tx, auth_rx) = mpsc::channel::<Result<(), String>>();
    let (auth_wake_r, auth_wake_w) = {
        let mut fds = [-1; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) } == 0 {
            unsafe {
                (
                    Some(OwnedFd::from_raw_fd(fds[0])),
                    Some(Arc::new(OwnedFd::from_raw_fd(fds[1]))),
                )
            }
        } else {
            (None, None)
        }
    };

    let mut status_error: Option<String> = None;
    let mut authenticating = false;
    let mut last_clock = String::new();
    let mut dirty = true;
    let mut hits_by_surface: HashMap<String, Vec<HitRegion>> = HashMap::new();
    let mut active_surfaces: HashSet<String> = HashSet::new();
    let mut logged_in = false;

    while !logged_in {
        let (clock, date, now_ms) = current_clock_and_date();
        if clock != last_clock {
            last_clock = clock.clone();
            dirty = true;
        }
        if dirty {
            let mut desired_surfaces = HashSet::new();
            hits_by_surface.clear();
            for (idx, (out_name, w, h, out_scale)) in outputs.iter().enumerate() {
                let eff_scale = (*out_scale).max(primary_scale);
                let pw = ((*w as f32) * eff_scale).round().max(1.0) as u32;
                let ph = ((*h as f32) * eff_scale).round().max(1.0) as u32;
                if !wallpapers.contains_key(&(pw, ph)) {
                    load_wp(*w, *h, eff_scale, &mut wallpapers);
                }
                let wp_tex = wallpapers.get(&(pw, ph)).and_then(Option::as_ref);
                let (scene, next_hits) = render_greeter_surface(
                    &config,
                    &palette,
                    &GreeterParity {
                        width: *w,
                        height: *h,
                        wallpaper: wp_tex,
                        username: view.current_user(),
                        session_name: view.current_session(),
                        clock: &clock,
                        date: &date,
                        password_chars: view.password_len(),
                        authenticating,
                        status_error: status_error.as_deref(),
                        now_ms,
                    },
                );
                let sid = if out_name.is_empty() {
                    "kaze-greeter".to_owned()
                } else {
                    format!("kaze-greeter:{out_name}")
                };
                hits_by_surface.insert(sid.clone(), next_hits);
                desired_surfaces.insert(sid.clone());
                presenter.upsert_surface_on_output(
                    SurfaceSpec {
                        id: sid,
                        namespace: "kaze-greeter".to_owned(),
                        role: LayerRole::Overlay,
                        anchor: Anchor::TOP | Anchor::LEFT,
                        width: *w,
                        height: *h,
                        exclusive_zone: -1,
                        margins: (0, 0, 0, 0),
                        keyboard_mode: if idx == 0 {
                            KeyboardMode::Exclusive
                        } else {
                            KeyboardMode::OnDemand
                        },
                        input_rect: None,
                    },
                    (!out_name.is_empty()).then_some(out_name.as_str()),
                    &scene,
                )?;
            }
            for stale in active_surfaces.difference(&desired_surfaces) {
                presenter.remove_surface(stale);
            }
            active_surfaces = desired_surfaces;
            presenter.flush()?;
            dirty = false;
        }

        let mut pfds = vec![libc::pollfd {
            fd: presenter.wayland_fd(),
            events: libc::POLLIN,
            revents: 0,
        }];
        let auth_idx = auth_wake_r.as_ref().map(|fd| {
            let idx = pfds.len();
            pfds.push(libc::pollfd {
                fd: fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            idx
        });
        let img_idx = img_wake_r.as_ref().map(|fd| {
            let idx = pfds.len();
            pfds.push(libc::pollfd {
                fd: fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            idx
        });
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let idle_clock_ms = ms_until_next_minute(now_ms);
        let mut timeout_ms = presenter.next_repeat_timeout().map_or(idle_clock_ms, |d| {
            d.as_millis().clamp(1, idle_clock_ms as u128) as i32
        });
        if authenticating && auth_wake_r.is_none() {
            timeout_ms = timeout_ms.min(50);
        }
        if presenter.dispatch_pending()? > 0 {
            timeout_ms = 0;
        }
        pfds[0].events = presenter.poll_events();
        let ready =
            unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, timeout_ms) };
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err.to_string());
        }
        if img_idx.is_some_and(|i| pfds[i].revents != 0) {
            if let Some(fd) = img_wake_r.as_ref() {
                let mut buf = [0u8; 64];
                loop {
                    let n =
                        unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
                    if n <= 0 {
                        break;
                    }
                }
            }
            dirty = true;
        }
        if auth_idx.is_some_and(|i| pfds[i].revents != 0) {
            if let Some(fd) = auth_wake_r.as_ref() {
                let mut buf = [0u8; 64];
                loop {
                    let n =
                        unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
                    if n <= 0 {
                        break;
                    }
                }
            }
        }
        for result in auth_rx.try_iter() {
            match result {
                Ok(()) => logged_in = true,
                Err(err) => {
                    status_error = Some(err);
                    authenticating = false;
                    dirty = true;
                }
            }
        }
        if logged_in {
            break;
        }
        let mut submit_now = false;
        if pfds[0].revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
            return Err("Wayland display disconnected".to_owned());
        }
        if pfds[0].revents & libc::POLLOUT != 0 {
            presenter.flush()?;
        }
        if pfds[0].revents & (libc::POLLIN | libc::POLLHUP) != 0 {
            presenter.read_and_dispatch()?;
            let next_primary_scale = presenter.primary_scale().max(1.0);
            if (next_primary_scale - primary_scale).abs() > 0.01 {
                primary_scale = next_primary_scale;
                dirty = true;
            }
            if presenter.outputs_changed() {
                let mut next_outputs: Vec<(String, u32, u32, f32)> = presenter
                    .outputs()
                    .into_iter()
                    .filter(|o| o.width > 0 && o.height > 0)
                    .map(|o| (o.name, o.width, o.height, (o.scale.max(1) as f32)))
                    .collect();
                if next_outputs.is_empty() {
                    next_outputs.push((String::new(), 1920, 1080, 1.0));
                }
                if next_outputs != outputs {
                    outputs = next_outputs;
                    wallpapers.clear();
                    dirty = true;
                }
            }
            for (out_name, w, h, _) in &mut outputs {
                let sid = if out_name.is_empty() {
                    "kaze-greeter".to_owned()
                } else {
                    format!("kaze-greeter:{out_name}")
                };
                if let Some((cw, ch)) = presenter.surface_configured_size(&sid) {
                    if cw != *w || ch != *h {
                        *w = cw;
                        *h = ch;
                        dirty = true;
                    }
                }
            }
        }
        let _ = presenter.poll_key_repeat();
        for (surface_id, event) in presenter.drain_input_events() {
            match event {
                InputEvent::TextInput(TextEvent::Commit(text) | TextEvent::Paste(text)) => {
                    let text = Zeroizing::new(text);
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
                    if modifiers.control && key.eq_ignore_ascii_case("u") {
                        view.clear();
                        status_error = None;
                        dirty = true;
                        continue;
                    }
                    match key.as_str() {
                        "Return" | "Enter" | "KP_Enter" => submit_now = true,
                        "BackSpace" | "Backspace" => {
                            view.pop_password_char();
                            status_error = None;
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
                        "Up" | "ArrowUp" => {
                            view.cycle_user(-1);
                            dirty = true;
                        }
                        "Down" | "ArrowDown" => {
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
                    let hits = hits_by_surface
                        .get(&surface_id)
                        .or_else(|| hits_by_surface.values().next())
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    match hit_at(hits, position.x, position.y) {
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

        if submit_now && !authenticating {
            if let Some(GreeterAction::Login { user, password, .. }) = view.submit() {
                let password = Zeroizing::new(password);
                let cmd = sessions
                    .get(view.selected_session_index())
                    .map(|s| s.command.clone())
                    .unwrap_or_else(|| vec!["start-hyprland".to_owned()]);
                match std::env::var_os("GREETD_SOCK") {
                    Some(sock) if !sock.is_empty() => {
                        authenticating = true;
                        status_error = None;
                        dirty = true;
                        let sock_path = PathBuf::from(sock);
                        let tx = auth_tx.clone();
                        let wake_fd = auth_wake_w.as_ref().map(Arc::clone);
                        std::thread::spawn(move || {
                            let res = authenticate_greetd(&sock_path, &user, &password, &cmd);
                            let _ = tx.send(res);
                            if let Some(fd) = wake_fd {
                                let byte = [1u8];
                                let _ =
                                    unsafe { libc::write(fd.as_raw_fd(), byte.as_ptr().cast(), 1) };
                            }
                        });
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

    set_async_image_wakeup(None);
    for sid in active_surfaces {
        presenter.remove_surface(&sid);
    }
    let _ = presenter.flush();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        authenticate_greetd, authenticate_greetd_with_timeout, greetd_request_buffer,
        greeter_config_from_cache, load_greeter_cache, ms_until_next_minute, parse_desktop_session,
        parse_passwd_users, render_greeter_surface, GreetdRequest, GreeterCache, GreeterParity,
        MAX_GREETD_ROUNDS, MAX_GREETD_SECRET_BYTES,
    };
    use crate::live_features::LiveFeatures;
    use kaze_render::PaintOp;
    use kaze_ui::Palette;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    use std::thread;
    use std::time::{Duration, Instant};
    use zeroize::{Zeroize, Zeroizing};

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

        assert!(parse_desktop_session(
            "[Desktop Entry]\nName=HiddenDE\nExec=hidden-wm\nHidden=true\n"
        )
        .is_none());
        assert!(parse_desktop_session(
            "[Desktop Entry]\nName=NoDisplayDE\nExec=nodisplay-wm\nNoDisplay=TRUE\n"
        )
        .is_none());

        assert_eq!(ms_until_next_minute(0), 60_000);
        assert_eq!(ms_until_next_minute(15_250), 44_750);
        assert_eq!(ms_until_next_minute(59_999), 1);
    }

    #[test]
    fn greetd_secret_serialization_keeps_its_allocation_and_scrubs_on_drop() {
        let secret = Zeroizing::new("\0".repeat(MAX_GREETD_SECRET_BYTES));
        let request = GreetdRequest::PostAuthMessageResponse {
            response: Some(&secret),
        };
        let mut buf: Zeroizing<Vec<u8>> = greetd_request_buffer(&request).expect("request buffer");
        let ptr = buf.as_ptr();
        let capacity = buf.capacity();
        serde_json::to_writer(&mut *buf, &request).expect("serialize secret");
        assert_eq!(buf.as_ptr(), ptr);
        assert_eq!(buf.capacity(), capacity);
        assert!(buf.len() > secret.len() * 6);
        drop(Zeroizing::new(buf.iter_mut()));
        assert!(buf.iter().all(|&byte| byte == 0));
        buf.zeroize();
        assert!(buf.is_empty());
    }

    #[test]
    fn greetd_rejects_oversized_secrets_before_serialization() {
        let secret = Zeroizing::new("x".repeat(MAX_GREETD_SECRET_BYTES + 1));
        let request = GreetdRequest::PostAuthMessageResponse {
            response: Some(&secret),
        };
        assert!(greetd_request_buffer(&request).is_err());
    }

    #[test]
    fn greetd_ipc_times_out_on_hung_server_and_caps_infinite_auth_rounds() {
        let dir = tempfile::tempdir().expect("tempdir");

        let hang_sock = dir.path().join("hang.sock");
        let hang_listener = UnixListener::bind(&hang_sock).expect("bind hang sock");
        let hang_server = thread::spawn(move || {
            let (mut conn, _) = hang_listener.accept().expect("accept hang");
            let _ = read_msg(&mut conn);
            thread::sleep(Duration::from_millis(400));
        });
        let started = Instant::now();
        let hang_res = authenticate_greetd_with_timeout(
            &hang_sock,
            "bench",
            "pw",
            &["start-hyprland".to_owned()],
            Duration::from_millis(120),
        );
        assert!(hang_res.is_err());
        assert!(started.elapsed() < Duration::from_millis(1000));
        hang_server.join().expect("hang server join");

        let loop_sock = dir.path().join("loop.sock");
        let loop_listener = UnixListener::bind(&loop_sock).expect("bind loop sock");
        let loop_server = thread::spawn(move || {
            let (mut conn, _) = loop_listener.accept().expect("accept loop");
            let req1 = read_msg(&mut conn);
            assert_eq!(req1["type"], "create_session");
            let mut saw_cancel = false;
            for _ in 0..=MAX_GREETD_ROUNDS + 2 {
                write_msg(
                    &mut conn,
                    &serde_json::json!({
                        "type": "auth_message",
                        "auth_message_type": "info",
                        "auth_message": "loop"
                    }),
                );
                let next_req = read_msg(&mut conn);
                if next_req["type"] == "cancel_session" {
                    saw_cancel = true;
                    write_msg(&mut conn, &serde_json::json!({ "type": "success" }));
                    break;
                }
                assert_eq!(next_req["type"], "post_auth_message_response");
            }
            assert!(saw_cancel, "expected CancelSession after round limit");
        });
        let loop_res = authenticate_greetd_with_timeout(
            &loop_sock,
            "bench",
            "pw",
            &["start-hyprland".to_owned()],
            Duration::from_secs(2),
        );
        assert!(loop_res
            .err()
            .is_some_and(|e| e.contains("exceeded round limit")));
        loop_server.join().expect("loop server join");
    }

    #[test]
    fn caelestia_config_activates_m3_greeter_rendering_and_preserves_sharp_preset() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("greeter.toml"),
            "[theme]\nmode = \"dark\"\nbuiltin = \"Kanagawa\"\n[shell]\ncorner_radius_scale = 1.45\nbutton_borders = false\ncard_borders = false\ninput_borders = false\npopup_borders = false\n[shell.panel]\nborders = false\n",
        )
        .expect("write caelestia greeter cache");
        let cache = load_greeter_cache(dir.path());
        assert_eq!(cache.corner_radius_scale, Some(1.45));
        assert_eq!(cache.button_borders, Some(false));
        assert_eq!(cache.card_borders, Some(false));
        assert_eq!(cache.input_borders, Some(false));
        assert_eq!(cache.popup_borders, Some(false));
        assert_eq!(cache.panel_borders, Some(false));

        let caelestia_cfg = greeter_config_from_cache(&cache);
        let style = LiveFeatures::resolve_theme_style(&caelestia_cfg);
        let palette = Palette::from_theme_style(&style);
        let state = GreeterParity {
            width: 1280,
            height: 720,
            clock: "14:05",
            date: "Wednesday, December 9",
            ..GreeterParity::default()
        };
        let (m3_scene, m3_hits) = render_greeter_surface(&caelestia_cfg, &palette, &state);
        let m3_paint = m3_scene.paint_scene.as_ref().expect("m3 greeter paint");
        assert!(
            m3_paint
                .ops
                .iter()
                .any(|op| matches!(op, PaintOp::Text { payload, .. } if payload.text == "14")),
            "expected M3 split hour text on greeter"
        );
        assert!(
            m3_paint
                .ops
                .iter()
                .any(|op| matches!(op, PaintOp::Text { payload, .. } if payload.text == "05")),
            "expected M3 split minute text on greeter"
        );
        assert!(
            m3_paint.ops.iter().any(|op| matches!(
                op,
                PaintOp::Text { payload, .. } if payload.text == "WEDNESDAY, DECEMBER 9"
            )),
            "expected M3 uppercase date on greeter"
        );
        assert!(
            m3_paint.ops.iter().any(|op| matches!(
                op,
                PaintOp::Rect { rect: r, style, .. }
                    if (r.width - 500.0).abs() < 0.5
                        && style.radii.tl >= 26.0
                        && style.border_width == 0.0
            )),
            "expected borderless rounded M3 greeter card"
        );
        for id in [
            "user:prev",
            "user:next",
            "session:prev",
            "session:next",
            "password",
            "submit",
            "power:suspend",
            "power:reboot",
            "power:poweroff",
        ] {
            assert!(
                m3_hits.iter().any(|h| h.id == id),
                "missing greeter hit {id}"
            );
        }

        let sharp_cfg = greeter_config_from_cache(&GreeterCache {
            corner_radius_scale: Some(0.0),
            button_borders: Some(true),
            card_borders: Some(true),
            input_borders: Some(true),
            popup_borders: Some(true),
            panel_borders: Some(true),
            ..GreeterCache::default()
        });
        let (sharp_scene, _) = render_greeter_surface(&sharp_cfg, &palette, &state);
        let sharp_paint = sharp_scene
            .paint_scene
            .as_ref()
            .expect("sharp greeter paint");
        assert!(
            !sharp_paint
                .ops
                .iter()
                .any(|op| matches!(op, PaintOp::Text { payload, .. } if payload.text == "14")),
            "sharp preset must not activate M3 split clock on greeter"
        );
        assert!(
            sharp_paint.ops.iter().any(|op| matches!(
                op,
                PaintOp::Rect { rect: r, style, .. }
                    if (r.width - 480.0).abs() < 0.5
                        && style.radii.tl == 0.0
                        && style.border_width >= 1.0
            )),
            "sharp preset must keep bordered 0px greeter card"
        );

        let nan_cfg = greeter_config_from_cache(&GreeterCache {
            corner_radius_scale: Some(f32::NAN),
            button_borders: Some(false),
            card_borders: Some(false),
            input_borders: Some(false),
            popup_borders: Some(false),
            panel_borders: Some(false),
            ..GreeterCache::default()
        });
        assert!((nan_cfg.shell.corner_radius_scale - 1.0).abs() < f32::EPSILON);
        let (nan_scene, _) = render_greeter_surface(&nan_cfg, &palette, &state);
        let nan_paint = nan_scene.paint_scene.as_ref().expect("nan greeter paint");
        assert!(nan_paint.ops.iter().all(|op| {
            if let PaintOp::Rect { style, .. } = op {
                style.radii.tl.is_finite()
                    && style.radii.tr.is_finite()
                    && style.radii.br.is_finite()
                    && style.radii.bl.is_finite()
            } else {
                true
            }
        }));
    }

    #[test]
    fn greeter_sync_propagates_caelestia_m3_and_sharp_chrome_to_greeter_runtime() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cfg_dir = dir.path().join("config");
        let cache_dir = dir.path().join("cache");
        std::fs::create_dir_all(&cfg_dir).expect("create config dir");
        std::fs::write(cfg_dir.join("master.key"), "DO_NOT_LEAK_GREETER_SECRET")
            .expect("write secret fixture");
        std::fs::write(
            cfg_dir.join("config.toml"),
            "[theme]\nmode = \"dark\"\nbuiltin = \"Kanagawa\"\n[shell]\ncorner_radius_scale = 1.45\nbutton_borders = false\ncard_borders = false\ninput_borders = false\npopup_borders = false\n[shell.panel]\nborders = false\n",
        )
        .expect("write caelestia config.toml");

        let paths = kaze_config::config_service::ConfigPaths {
            config_dir: cfg_dir.clone(),
            system_dirs: Vec::new(),
            settings_path: cfg_dir.join("settings.json"),
            state_path: cfg_dir.join("state.json"),
            setup_marker: cfg_dir.join(".setup-complete"),
        };
        let manifest_path = crate::cli_dispatch::sync_greeter_to_with_paths(&cache_dir, &paths)
            .expect("sync caelestia greeter");
        let raw = std::fs::read_to_string(&manifest_path).expect("read greeter.toml");
        assert!(!raw.contains("DO_NOT_LEAK_GREETER_SECRET"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&manifest_path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o644);
        }

        let parsed: toml::Table = toml::from_str(&raw).expect("parse synced greeter.toml");
        let mut top_keys: Vec<&str> = parsed.keys().map(String::as_str).collect();
        top_keys.sort();
        assert_eq!(top_keys, vec!["shell", "theme", "wallpaper"]);
        let shell_tbl = parsed
            .get("shell")
            .and_then(toml::Value::as_table)
            .expect("shell table");
        for key in shell_tbl.keys() {
            assert!(
                matches!(
                    key.as_str(),
                    "corner_radius_scale"
                        | "button_borders"
                        | "card_borders"
                        | "input_borders"
                        | "popup_borders"
                        | "panel"
                ),
                "unexpected greeter.toml shell key: {key}"
            );
        }
        let panel_tbl = shell_tbl
            .get("panel")
            .and_then(toml::Value::as_table)
            .expect("shell.panel table");
        assert_eq!(panel_tbl.keys().count(), 1);
        assert!(panel_tbl.contains_key("borders"));

        let cache = load_greeter_cache(&cache_dir);
        let cfg = greeter_config_from_cache(&cache);
        let style = LiveFeatures::resolve_theme_style(&cfg);
        let palette = Palette::from_theme_style(&style);
        let state = GreeterParity {
            width: 1280,
            height: 720,
            clock: "08:30",
            date: "Wednesday, December 9",
            ..GreeterParity::default()
        };
        let (m3_scene, _) = render_greeter_surface(&cfg, &palette, &state);
        let m3_paint = m3_scene.paint_scene.as_ref().expect("synced m3 paint");
        assert!(
            m3_paint
                .ops
                .iter()
                .any(|op| matches!(op, PaintOp::Text { payload, .. } if payload.text == "08")),
            "greeter-sync must propagate Caelestia chrome so greeter activates M3 split clock"
        );
        assert!(
            m3_paint.ops.iter().any(|op| matches!(
                op,
                PaintOp::Rect { rect: r, style, .. }
                    if (r.width - 500.0).abs() < 0.5
                        && style.radii.tl >= 26.0
                        && style.border_width == 0.0
            )),
            "greeter-sync must propagate Caelestia chrome for borderless rounded M3 greeter card"
        );

        std::fs::write(
            cfg_dir.join("config.toml"),
            "[theme]\nmode = \"dark\"\nbuiltin = \"Kanagawa\"\n[shell]\ncorner_radius_scale = 0.0\nbutton_borders = true\ncard_borders = true\ninput_borders = true\npopup_borders = true\n[shell.panel]\nborders = true\n",
        )
        .expect("write sharp config.toml");
        crate::cli_dispatch::sync_greeter_to_with_paths(&cache_dir, &paths)
            .expect("sync sharp greeter");
        let sharp_cfg = greeter_config_from_cache(&load_greeter_cache(&cache_dir));
        let (sharp_scene, _) = render_greeter_surface(&sharp_cfg, &palette, &state);
        let sharp_paint = sharp_scene
            .paint_scene
            .as_ref()
            .expect("synced sharp paint");
        assert!(
            !sharp_paint
                .ops
                .iter()
                .any(|op| matches!(op, PaintOp::Text { payload, .. } if payload.text == "08")),
            "synced sharp preset must not activate M3 split clock"
        );
        assert!(
            sharp_paint.ops.iter().any(|op| matches!(
                op,
                PaintOp::Rect { rect: r, style, .. }
                    if (r.width - 480.0).abs() < 0.5
                        && style.radii.tl == 0.0
                        && style.border_width >= 1.0
            )),
            "synced sharp preset must keep bordered 0px greeter card"
        );

        std::fs::write(
            cfg_dir.join("config.toml"),
            "[theme]\nmode = \"dark\"\nbuiltin = \"Kanagawa\"\n[shell]\ncorner_radius_scale = 1.45\nbutton_borders = false\ncard_borders = false\ninput_borders = false\npopup_borders = false\n[shell.panel]\nborders = false\n[shell.launcher]\nwidth = -9999\n",
        )
        .expect("write fallback config.toml");
        crate::cli_dispatch::sync_greeter_to_with_paths(&cache_dir, &paths)
            .expect("sync fallback greeter");
        let fallback_cfg = greeter_config_from_cache(&load_greeter_cache(&cache_dir));
        assert!((fallback_cfg.shell.corner_radius_scale - 1.45).abs() < 0.002);
        assert!(!fallback_cfg.shell.button_borders);
        assert!(!fallback_cfg.shell.card_borders);
        assert!(!fallback_cfg.shell.popup_borders);
        assert!(!fallback_cfg.shell.panel.borders);

        std::fs::write(
            cache_dir.join("greeter.toml"),
            "[theme]\nmode = \"dark\"\nbuiltin = \"Kanagawa\"\n[wallpaper]\npath = \"\"\n",
        )
        .expect("write legacy greeter.toml");
        let legacy_cfg = greeter_config_from_cache(&load_greeter_cache(&cache_dir));
        let (legacy_scene, _) = render_greeter_surface(&legacy_cfg, &palette, &state);
        let legacy_paint = legacy_scene.paint_scene.as_ref().expect("legacy paint");
        assert!(
            !legacy_paint
                .ops
                .iter()
                .any(|op| matches!(op, PaintOp::Text { payload, .. } if payload.text == "08")),
            "legacy greeter.toml without [shell] must remain backward-compatible non-M3"
        );
    }
}
