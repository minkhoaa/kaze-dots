#![deny(clippy::unwrap_used)]

use kaze_calendar::{
    caldav_discovery::CalDavCredentials,
    calendar_poll_source::CalendarPollSource,
    calendar_reminder_monitor::{CalendarReminderMonitor, ReminderEvent},
    calendar_reminder_poll_source::CalendarReminderPollSource,
    calendar_reminders::ReminderSettings,
    calendar_service::{
        CalendarAccount as ServiceCalendarAccount, CalendarBackend, CalendarService,
    },
};

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
use kaze_capture::screenshot_image::ScreenshotFormat as CaptureScreenshotFormat;
use kaze_capture::screenshot_service::{
    parse_screenshot_ipc_request, OutputOptions as ScreenshotOutputOptions, ScreenshotIpcRequest,
};
use kaze_config::{
    config_types::{
        CalendarCredentialSource, PaletteSource as ConfigPaletteSource, ShellThemeMode,
        TerminalColors as ConfigTerminalColors, ThemeMode,
    },
    Config as PublicConfig,
};
use kaze_core::core::poll_source::PollSource;
use kaze_core::time::time_format::format_local_unix_time;
use kaze_launcher::{
    dmenu_ipc::{DmenuIpc, DmenuRequest},
    dmenu_provider::DmenuProvider,
    dmenu_socket_path::resolve_dmenu_socket_path,
    dmenu_stdin_provider::DmenuStdinProvider,
    launcher_provider::{LauncherProvider, LauncherResult},
    panel_provider::PanelProvider,
    plugin_launcher_provider::PluginLauncherProvider,
    session_provider::{SessionAction as LauncherSessionAction, SessionEntry, SessionProvider},
    usage_tracker::UsageTracker,
    wallpaper_provider::WallpaperProvider,
    window_provider::{Window, WindowProvider},
};
use kaze_net::http_client::{HttpClient, HttpRequest};
use kaze_scripting::{plugin_manager::PluginManager, plugin_source_paths::PluginPaths};
use kaze_security::{SecureBuffer, StorageKeyProvider, StorageKeyPurpose};
use kaze_system::{
    location_service::{LocationConfig as SysLocationConfig, LocationService},
    screen_time_service::ScreenTimeService,
    weather_service::{WeatherConfig as SysWeatherConfig, WeatherService, WeatherSnapshot},
};
use kaze_theme::{
    builtin_palettes::find_builtin_palette,
    community_palettes::{community_palette_cache_path, community_palette_download_url},
    custom_palettes::{
        allocate_custom_palette_name, custom_palette_path, save_custom_palette_from_generated,
    },
    fixed_palette::map_generated_palette_mode,
    fixed_palette_json::{parse_palette_file, parse_palette_json},
    palette::{GeneratedPalette, UiPalette},
    template_apply_service::{
        Application as TemplateApplication, ApplyConfig, TemplateApplyBackend, TemplateApplyHost,
        TemplateApplyPaths, TemplateApplyService, TemplatesConfig as ThemeTemplatesConfig,
    },
    template_engine::{create_context, RenderOptions},
    theme_service::{
        CommunityPalette, PaletteSource as ThemePaletteSource, ResolvedMode, Schedule,
        TerminalColors as ThemeTerminalColors, ThemeConfig as ServiceThemeConfig, ThemeHost,
        ThemeMode as ServiceThemeMode, ThemeService, WallpaperRequest,
    },
};
use kaze_ui::{Palette, ThemeStyle};
use std::{
    collections::HashMap,
    fs, io,
    os::fd::RawFd,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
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
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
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
    if result.is_some() {
        while Instant::now() < deadline {
            if child.try_wait().ok().flatten().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    child.wait().ok().filter(|status| status.success())?;
    result
}

fn capture_wayland_output_to_file(
    target_output: Option<&str>,
    show_cursor: bool,
    jpeg: bool,
    quality: u8,
    dest: &Path,
) -> Result<(), String> {
    use kaze_capture::screenshot_capture::{CaptureBackend, ProtocolBackend};
    use kaze_capture::screenshot_image::{encode, ScreenshotFormat};
    use kaze_capture::wayland_capture::WaylandCaptureConnection;
    use kaze_wayland::core_wl::wayland_connection::{ConnectionPurpose, WaylandConnection};
    use kaze_wayland::shell_wl::state::ShellWayland;
    use kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind;

    let mut core = WaylandConnection::new(ConnectionPurpose::Primary);
    core.connect().map_err(|err| err.to_string())?;
    let _ = core.roundtrip();
    let shell = ShellWayland::new(&core, CompositorKind::Hyprland)
        .ok_or_else(|| "wayland shell globals unavailable".to_owned())?;
    let conn = WaylandCaptureConnection::new(&core, &shell.state).map_err(|err| err.to_string())?;
    let mut backend = ProtocolBackend { connection: conn };
    if !backend.available() {
        return Err("screencopy protocol unavailable".to_owned());
    }
    let outputs = core.outputs();
    let chosen = if let Some(selector) = target_output {
        outputs
            .iter()
            .find(|out| out.connector_name == selector || out.description == selector)
            .ok_or_else(|| format!("unknown output: {selector}"))?
    } else {
        outputs
            .first()
            .ok_or_else(|| "no Wayland outputs available".to_owned())?
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    let img = backend
        .output_frame(chosen.id, None, show_cursor, deadline)
        .map_err(|err| err.to_string())?;
    let format = if jpeg {
        ScreenshotFormat::Jpeg
    } else {
        ScreenshotFormat::Png
    };
    let mut encoded = Vec::new();
    encode(&img, format, quality, &mut encoded).map_err(|err| err.to_string())?;
    fs::write(dest, &encoded).map_err(|err| err.to_string())?;
    Ok(())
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

enum HttpFetchCompletion {
    Location(u64, io::Result<Vec<u8>>),
    Weather(u64, io::Result<Vec<u8>>),
    MediaArt(String, PathBuf, bool),
    CommunityPalette(String, PathBuf, io::Result<Vec<u8>>),
}

pub struct LiveThemeHost {
    config_root: PathBuf,
    cache_root: PathBuf,
    pub pending_community_downloads: Vec<String>,
    pub last_palette: Option<(UiPalette, ResolvedMode)>,
    pub last_generated: Option<(GeneratedPalette, ResolvedMode)>,
}

impl LiveThemeHost {
    fn new(config_root: PathBuf, cache_root: PathBuf) -> Self {
        Self {
            config_root,
            cache_root,
            pending_community_downloads: Vec::new(),
            last_palette: None,
            last_generated: None,
        }
    }
}

impl ThemeHost for LiveThemeHost {
    fn schedule(&self, latitude: Option<f64>, longitude: Option<f64>) -> Schedule {
        Schedule::solar(latitude, longitude, SystemTime::now())
    }

    fn set_mode(&mut self, _mode: ServiceThemeMode) -> Result<(), String> {
        Ok(())
    }

    fn set_color_scheme(&mut self, _source: ThemePaletteSource, _name: &str) -> Result<(), String> {
        Ok(())
    }

    fn load_custom(&self, name: &str) -> Result<GeneratedPalette, String> {
        let path = custom_palette_path(&self.config_root, name)
            .ok_or_else(|| "invalid custom palette name".to_owned())?;
        parse_palette_file(&path)
            .map(|parsed| parsed.expand())
            .ok_or_else(|| format!("missing or invalid custom palette: {name}"))
    }

    fn load_community(&self, name: &str) -> CommunityPalette {
        let path = community_palette_cache_path(&self.cache_root, name);
        match parse_palette_file(&path) {
            Some(parsed) => CommunityPalette {
                generated: Some(parsed.expand()),
                stale: false,
            },
            None => CommunityPalette {
                generated: None,
                stale: true,
            },
        }
    }

    fn download_community(&mut self, name: &str) {
        if !name.is_empty() && !self.pending_community_downloads.iter().any(|n| n == name) {
            self.pending_community_downloads.push(name.to_owned());
        }
    }

    fn save_custom(
        &mut self,
        wallpaper: &Path,
        scheme: &str,
        palette: &GeneratedPalette,
    ) -> Result<String, String> {
        let wp = wallpaper.to_string_lossy();
        let name = allocate_custom_palette_name(&self.config_root, &wp, scheme)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "unable to allocate custom palette name".to_owned())?;
        save_custom_palette_from_generated(&self.config_root, &name, palette)
            .map_err(|e| e.to_string())?;
        Ok(name)
    }

    fn decode_wallpaper(&mut self, _request: WallpaperRequest) {}

    fn palette_changed(&mut self, palette: &UiPalette, shell_mode: ResolvedMode) {
        self.last_palette = Some((*palette, shell_mode));
    }

    fn theme_resolved(&mut self, palette: &GeneratedPalette, mode: ResolvedMode) {
        self.last_generated = Some((palette.clone(), mode));
    }
}

struct LiveTemplateApplyHost {
    config: Mutex<ApplyConfig>,
    state: Mutex<HashMap<(String, String), String>>,
}

impl LiveTemplateApplyHost {
    fn new() -> Self {
        Self {
            config: Mutex::new(ApplyConfig::default()),
            state: Mutex::new(HashMap::new()),
        }
    }

    fn set_config(&self, next: ApplyConfig) {
        if let Ok(mut cfg) = self.config.lock() {
            *cfg = next;
        }
    }
}

impl TemplateApplyHost for LiveTemplateApplyHost {
    fn snapshot(&self) -> ApplyConfig {
        self.config
            .lock()
            .map(|cfg| cfg.clone())
            .unwrap_or_default()
    }

    fn state_string(&self, owner: &str, key: &str) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|map| map.get(&(owner.to_owned(), key.to_owned())).cloned())
    }

    fn set_state_string(&self, owner: &str, key: &str, value: &str) {
        if let Ok(mut map) = self.state.lock() {
            map.insert((owner.to_owned(), key.to_owned()), value.to_owned());
        }
    }
}

struct LiveTemplateApplyBackend;

impl TemplateApplyBackend for LiveTemplateApplyBackend {
    fn process_table(
        &self,
        root: &toml::Table,
        path: &Path,
        application: &TemplateApplication<'_>,
    ) -> bool {
        let options = RenderOptions {
            default_mode: application.default_mode.to_owned(),
            image_path: application.image_path.to_owned(),
            scheme_type: application.scheme_type.to_owned(),
            config_table: Some((**application.config_table).clone()),
            ..RenderOptions::default()
        };
        let context = create_context(application.palette, options);
        context.process_config_templates(root, path)
    }

    fn run_undo(
        &self,
        command: &str,
        cancel: &Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<(), String> {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err("cancelled".to_owned());
        }
        let output = command_output_bounded(
            Command::new("/bin/sh").args(["-c", command]),
            Duration::from_secs(10),
        )
        .map_err(|e| e.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
        }
    }
}

pub struct LiveFeatures {
    dmenu: Option<DmenuIpc>,
    dmenu_fd: Option<RawFd>,
    pending_dmenu: Option<u64>,
    active_dmenu_provider: Option<DmenuStdinProvider>,
    usage: UsageTracker,
    calendar_events: Vec<kaze_calendar::CalendarEvent>,
    calendar_service: Option<CalendarService>,
    calendar_cache_path: Option<PathBuf>,
    calendar_cache_loaded: bool,
    calendar_reminders: CalendarReminderMonitor,
    storage_key_provider: Option<Arc<StorageKeyProvider>>,
    location_service: LocationService,
    weather_service: WeatherService,
    weather_active: bool,
    http_client: Option<HttpClient>,
    http_done: Arc<Mutex<Vec<HttpFetchCompletion>>>,
    http_in_flight: HashMap<String, String>,
    pub media_art_downloaded: Option<(String, PathBuf)>,
    pub screen_time: ScreenTimeService,
    screen_time_loaded: bool,
    theme_service: ThemeService<LiveThemeHost>,
    template_apply_host: Arc<LiveTemplateApplyHost>,
    template_apply_service: Option<TemplateApplyService>,
    community_palette_ready: bool,
    cache_root: PathBuf,
    plugin_manager: PluginManager,
    plugin_providers: Vec<PluginLauncherProvider>,
    dmenu_providers: Vec<(DmenuProvider, String, String, bool)>,
    ignored_panels: Vec<String>,
}

pub fn resolve_kaze_vm_bin() -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join("kaze-vm");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let local = PathBuf::from(home).join(".local/bin/kaze-vm");
        if local.is_file() {
            return Some(local);
        }
    }
    None
}

