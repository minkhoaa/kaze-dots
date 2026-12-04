#![deny(clippy::unwrap_used)]

use kaze_config::{config_types::ThemeMode, Config as PublicConfig};
use kaze_launcher::{
    dmenu_ipc::{DmenuIpc, DmenuRequest},
    dmenu_socket_path::resolve_dmenu_socket_path,
    launcher_provider::{LauncherProvider, LauncherResult},
    plugin_launcher_provider::PluginLauncherProvider,
    wallpaper_provider::WallpaperProvider,
    window_provider::{Window, WindowProvider},
};
use kaze_scripting::{plugin_manager::PluginManager, plugin_source_paths::PluginPaths};
use kaze_theme::{
    builtin_palettes::find_builtin_palette,
    fixed_palette::{expand_fixed_palettes, map_generated_palette_mode},
};
use kaze_ui::{Palette, ThemeStyle};
use std::{
    fs,
    os::fd::RawFd,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn read_clipboard_text_bounded(max_bytes: usize, timeout_ms: u64) -> Option<String> {
    use std::io::Read;
    use std::os::fd::AsRawFd;

    let wayland_display = std::env::var_os("WAYLAND_DISPLAY")?;
    let mut child = Command::new("wl-paste")
        .env("WAYLAND_DISPLAY", wayland_display)
        .arg("--no-newline")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let result = (|| {
        let mut stdout = child.stdout.take()?;
        if max_bytes == 0 {
            return Some(String::new());
        }
        let mut descriptor = libc::pollfd {
            fd: stdout.as_raw_fd(),
            events: libc::POLLIN | libc::POLLHUP,
            revents: 0,
        };
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let remaining = deadline.saturating_duration_since(Instant::now());
        let timeout = remaining.as_millis().min(i32::MAX as u128) as i32;
        let ready = unsafe { libc::poll(&mut descriptor, 1, timeout) };
        if ready <= 0 {
            return None;
        }
        let mut bytes = vec![0; max_bytes];
        let mut count = 0;
        loop {
            if count == max_bytes {
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            descriptor.revents = 0;
            let timeout = remaining.as_millis().min(i32::MAX as u128) as i32;
            let ready = unsafe { libc::poll(&mut descriptor, 1, timeout) };
            if ready <= 0 {
                return None;
            }
            let read_count = stdout.read(&mut bytes[count..]).ok()?;
            if read_count == 0 {
                break;
            }
            count += read_count;
        }
        bytes.truncate(count);
        Some(String::from_utf8_lossy(&bytes).into_owned())
    })();
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    child.wait().ok().filter(|status| status.success())?;
    result
}

fn command_output_bounded(
    command: &mut Command,
    timeout: Duration,
) -> std::io::Result<std::process::Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + timeout;
    loop {
        if child.try_wait()?.is_some() {
            return child.wait_with_output();
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "command timed out",
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub struct DmenuPrompt {
    pub token: u64,
    pub prompt: String,
    pub items: Vec<LauncherResult>,
}

pub struct LiveFeatures {
    dmenu: Option<DmenuIpc>,
    dmenu_fd: Option<RawFd>,
    pending_dmenu: Option<u64>,
    calendar_events: Vec<kaze_calendar::CalendarEvent>,
    plugin_manager: PluginManager,
    plugin_providers: Vec<PluginLauncherProvider>,
}

pub fn spawn_detached_shell_command(cmd: &str) -> std::io::Result<()> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

impl LiveFeatures {
    pub fn new_headless() -> Self {
        Self {
            dmenu: None,
            dmenu_fd: None,
            pending_dmenu: None,
            calendar_events: Vec::new(),
            plugin_manager: PluginManager::new(
                PluginPaths {
                    state: PathBuf::new(),
                    local: PathBuf::new(),
                },
                Default::default(),
            ),
            plugin_providers: Vec::new(),
        }
    }

    pub fn start_dmenu(&mut self) -> std::io::Result<()> {
        use kaze_core::core::poll_source::{PollFd, PollSource};
        let path = resolve_dmenu_socket_path()?;
        let mut listener = DmenuIpc::bind(&path)?;
        let mut fds = Vec::<PollFd>::new();
        listener.append_poll_fds(&mut fds);
        self.dmenu_fd = fds.first().map(|fd| fd.fd);
        self.dmenu = Some(listener);
        Ok(())
    }

    pub fn append_dmenu_poll_fds(&mut self, out: &mut Vec<libc::pollfd>) -> (usize, i32) {
        use kaze_core::core::poll_source::PollSource;
        let Some(ipc) = self.dmenu.as_mut() else {
            return (0, -1);
        };
        let mut fds = Vec::new();
        ipc.append_poll_fds(&mut fds);
        let timeout = ipc.poll_timeout_ms();
        let count = fds.len();
        for fd in fds {
            out.push(libc::pollfd {
                fd: fd.fd,
                events: fd.events,
                revents: 0,
            });
        }
        (count, timeout)
    }

    pub fn dispatch_dmenu_poll(
        &mut self,
        fds: &[libc::pollfd],
        start: usize,
    ) -> Option<DmenuPrompt> {
        use kaze_core::core::poll_source::{PollFd, PollSource};
        let ipc = self.dmenu.as_mut()?;
        let converted: Vec<PollFd> = fds
            .iter()
            .map(|fd| PollFd {
                fd: fd.fd,
                events: fd.events,
                revents: fd.revents,
            })
            .collect();
        ipc.dispatch(&converted, start);
        let mut requests = ipc.take_requests();
        let request = requests.pop()?;
        self.pending_dmenu = Some(request.token);
        Some(dmenu_prompt(request))
    }

    pub fn dmenu_fd(&self) -> Option<RawFd> {
        self.dmenu_fd
    }

    pub fn poll_dmenu(&mut self) -> Option<DmenuPrompt> {
        use kaze_core::core::poll_source::PollSource;
        let ipc = self.dmenu.as_mut()?;
        let mut fds = Vec::new();
        ipc.append_poll_fds(&mut fds);
        let mut raw: Vec<_> = fds
            .iter()
            .map(|fd| libc::pollfd {
                fd: fd.fd,
                events: fd.events,
                revents: 0,
            })
            .collect();
        let result = unsafe { libc::poll(raw.as_mut_ptr(), raw.len() as libc::nfds_t, 0) };
        if result > 0 {
            for (fd, ready) in fds.iter_mut().zip(raw.iter()) {
                fd.revents = ready.revents;
            }
            ipc.dispatch(&fds, 0);
        }
        let mut requests = ipc.take_requests();
        let request = requests.pop()?;
        self.pending_dmenu = Some(request.token);
        Some(dmenu_prompt(request))
    }

    pub fn finish_dmenu(&mut self, selection: Option<&str>) {
        if let (Some(ipc), Some(token)) = (&mut self.dmenu, self.pending_dmenu.take()) {
            ipc.complete(token, selection);
        }
    }

    pub fn search_providers(
        &self,
        query: &str,
        windows: &[(String, String)],
        wallpapers: &[PathBuf],
    ) -> Vec<LauncherResult> {
        let window_provider = WindowProvider {
            windows: windows
                .iter()
                .map(|(id, title)| Window {
                    id: id.clone(),
                    title: title.clone(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let wallpaper_provider = WallpaperProvider {
            candidates: wallpapers.to_vec(),
        };
        let mut results = window_provider.query(query);
        results.extend(wallpaper_provider.query(query));
        for provider in &self.plugin_providers {
            results.extend(provider.query(query));
        }
        results.sort_by(|a, b| b.score.total_cmp(&a.score));
        results
    }

    pub fn reload_calendar(&mut self, config: &PublicConfig) {
        self.calendar_events.clear();
        let path = if config.calendar.accounts.is_empty() {
            kaze_calendar::vdir_reader::default_vdir_path()
        } else {
            PathBuf::from(
                config
                    .calendar
                    .accounts
                    .iter()
                    .find(|account| account.r#type == "vdir")
                    .map(|account| account.path.as_str())
                    .unwrap_or(""),
            )
        };
        if path.as_os_str().is_empty() {
            return;
        }
        let Ok(collections) = kaze_calendar::vdir_reader::discover(&path, 4) else {
            return;
        };
        let now = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(value) => value.as_secs() as i64,
            Err(_) => 0,
        };
        let window = kaze_calendar::TimeWindow {
            start: now.saturating_sub(366 * 86400),
            end: now.saturating_add(366 * 86400),
        };
        let mut remaining = 20_000;
        for collection in collections {
            if let Ok(mut events) =
                kaze_calendar::vdir_reader::load_events(&collection, window, &mut remaining, None)
            {
                self.calendar_events.append(&mut events);
            }
        }
    }

    pub fn calendar_events(&self) -> &[kaze_calendar::CalendarEvent] {
        &self.calendar_events
    }

    pub fn month_events(&self, year: i32, month: u32) -> Vec<(u32, String)> {
        self.calendar_events
            .iter()
            .filter_map(|event| {
                let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
                let seconds = event.start as libc::time_t;
                if unsafe { libc::localtime_r(&seconds, &mut tm) }.is_null()
                    || tm.tm_year + 1900 != year
                    || (tm.tm_mon + 1) as u32 != month
                {
                    return None;
                }
                Some((tm.tm_mday as u32, event.title.clone()))
            })
            .collect()
    }

    pub fn take_screenshot(&mut self, mode: &str, output_dir: &Path) -> Result<PathBuf, String> {
        use kaze_capture::screenshot_service::{parse_screenshot_ipc_request, OutputOptions};
        if mode == "annotate" {
            return Err("annotation requires the interactive screenshot UI".into());
        }
        if !matches!(mode, "fullscreen" | "region" | "window") {
            return Err(format!("unsupported screenshot mode: {mode}"));
        }
        let dir = if output_dir.as_os_str().is_empty() {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|path| path.join("Pictures/Screenshots"))
                .unwrap_or_else(|| PathBuf::from("/tmp"))
        } else {
            output_dir.to_path_buf()
        };
        fs::create_dir_all(&dir).map_err(|e| format!("cannot create screenshot directory: {e}"))?;
        let stamp = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(value) => format!("{}-{}", value.as_secs(), value.subsec_nanos()),
            Err(e) => return Err(format!("system clock is invalid: {e}")),
        };
        let path = dir.join(format!("Screenshot-{stamp}.png"));
        let request = parse_screenshot_ipc_request(
            &format!(
                "--directory {} --filename-pattern Screenshot-{stamp}.png {mode}",
                shell_quote(&dir.to_string_lossy())
            ),
            OutputOptions::default(),
            None,
        )
        .map_err(|e| e.to_string())?;
        let target = match request.target.as_str() {
            "fullscreen" => Vec::new(),
            "region" => {
                let geometry =
                    command_output_bounded(&mut Command::new("slurp"), Duration::from_secs(30))
                        .map_err(|e| format!("slurp unavailable or timed out: {e}"))?;
                if !geometry.status.success() {
                    return Err("slurp did not select a region".into());
                }
                vec![String::from_utf8_lossy(&geometry.stdout).trim().to_owned()]
            }
            "window" => {
                let active = command_output_bounded(
                    Command::new("hyprctl").args(["activewindow", "-j"]),
                    Duration::from_secs(5),
                )
                .map_err(|e| format!("hyprctl unavailable or timed out: {e}"))?;
                if !active.status.success() {
                    return Err("hyprctl could not query the active window".into());
                }
                let value: serde_json::Value = serde_json::from_slice(&active.stdout)
                    .map_err(|e| format!("invalid active window response: {e}"))?;
                let pos = value
                    .get("at")
                    .and_then(|v| v.as_array())
                    .filter(|v| v.len() == 2)
                    .ok_or("active window position unavailable")?;
                let size = value
                    .get("size")
                    .and_then(|v| v.as_array())
                    .filter(|v| v.len() == 2)
                    .ok_or("active window size unavailable")?;
                let numbers: Option<Vec<i64>> = pos
                    .iter()
                    .chain(size)
                    .map(serde_json::Value::as_i64)
                    .collect();
                let n = numbers.ok_or("invalid active window geometry")?;
                vec![format!("{},{} {}x{}", n[0], n[1], n[2], n[3])]
            }
            _ => return Err("unsupported screenshot request".into()),
        };
        let mut command = Command::new("grim");
        if mode == "region" || mode == "window" {
            command.arg("-g").args(target);
        }
        command.arg(&path);
        let output = command_output_bounded(&mut command, Duration::from_secs(30))
            .map_err(|e| format!("grim unavailable or timed out: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "grim failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        if !path.is_file() {
            return Err("grim reported success but did not write a PNG".into());
        }
        Ok(path)
    }

    pub fn resolve_theme_style(config: &PublicConfig) -> ThemeStyle {
        let dark = match config.theme.mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::Auto => local_hour().is_none_or(|hour| !(7..19).contains(&hour)),
        };
        let fallback = if dark {
            ThemeStyle::dark_default()
        } else {
            ThemeStyle::light_default()
        };
        let Some(palette) = find_builtin_palette(&config.theme.builtin_palette) else {
            return fallback;
        };
        let expanded = expand_fixed_palettes(&palette.dark.palette, &palette.light.palette);
        let expanded = map_generated_palette_mode(if dark {
            &expanded.dark
        } else {
            &expanded.light
        });
        let ui_palette = Palette::from_theme_palette(&expanded);
        ThemeStyle {
            surface_variant: ui_palette.surface_container,
            resolved_palette: Some(ui_palette),
            ..ThemeStyle::from_palette(&ui_palette)
        }
    }

    pub fn reload_plugins(&mut self, config: &PublicConfig) -> usize {
        self.plugin_manager = PluginManager::new(PluginPaths::default(), config.plugins.clone());
        let ids = self.plugin_manager.refresh();
        self.plugin_providers = config
            .plugins
            .enabled
            .iter()
            .map(|id| PluginLauncherProvider::new(id.clone(), String::new()))
            .collect();
        ids.len()
    }

    pub fn plugin_count(&self) -> usize {
        self.plugin_providers.len()
    }
}

fn dmenu_prompt(request: DmenuRequest) -> DmenuPrompt {
    let items = request.provider.query("");
    DmenuPrompt {
        token: request.token,
        prompt: request.prompt,
        items,
    }
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn local_hour() -> Option<u32> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as libc::time_t;
    let mut local = unsafe { std::mem::zeroed::<libc::tm>() };
    (!unsafe { libc::localtime_r(&now, &mut local) }.is_null()).then_some(local.tm_hour as u32)
}

#[cfg(test)]
mod tests {
    use super::LiveFeatures;
    use kaze_config::{config_types::ThemeMode, Config};
    use kaze_theme::color::RgbaColor;
    use kaze_ui::Palette;
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
        path::PathBuf,
        time::Duration,
    };

    #[test]
    fn dmenu_listener_displays_items_and_returns_selection() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let socket = directory.path().join("dmenu.sock");
        let mut features = LiveFeatures::new_headless();
        features.dmenu = Some(kaze_launcher::dmenu_ipc::DmenuIpc::bind(&socket)?);
        features.dmenu_fd = {
            use kaze_core::core::poll_source::{PollFd, PollSource};
            let mut fds = Vec::<PollFd>::new();
            if let Some(ipc) = features.dmenu.as_mut() {
                ipc.append_poll_fds(&mut fds);
            }
            fds.first().map(|fd| fd.fd)
        };
        let mut client = UnixStream::connect(&socket)?;
        client.write_all(b"Pick one\nalpha\nbeta\n")?;
        client.shutdown(std::net::Shutdown::Write)?;
        let mut prompt = None;
        for _ in 0..10 {
            prompt = features.poll_dmenu();
            if prompt.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let prompt = prompt.ok_or_else(|| std::io::Error::other("dmenu prompt not delivered"))?;
        assert_eq!(prompt.prompt, "Pick one");
        assert!(prompt.items.iter().any(|item| item.id == "alpha"));
        features.finish_dmenu(Some("beta"));
        let _ = features.poll_dmenu();
        let mut response = String::new();
        client.read_to_string(&mut response)?;
        assert_eq!(response, "beta\n");
        Ok(())
    }

    #[test]
    fn extra_providers_return_matching_window_and_wallpaper() -> std::io::Result<()> {
        kaze_core::core::application_identity::set_application_identity(
            kaze_core::core::application_identity::ApplicationIdentity {
                name: "kaze-shell".into(),
                env_prefix: "KAZE_SHELL".into(),
            },
        );
        let directory = tempfile::tempdir()?;
        let wallpaper = directory.path().join("blue-mountain.png");
        std::fs::write(&wallpaper, b"")?;
        let features = LiveFeatures::new_headless();
        let results = features.search_providers(
            "mountain",
            &[("window-1".into(), "Mountain photo editor".into())],
            &[wallpaper],
        );
        assert!(results.iter().any(|result| result.provider_id == "Windows"));
        assert!(results
            .iter()
            .any(|result| result.provider_id == "Wallpaper"));
        Ok(())
    }

    #[test]
    fn theme_resolves_modes_and_builtin_palette() {
        let mut config = Config::default();
        config.theme.mode = ThemeMode::Dark;
        let dark = LiveFeatures::resolve_theme_style(&config);
        config.theme.mode = ThemeMode::Light;
        let light = LiveFeatures::resolve_theme_style(&config);
        assert_ne!(dark.surface, light.surface);
        config.theme.mode = ThemeMode::Auto;
        let auto = LiveFeatures::resolve_theme_style(&config);
        assert!(auto == dark || auto == light);
        config.theme.mode = ThemeMode::Dark;
        config.theme.builtin_palette = "Kanagawa".into();
        let kanagawa = LiveFeatures::resolve_theme_style(&config);
        assert_ne!(kanagawa, dark);
    }

    #[test]
    fn kanagawa_dark_matches_cpp_palette() {
        let mut config = Config::default();
        config.theme.mode = ThemeMode::Dark;
        config.theme.builtin_palette = "Kanagawa".into();
        let style = LiveFeatures::resolve_theme_style(&config);
        let palette = Palette::from_theme_style(&style);
        assert_eq!(style.resolved_palette, Some(palette));
        let rgb = RgbaColor::rgb_hex;
        assert_eq!(
            palette,
            Palette {
                primary: rgb(0x76946a),
                on_primary: rgb(0x1f1f28),
                primary_container: rgb(0x39423b),
                on_primary_container: rgb(0x94b488),
                secondary: rgb(0xc0a36e),
                on_secondary: rgb(0x1f1f28),
                secondary_container: rgb(0x4f463d),
                on_secondary_container: rgb(0xcfb27c),
                tertiary: rgb(0x7e9cd8),
                on_tertiary: rgb(0x1f1f28),
                tertiary_container: rgb(0x3b445c),
                on_tertiary_container: rgb(0x92b1ef),
                error: rgb(0xc34043),
                on_error: rgb(0x1f1f28),
                error_container: rgb(0x502830),
                on_error_container: rgb(0xf9716f),
                surface: rgb(0x1f1f28),
                on_surface: rgb(0xc8c093),
                on_surface_variant: rgb(0x717c7c),
                surface_container_low: rgb(0x24242f),
                surface_container: rgb(0x2a2a37),
                surface_container_high: rgb(0x333343),
                surface_container_highest: rgb(0x3c3c4e),
                outline_variant: rgb(0x363646),
                shadow: rgb(0x1f1f28),
                scrim: rgb(0x000000),
                hover: rgb(0x7e9cd8),
                on_hover: rgb(0x1f1f28),
            }
        );
    }

    #[test]
    fn screenshot_failure_reports_missing_grim_and_creates_output_dir() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let output = directory.path().join("screenshots");
        let old_path = std::env::var_os("PATH");
        std::env::set_var("PATH", directory.path());
        let result = LiveFeatures::new_headless().take_screenshot("fullscreen", &output);
        if let Some(path) = old_path {
            std::env::set_var("PATH", path);
        } else {
            std::env::remove_var("PATH");
        }
        assert!(result.is_err());
        assert!(output.is_dir());
        assert!(std::fs::read_dir(&output)?.next().is_none());
        Ok(())
    }

    #[test]
    fn empty_plugin_config_is_headless_safe() {
        kaze_core::core::application_identity::set_application_identity(
            kaze_core::core::application_identity::ApplicationIdentity {
                name: "kaze-shell".into(),
                env_prefix: "KAZE_SHELL".into(),
            },
        );
        let mut features = LiveFeatures::new_headless();
        assert_eq!(features.reload_plugins(&Config::default()), 0);
        assert_eq!(features.plugin_count(), 0);
    }

    #[test]
    fn screenshot_mode_rejects_unknown_value() {
        let result = LiveFeatures::new_headless().take_screenshot("not-a-mode", &PathBuf::new());
        assert!(result.is_err());
    }
}