pub fn spawn_detached_kaze_vm(args: &[&str]) -> std::io::Result<()> {
    let bin = resolve_kaze_vm_bin()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "kaze-vm not found"))?;
    let mut child = Command::new(bin)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[derive(Clone, Debug)]
pub struct VmLauncherEntry {
    pub name: String,
    pub distro: String,
    pub state: String,
    pub ssh_port: Option<u16>,
    pub cpus: u32,
    pub mem_mb: u32,
    pub disk_size: String,
    pub firmware: String,
}

pub fn query_kaze_vm_list() -> (bool, Vec<VmLauncherEntry>) {
    let Some(bin) = resolve_kaze_vm_bin() else {
        return (false, Vec::new());
    };
    let Ok(out) = Command::new(bin).args(["list", "--json"]).output() else {
        return (true, Vec::new());
    };
    if !out.status.success() {
        return (true, Vec::new());
    }
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return (true, Vec::new());
    };
    let mut entries = Vec::new();
    if let Some(arr) = val.get("vms").and_then(|v| v.as_array()) {
        for item in arr {
            let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            entries.push(VmLauncherEntry {
                name: name.to_owned(),
                distro: item
                    .get("distro")
                    .and_then(|v| v.as_str())
                    .unwrap_or("custom")
                    .to_owned(),
                state: item
                    .get("state")
                    .and_then(|v| v.as_str())
                    .unwrap_or("stopped")
                    .to_owned(),
                ssh_port: item
                    .get("ssh_port")
                    .and_then(|v| v.as_u64())
                    .and_then(|p| u16::try_from(p).ok()),
                cpus: item
                    .get("cpus")
                    .and_then(|v| v.as_u64())
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(2),
                mem_mb: item
                    .get("mem_mb")
                    .and_then(|v| v.as_u64())
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(1024),
                disk_size: item
                    .get("disk_size")
                    .and_then(|v| v.as_str())
                    .unwrap_or("-")
                    .to_owned(),
                firmware: item
                    .get("firmware")
                    .and_then(|v| v.as_str())
                    .unwrap_or("bios-fast")
                    .to_owned(),
            });
        }
    }
    (true, entries)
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
        let usage_dir = std::env::var_os("XDG_STATE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|h| PathBuf::from(h).join(".local/state"))
            })
            .map(|p| p.join("kaze-shell"))
            .unwrap_or_default();
        let state_dir = usage_dir;
        let weather_cache =
            (!state_dir.as_os_str().is_empty()).then(|| state_dir.join("weather-cache.json"));
        let loc_cache =
            (!state_dir.as_os_str().is_empty()).then(|| state_dir.join("location-cache.json"));
        let st_path = if state_dir.as_os_str().is_empty() {
            PathBuf::from("screen-time.json")
        } else {
            state_dir.join("screen-time.json")
        };
        let calendar_cache_path =
            (!state_dir.as_os_str().is_empty()).then(|| state_dir.join("calendar-cache.enc"));
        let cache_root = std::env::var_os("XDG_CACHE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|h| PathBuf::from(h).join(".cache"))
            })
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join("kaze-shell");
        let config_root = kaze_config::config_service::ConfigPaths::from_environment().config_dir;
        let theme_host = LiveThemeHost::new(config_root, cache_root.clone());
        let now = SystemTime::now();
        Self {
            dmenu: None,
            dmenu_fd: None,
            pending_dmenu: None,
            active_dmenu_provider: None,
            usage: UsageTracker::load(state_dir.clone()),
            calendar_events: Vec::new(),
            calendar_service: None,
            calendar_cache_path,
            calendar_cache_loaded: false,
            calendar_reminders: CalendarReminderMonitor::default(),
            storage_key_provider: None,
            location_service: LocationService::with_cache(
                SysLocationConfig::default(),
                loc_cache,
                now,
            ),
            weather_service: WeatherService::with_cache(
                SysWeatherConfig::default(),
                weather_cache,
                now,
            ),
            weather_active: false,
            http_client: None,
            http_done: Arc::new(Mutex::new(Vec::new())),
            http_in_flight: HashMap::new(),
            media_art_downloaded: None,
            screen_time: ScreenTimeService::new(st_path),
            screen_time_loaded: false,
            theme_service: ThemeService::new(
                theme_host,
                ServiceThemeConfig::default(),
                PathBuf::new(),
            ),
            template_apply_host: Arc::new(LiveTemplateApplyHost::new()),
            template_apply_service: None,
            community_palette_ready: false,
            cache_root,
            plugin_manager: PluginManager::new(
                PluginPaths {
                    state: PathBuf::new(),
                    local: PathBuf::new(),
                },
                Default::default(),
            ),
            plugin_providers: Vec::new(),
            dmenu_providers: Vec::new(),
            ignored_panels: Vec::new(),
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
        for old in requests {
            ipc.complete(old.token, None);
        }
        if let Some(prev_token) = self.pending_dmenu.replace(request.token) {
            if prev_token != request.token {
                ipc.complete(prev_token, None);
            }
        }
        let prompt = dmenu_prompt(&request);
        self.active_dmenu_provider = Some(request.provider);
        Some(prompt)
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
        for old in requests {
            ipc.complete(old.token, None);
        }
        if let Some(prev_token) = self.pending_dmenu.replace(request.token) {
            if prev_token != request.token {
                ipc.complete(prev_token, None);
            }
        }
        let prompt = dmenu_prompt(&request);
        self.active_dmenu_provider = Some(request.provider);
        Some(prompt)
    }

    pub fn query_dmenu(&self, query: &str) -> Vec<LauncherResult> {
        let Some(provider) = &self.active_dmenu_provider else {
            return Vec::new();
        };
        let mut results = provider.query(query);
        let trimmed = query.trim();
        if results.is_empty() && !trimmed.is_empty() {
            results.push(LauncherResult {
                id: trimmed.to_owned(),
                provider_id: "dmenu".into(),
                title: trimmed.to_owned(),
                subtitle: "Use custom input".into(),
                score: 1.0,
                ..LauncherResult::default()
            });
        }
        results
    }

    pub fn finish_dmenu(&mut self, selection: Option<&str>) {
        self.active_dmenu_provider = None;
        if let (Some(ipc), Some(token)) = (&mut self.dmenu, self.pending_dmenu.take()) {
            ipc.complete(token, selection);
        }
    }

    pub fn record_usage(&mut self, provider: &str, id: &str) {
        let _ = self.usage.record(provider, id);
    }

    pub fn usage_count(&self, provider: &str, id: &str) -> u32 {
        self.usage.count(provider, id)
    }

    pub fn reload_launcher_providers(&mut self, config: &PublicConfig) {
        self.ignored_panels = config.shell.launcher.panels.ignored.clone();
        self.dmenu_providers = config
            .shell
            .launcher
            .dmenu
            .entries
            .iter()
            .map(|entry| {
                let prefix = entry.prefix.clone().unwrap_or_default();
                let mut provider =
                    DmenuProvider::new(&entry.id, prefix.clone(), entry.command.clone());
                provider.execute = entry.exec.clone();
                provider.freeform = entry.freeform;
                provider.global_search = entry.global;
                let label = entry
                    .label
                    .clone()
                    .filter(|l| !l.trim().is_empty())
                    .unwrap_or_else(|| entry.id.clone());
                let glyph = entry
                    .glyph
                    .clone()
                    .filter(|g| !g.trim().is_empty())
                    .unwrap_or_else(|| "terminal".to_owned());
                (provider, label, glyph, false)
            })
            .collect();
    }

    pub fn dmenu_provider_overview(&self) -> Vec<(String, String, String, String, String)> {
        self.dmenu_providers
            .iter()
            .map(|(provider, label, glyph, _)| {
                (
                    provider.id().to_owned(),
                    label.clone(),
                    provider.prefix.clone(),
                    provider.command.clone(),
                    glyph.clone(),
                )
            })
            .collect()
    }

    pub fn activate_dmenu_result(&self, provider_id: &str, id: &str) -> bool {
        let Some((provider, _, _, _)) = self
            .dmenu_providers
            .iter()
            .find(|(p, _, _, _)| p.id() == provider_id)
        else {
            return false;
        };
        if let Some(template) = &provider.execute {
            let cmd = template.replace("{selection}", id).replace("{}", id);
            let _ = spawn_detached_shell_command(&cmd);
            return true;
        }
        false
    }

    pub fn search_providers(
        &mut self,
        query: &str,
        windows: &[(String, String)],
        wallpapers: &[PathBuf],
    ) -> Vec<LauncherResult> {
        let trimmed = query.trim();
        if trimmed == "/emoji" || trimmed.starts_with("/emoji ") {
            return Vec::new();
        }
        if trimmed == "/" {
            return Vec::new();
        }
        if trimmed == "/calc" || trimmed.starts_with("/calc ") || trimmed.starts_with('=') {
            return Vec::new();
        }
        if let Some(cmd) = trimmed.strip_prefix('>') {
            let cmd = cmd.trim();
            if cmd.is_empty() {
                return Vec::new();
            }
            return vec![LauncherResult {
                id: format!("cmd:{cmd}"),
                provider_id: "Commands".into(),
                title: format!("Run: {cmd}"),
                subtitle: "Execute shell command".into(),
                icon_name: "terminal".into(),
                score: 100.0,
                ..LauncherResult::default()
            }];
        }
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
        let normalize_window = |mut r: LauncherResult| {
            if !r.id.starts_with("window:") {
                r.id = format!("window:{}", r.id);
            }
            r
        };
        let normalize_wallpaper = |mut r: LauncherResult| {
            if !r.id.starts_with("wallpaper:") {
                r.id = format!("wallpaper:{}", r.id);
            }
            r
        };
        if trimmed == "/win" || trimmed.starts_with("/win ") || trimmed.starts_with('@') {
            let sub = trimmed
                .strip_prefix("/win")
                .or_else(|| trimmed.strip_prefix('@'))
                .unwrap_or("")
                .trim();
            return window_provider
                .query(sub)
                .into_iter()
                .map(normalize_window)
                .collect();
        }
        if trimmed == "/wall" || trimmed.starts_with("/wall ") || trimmed.starts_with('#') {
            let sub = trimmed
                .strip_prefix("/wall")
                .or_else(|| trimmed.strip_prefix('#'))
                .unwrap_or("")
                .trim();
            return wallpaper_provider
                .query(sub)
                .into_iter()
                .map(normalize_wallpaper)
                .collect();
        }
        let panel_provider = PanelProvider {
            available: [
                "control-center",
                "settings",
                "clipboard",
                "calendar",
                "notifications",
                "wallpaper",
                "vm",
                "session",
                "switcher",
                "overview",
            ]
            .into_iter()
            .filter(|name| !self.ignored_panels.iter().any(|ig| ig == name))
            .map(str::to_owned)
            .collect(),
            ..PanelProvider::default()
        };
        if trimmed == "/pan" || trimmed.starts_with("/pan ") {
            let sub = trimmed.strip_prefix("/pan").unwrap_or("").trim();
            return panel_provider
                .query(sub)
                .into_iter()
                .map(|mut r| {
                    if !r.id.starts_with("panel:") {
                        r.id = format!("panel:{}", r.id);
                    }
                    r
                })
                .collect();
        }
        let session_provider = SessionProvider {
            actions: [
                LauncherSessionAction::Lock,
                LauncherSessionAction::Logout,
                LauncherSessionAction::Suspend,
                LauncherSessionAction::Reboot,
                LauncherSessionAction::Shutdown,
            ]
            .into_iter()
            .map(|action| SessionEntry {
                action,
                enabled: true,
                label: None,
                glyph: None,
                command_override: None,
            })
            .collect(),
            lock_enabled: true,
        };
        if trimmed == "/vm" || trimmed.starts_with("/vm ") {
            let sub = trimmed
                .strip_prefix("/vm")
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let (_, vms) = query_kaze_vm_list();
            let mut out = Vec::new();
            let mut push_vm_item = |id: String,
                                    title: String,
                                    subtitle: String,
                                    icon: &str,
                                    badge: &str,
                                    base_score: f64| {
                let hay = format!("{} {} {}", title, subtitle, id).to_ascii_lowercase();
                if sub.is_empty() || hay.contains(&sub) {
                    let score = if sub.is_empty() {
                        base_score
                    } else if title.to_ascii_lowercase().starts_with(&sub) {
                        base_score + 100.0
                    } else {
                        base_score
                    };
                    out.push(LauncherResult {
                        id,
                        provider_id: "vm".to_owned(),
                        title,
                        subtitle,
                        glyph_name: icon.to_owned(),
                        badge: badge.to_owned(),
                        score,
                        ..LauncherResult::default()
                    });
                }
            };
            push_vm_item(
                "vm:hub".to_owned(),
                "Open Virtual Machines Hub".to_owned(),
                "Manage and launch KVM virtual machines".to_owned(),
                "cpu",
                "Hub",
                900.0,
            );
            for vm in &vms {
                if vm.state == "running" {
                    let port_txt = vm
                        .ssh_port
                        .map_or_else(|| "-".to_owned(), |p| p.to_string());
                    push_vm_item(
                        format!("vm:ssh:{}", vm.name),
                        format!("SSH: {}", vm.name),
                        format!("{} - running on port {}", vm.distro, port_txt),
                        "terminal",
                        "Running",
                        850.0,
                    );
                    push_vm_item(
                        format!("vm:stop:{}", vm.name),
                        format!("Stop: {}", vm.name),
                        format!("Graceful shutdown ({})", vm.distro),
                        "player-stop",
                        "Stop",
                        800.0,
                    );
                } else {
                    push_vm_item(
                        format!("vm:start:{}", vm.name),
                        format!("Start: {}", vm.name),
                        format!("{} - boot KVM instance", vm.distro),
                        "play",
                        "Start",
                        820.0,
                    );
                    push_vm_item(
                        format!("vm:ssh:{}", vm.name),
                        format!("Start + SSH: {}", vm.name),
                        format!("{} - boot and open Foot terminal", vm.distro),
                        "terminal",
                        "SSH",
                        810.0,
                    );
                }
            }
            for (distro_id, label, desc) in [
                ("alpine", "Alpine Linux", "Fastest minimal cloud image"),
                ("debian", "Debian 12", "Bookworm cloud image"),
                ("arch", "Arch Linux", "Rolling cloud-init image"),
                ("ubuntu", "Ubuntu 24.04", "Noble LTS cloud image"),
                ("fedora", "Fedora Cloud", "Fedora cloud base image"),
            ] {
                push_vm_item(
                    format!("vm:new:{distro_id}"),
                    format!("New {label} VM"),
                    format!("{desc} - boot + SSH in Foot"),
                    "plus",
                    "New",
                    700.0,
                );
            }
            out.sort_by(|a, b| b.score.total_cmp(&a.score));
            return out;
        }
        if trimmed == "/session" || trimmed.starts_with("/session ") {
            let sub = trimmed.strip_prefix("/session").unwrap_or("").trim();
            return session_provider
                .query(sub)
                .into_iter()
                .map(|mut r| {
                    if !r.id.starts_with("session:") {
                        r.id = format!("session:{}", r.id);
                    }
                    r
                })
                .collect();
        }
        for (provider, _, _, loaded) in &mut self.dmenu_providers {
            if !provider.prefix.is_empty()
                && (trimmed == provider.prefix
                    || trimmed.starts_with(&format!("{} ", provider.prefix)))
            {
                if !*loaded {
                    if let Ok(out) = provider.load_candidates(None) {
                        provider.replace_candidates(&out);
                    }
                    *loaded = true;
                }
                let sub = trimmed.strip_prefix(&provider.prefix).unwrap_or("").trim();
                return provider.query(sub);
            }
        }
        if trimmed.starts_with('/') {
            return Vec::new();
        }
        let mut results: Vec<LauncherResult> = window_provider
            .query(trimmed)
            .into_iter()
            .map(normalize_window)
            .collect();
        results.extend(
            wallpaper_provider
                .query(trimmed)
                .into_iter()
                .map(normalize_wallpaper),
        );
        results.extend(panel_provider.query(trimmed).into_iter().map(|mut r| {
            if !r.id.starts_with("panel:") {
                r.id = format!("panel:{}", r.id);
            }
            r
        }));
        results.extend(session_provider.query(trimmed).into_iter().map(|mut r| {
            if !r.id.starts_with("session:") {
                r.id = format!("session:{}", r.id);
            }
            r
        }));
        for (provider, _, _, loaded) in &mut self.dmenu_providers {
            if provider.include_in_global_search() {
                if !*loaded {
                    if let Ok(out) = provider.load_candidates(None) {
                        provider.replace_candidates(&out);
                    }
                    *loaded = true;
                }
                results.extend(provider.query(trimmed));
            }
        }
        for provider in &self.plugin_providers {
            results.extend(provider.query(trimmed));
        }
        results.sort_by(|a, b| b.score.total_cmp(&a.score));
        results
    }

    pub fn set_storage_key_provider(&mut self, provider: Arc<StorageKeyProvider>) {
        self.storage_key_provider = Some(provider);
    }

    pub fn set_calendar_cache_path(&mut self, path: PathBuf) {
        self.calendar_cache_path = Some(path);
    }

    pub fn sync_calendar_cache(&mut self) -> bool {
        if self.calendar_cache_loaded {
            return false;
        }
        let (Some(service), Some(path), Some(key)) = (
            self.calendar_service.as_mut(),
            self.calendar_cache_path.as_ref(),
            self.storage_key_provider
                .as_ref()
                .and_then(|provider| provider.derive_key(StorageKeyPurpose::CalendarEvents)),
        ) else {
            return false;
        };
        if service.load_cache(path, &key).unwrap_or(false) {
            self.calendar_cache_loaded = true;
            self.calendar_events = service.snapshot().events.clone();
            self.calendar_reminders
                .set_snapshot(service.snapshot().clone(), unix_now());
            return true;
        }
        false
    }

    pub fn reload_calendar(&mut self, config: &PublicConfig) {
        self.calendar_events.clear();
        self.calendar_cache_loaded = false;
        self.calendar_reminders.settings = ReminderSettings {
            enabled: config.calendar.reminders.enabled,
            default_lead_minutes: config.calendar.reminders.default_lead_minutes,
            use_event_reminders: config.calendar.reminders.use_event_reminders,
            all_day_digest_time: config.calendar.reminders.all_day_digest_time.clone(),
        };
        if !config.calendar.enabled || config.calendar.accounts.is_empty() {
            self.calendar_service = None;
            if config.calendar.accounts.is_empty() {
                let path = kaze_calendar::vdir_reader::default_vdir_path();
                if let Ok(collections) = kaze_calendar::vdir_reader::discover(&path, 4) {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |v| v.as_secs() as i64);
                    let window = kaze_calendar::TimeWindow {
                        start: now.saturating_sub(366 * 86400),
                        end: now.saturating_add(366 * 86400),
                    };
                    let mut remaining = 20_000;
                    for collection in collections {
                        if let Ok(mut events) = kaze_calendar::vdir_reader::load_events(
                            &collection,
                            window,
                            &mut remaining,
                            None,
                        ) {
                            self.calendar_events.append(&mut events);
                        }
                    }
                }
            }
            return;
        }
        let ca_bundle = PathBuf::from("/etc/ssl/certs/ca-certificates.crt");
        let mut service = match self.calendar_service.take() {
            Some(existing) => existing,
            None => match CalendarService::new(ca_bundle) {
                Ok(created) => created,
                Err(_) => return,
            },
        };
        let mut accounts = Vec::new();
        for acct in &config.calendar.accounts {
            let password = if acct.credential_source == CalendarCredentialSource::File
                && !acct.password_file.is_empty()
            {
                fs::read_to_string(&acct.password_file)
                    .ok()
                    .map(|s| Arc::new(SecureBuffer::from_bytes(s.trim().as_bytes())))
            } else {
                None
            };
            let backend = match acct.r#type.to_ascii_lowercase().as_str() {
                "vdir" => CalendarBackend::Vdir(PathBuf::from(&acct.path)),
                "google" => {
                    let tok = password
                        .as_deref()
                        .map(|b| SecureBuffer::from_bytes(b.bytes()))
                        .unwrap_or_default();
                    CalendarBackend::Google {
                        refresh_token: tok,
                        access: None,
                    }
                }
                _ => CalendarBackend::CalDav {
                    credentials: CalDavCredentials {
                        endpoint: acct.server_url.clone(),
                        username: acct.username.clone(),
                        password,
                        allow_redirect_auth: false,
                        tls: None,
                    },
                    direct: None,
                },
            };
            accounts.push(ServiceCalendarAccount {
                id: acct.id.clone(),
                selected: acct.calendars.clone(),
                backend,
            });
        }
        let interval = (config.calendar.refresh_minutes > 0)
            .then(|| Duration::from_secs((config.calendar.refresh_minutes as u64) * 60));
        service.set_accounts(accounts);
        service.set_interval(interval);
        if let (Some(path), Some(key)) = (
            self.calendar_cache_path.as_ref(),
            self.storage_key_provider
                .as_ref()
                .and_then(|provider| provider.derive_key(StorageKeyPurpose::CalendarEvents)),
        ) {
            if service.load_cache(path, &key).unwrap_or(false) {
                self.calendar_cache_loaded = true;
            }
        }
        service.refresh();
        self.calendar_events = service.snapshot().events.clone();
        self.calendar_reminders
            .set_snapshot(service.snapshot().clone(), unix_now());
        self.calendar_service = Some(service);
    }

    pub fn reload_weather(&mut self, config: &PublicConfig, active: bool) {
        self.weather_active = active && config.weather.enabled;
        let now = SystemTime::now();
        self.location_service.reload(
            SysLocationConfig {
                auto_locate: config.location.auto_locate,
                address: config.location.address.clone(),
                latitude: config.location.latitude,
                longitude: config.location.longitude,
            },
            now,
        );
        self.weather_service.reload(
            SysWeatherConfig {
                enabled: config.weather.enabled,
                effects: config.weather.effects,
                refresh_minutes: config.weather.refresh_minutes.max(5) as u32,
                imperial: config.weather.unit.eq_ignore_ascii_case("imperial"),
            },
            now,
        );
        self.weather_service
            .set_location(self.location_service.resolved_location(), now);
    }

    pub fn request_weather_refresh(&mut self) {
        self.weather_active = true;
        let now = SystemTime::now();
        self.weather_service.request_refresh(now);
    }

    pub fn weather_snapshot(&self) -> Option<&WeatherSnapshot> {
        self.weather_service.snapshot()
    }

    pub fn weather_imperial(&self) -> bool {
        self.weather_service.use_imperial()
    }

    pub fn ensure_screen_time_loaded(
        &mut self,
        desktop_entries: Vec<kaze_system::desktop_entry::DesktopEntry>,
    ) {
        self.screen_time.set_desktop_entries(desktop_entries);
        if !self.screen_time_loaded {
            self.screen_time_loaded = true;
            self.screen_time.load();
        }
    }

    pub fn request_media_art_download(&mut self, url: &str) {
        if url.is_empty() || self.http_in_flight.contains_key(url) {
            return;
        }
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let dir = runtime_dir.join("kaze-shell");
        let _ = fs::create_dir_all(&dir);
        let mut hash = 5381u64;
        for b in url.as_bytes() {
            hash = hash.wrapping_mul(33).wrapping_add(u64::from(*b));
        }
        let dest = dir.join(format!("mpris-art-{hash:x}"));
        if dest.is_file() {
            self.media_art_downloaded = Some((url.to_owned(), dest));
            return;
        }
        let client = self
            .http_client
            .get_or_insert_with(|| HttpClient::new("/etc/ssl/certs/ca-certificates.crt"));
        let done = Arc::clone(&self.http_done);
        let url_owned = url.to_owned();
        let dest_clone = dest.clone();
        self.http_in_flight
            .insert(url.to_owned(), dest.to_string_lossy().into_owned());
        client.download(url.to_owned(), dest, move |ok| {
            if let Ok(mut list) = done.lock() {
                list.push(HttpFetchCompletion::MediaArt(url_owned, dest_clone, ok));
            }
        });
    }

    pub fn append_network_poll_fds(&mut self, out: &mut Vec<libc::pollfd>) -> (usize, usize, i32) {
        let now = SystemTime::now();
        let mut timeout = -1i32;
        let merge = |cur: i32, next: i32| -> i32 {
            if next < 0 {
                cur
            } else if cur < 0 {
                next
            } else {
                cur.min(next)
            }
        };
        if self.weather_active && self.weather_service.enabled() {
            if let Some(req) = self.location_service.tick(now) {
                let client = self
                    .http_client
                    .get_or_insert_with(|| HttpClient::new("/etc/ssl/certs/ca-certificates.crt"));
                let done = Arc::clone(&self.http_done);
                let serial = req.serial;
                client.request(HttpRequest::get(req.url), move |resp| {
                    let res = if resp.transport_ok && (200..300).contains(&resp.status) {
                        Ok(resp.body)
                    } else {
                        Err(io::Error::other("http error"))
                    };
                    if let Ok(mut list) = done.lock() {
                        list.push(HttpFetchCompletion::Location(serial, res));
                    }
                });
            }
            if let Some(req) = self.weather_service.tick(now) {
                let client = self
                    .http_client
                    .get_or_insert_with(|| HttpClient::new("/etc/ssl/certs/ca-certificates.crt"));
                let done = Arc::clone(&self.http_done);
                let serial = req.serial;
                client.request(HttpRequest::get(req.url), move |resp| {
                    let res = if resp.transport_ok && (200..300).contains(&resp.status) {
                        Ok(resp.body)
                    } else {
                        Err(io::Error::other("http error"))
                    };
                    if let Ok(mut list) = done.lock() {
                        list.push(HttpFetchCompletion::Weather(serial, res));
                    }
                });
            }
            timeout = merge(timeout, self.location_service.poll_timeout_ms(now));
            timeout = merge(timeout, self.weather_service.poll_timeout_ms(now));
        }
        let mut cal_fds = Vec::new();
        if let Some(cal) = self.calendar_service.as_mut() {
            let mut src = CalendarPollSource(cal);
            src.append_poll_fds(&mut cal_fds);
            timeout = merge(timeout, src.poll_timeout_ms());
        }
        let rem_t = CalendarReminderPollSource(&mut self.calendar_reminders).poll_timeout_ms();
        timeout = merge(timeout, rem_t);
        let cal_count = cal_fds.len();
        for fd in cal_fds {
            out.push(libc::pollfd {
                fd: fd.fd,
                events: fd.events,
                revents: 0,
            });
        }
        let mut http_fds = Vec::new();
        if let Some(http) = self.http_client.as_mut() {
            http.add_poll_fds(&mut http_fds);
            timeout = merge(timeout, http.timeout_ms());
        }
        let http_count = http_fds.len();
        for fd in http_fds {
            out.push(libc::pollfd {
                fd: fd.fd,
                events: fd.events,
                revents: 0,
            });
        }
        (cal_count, http_count, timeout)
    }

    pub fn dispatch_network_poll(
        &mut self,
        cal_ready: &[libc::pollfd],
        http_ready: &[libc::pollfd],
    ) -> (bool, bool, Vec<ReminderEvent>) {
        let mut calendar_changed = false;
        let mut weather_changed = false;
        let now_sys = SystemTime::now();
        let now_unix = unix_now();
        if let Some(cal) = self.calendar_service.as_mut() {
            let fds: Vec<kaze_core::core::poll_source::PollFd> = cal_ready
                .iter()
                .map(|p| kaze_core::core::poll_source::PollFd {
                    fd: p.fd,
                    events: p.events,
                    revents: p.revents,
                })
                .collect();
            CalendarPollSource(cal).dispatch(&fds, 0);
            if !cal.take_changes().is_empty() {
                self.calendar_events = cal.snapshot().events.clone();
                self.calendar_reminders
                    .set_snapshot(cal.snapshot().clone(), now_unix);
                if let (Some(path), Some(key)) = (
                    self.calendar_cache_path.as_ref(),
                    self.storage_key_provider.as_ref().and_then(|provider| {
                        provider.derive_key(StorageKeyPurpose::CalendarEvents)
                    }),
                ) {
                    if cal.save_cache(path, &key).is_ok() {
                        self.calendar_cache_loaded = true;
                        if let Some(provider) = &self.storage_key_provider {
                            provider.note_encrypted_data_exists();
                        }
                    }
                }
                calendar_changed = true;
            }
        }
        CalendarReminderPollSource(&mut self.calendar_reminders).dispatch(&[], 0);
        let reminders = self.calendar_reminders.take_events();
        if let Some(http) = self.http_client.as_mut() {
            let fds: Vec<kaze_core::core::poll_source::PollFd> = http_ready
                .iter()
                .map(|p| kaze_core::core::poll_source::PollFd {
                    fd: p.fd,
                    events: p.events,
                    revents: p.revents,
                })
                .collect();
            http.dispatch(&fds, 0);
        }
        let items = self
            .http_done
            .lock()
            .map(|mut list| std::mem::take(&mut *list))
            .unwrap_or_default();
        for item in items {
            match item {
                HttpFetchCompletion::Location(serial, res) => {
                    if self.location_service.complete(
                        serial,
                        res.as_deref().map_err(|_| io::Error::other("err")),
                        now_sys,
                    ) {
                        self.weather_service
                            .set_location(self.location_service.resolved_location(), now_sys);
                        weather_changed = true;
                    }
                }
                HttpFetchCompletion::Weather(serial, res) => {
                    if self.weather_service.complete(
                        serial,
                        res.as_deref().map_err(|_| io::Error::other("err")),
                        now_sys,
                    ) {
                        weather_changed = true;
                    }
                }
                HttpFetchCompletion::MediaArt(url, dest, ok) => {
                    self.http_in_flight.remove(&url);
                    if ok && dest.is_file() {
                        self.media_art_downloaded = Some((url, dest));
                    }
                }
                HttpFetchCompletion::CommunityPalette(name, dest, res) => {
                    let key = format!("community-palette:{name}");
                    self.http_in_flight.remove(&key);
                    let ok = match res {
                        Ok(bytes) if parse_palette_json(&bytes).is_some() => {
                            write_file_atomic(&dest, &bytes).is_ok()
                        }
                        _ => false,
                    };
                    self.theme_service
                        .on_community_downloaded(&name, ok, Instant::now());
                    if ok {
                        self.community_palette_ready = true;
                    }
                }
            }
        }
        (calendar_changed, weather_changed, reminders)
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

    pub fn screenshot_output_options_from_config(config: &PublicConfig) -> ScreenshotOutputOptions {
        let sc = &config.shell.screenshot;
        ScreenshotOutputOptions {
            save_to_file: sc.save_to_file,
            copy_to_clipboard: sc.copy_to_clipboard,
            pipe_to_command: sc.pipe_to_command,
            freeze_screen: sc.freeze_screen,
            confirm_region: sc.confirm_region,
            remember_last_region: sc.remember_last_region,
            show_cursor: sc.show_cursor,
            annotate: sc.annotate,
            skip_annotate_on_copy_save: sc.skip_annotate_on_copy_save,
            close_on_copy: sc.close_on_copy,
            close_on_save: sc.close_on_save,
            copy_on_close: sc.copy_on_close,
            pipe_command: sc.pipe_command.clone(),
            directory: if sc.directory.trim().is_empty() {
                PathBuf::new()
            } else {
                PathBuf::from(&sc.directory)
            },
            filename_pattern: sc.filename_pattern.clone(),
            append_mode_suffix: sc.append_mode_suffix,
            format: match sc.format {
                kaze_config::config_types::ScreenshotFormat::Jpeg => CaptureScreenshotFormat::Jpeg,
                _ => CaptureScreenshotFormat::Png,
            },
            quality: sc.quality.clamp(1, 100) as u8,
            backdrop: None,
            geom_only: false,
            save_only_path: None,
        }
    }

    pub fn take_screenshot_with_config(
        config: &PublicConfig,
        mode: &str,
    ) -> Result<PathBuf, String> {
        let mut parts = mode.trim().splitn(2, char::is_whitespace);
        let base_mode = parts.next().unwrap_or("");
        let args = parts.next().unwrap_or("");
        let defaults = Self::screenshot_output_options_from_config(config);
        let request =
            parse_screenshot_ipc_request(args, defaults, None).map_err(|e| e.to_string())?;
        Self::new_headless().take_screenshot(base_mode, &request)
    }

    pub fn take_screenshot(
        &mut self,
        mode: &str,
        request: &ScreenshotIpcRequest,
    ) -> Result<PathBuf, String> {
        if mode == "annotate" {
            return Err("annotation requires the interactive screenshot UI".into());
        }
        if !matches!(mode, "fullscreen" | "region" | "window") {
            return Err(format!("unsupported screenshot mode: {mode}"));
        }
        let options = &request.options;
        let dir = if !options.directory.as_os_str().is_empty() {
            options.directory.clone()
        } else {
            std::env::var_os("XDG_PICTURES_DIR")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME")
                        .filter(|v| !v.is_empty())
                        .map(|path| PathBuf::from(path).join("Pictures/Screenshots"))
                })
                .unwrap_or_else(std::env::temp_dir)
        };
        if options.save_to_file && options.save_only_path.is_none() {
            fs::create_dir_all(&dir)
                .map_err(|e| format!("cannot create screenshot directory: {e}"))?;
        }
        let now_dur = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| format!("system clock is invalid: {e}"))?;
        let unix_secs = now_dur.as_secs() as i64;
        let stamp = format!("{}-{}", now_dur.as_secs(), now_dur.subsec_nanos());
        let jpeg = options.format == CaptureScreenshotFormat::Jpeg;
        let quality = options.quality.clamp(1, 100);
        let ext = if jpeg { "jpg" } else { "png" };
        let pattern = options.filename_pattern.trim();
        let fname = if pattern.is_empty() {
            if options.append_mode_suffix {
                format!("Screenshot-{stamp}-{mode}.{ext}")
            } else {
                format!("Screenshot-{stamp}.{ext}")
            }
        } else {
            let formatted =
                format_local_unix_time(unix_secs, pattern).replace("%Y%m%d-%H%M%S", &stamp);
            let sanitized: String = formatted
                .chars()
                .map(|c| {
                    if c == '/' || c == '\\' || c.is_control() {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            let base = if sanitized.is_empty() || sanitized == "." || sanitized == ".." {
                format!("Screenshot-{stamp}")
            } else {
                sanitized
            };
            let with_mode = if options.append_mode_suffix
                && !base.ends_with(&format!("-{mode}"))
                && !base.ends_with(".png")
                && !base.ends_with(".jpg")
                && !base.ends_with(".jpeg")
            {
                format!("{base}-{mode}")
            } else {
                base
            };
            if with_mode.ends_with(".png")
                || with_mode.ends_with(".jpg")
                || with_mode.ends_with(".jpeg")
            {
                with_mode
            } else {
                format!("{with_mode}.{ext}")
            }
        };
        struct TempCaptureGuard(Option<PathBuf>);
        impl Drop for TempCaptureGuard {
            fn drop(&mut self) {
                if let Some(path) = self.0.take() {
                    let _ = fs::remove_file(path);
                }
            }
        }
        let mut temp_guard = TempCaptureGuard(None);
        let capture_path = if let Some(explicit) = &options.save_only_path {
            if let Some(parent) = explicit.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("cannot create screenshot directory: {e}"))?;
            }
            explicit.clone()
        } else if options.save_to_file {
            dir.join(&fname)
        } else {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let base = std::env::var_os("XDG_RUNTIME_DIR")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    let uid = unsafe { libc::geteuid() };
                    let fallback = PathBuf::from(format!("/tmp/kaze-runtime-{uid}"));
                    let _ = fs::create_dir_all(&fallback);
                    let _ = fs::set_permissions(&fallback, fs::Permissions::from_mode(0o700));
                    fallback
                });
            let _ = fs::create_dir_all(&base);
            let path = base.join(format!(
                "kaze-screenshot-{}-{stamp}.{ext}",
                std::process::id()
            ));
            let _ = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path);
            temp_guard.0 = Some(path.clone());
            path
        };
        let mut grim_geometry: Option<String> = None;
        let mut grim_output: Option<String> = None;
        let target_arg = request.target.trim();
        if mode == "fullscreen"
            && target_arg != "pick"
            && target_arg != "all"
            && capture_wayland_output_to_file(
                (!target_arg.is_empty()).then_some(target_arg),
                options.show_cursor,
                jpeg,
                quality,
                &capture_path,
            )
            .is_ok()
        {
            let need_bytes = options.copy_to_clipboard
                || (options.pipe_to_command && !options.pipe_command.trim().is_empty());
            if need_bytes {
                use std::io::Write;
                if let Ok(bytes) = fs::read(&capture_path) {
                    if options.copy_to_clipboard {
                        let mime = if jpeg { "image/jpeg" } else { "image/png" };
                        if let Ok(mut child) = Command::new("wl-copy")
                            .args(["--type", mime])
                            .stdin(Stdio::piped())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn()
                        {
                            if let Some(mut stdin) = child.stdin.take() {
                                let _ = stdin.write_all(&bytes);
                            }
                            let _ = child.wait();
                        }
                    }
                    if options.pipe_to_command && !options.pipe_command.trim().is_empty() {
                        if let Ok(mut child) = Command::new("sh")
                            .args(["-c", &options.pipe_command])
                            .stdin(Stdio::piped())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn()
                        {
                            if let Some(mut stdin) = child.stdin.take() {
                                let _ = stdin.write_all(&bytes);
                            }
                            let _ = child.wait();
                        }
                    }
                }
            }
            if !options.save_to_file {
                let _ = fs::remove_file(&capture_path);
            }
            return Ok(capture_path);
        }
        match mode {
            "fullscreen" => {
                if target_arg == "pick" {
                    let geometry =
                        command_output_bounded(&mut Command::new("slurp"), Duration::from_secs(30))
                            .map_err(|e| format!("slurp unavailable or timed out: {e}"))?;
                    if !geometry.status.success() {
                        return Err("slurp did not select an output".into());
                    }
                    grim_geometry =
                        Some(String::from_utf8_lossy(&geometry.stdout).trim().to_owned());
                } else if !target_arg.is_empty() && target_arg != "all" {
                    grim_output = Some(target_arg.to_owned());
                }
            }
            "region" => {
                if !target_arg.is_empty() {
                    return Err("screenshot-region does not accept a positional target".into());
                }
                let geometry =
                    command_output_bounded(&mut Command::new("slurp"), Duration::from_secs(30))
                        .map_err(|e| format!("slurp unavailable or timed out: {e}"))?;
                if !geometry.status.success() {
                    return Err("slurp did not select a region".into());
                }
                grim_geometry = Some(String::from_utf8_lossy(&geometry.stdout).trim().to_owned());
            }
            "window" => {
                if !target_arg.is_empty() {
                    return Err("screenshot-window does not accept a positional target".into());
                }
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
                grim_geometry = Some(format!("{},{} {}x{}", n[0], n[1], n[2], n[3]));
            }
            _ => return Err("unsupported screenshot request".into()),
        }
        let mut command = Command::new("grim");
        if options.show_cursor {
            command.arg("-c");
        }
        if jpeg {
            command.args(["-t", "jpeg", "-q", &quality.to_string()]);
        }
        if let Some(out) = &grim_output {
            command.args(["-o", out]);
        }
        if let Some(geom) = &grim_geometry {
            command.args(["-g", geom]);
        }
        command.arg(&capture_path);
        let output = command_output_bounded(&mut command, Duration::from_secs(30))
            .map_err(|e| format!("grim unavailable or timed out: {e}"))?;
        if !output.status.success() {
            if !options.save_to_file {
                let _ = fs::remove_file(&capture_path);
            }
            return Err(format!(
                "grim failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        if !capture_path.is_file() {
            return Err("grim reported success but did not write a screenshot".into());
        }
        let need_bytes = options.copy_to_clipboard
            || (options.pipe_to_command && !options.pipe_command.trim().is_empty());
        if need_bytes {
            if let Ok(bytes) = fs::read(&capture_path) {
                if options.copy_to_clipboard {
                    let mime = if jpeg { "image/jpeg" } else { "image/png" };
                    if let Ok(mut child) = Command::new("wl-copy")
                        .args(["--type", mime])
                        .stdin(Stdio::piped())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                    {
                        if let Some(mut stdin) = child.stdin.take() {
                            use std::io::Write;
                            let _ = stdin.write_all(&bytes);
                        }
                        let _ = child.wait();
                    }
                }
                if options.pipe_to_command && !options.pipe_command.trim().is_empty() {
                    if let Ok(mut child) = Command::new("/bin/sh")
                        .args(["-c", &options.pipe_command])
                        .stdin(Stdio::piped())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                    {
                        if let Some(mut stdin) = child.stdin.take() {
                            use std::io::Write;
                            let _ = stdin.write_all(&bytes);
                        }
                        let _ = child.wait();
                    }
                }
            }
        }
        if !options.save_to_file {
            let _ = fs::remove_file(&capture_path);
            return Ok(PathBuf::new());
        }
        Ok(capture_path)
    }

    pub fn resolve_theme_style(config: &PublicConfig) -> ThemeStyle {
        Self::resolve_theme_style_with_wallpaper(config, None).0
    }

    pub fn resolve_theme_style_with_wallpaper(
        config: &PublicConfig,
        wallpaper_path: Option<&str>,
    ) -> (
        ThemeStyle,
        Option<kaze_theme::palette::GeneratedPalette>,
        bool,
    ) {
        let solar_night = kaze_theme::theme_service::Schedule::solar(
            config.location.latitude,
            config.location.longitude,
            SystemTime::now(),
        )
        .night;
        let mode_dark = match config.theme.mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::Auto => solar_night,
        };
        let dark = match config.theme.shell_mode {
            kaze_config::config_types::ShellThemeMode::Follow => mode_dark,
            kaze_config::config_types::ShellThemeMode::Dark => true,
            kaze_config::config_types::ShellThemeMode::Light => false,
            kaze_config::config_types::ShellThemeMode::Auto => solar_night,
        };
        let fallback = if dark {
            ThemeStyle::dark_default()
        } else {
            ThemeStyle::light_default()
        };
        let mut generated = match config.theme.source {
            kaze_config::config_types::PaletteSource::Wallpaper => wallpaper_path
                .filter(|p| Path::new(p).is_file())
                .and_then(|path| {
                    let scheme =
                        kaze_theme::scheme::scheme_from_str(&config.theme.wallpaper_scheme)
                            .unwrap_or(kaze_theme::scheme::Scheme::Content);
                    let loaded = kaze_theme::image_loader::load_and_resize(path, scheme).ok()?;
                    kaze_theme::palette_generator::generate(&loaded.rgb, scheme).ok()
                }),
            kaze_config::config_types::PaletteSource::Custom => {
                let config_root =
                    kaze_config::config_service::ConfigPaths::from_environment().config_dir;
                kaze_theme::custom_palettes::custom_palette_path(
                    &config_root,
                    &config.theme.custom_palette,
                )
                .and_then(|p| kaze_theme::fixed_palette_json::parse_palette_file(&p))
                .map(|parsed| parsed.expand())
            }
            kaze_config::config_types::PaletteSource::Community => {
                let cache_root = std::env::var_os("XDG_CACHE_HOME")
                    .map(PathBuf::from)
                    .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
                    .unwrap_or_else(|| PathBuf::from("/tmp"))
                    .join("kaze-shell");
                let path = kaze_theme::community_palettes::community_palette_cache_path(
                    &cache_root,
                    &config.theme.community_palette,
                );
                kaze_theme::fixed_palette_json::parse_palette_file(&path)
                    .map(|parsed| parsed.expand())
            }
            kaze_config::config_types::PaletteSource::Builtin => None,
        };
        if generated.is_none() {
            if let Some(palette) = find_builtin_palette(&config.theme.builtin_palette) {
                generated = Some(GeneratedPalette {
                    dark: palette.dark.expand(true),
                    light: palette.light.expand(false),
                });
            }
        }
        let Some(mut gen) = generated else {
            return (fallback, None, dark);
        };
        if config.theme.pure_black_dark {
            kaze_theme::palette_transform::apply_pure_black_dark(&mut gen);
        }
        if config.accessibility.high_contrast {
            kaze_theme::palette_transform::apply_high_contrast(&mut gen);
        }
        let expanded = map_generated_palette_mode(if dark { &gen.dark } else { &gen.light });
        let ui_palette = Palette::from_theme_palette(&expanded);
        let style = ThemeStyle {
            surface_variant: ui_palette.surface_container,
            resolved_palette: Some(ui_palette),
            ..ThemeStyle::from_palette(&ui_palette)
        };
        (style, Some(gen), dark)
    }

    pub fn sync_color_scheme_async(config: &PublicConfig, dark: bool) {
        if !config.theme.sync_color_scheme {
            return;
        }
        let scheme = if dark { "prefer-dark" } else { "prefer-light" };
        let _ = spawn_detached_shell_command(&format!(
            "gsettings set org.gnome.desktop.interface color-scheme {scheme} >/dev/null 2>&1"
        ));
    }

    fn resolve_user_config_home() -> PathBuf {
        if let Some(config_home) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(config_home);
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home).join(".config");
        }
        PathBuf::new()
    }

    fn apply_builtin_rust_templates_in(
        config: &PublicConfig,
        enriched: &GeneratedPalette,
        dark: bool,
        wallpaper_path: Option<&str>,
        config_home: &Path,
    ) -> usize {
        if !config.theme.templates.enable_builtin_templates || config_home.as_os_str().is_empty() {
            return 0;
        }
        let options = RenderOptions {
            default_mode: if dark { "dark" } else { "light" }.to_owned(),
            image_path: wallpaper_path.unwrap_or("").to_owned(),
            scheme_type: config.theme.wallpaper_scheme.clone(),
            ..RenderOptions::default()
        };
        let mut context = create_context(enriched, options);
        let user_root = build_user_template_root_from_config(&config.theme.templates);
        if !config.theme.templates.custom_colors.is_empty() {
            let _ = context.apply_custom_colors(&user_root);
        }
        let mut applied = 0usize;
        for id in &config.theme.templates.builtin_ids {
            let Some((output, source)) = builtin_template_spec(id, config_home) else {
                continue;
            };
            let rendered = context.render(source);
            if rendered.error_count != 0 {
                continue;
            }
            if fs::read(&output).is_ok_and(|prev| prev == rendered.text.as_bytes()) {
                applied += 1;
                continue;
            }
            if write_file_atomic(&output, rendered.text.as_bytes()).is_ok() {
                applied += 1;
            }
        }
        applied
    }

    pub fn apply_theme_templates_in(
        config: &PublicConfig,
        palette: &GeneratedPalette,
        dark: bool,
        wallpaper_path: Option<&str>,
        config_home: &Path,
        home: &Path,
    ) -> usize {
        let mut enriched = palette.clone();
        ensure_terminal_tokens(&mut enriched);
        let options = RenderOptions {
            default_mode: if dark { "dark" } else { "light" }.to_owned(),
            image_path: wallpaper_path.unwrap_or("").to_owned(),
            scheme_type: config.theme.wallpaper_scheme.clone(),
            ..RenderOptions::default()
        };
        let mut context = create_context(&enriched, options);
        let user_root = build_user_template_root_from_config(&config.theme.templates);
        if !config.theme.templates.custom_colors.is_empty() {
            let _ = context.apply_custom_colors(&user_root);
        }
        let mut applied = 0usize;
        let gtk3_dir = config_home.join("gtk-3.0");
        let gtk4_dir = config_home.join("gtk-4.0");
        let mut gtk3_files = Vec::new();
        let mut gtk4_files = Vec::new();
        let toolkits = kaze_theme::gtk_extensions::GtkToolkits {
            gtk3: gtk3_dir.exists(),
            gtk4: gtk4_dir.exists(),
        };
        if config.theme.templates.enable_builtin_templates {
            let builtin_toml =
                kaze_core::core::resource_paths::asset_path("templates/builtin.toml");
            if builtin_toml.is_file() {
                if let Ok(raw) = fs::read_to_string(&builtin_toml) {
                    if let Ok(root) = raw.parse::<toml::Table>() {
                        if context.process_config_templates(&root, &builtin_toml) {
                            applied += 1;
                        }
                    }
                }
            }
            applied += Self::apply_builtin_rust_templates_in(
                config,
                &enriched,
                dark,
                wallpaper_path,
                config_home,
            );
        }
        if config.theme.templates.enable_community_templates {
            let community_dir = kaze_theme::community_templates::community_templates_cache_dir();
            for id in &config.theme.templates.community_ids {
                if id.is_empty() || id.contains('/') || id.contains('\\') || id.contains("..") {
                    continue;
                }
                let cfg_path = community_dir.join(id).join("template.toml");
                if !cfg_path.is_file() {
                    continue;
                }
                if let Ok(raw) = fs::read_to_string(&cfg_path) {
                    if let Ok(mut root) = raw.parse::<toml::Table>() {
                        for ext in kaze_theme::gtk_extensions::prepare_gtk_extensions(
                            &mut root, id, &toolkits, &gtk3_dir, &gtk4_dir,
                        ) {
                            match ext.toolkit {
                                kaze_theme::gtk_extensions::GtkToolkit::Gtk3 => {
                                    gtk3_files.push(ext.file_name);
                                }
                                kaze_theme::gtk_extensions::GtkToolkit::Gtk4 => {
                                    gtk4_files.push(ext.file_name);
                                }
                            }
                        }
                        if context.process_config_templates(&root, &cfg_path) {
                            applied += 1;
                        }
                    }
                }
            }
        }
        if toolkits.gtk3 {
            kaze_theme::gtk_extensions::sync_gtk_extensions(&gtk3_dir, gtk3_files);
        }
        if toolkits.gtk4 {
            kaze_theme::gtk_extensions::sync_gtk_extensions(&gtk4_dir, gtk4_files);
        }
        if !config.theme.templates.user_templates.is_empty() {
            let user_cfg = config_home.join("kaze-shell/config.toml");
            if context.process_config_templates(&user_root, &user_cfg) {
                applied += 1;
            }
        }
        let _ = home;
        applied
    }

    pub fn theme_service(&self) -> &ThemeService<LiveThemeHost> {
        &self.theme_service
    }

    pub fn theme_service_mut(&mut self) -> &mut ThemeService<LiveThemeHost> {
        &mut self.theme_service
    }

    pub fn sync_theme(&mut self, config: &PublicConfig, wallpaper_path: Option<&str>) {
        let map_mode = |m: ThemeMode| match m {
            ThemeMode::Dark => ServiceThemeMode::Dark,
            ThemeMode::Light => ServiceThemeMode::Light,
            ThemeMode::Auto => ServiceThemeMode::Auto,
        };
        let shell_mode = match config.theme.shell_mode {
            ShellThemeMode::Follow => None,
            ShellThemeMode::Dark => Some(ServiceThemeMode::Dark),
            ShellThemeMode::Light => Some(ServiceThemeMode::Light),
            ShellThemeMode::Auto => Some(ServiceThemeMode::Auto),
        };
        let source = match config.theme.source {
            ConfigPaletteSource::Builtin => ThemePaletteSource::Builtin,
            ConfigPaletteSource::Wallpaper => ThemePaletteSource::Wallpaper,
            ConfigPaletteSource::Community => ThemePaletteSource::Community,
            ConfigPaletteSource::Custom => ThemePaletteSource::Custom,
        };
        let terminal_colors = match config.theme.terminal_colors {
            ConfigTerminalColors::Palette => ThemeTerminalColors::Palette,
            ConfigTerminalColors::Standard => ThemeTerminalColors::Standard,
        };
        let theme_cfg = ServiceThemeConfig {
            mode: map_mode(config.theme.mode),
            shell_mode,
            source,
            builtin_palette: config.theme.builtin_palette.clone(),
            wallpaper_scheme: config.theme.wallpaper_scheme.clone(),
            community_palette: config.theme.community_palette.clone(),
            custom_palette: config.theme.custom_palette.clone(),
            terminal_colors,
            pure_black_dark: config.theme.pure_black_dark,
            high_contrast: config.accessibility.high_contrast,
        };
        let wp = wallpaper_path.map(PathBuf::from).unwrap_or_default();
        self.theme_service.set_auto_coordinates(
            config.location.latitude,
            config.location.longitude,
            Instant::now(),
        );
        self.theme_service
            .on_config_reload(theme_cfg, wp, Instant::now());
        let pending =
            std::mem::take(&mut self.theme_service.host_mut().pending_community_downloads);
        for name in pending {
            self.request_community_palette_fetch(&name);
        }
    }

    pub fn request_community_palette_fetch(&mut self, name: &str) {
        if name.trim().is_empty() {
            return;
        }
        let dest = community_palette_cache_path(&self.cache_root, name);
        if dest.is_file() {
            return;
        }
        let key = format!("community-palette:{name}");
        if self.http_in_flight.contains_key(&key) {
            return;
        }
        let url = community_palette_download_url(name);
        self.http_in_flight
            .insert(key, dest.to_string_lossy().into_owned());
        let client = self
            .http_client
            .get_or_insert_with(|| HttpClient::new("/etc/ssl/certs/ca-certificates.crt"));
        let done = Arc::clone(&self.http_done);
        let name_owned = name.to_owned();
        client.request(HttpRequest::get(url), move |resp| {
            let res = if resp.transport_ok && (200..300).contains(&resp.status) {
                Ok(resp.body)
            } else {
                Err(io::Error::other(format!("http status {}", resp.status)))
            };
            if let Ok(mut list) = done.lock() {
                list.push(HttpFetchCompletion::CommunityPalette(name_owned, dest, res));
            }
        });
    }

    pub fn take_community_palette_ready(&mut self) -> bool {
        std::mem::take(&mut self.community_palette_ready)
    }

    pub fn apply_theme_templates_service(
        &mut self,
        config: &PublicConfig,
        palette: &GeneratedPalette,
        dark: bool,
        wallpaper_path: Option<&str>,
    ) {
        let mut enriched = palette.clone();
        ensure_terminal_tokens(&mut enriched);
        let templates_cfg = ThemeTemplatesConfig {
            enable_builtin_templates: config.theme.templates.enable_builtin_templates,
            builtin_ids: config.theme.templates.builtin_ids.clone(),
            enable_community_templates: config.theme.templates.enable_community_templates,
            community_ids: config.theme.templates.community_ids.clone(),
            custom_colors: config
                .theme
                .templates
                .custom_colors
                .iter()
                .map(
                    |c| kaze_theme::template_apply_service::TemplateColorConfig {
                        name: c.name.clone(),
                        color: c.color.clone(),
                        color_dark: c.color_dark.clone(),
                        color_light: c.color_light.clone(),
                        blend: c.blend,
                    },
                )
                .collect(),
            user_templates: config
                .theme
                .templates
                .user_templates
                .iter()
                .map(|u| kaze_theme::template_apply_service::UserTemplateConfig {
                    id: u.id.clone(),
                    enabled: u.enabled,
                    input_path: u.input_path.clone(),
                    input_path_modes: u.input_path_modes.as_ref().map(|m| {
                        kaze_theme::template_apply_service::TemplateInputPathModesConfig {
                            dark: m.dark.clone(),
                            light: m.light.clone(),
                        }
                    }),
                    output_paths: u.output_paths.clone(),
                    output_path_dynamic: u.output_path_dynamic.clone(),
                    requires_path: u.requires_path.clone(),
                    compare_to: u.compare_to.clone(),
                    colors_to_compare: u
                        .colors_to_compare
                        .iter()
                        .map(
                            |c| kaze_theme::template_apply_service::TemplateCompareColorConfig {
                                name: c.name.clone(),
                                color: c.color.clone(),
                            },
                        )
                        .collect(),
                    pre_hook: u.pre_hook.clone(),
                    post_hook: u.post_hook.clone(),
                    post_action: u.post_action.clone(),
                    index: u.index,
                    hook_async: u.hook_async,
                })
                .collect(),
        };
        let config_table = toml::Value::try_from(config)
            .ok()
            .and_then(|v| v.as_table().cloned())
            .unwrap_or_default();
        self.template_apply_host.set_config(ApplyConfig {
            templates: templates_cfg,
            config_table: Arc::new(config_table),
            image_path: wallpaper_path.unwrap_or("").to_owned(),
            wallpaper_scheme: config.theme.wallpaper_scheme.clone(),
        });
        if self.template_apply_service.is_none() {
            let paths = TemplateApplyPaths::new(kaze_core::core::resource_paths::asset_path(
                "templates/builtin.toml",
            ));
            if let Ok(service) = TemplateApplyService::new(
                Arc::clone(&self.template_apply_host) as Arc<dyn TemplateApplyHost>,
                paths,
                Arc::new(LiveTemplateApplyBackend),
            ) {
                self.template_apply_service = Some(service);
            }
        }
        let config_home = Self::resolve_user_config_home();
        let _ = Self::apply_builtin_rust_templates_in(
            config,
            &enriched,
            dark,
            wallpaper_path,
            &config_home,
        );
        if let Some(service) = &self.template_apply_service {
            let mode = if dark { "dark" } else { "light" };
            service.apply(&enriched, mode, true, true);
        }
        Self::sync_color_scheme_async(config, dark);
    }

    pub fn apply_theme_templates_async(
        config: PublicConfig,
        palette: GeneratedPalette,
        dark: bool,
        wallpaper_path: Option<String>,
    ) {
        std::thread::spawn(move || {
            let home = std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_default();
            let config_home = Self::resolve_user_config_home();
            if !config_home.as_os_str().is_empty() {
                let _ = Self::apply_theme_templates_in(
                    &config,
                    &palette,
                    dark,
                    wallpaper_path.as_deref(),
                    &config_home,
                    &home,
                );
            }
            Self::sync_color_scheme_async(&config, dark);
        });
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

fn write_file_atomic(output: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = output
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("kaze");
    let pid = std::process::id();
    let mut last_err = None;
    for _ in 0..16 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{stem}.kaze-tmp-{pid}-{seq}"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                    let _ = fs::remove_file(&tmp);
                    return Err(err);
                }
                drop(file);
                if let Err(err) = fs::rename(&tmp, output) {
                    let _ = fs::remove_file(&tmp);
                    return Err(err);
                }
                return Ok(());
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = Some(err);
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::new(std::io::ErrorKind::AlreadyExists, "tmp")))
}

fn ensure_terminal_tokens(palette: &mut GeneratedPalette) {
    for (tokens, dark) in [(&mut palette.dark, true), (&mut palette.light, false)] {
        let surface =
            tokens
                .get("surface")
                .copied()
                .unwrap_or(if dark { 0xff16_161e } else { 0xfff4_f5f8 });
        let on_surface = tokens.get("on_surface").copied().unwrap_or(if dark {
            0xffe4_e4ea
        } else {
            0xff1a_1b26
        });
        let surface_hi = tokens
            .get("surface_container_high")
            .copied()
            .unwrap_or(surface);
        let variant = tokens
            .get("on_surface_variant")
            .copied()
            .unwrap_or(on_surface);
        let primary = tokens.get("primary").copied().unwrap_or(0xff7a_a2f7);
        let secondary = tokens.get("secondary").copied().unwrap_or(0xff9e_ce6a);
        let tertiary = tokens.get("tertiary").copied().unwrap_or(0xffbb_9af7);
        let error = tokens.get("error").copied().unwrap_or(0xfff7_768e);
        let primary_c = tokens.get("primary_container").copied().unwrap_or(primary);
        let on_primary_c = tokens
            .get("on_primary_container")
            .copied()
            .unwrap_or(on_surface);
        let defaults = [
            ("terminal_background", surface),
            ("terminal_foreground", on_surface),
            ("terminal_cursor", primary),
            ("terminal_cursor_text", surface),
            ("terminal_selection_bg", primary_c),
            ("terminal_selection_fg", on_primary_c),
            ("terminal_normal_black", surface),
            ("terminal_normal_red", error),
            ("terminal_normal_green", secondary),
            ("terminal_normal_yellow", tertiary),
            ("terminal_normal_blue", primary),
            ("terminal_normal_magenta", tertiary),
            ("terminal_normal_cyan", secondary),
            ("terminal_normal_white", on_surface),
            ("terminal_bright_black", surface_hi),
            ("terminal_bright_red", error),
            ("terminal_bright_green", secondary),
            ("terminal_bright_yellow", tertiary),
            ("terminal_bright_blue", primary),
            ("terminal_bright_magenta", tertiary),
            ("terminal_bright_cyan", primary),
            ("terminal_bright_white", variant),
        ];
        for (key, value) in defaults {
            tokens.entry(key.to_owned()).or_insert(value);
        }
    }
}

const BUILTIN_HYPRLAND_TEMPLATE: &str = r#"local colors = {
    primary = "rgba({{ colors.primary.default.hex_stripped }}ee)",
    secondary = "rgba({{ colors.secondary.default.hex_stripped }}cc)",
    tertiary = "rgba({{ colors.tertiary.default.hex_stripped }}cc)",
    error = "rgba({{ colors.error.default.hex_stripped }}dd)",
    surface = "rgba({{ colors.surface.default.hex_stripped }}ff)",
    outline = "rgba({{ colors.outline_variant.default.hex_stripped }}aa)",
}
local function apply_theme()
    if hl and hl.config then
        hl.config({
            general = {
                ["col.active_border"] = colors.primary,
                ["col.inactive_border"] = colors.outline,
            },
        })
    end
end
return {
    colors = colors,
    apply_theme = apply_theme,
}
"#;

const BUILTIN_FOOT_TEMPLATE: &str = r#"[colors-dark]
background={{ colors.terminal_background.dark.hex_stripped }}
foreground={{ colors.terminal_foreground.dark.hex_stripped }}
cursor={{ colors.terminal_cursor_text.dark.hex_stripped }} {{ colors.terminal_cursor.dark.hex_stripped }}
selection-background={{ colors.terminal_selection_bg.dark.hex_stripped }}
selection-foreground={{ colors.terminal_selection_fg.dark.hex_stripped }}
urls={{ colors.primary.dark.hex_stripped }}
jump-labels={{ colors.terminal_background.dark.hex_stripped }} {{ colors.secondary.dark.hex_stripped }}
scrollback-indicator={{ colors.terminal_background.dark.hex_stripped }} {{ colors.primary.dark.hex_stripped }}
search-box-no-match={{ colors.terminal_background.dark.hex_stripped }} {{ colors.error.dark.hex_stripped }}
search-box-match={{ colors.terminal_background.dark.hex_stripped }} {{ colors.primary.dark.hex_stripped }}
regular0={{ colors.terminal_normal_black.dark.hex_stripped }}
regular1={{ colors.terminal_normal_red.dark.hex_stripped }}
regular2={{ colors.terminal_normal_green.dark.hex_stripped }}
regular3={{ colors.terminal_normal_yellow.dark.hex_stripped }}
regular4={{ colors.terminal_normal_blue.dark.hex_stripped }}
regular5={{ colors.terminal_normal_magenta.dark.hex_stripped }}
regular6={{ colors.terminal_normal_cyan.dark.hex_stripped }}
regular7={{ colors.terminal_normal_white.dark.hex_stripped }}
bright0={{ colors.terminal_bright_black.dark.hex_stripped }}
bright1={{ colors.terminal_bright_red.dark.hex_stripped }}
bright2={{ colors.terminal_bright_green.dark.hex_stripped }}
bright3={{ colors.terminal_bright_yellow.dark.hex_stripped }}
bright4={{ colors.terminal_bright_blue.dark.hex_stripped }}
bright5={{ colors.terminal_bright_magenta.dark.hex_stripped }}
bright6={{ colors.terminal_bright_cyan.dark.hex_stripped }}
bright7={{ colors.terminal_bright_white.dark.hex_stripped }}

[colors-light]
background={{ colors.terminal_background.light.hex_stripped }}
foreground={{ colors.terminal_foreground.light.hex_stripped }}
cursor={{ colors.terminal_cursor_text.light.hex_stripped }} {{ colors.terminal_cursor.light.hex_stripped }}
selection-background={{ colors.terminal_selection_bg.light.hex_stripped }}
selection-foreground={{ colors.terminal_selection_fg.light.hex_stripped }}
urls={{ colors.primary.light.hex_stripped }}
jump-labels={{ colors.terminal_background.light.hex_stripped }} {{ colors.secondary.light.hex_stripped }}
scrollback-indicator={{ colors.terminal_background.light.hex_stripped }} {{ colors.primary.light.hex_stripped }}
search-box-no-match={{ colors.terminal_background.light.hex_stripped }} {{ colors.error.light.hex_stripped }}
search-box-match={{ colors.terminal_background.light.hex_stripped }} {{ colors.primary.light.hex_stripped }}
regular0={{ colors.terminal_normal_black.light.hex_stripped }}
regular1={{ colors.terminal_normal_red.light.hex_stripped }}
regular2={{ colors.terminal_normal_green.light.hex_stripped }}
regular3={{ colors.terminal_normal_yellow.light.hex_stripped }}
regular4={{ colors.terminal_normal_blue.light.hex_stripped }}
regular5={{ colors.terminal_normal_magenta.light.hex_stripped }}
regular6={{ colors.terminal_normal_cyan.light.hex_stripped }}
regular7={{ colors.terminal_normal_white.light.hex_stripped }}
bright0={{ colors.terminal_bright_black.light.hex_stripped }}
bright1={{ colors.terminal_bright_red.light.hex_stripped }}
bright2={{ colors.terminal_bright_green.light.hex_stripped }}
bright3={{ colors.terminal_bright_yellow.light.hex_stripped }}
bright4={{ colors.terminal_bright_blue.light.hex_stripped }}
bright5={{ colors.terminal_bright_magenta.light.hex_stripped }}
bright6={{ colors.terminal_bright_cyan.light.hex_stripped }}
bright7={{ colors.terminal_bright_white.light.hex_stripped }}
"#;

const BUILTIN_GTK_TEMPLATE: &str = r#"@define-color accent_color {{ colors.primary.default.hex }};
@define-color accent_bg_color {{ colors.primary.default.hex }};
@define-color accent_fg_color {{ colors.on_primary.default.hex }};
@define-color destructive_color {{ colors.error.default.hex }};
@define-color destructive_bg_color {{ colors.error.default.hex }};
@define-color destructive_fg_color {{ colors.on_error.default.hex }};
@define-color error_color {{ colors.error.default.hex }};
@define-color window_bg_color {{ colors.surface.default.hex }};
@define-color window_fg_color {{ colors.on_surface.default.hex }};
@define-color view_bg_color {{ colors.surface_container_low.default.hex }};
@define-color view_fg_color {{ colors.on_surface.default.hex }};
@define-color headerbar_bg_color {{ colors.surface_container.default.hex }};
@define-color headerbar_fg_color {{ colors.on_surface.default.hex }};
@define-color sidebar_bg_color {{ colors.surface_container_low.default.hex }};
@define-color sidebar_fg_color {{ colors.on_surface.default.hex }};
@define-color card_bg_color {{ colors.surface_container.default.hex }};
@define-color card_fg_color {{ colors.on_surface.default.hex }};
@define-color dialog_bg_color {{ colors.surface_container_high.default.hex }};
@define-color dialog_fg_color {{ colors.on_surface.default.hex }};
@define-color popover_bg_color {{ colors.surface_container_high.default.hex }};
@define-color popover_fg_color {{ colors.on_surface.default.hex }};
@define-color borders {{ colors.outline_variant.default.hex }};
"#;

const BUILTIN_BTOP_TEMPLATE: &str = r#"theme[main_bg]="{{ colors.surface.default.hex }}"
theme[main_fg]="{{ colors.on_surface.default.hex }}"
theme[title]="{{ colors.primary.default.hex }}"
theme[hi_fg]="{{ colors.primary.default.hex }}"
theme[selected_bg]="{{ colors.primary_container.default.hex }}"
theme[selected_fg]="{{ colors.on_primary_container.default.hex }}"
theme[inactive_fg]="{{ colors.on_surface_variant.default.hex }}"
theme[graph_text]="{{ colors.on_surface_variant.default.hex }}"
theme[meter_bg]="{{ colors.surface_container_high.default.hex }}"
theme[proc_misc]="{{ colors.tertiary.default.hex }}"
theme[cpu_box]="{{ colors.outline_variant.default.hex }}"
theme[mem_box]="{{ colors.outline_variant.default.hex }}"
theme[net_box]="{{ colors.outline_variant.default.hex }}"
theme[proc_box]="{{ colors.outline_variant.default.hex }}"
theme[div_line]="{{ colors.outline_variant.default.hex }}"
theme[temp_start]="{{ colors.secondary.default.hex }}"
theme[temp_mid]="{{ colors.tertiary.default.hex }}"
theme[temp_end]="{{ colors.error.default.hex }}"
theme[cpu_start]="{{ colors.secondary.default.hex }}"
theme[cpu_mid]="{{ colors.primary.default.hex }}"
theme[cpu_end]="{{ colors.error.default.hex }}"
theme[free_start]="{{ colors.secondary.default.hex }}"
theme[free_mid]="{{ colors.primary.default.hex }}"
theme[free_end]="{{ colors.tertiary.default.hex }}"
theme[cached_start]="{{ colors.tertiary.default.hex }}"
theme[cached_mid]="{{ colors.primary.default.hex }}"
theme[cached_end]="{{ colors.secondary.default.hex }}"
theme[available_start]="{{ colors.secondary.default.hex }}"
theme[available_mid]="{{ colors.primary.default.hex }}"
theme[available_end]="{{ colors.tertiary.default.hex }}"
theme[used_start]="{{ colors.primary.default.hex }}"
theme[used_mid]="{{ colors.tertiary.default.hex }}"
theme[used_end]="{{ colors.error.default.hex }}"
theme[download_start]="{{ colors.secondary.default.hex }}"
theme[download_mid]="{{ colors.primary.default.hex }}"
theme[download_end]="{{ colors.tertiary.default.hex }}"
theme[upload_start]="{{ colors.tertiary.default.hex }}"
theme[upload_mid]="{{ colors.primary.default.hex }}"
theme[upload_end]="{{ colors.error.default.hex }}"
"#;

fn builtin_template_spec(id: &str, config_home: &Path) -> Option<(PathBuf, &'static str)> {
    match id {
        "hyprland" => Some((
            config_home.join("hypr/kaze-theme.lua"),
            BUILTIN_HYPRLAND_TEMPLATE,
        )),
        "foot" => Some((
            config_home.join("foot/themes/kaze-shell"),
            BUILTIN_FOOT_TEMPLATE,
        )),
        "gtk3" => Some((
            config_home.join("gtk-3.0/kaze-shell.css"),
            BUILTIN_GTK_TEMPLATE,
        )),
        "gtk4" => Some((
            config_home.join("gtk-4.0/kaze-shell.css"),
            BUILTIN_GTK_TEMPLATE,
        )),
        "btop" => Some((
            config_home.join("btop/themes/kaze-shell.theme"),
            BUILTIN_BTOP_TEMPLATE,
        )),
        _ => None,
    }
}

fn dmenu_prompt(request: &DmenuRequest) -> DmenuPrompt {
    let items = request.provider.query("");
    DmenuPrompt {
        token: request.token,
        prompt: request.prompt.clone(),
        items,
    }
}

fn build_user_template_root_from_config(
    templates_cfg: &kaze_config::config_types::TemplatesConfig,
) -> toml::Table {
    let mut root = toml::Table::new();
    if !templates_cfg.custom_colors.is_empty() {
        let custom_colors: toml::Table = templates_cfg
            .custom_colors
            .iter()
            .map(|c| {
                let mut t = toml::Table::new();
                t.insert("color".into(), toml::Value::String(c.color.clone()));
                t.insert("blend".into(), toml::Value::Boolean(c.blend));
                if !c.color_dark.is_empty() {
                    t.insert(
                        "color_dark".into(),
                        toml::Value::String(c.color_dark.clone()),
                    );
                }
                if !c.color_light.is_empty() {
                    t.insert(
                        "color_light".into(),
                        toml::Value::String(c.color_light.clone()),
                    );
                }
                (c.name.clone(), toml::Value::Table(t))
            })
            .collect();
        root.insert(
            "config".into(),
            toml::Value::Table(toml::Table::from_iter([(
                "custom_colors".into(),
                toml::Value::Table(custom_colors),
            )])),
        );
    }
    let user_table: toml::Table = templates_cfg
        .user_templates
        .iter()
        .filter(|entry| entry.enabled)
        .map(|entry| {
            let mut table = toml::Table::new();
            if let Some(modes) = &entry.input_path_modes {
                table.insert(
                    "input_path_modes".into(),
                    toml::Value::Table(toml::Table::from_iter([
                        ("dark".into(), toml::Value::String(modes.dark.clone())),
                        ("light".into(), toml::Value::String(modes.light.clone())),
                    ])),
                );
            }
            if !entry.input_path.is_empty() {
                table.insert(
                    "input_path".into(),
                    toml::Value::String(entry.input_path.clone()),
                );
            }
            if entry.output_paths.len() == 1 {
                table.insert(
                    "output_path".into(),
                    toml::Value::String(entry.output_paths[0].clone()),
                );
            } else if !entry.output_paths.is_empty() {
                table.insert(
                    "output_path".into(),
                    toml::Value::Array(
                        entry
                            .output_paths
                            .iter()
                            .cloned()
                            .map(toml::Value::String)
                            .collect(),
                    ),
                );
            }
            for (k, v) in [
                ("output_path_dynamic", &entry.output_path_dynamic),
                ("requires_path", &entry.requires_path),
                ("compare_to", &entry.compare_to),
                ("pre_hook", &entry.pre_hook),
                ("post_hook", &entry.post_hook),
                ("post_action", &entry.post_action),
            ] {
                if !v.is_empty() {
                    table.insert(k.into(), toml::Value::String(v.clone()));
                }
            }
            if !entry.colors_to_compare.is_empty() {
                table.insert(
                    "colors_to_compare".into(),
                    toml::Value::Array(
                        entry
                            .colors_to_compare
                            .iter()
                            .map(|c| {
                                toml::Value::Table(toml::Table::from_iter([
                                    ("name".into(), toml::Value::String(c.name.clone())),
                                    ("color".into(), toml::Value::String(c.color.clone())),
                                ]))
                            })
                            .collect(),
                    ),
                );
            }
            if entry.index != 0 {
                table.insert("index".into(), toml::Value::Integer(i64::from(entry.index)));
            }
            table.insert("hook_async".into(), toml::Value::Boolean(entry.hook_async));
            (entry.id.clone(), toml::Value::Table(table))
        })
        .collect();
    root.insert("templates".into(), toml::Value::Table(user_table));
    root
}

#[cfg(test)]
mod tests {
    use super::LiveFeatures;
    use kaze_capture::screenshot_service::{OutputOptions, ScreenshotIpcRequest};
    use kaze_config::{config_types::ThemeMode, Config};
    use kaze_theme::color::RgbaColor;
    use kaze_ui::Palette;
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
        time::Duration,
    };

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct EnvVarGuard {
        _lock: std::sync::MutexGuard<'static, ()>,
        saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    }

    impl EnvVarGuard {
        fn set(vars: &[(&'static str, Option<&std::ffi::OsStr>)]) -> Self {
            let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut saved = Vec::with_capacity(vars.len());
            for (key, value) in vars {
                saved.push((*key, std::env::var_os(key)));
                match value {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
            Self { _lock: lock, saved }
        }
    }

    impl Drop for EnvVarGuard {
        fn drop(&mut self) {
            for (key, prev) in self.saved.iter().rev() {
                match prev {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
    }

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
        let mut features = LiveFeatures::new_headless();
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
        let _env = EnvVarGuard::set(&[("PATH", Some(directory.path().as_os_str()))]);
        let request = ScreenshotIpcRequest {
            options: OutputOptions {
                directory: output.clone(),
                ..OutputOptions::default()
            },
            target: String::new(),
        };
        let result = LiveFeatures::new_headless().take_screenshot("fullscreen", &request);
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
        let request = ScreenshotIpcRequest {
            options: OutputOptions::default(),
            target: String::new(),
        };
        let result = LiveFeatures::new_headless().take_screenshot("not-a-mode", &request);
        assert!(result.is_err());
    }

    #[test]
    fn theme_templates_render_builtins_and_user_template() -> std::io::Result<()> {
        crate::shell_identity::shell_application_identity();
        let dir = tempfile::tempdir()?;
        let cfg_home = dir.path().join("config");
        let user_in = dir.path().join("custom.tpl");
        let user_out = cfg_home.join("custom/colors.txt");
        std::fs::write(&user_in, "accent={{ colors.primary.default.hex }}\n")?;
        let mut config = Config::default();
        config.theme.mode = ThemeMode::Dark;
        config.theme.builtin_palette = "Kanagawa".into();
        config.theme.templates.enable_builtin_templates = true;
        config.theme.templates.builtin_ids = vec![
            "hyprland".into(),
            "foot".into(),
            "gtk3".into(),
            "gtk4".into(),
            "btop".into(),
        ];
        config.theme.templates.user_templates =
            vec![kaze_config::config_types::UserTemplateConfig {
                id: "custom".into(),
                enabled: true,
                input_path: user_in.to_string_lossy().into_owned(),
                output_paths: vec![user_out.to_string_lossy().into_owned()],
                ..Default::default()
            }];
        let (_, generated, dark) = LiveFeatures::resolve_theme_style_with_wallpaper(&config, None);
        let palette = generated.expect("kanagawa palette");
        let written = LiveFeatures::apply_theme_templates_in(
            &config,
            &palette,
            dark,
            None,
            &cfg_home,
            dir.path(),
        );
        assert_eq!(written, 6);
        for rel in [
            "hypr/kaze-theme.lua",
            "foot/themes/kaze-shell",
            "gtk-3.0/kaze-shell.css",
            "gtk-4.0/kaze-shell.css",
            "btop/themes/kaze-shell.theme",
            "custom/colors.txt",
        ] {
            let text = std::fs::read_to_string(cfg_home.join(rel))?;
            assert!(!text.is_empty(), "{rel} should not be empty");
            assert!(
                !text.contains("{{"),
                "{rel} has unresolved template: {text}"
            );
        }
        assert!(std::fs::read_to_string(&user_out)?.contains("#76946a"));
        let foot_text = std::fs::read_to_string(cfg_home.join("foot/themes/kaze-shell"))?;
        assert!(foot_text.contains("cursor="));
        assert!(foot_text.contains("urls="));
        assert!(foot_text.contains("search-box-match="));
        let btop_text = std::fs::read_to_string(cfg_home.join("btop/themes/kaze-shell.theme"))?;
        assert!(btop_text.contains("theme[meter_bg]="));
        assert!(btop_text.contains("theme[graph_text]="));
        Ok(())
    }

    #[test]
    fn resolve_user_config_home_returns_empty_without_xdg_or_home() {
        {
            let _env = EnvVarGuard::set(&[("XDG_CONFIG_HOME", None), ("HOME", None)]);
            assert!(LiveFeatures::resolve_user_config_home()
                .as_os_str()
                .is_empty());
        }
        {
            let empty = std::ffi::OsStr::new("");
            let _env = EnvVarGuard::set(&[("XDG_CONFIG_HOME", Some(empty)), ("HOME", Some(empty))]);
            assert!(LiveFeatures::resolve_user_config_home()
                .as_os_str()
                .is_empty());
        }
        {
            let _env = EnvVarGuard::set(&[
                ("XDG_CONFIG_HOME", None),
                ("HOME", Some(std::ffi::OsStr::new("/tmp/test-home"))),
            ]);
            assert_eq!(
                LiveFeatures::resolve_user_config_home(),
                std::path::PathBuf::from("/tmp/test-home/.config")
            );
        }
    }

    #[test]
    fn apply_theme_templates_service_writes_builtin_theme_files() -> std::io::Result<()> {
        crate::shell_identity::shell_application_identity();
        let dir = tempfile::tempdir()?;
        let cfg_home = dir.path().join("config");
        std::fs::create_dir_all(&cfg_home)?;
        let _env = EnvVarGuard::set(&[("XDG_CONFIG_HOME", Some(cfg_home.as_os_str()))]);
        let mut config = Config::default();
        config.theme.mode = ThemeMode::Dark;
        config.theme.builtin_palette = "Kanagawa".into();
        config.theme.sync_color_scheme = false;
        config.theme.templates.enable_builtin_templates = true;
        config.theme.templates.enable_community_templates = false;
        config.theme.templates.builtin_ids = vec![
            "hyprland".into(),
            "foot".into(),
            "gtk3".into(),
            "gtk4".into(),
            "btop".into(),
        ];
        let (_, generated, dark) = LiveFeatures::resolve_theme_style_with_wallpaper(&config, None);
        let palette = generated.expect("kanagawa palette");
        let mut features = LiveFeatures::new_headless();
        features.apply_theme_templates_service(&config, &palette, dark, None);
        drop(features);
        for rel in [
            "hypr/kaze-theme.lua",
            "foot/themes/kaze-shell",
            "gtk-3.0/kaze-shell.css",
            "gtk-4.0/kaze-shell.css",
            "btop/themes/kaze-shell.theme",
        ] {
            let text = std::fs::read_to_string(cfg_home.join(rel))?;
            assert!(!text.is_empty(), "{rel} should not be empty");
            assert!(
                !text.contains("{{"),
                "{rel} has unresolved template: {text}"
            );
        }
        Ok(())
    }
}
