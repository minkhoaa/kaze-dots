use super::*;

pub fn load_desktop_entries(sources: &DesktopSources, language: &str) -> Vec<DesktopEntry> {
    sources.scan(language)
}

pub(super) fn launcher_panel_for(
    entries: &[DesktopEntry],
    icon_paths: &HashMap<String, String>,
) -> LauncherPanel {
    let mut panel = LauncherPanel::default();
    panel.set_results(
        entries
            .iter()
            .filter(|entry| !entry.no_display)
            .map(|entry| {
                let id = entry.path.to_string_lossy().into_owned();
                let icon_path = icon_paths.get(&id).map(PathBuf::from).unwrap_or_default();
                LauncherResult {
                    id,
                    provider_id: "Applications".into(),
                    title: entry.name.clone(),
                    subtitle: if entry.generic_name.is_empty() {
                        entry.comment.clone()
                    } else {
                        entry.generic_name.clone()
                    },
                    desktop_entry_path: entry.path.clone(),
                    icon_name: entry.icon.clone(),
                    icon_path,
                    category: entry.categories.first().cloned().unwrap_or_default(),
                    ..LauncherResult::default()
                }
            })
            .collect(),
    );
    panel
}

pub(super) fn hit_index(id: &str, prefix: &str) -> Option<usize> {
    id.strip_prefix(prefix)?.parse().ok()
}

pub(super) fn scroll_index(offset: usize, delta: f32, max: usize) -> usize {
    if !delta.is_finite() || delta == 0.0 {
        return offset.min(max);
    }
    offset
        .saturating_add_signed(delta.signum() as isize)
        .min(max)
}

pub(super) fn session_action(id: &str) -> Option<SessionAction> {
    match id {
        "lock" => Some(SessionAction::Lock),
        "logout" => Some(SessionAction::Logout),
        "suspend" | "lock_and_suspend" => Some(SessionAction::Suspend),
        "hibernate" => Some(SessionAction::Hibernate),
        "reboot" => Some(SessionAction::Reboot),
        "reboot_uefi" => Some(SessionAction::RebootUefi),
        "shutdown" => Some(SessionAction::Shutdown),
        "command" => Some(SessionAction::Command),
        _ => None,
    }
}

pub(super) fn settings_page(tab: SettingsTab) -> usize {
    match tab {
        SettingsTab::Appearance => 0,
        SettingsTab::Wallpaper => 1,
        SettingsTab::Bar | SettingsTab::Widgets => parity_session::SETTINGS_BAR_TAB,
        SettingsTab::Dock => 3,
        SettingsTab::Panels | SettingsTab::Launcher | SettingsTab::ControlCenter => 4,
        SettingsTab::Notifications => 5,
        SettingsTab::LockScreen | SettingsTab::Idle => 7,
        SettingsTab::Shortcuts | SettingsTab::General | SettingsTab::About => 9,
        SettingsTab::Plugins => parity_session::SETTINGS_PLUGINS_TAB,
        _ => 9,
    }
}

pub(super) fn resolve_settings_context(raw: &str) -> Option<(usize, usize)> {
    let section = raw.split(':').next().unwrap_or(raw).trim();
    let norm: String = section
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect();
    match norm.as_str() {
        "appearance" | "theme" => Some((0, 0)),
        "interface" => Some((0, 1)),
        "motion" => Some((0, 2)),
        "borders" | "effects" => Some((0, 3)),
        "accessibility" => Some((0, 4)),
        "wallpaper" | "wallpapers" | "templates" | "template" => Some((1, 0)),
        "bar" | "bars" | "widgets" | "widget" => Some((parity_session::SETTINGS_BAR_TAB, 0)),
        "dock" | "desktop" | "canvas" => Some((3, 0)),
        "panels" | "panel" | "island" | "launcher" | "controlcenter" | "cc" => Some((4, 0)),
        "notifications" | "notification" | "osd" => Some((5, 0)),
        "display" | "nightlight" | "power" => Some((6, 0)),
        "lockscreen" | "lock" | "idle" | "session" => Some((7, 0)),
        "screenshot" | "capture" | "clipboard" => Some((8, 0)),
        "system" | "general" | "shell" | "services" | "service" | "keybinds" | "shortcuts"
        | "calendar" | "privacy" | "security" => Some((9, 0)),
        "hooks" | "hook" => Some((parity_session::SETTINGS_HOOKS_TAB, 0)),
        "plugins" | "plugin" => Some((parity_session::SETTINGS_PLUGINS_TAB, 0)),
        "vm" | "virtualmachines" => Some((parity_session::SETTINGS_VM_TAB, 0)),
        "optimizer" | "optimize" | "mirror" | "mirrors" | "tune" | "tuner" => {
            Some((parity_session::SETTINGS_OPTIMIZER_TAB, 0))
        }
        _ => None,
    }
}

impl ShellGuiState {
    pub(super) fn settings_window_dims(&self) -> (u32, u32) {
        let (w, h) = self.settings_window_size.unwrap_or_else(|| {
            parity_session::settings_window_size(self.monitor_w.max(640), self.monitor_h.max(480))
        });
        (w.max(640), h.max(480))
    }

    pub(super) fn settings_content_extent(&self) -> f32 {
        self.with_settings_layout(parity_session::settings_content_extent)
    }

    pub(super) fn with_settings_layout<T>(
        &self,
        action: impl FnOnce(
            &kaze_config::Config,
            &SettingsParity<'_>,
            &parity_session::SettingsParityExtras<'_>,
            u32,
            u32,
        ) -> T,
    ) -> T {
        let (w, h) = self.settings_window_dims();
        let active_tab = self.settings.active_tab();
        let page = self.settings_page.filter(|(tab, _)| *tab == active_tab);
        let overridden_refs: Vec<&str> = self
            .settings_overridden_paths
            .iter()
            .map(String::as_str)
            .collect();
        let installed_refs: Vec<&str> = self.installed_plugins.iter().map(String::as_str).collect();
        let state = SettingsParity {
            pending_reset: self.pending_settings_reset,
            tab: page.map_or_else(|| settings_page(active_tab), |(_, index)| index),
            active_subtab: if page.is_some() {
                self.settings_subtab
            } else {
                0
            },
            active_bar: self.settings_target_bar.as_deref(),
            expanded_groups: self.settings_expanded_groups.as_deref(),
            query: self.settings.query(),
            advanced: self.settings_advanced,
            overridden_only: self.settings_overridden_only,
            overridden_paths: &overridden_refs,
            search_focused: self.settings_focus.as_deref() == Some("search"),
            focused_hit: self.settings_focus.as_deref(),
            hovered_hit: self.panel_hover.as_deref(),
            content_scroll: self.settings_scroll,
            sidebar_scroll: self.settings_sidebar_scroll,
        };
        let subview = match self.settings_subview {
            1 => parity_session::SettingsSubview::PaletteInspector,
            2 => parity_session::SettingsSubview::Hooks,
            3 => parity_session::SettingsSubview::Plugins,
            4 => self
                .settings_target_widget
                .as_deref()
                .map_or(parity_session::SettingsSubview::None, |w_name| {
                    parity_session::SettingsSubview::WidgetInspector(w_name)
                }),
            _ => parity_session::SettingsSubview::None,
        };
        let extras = parity_session::SettingsParityExtras {
            subview,
            optimizer: Some(&self.optimizer.view),
            menu_open: self.settings_menu_open,
            installed_plugins: &installed_refs,
            validation_error: self.settings_error.as_deref(),
            ..parity_session::SettingsParityExtras::default()
        };
        action(&self.settings.config, &state, &extras, w, h)
    }

    pub(super) fn settings_content_max_scroll(&self) -> f32 {
        let vp = self.with_settings_layout(parity_session::settings_content_viewport);
        (self.settings_content_extent() - vp.height).max(0.0)
    }

    pub(super) fn settings_sidebar_max_scroll(&self) -> f32 {
        let (_, h) = self.settings_window_dims();
        let vp = parity_session::settings_sidebar_viewport(h);
        (parity_session::settings_sidebar_extent() - vp.height).max(0.0)
    }
}

pub(super) fn format_uptime_human(secs: i64) -> String {
    let formatted = kaze_core::time::time_format::format_duration(secs);
    if !formatted.starts_with("!!") {
        return formatted;
    }
    let total = secs.max(0) as u64;
    let days = total / 86_400;
    let hours = (total / 3600) % 24;
    let minutes = (total / 60) % 60;
    let mut parts = Vec::new();
    if days > 0 {
        parts.push(if days == 1 {
            "1 day".to_owned()
        } else {
            format!("{days} days")
        });
    }
    if hours > 0 {
        parts.push(if hours == 1 {
            "1 hour".to_owned()
        } else {
            format!("{hours} hours")
        });
    }
    if minutes > 0 {
        parts.push(if minutes == 1 {
            "1 minute".to_owned()
        } else {
            format!("{minutes} minutes")
        });
    }
    if parts.is_empty() {
        "less than a minute".to_owned()
    } else {
        parts.join(", ")
    }
}

pub(super) fn resolve_uid_username(uid: u32) -> String {
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0u8; 1024];
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let rc = unsafe {
        libc::getpwuid_r(
            uid,
            &mut pwd,
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut result,
        )
    };
    if rc == 0 && !result.is_null() && !pwd.pw_name.is_null() {
        let name = unsafe { std::ffi::CStr::from_ptr(pwd.pw_name) }
            .to_string_lossy()
            .into_owned();
        if !name.is_empty() {
            return name;
        }
    }
    format!("uid:{uid}")
}

pub(super) fn parse_percent_arg_capped(arg: &str, default: u8, max_percent: u8) -> u8 {
    let cleaned = arg.trim().trim_end_matches('%');
    if let Ok(value) = cleaned.parse::<f32>() {
        if !value.is_finite() {
            return default;
        }
        let max_f = f32::from(max_percent);
        if value <= 1.0 && cleaned.contains('.') {
            (value.clamp(0.0, 1.0) * 100.0).min(max_f).round() as u8
        } else {
            value.clamp(0.0, max_f).round() as u8
        }
    } else {
        default
    }
}

pub(super) fn parse_percent_arg(arg: &str, default: u8) -> u8 {
    parse_percent_arg_capped(arg, default, 100)
}

pub(super) fn json_to_toml(value: &serde_json::Value) -> Option<toml::Value> {
    match value {
        serde_json::Value::Bool(v) => Some(toml::Value::Boolean(*v)),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(toml::Value::Integer(i))
            } else if let Some(u) = n.as_u64().and_then(|v| i64::try_from(v).ok()) {
                Some(toml::Value::Integer(u))
            } else {
                n.as_f64().filter(|f| f.is_finite()).map(toml::Value::Float)
            }
        }
        serde_json::Value::String(s) => Some(toml::Value::String(s.clone())),
        serde_json::Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(json_to_toml(item)?);
            }
            Some(toml::Value::Array(out))
        }
        serde_json::Value::Object(map) => {
            let mut table = toml::map::Map::new();
            for (key, item) in map {
                table.insert(key.clone(), json_to_toml(item)?);
            }
            Some(toml::Value::Table(table))
        }
        serde_json::Value::Null => None,
    }
}

pub(super) fn copy_to_clipboard(text: &str) -> bool {
    let Ok(mut child) = std::process::Command::new("wl-copy")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    let write_result = child
        .stdin
        .take()
        .map_or(Ok(()), |mut stdin| stdin.write_all(text.as_bytes()));
    if write_result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return false;
    }
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

pub fn read_battery_percentage(root: &Path) -> Option<u8> {
    let entries = fs::read_dir(root).ok()?;
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("BAT"))
        .find_map(|entry| {
            fs::read_to_string(entry.path().join("capacity"))
                .ok()
                .and_then(|value| value.trim().parse::<u8>().ok())
                .filter(|value| *value <= 100)
        })
}

pub fn parse_hyprland_snapshot(
    workspaces_json: &str,
    active_workspace_json: &str,
    active_window_json: &str,
) -> (Vec<Workspace>, String) {
    let active_id = serde_json::from_str::<serde_json::Value>(active_workspace_json)
        .ok()
        .and_then(|value| value.get("id").and_then(serde_json::Value::as_i64))
        .and_then(|id| i32::try_from(id).ok());
    let workspaces = serde_json::from_str::<serde_json::Value>(workspaces_json)
        .ok()
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|value| {
            let id = value
                .get("id")?
                .as_i64()
                .and_then(|id| i32::try_from(id).ok())?;
            Some(Workspace {
                selector: String::new(),
                coordinate: None,
                occupied: false,
                urgent: false,
                id,
                name: value
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                active: Some(id) == active_id,
            })
        })
        .collect();
    let title = serde_json::from_str::<serde_json::Value>(active_window_json)
        .ok()
        .and_then(|value| {
            value
                .get("title")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default();
    (workspaces, title)
}

pub(super) fn hyprland_socket() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?)
            .join("hypr")
            .join(std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?)
            .join(".socket.sock"),
    )
}

pub(super) fn hyprland_request(request: &str) -> Option<String> {
    let socket = UnixStream::connect(hyprland_socket()?).ok()?;
    let timeout = Some(Duration::from_millis(200));
    socket.set_read_timeout(timeout).ok()?;
    socket.set_write_timeout(timeout).ok()?;
    let mut socket = socket;
    socket.write_all(request.as_bytes()).ok()?;
    socket.shutdown(std::net::Shutdown::Write).ok()?;
    let mut response = String::new();
    socket
        .take(1024 * 1024)
        .read_to_string(&mut response)
        .ok()?;
    Some(response)
}

pub(super) fn hyprland_snapshot() -> (Vec<Workspace>, String) {
    if hyprland_socket().is_none() {
        return (Vec::new(), String::new());
    }
    let Some(workspaces) = hyprland_request("j/workspaces") else {
        return (Vec::new(), String::new());
    };
    let Some(active_workspace) = hyprland_request("j/activeworkspace") else {
        return (Vec::new(), String::new());
    };
    let active_window = hyprland_request("j/activewindow").unwrap_or_default();
    parse_hyprland_snapshot(&workspaces, &active_workspace, &active_window)
}

pub(super) fn spawn_desktop_entry(entry: &DesktopEntry, action_id: &str) -> std::io::Result<()> {
    let exec = if action_id.is_empty() {
        entry.exec.as_str()
    } else {
        entry
            .actions
            .iter()
            .find(|action| action.id == action_id)
            .map_or(entry.exec.as_str(), |action| action.exec.as_str())
    };
    let args = kaze_system::desktop_entry_launch::prepare_command(
        exec,
        entry.terminal,
        &kaze_system::desktop_entry_launch::ExecContext {
            icon: &entry.icon,
            name: &entry.name,
            path: &entry.path.to_string_lossy(),
            ..Default::default()
        },
        &Default::default(),
    )
    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
    let working_dir = entry
        .working_dir
        .is_dir()
        .then_some(entry.working_dir.as_path());
    kaze_system::process::launch_detached(
        &args,
        &kaze_system::process::LaunchOptions {
            working_dir,
            ..Default::default()
        },
    )
    .map(|_| ())
}

pub(super) fn distinct_disk_mounts() -> Vec<&'static str> {
    use std::os::unix::fs::MetadataExt;
    let mut mounts = vec!["/"];
    let root_dev = std::fs::metadata("/").ok().map(|m| m.dev());
    if let Ok(home_meta) = std::fs::metadata("/home") {
        if root_dev != Some(home_meta.dev()) {
            mounts.push("/home");
        }
    }
    mounts
}

pub(super) fn read_proc_total_cpu_ticks() -> u64 {
    let Ok(stat) = fs::read_to_string("/proc/stat") else {
        return 0;
    };
    let Some(first) = stat.lines().next() else {
        return 0;
    };
    first
        .split_whitespace()
        .skip(1)
        .take(8)
        .filter_map(|part| part.parse::<u64>().ok())
        .sum()
}

pub(super) fn parse_proc_stat_line(line: &str) -> Option<(String, u64, u64)> {
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    if close <= open {
        return None;
    }
    let name = line[open + 1..close].to_owned();
    let rest = line.get(close + 1..)?;
    let mut fields = rest.split_whitespace();
    let utime = fields.nth(11)?.parse::<u64>().ok()?;
    let stime = fields.next()?.parse::<u64>().ok()?;
    let rss = fields.nth(8)?.parse::<i64>().ok()?.max(0) as u64;
    Some((name, utime.saturating_add(stime), rss))
}

pub(super) fn apply_system_stats(state: &mut ShellGuiState, monitor: &SystemMonitorService) {
    let stats = monitor.latest();
    let cpu = stats.cpu_usage_percent.round() as f32;
    let ram = stats.ram_usage_percent.round() as f32;
    let history_advanced =
        stats.sampled_at.is_none() || stats.sampled_at != state.last_sysmon_history_at;
    if stats.sampled_at.is_some() {
        state.last_sysmon_history_at = stats.sampled_at;
    }
    state.cpu_percent = cpu;
    state.ram_percent = ram;
    state.cpu_cores = stats
        .cpu_core_usage_percent
        .iter()
        .map(|v| *v as f32)
        .collect();
    if monitor.has_cpu_usage() && (history_advanced || state.cpu_history.is_empty()) {
        state.cpu_history.push_back(cpu);
        while state.cpu_history.len() > 32 {
            state.cpu_history.pop_front();
        }
    }
    if stats.ram_total_mb > 0 && (history_advanced || state.ram_history.is_empty()) {
        state.ram_history.push_back(ram);
        while state.ram_history.len() > 32 {
            state.ram_history.pop_front();
        }
    }
    state.gpu_percent = stats.gpu_usage_percent.map(|v| v as f32);
    if let Some(gpu) = state.gpu_percent {
        if history_advanced || state.gpu_history.is_empty() {
            state.gpu_history.push_back(gpu);
            while state.gpu_history.len() > 32 {
                state.gpu_history.pop_front();
            }
        }
    }
    state.gpu_temp_c = stats.gpu_temp_c.map(|v| v as f32);
    state.gpu_vram_detail = match (stats.gpu_vram_used_bytes, stats.gpu_vram_total_bytes) {
        (Some(used), Some(total)) if total > 0 => format!(
            "{:.1}/{:.1} GB",
            used as f64 / 1_073_741_824.0,
            total as f64 / 1_073_741_824.0
        ),
        _ => String::new(),
    };
    state.cpu_temp_c = stats
        .cpu_temp_available
        .then(|| stats.cpu_temp_c.map(|v| v as f32))
        .flatten();
    state.cpu_freq_ghz = (stats.cpu_freq_mhz > 0.0).then(|| (stats.cpu_freq_mhz / 1000.0) as f32);
    state.ram_detail = if stats.ram_total_mb > 0 {
        format!(
            "{:.1}/{:.1} GB",
            stats.ram_used_mb as f64 / 1024.0,
            stats.ram_total_mb as f64 / 1024.0
        )
    } else {
        String::new()
    };
    state.swap_percent = (stats.swap_total_mb > 0)
        .then(|| (stats.swap_used_mb as f32 / stats.swap_total_mb as f32) * 100.0);
    state.load_avg = format!(
        "{:.2}  {:.2}  {:.2}",
        stats.load_avg[0], stats.load_avg[1], stats.load_avg[2]
    );
    state.net_rx_rate = format_rate_bps(stats.net_rx_bytes_per_sec);
    state.net_tx_rate = format_rate_bps(stats.net_tx_bytes_per_sec);
    state.net_rx_bps = Some(stats.net_rx_bytes_per_sec);
    state.net_tx_bps = Some(stats.net_tx_bytes_per_sec);
    let mut disks = Vec::new();
    for mount in distinct_disk_mounts() {
        let p = Path::new(mount);
        if let Some(d) = monitor.disk_stats(p) {
            let total_gb = d.total_bytes as f64 / 1_073_741_824.0;
            let free_gb = d.available_bytes as f64 / 1_073_741_824.0;
            let used_gb = (total_gb - free_gb).max(0.0);
            disks.push((
                mount.to_owned(),
                d.usage_percent,
                format!("{used_gb:.1} / {total_gb:.1} GB"),
            ));
        }
    }
    state.sys_disks = disks;
    if state.panel_manager.active() == Some(&PanelId::ControlCenter)
        && state.control_center.active_tab == ControlCenterTab::System
    {
        state.sample_top_processes();
    }
    state.mark_bar_dirty();
    state.mark_desktop_widgets_dirty();
    if state.panel_manager.active() == Some(&PanelId::ControlCenter) {
        state.mark_panel_dirty();
    }
}

pub(super) fn is_hyprland_compositor() -> bool {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|v| !v.is_empty()) {
        return true;
    }
    std::env::var("XDG_CURRENT_DESKTOP")
        .map(|d| d.to_ascii_lowercase().contains("hyprland"))
        .unwrap_or(false)
}

pub(super) fn json_hex_rgb(obj: &serde_json::Value, keys: &[&str], fallback: [f32; 3]) -> [f32; 3] {
    for key in keys {
        if let Some(hex) = obj.get(*key).and_then(|v| v.as_str()) {
            let clean = hex.trim().trim_start_matches('#');
            if clean.len() == 6 && clean.is_ascii() {
                if let (Ok(r), Ok(g), Ok(b)) = (
                    u8::from_str_radix(&clean[0..2], 16),
                    u8::from_str_radix(&clean[2..4], 16),
                    u8::from_str_radix(&clean[4..6], 16),
                ) {
                    return [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
                }
            }
        }
    }
    fallback
}

pub(super) fn panel_keyboard_mode(panel: &PanelId) -> KeyboardMode {
    match panel {
        PanelId::Launcher | PanelId::Clipboard | PanelId::Switcher | PanelId::Overview => {
            KeyboardMode::Exclusive
        }
        PanelId::Custom(name)
            if matches!(
                name.as_str(),
                "session"
                    | "polkit"
                    | "confirm"
                    | "annotate"
                    | "eyedropper"
                    | "region-capture"
                    | "theme-hub"
                    | "keybinds"
                    | "vm"
                    | "wallpaper"
            ) =>
        {
            KeyboardMode::Exclusive
        }
        _ => KeyboardMode::OnDemand,
    }
}

pub(super) fn relaxed_keyboard_mode(panel: &PanelId) -> Option<KeyboardMode> {
    match panel {
        PanelId::Launcher | PanelId::Switcher | PanelId::Overview => None,
        PanelId::Custom(name)
            if matches!(
                name.as_str(),
                "settings"
                    | "polkit"
                    | "confirm"
                    | "annotate"
                    | "region-capture"
                    | "eyedropper"
                    | "lock"
            ) =>
        {
            None
        }
        _ => Some(KeyboardMode::OnDemand),
    }
}

pub(super) fn panel_uses_focus_grab(panel: &PanelId) -> bool {
    !matches!(panel, PanelId::Launcher)
        && !matches!(
            panel,
            PanelId::Custom(name) if matches!(name.as_str(), "settings" | "polkit" | "confirm")
        )
}

pub(super) fn resolve_panel_keyboard_mode(
    panel: &PanelId,
    use_focus_grab: bool,
    relaxed: bool,
) -> KeyboardMode {
    if use_focus_grab && panel_uses_focus_grab(panel) {
        if relaxed {
            relaxed_keyboard_mode(panel).unwrap_or(KeyboardMode::Exclusive)
        } else {
            KeyboardMode::Exclusive
        }
    } else {
        panel_keyboard_mode(panel)
    }
}

pub(super) fn format_panel_id(panel: &PanelId) -> String {
    match panel {
        PanelId::Launcher => "launcher".to_owned(),
        PanelId::ControlCenter => "control-center".to_owned(),
        PanelId::Notifications => "notifications".to_owned(),
        PanelId::Calendar => "calendar".to_owned(),
        PanelId::Clipboard => "clipboard".to_owned(),
        PanelId::Switcher => "switcher".to_owned(),
        PanelId::Overview => "overview".to_owned(),
        PanelId::Custom(name) => name.clone(),
    }
}

pub(super) fn parse_panel_id(name: &str) -> PanelId {
    match name {
        "launcher" | "" => PanelId::Launcher,
        "control-center" | "cc" => PanelId::ControlCenter,
        "notifications" | "notify" => PanelId::Notifications,
        "calendar" => PanelId::Calendar,
        "clipboard" => PanelId::Clipboard,
        "switcher" => PanelId::Switcher,
        "overview" => PanelId::Overview,
        other => PanelId::Custom(other.to_owned()),
    }
}

pub(super) fn local_utc_offset_secs(unix_seconds: i64) -> i64 {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t = unix_seconds as libc::time_t;
    let ptr = unsafe { libc::localtime_r(&t, &mut tm) };
    if ptr.is_null() {
        0
    } else {
        tm.tm_gmtoff
    }
}

pub(super) fn posix_regex_matches(pattern: &str, text: &str) -> bool {
    let trimmed = pattern.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Ok(c_pat) = std::ffi::CString::new(trimmed) else {
        return false;
    };
    let Ok(c_text) = std::ffi::CString::new(text) else {
        return false;
    };
    let mut compiled: libc::regex_t = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::regcomp(
            &mut compiled,
            c_pat.as_ptr(),
            libc::REG_EXTENDED | libc::REG_NOSUB | libc::REG_ICASE,
        )
    };
    if rc != 0 {
        return false;
    }
    let matched =
        unsafe { libc::regexec(&compiled, c_text.as_ptr(), 0, std::ptr::null_mut(), 0) } == 0;
    unsafe {
        libc::regfree(&mut compiled);
    }
    matched
}

pub(super) fn filter_privacy_apps(apps: &[String], filter_regex: &str) -> Vec<String> {
    let mut out = Vec::new();
    for app in apps {
        let name = app.trim();
        if name.is_empty() || posix_regex_matches(filter_regex, name) {
            continue;
        }
        if !out.iter().any(|existing: &String| existing == name) {
            out.push(name.to_owned());
        }
    }
    out.sort();
    out
}

pub(super) fn setup_complete_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("kaze-shell/.setup-complete"));
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|home| PathBuf::from(home).join(".config/kaze-shell/.setup-complete"))
}

pub(super) fn mark_setup_complete() {
    if cfg!(test) {
        return;
    }
    if let Some(path) = setup_complete_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, b"1\n");
    }
}

pub(super) fn desktop_dirs_latest_mtime(sources: &DesktopSources) -> Option<SystemTime> {
    sources
        .user_data
        .iter()
        .chain(sources.data_dirs.iter())
        .filter_map(|dir| fs::metadata(dir.join("applications")).ok()?.modified().ok())
        .max()
}

pub(super) fn launcher_grid_columns(config: &kaze_config::config_types::Config) -> usize {
    if config.shell.launcher.layout == kaze_config::config_types::LauncherLayout::Full
        && config.shell.launcher.app_grid
    {
        5
    } else {
        1
    }
}

pub(super) fn min_brightness_percent(cfg: &kaze_config::config_types::BrightnessConfig) -> u8 {
    let raw = cfg.minimum_brightness;
    let pct = if raw <= 1.0 && raw > 0.0 {
        (raw * 100.0).round() as u8
    } else {
        raw.round().clamp(1.0, 100.0) as u8
    };
    pct.clamp(1, 100)
}

pub(super) fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

pub(super) fn sanitize_short_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(super) fn parse_island_activity_view(
    id: &str,
    raw: &str,
) -> kaze_shell_bar::widget::IslandActivityView {
    let mut view = kaze_shell_bar::widget::IslandActivityView {
        id: id.to_owned(),
        ..kaze_shell_bar::widget::IslandActivityView::default()
    };
    if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(raw) {
        if let Some(label) = map
            .get("label")
            .or_else(|| map.get("title"))
            .and_then(serde_json::Value::as_str)
        {
            view.label = sanitize_short_text(label, 32);
        }
        if let Some(mode) = map.get("mode").and_then(serde_json::Value::as_str) {
            view.mode = sanitize_short_text(mode, 24);
        }
        if let Some(ws) = map.get("ws").and_then(serde_json::Value::as_i64) {
            view.detail = format!("WS {ws}");
        } else if let Some(out) = map.get("output").and_then(serde_json::Value::as_str) {
            view.detail = sanitize_short_text(out, 24);
        } else if let Some(names) = map.get("names").and_then(serde_json::Value::as_array) {
            let joined: Vec<String> = names
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(|s| sanitize_short_text(s, 20))
                .filter(|s| !s.is_empty())
                .take(4)
                .collect();
            view.detail = joined.join(", ");
        }
        view.gif = map
            .get("gif")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        view.count = map
            .get("count")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;
    } else if !raw.trim().is_empty() && !raw.trim_start().starts_with(['{', '[']) {
        view.label = sanitize_short_text(raw, 24);
    }
    view
}

pub(super) fn layout_state_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local/state"))
        })?;
    Some(base.join("kaze/layout-state.toml"))
}

pub(super) fn load_layout_state_preset() -> Option<String> {
    let path = layout_state_path()?;
    let state_mtime = std::fs::metadata(&path).ok()?.modified().ok();
    let cfg_path = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })
        .map(|base| base.join("kaze-shell/config.toml"));
    if let (Some(state_ts), Some(cfg_ts)) = (
        state_mtime,
        cfg_path.and_then(|p| std::fs::metadata(p).ok()?.modified().ok()),
    ) {
        if cfg_ts > state_ts {
            return None;
        }
    }
    let raw = std::fs::read_to_string(path).ok()?;
    parse_layout_state_preset(&raw)
}

fn parse_layout_state_preset(raw: &str) -> Option<String> {
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("preset") {
            let Some(after_eq) = rest.trim_start().strip_prefix('=') else {
                continue;
            };
            let val = after_eq.trim().trim_matches('"').trim_matches('\'');
            if let Some(canonical) = crate::application_ipc::canonical_layout_preset(val) {
                return Some(canonical.to_owned());
            }
        }
    }
    None
}

pub(super) fn save_layout_state_preset(preset: &str) {
    if cfg!(test) {
        return;
    }
    let Some(path) = layout_state_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("toml.{}.tmp", std::process::id()));
    let body = format!("preset = \"{preset}\"\n");
    if std::fs::write(&tmp, body).is_ok() {
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

pub(super) fn render_submap_hud_scene(
    style: &ThemeStyle,
    submap: &str,
    ui_scale: f32,
) -> (u32, u32, Scene) {
    let scale = if ui_scale.is_finite() {
        ui_scale.clamp(0.75, 2.0)
    } else {
        1.0
    };
    let label = match submap.to_ascii_lowercase().as_str() {
        "passthrough" => "PASSTHROUGH  [Super+Esc to exit]".to_owned(),
        "resize" => "RESIZE  [HJKL / Arrows, Esc to exit]".to_owned(),
        _ => format!("MODE: {}  [Esc to exit]", submap.to_ascii_uppercase()),
    };
    let font_size = (12.0 * scale).round();
    let char_w = (font_size * 0.62).max(6.0);
    let pad_x = (16.0 * scale).round();
    let pad_y = (8.0 * scale).round();
    let width =
        ((label.chars().count() as f32 * char_w + pad_x * 2.0).ceil() as u32).clamp(160, 520);
    let height = ((font_size + pad_y * 2.0).ceil() as u32).clamp(30, 56);
    let mut scene = Scene::new(width, height);
    let radius = kaze_render::core::CornerRadius::uniform((height as f32 * 0.5).min(18.0));
    let f2u = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let bg = Color::rgba(
        f2u(style.surface_variant.r),
        f2u(style.surface_variant.g),
        f2u(style.surface_variant.b),
        f2u(style.surface_variant.a),
    );
    let border = Color::rgba(
        f2u(style.primary.r),
        f2u(style.primary.g),
        f2u(style.primary.b),
        f2u(style.primary.a),
    );
    let fg = Color::rgba(
        f2u(style.text.r),
        f2u(style.text.g),
        f2u(style.text.b),
        f2u(style.text.a),
    );
    let full = kaze_render::Rect::new(0.0, 0.0, width as f32, height as f32);
    scene.push(kaze_render::RenderCommand::RoundedRect {
        rect: full,
        radius,
        color: bg,
    });
    scene.push(kaze_render::RenderCommand::Border {
        rect: full,
        radius,
        color: border,
        width: 1.5,
    });
    scene.push(kaze_render::RenderCommand::Text {
        position: kaze_render::core::Point::new(pad_x, pad_y),
        text: label,
        color: fg,
        size: font_size,
    });
    (width, height, scene)
}

pub(super) type ImeCursorRect = (i32, i32, i32, i32);

#[cfg(test)]
mod cycle5c_tests {
    use super::*;

    #[test]
    fn json_hex_rgb_rejects_multibyte_six_byte_strings_without_panicking() {
        let fallback = [0.25, 0.5, 0.75];
        let cjk = serde_json::json!({ "color": "\u{65E5}\u{672C}" });
        assert_eq!(json_hex_rgb(&cjk, &["color"], fallback), fallback);

        let emoji = serde_json::json!({ "color": "#\u{1F980}ab" });
        assert_eq!(json_hex_rgb(&emoji, &["color"], fallback), fallback);

        let valid = serde_json::json!({ "color": "#112233" });
        let rgb = json_hex_rgb(&valid, &["color"], fallback);
        assert!((rgb[0] - 0x11 as f32 / 255.0).abs() < 1e-6);
        assert!((rgb[1] - 0x22 as f32 / 255.0).abs() < 1e-6);
        assert!((rgb[2] - 0x33 as f32 / 255.0).abs() < 1e-6);
    }

    #[test]
    fn parse_percent_arg_rejects_non_finite_and_respects_cap() {
        assert_eq!(parse_percent_arg("NaN", 42), 42);
        assert_eq!(parse_percent_arg("inf", 42), 42);
        assert_eq!(parse_percent_arg("-inf", 42), 42);
        assert_eq!(parse_percent_arg("135", 42), 100);
        assert_eq!(parse_percent_arg_capped("135", 42, 150), 135);
        assert_eq!(parse_percent_arg_capped("140%", 42, 150), 140);
        assert_eq!(parse_percent_arg_capped("180", 42, 150), 150);
        assert_eq!(parse_percent_arg_capped("140", 42, 100), 100);
        assert_eq!(parse_percent_arg_capped("0.5", 42, 150), 50);
        assert_eq!(parse_percent_arg_capped("NaN", 42, 150), 42);
    }

    #[test]
    fn scroll_index_handles_zero_negative_zero_and_non_finite() {
        assert_eq!(scroll_index(3, 0.0, 10), 3);
        assert_eq!(scroll_index(3, -0.0, 10), 3);
        assert_eq!(scroll_index(3, f32::NAN, 10), 3);
        assert_eq!(scroll_index(3, f32::INFINITY, 10), 3);
        assert_eq!(scroll_index(3, f32::NEG_INFINITY, 10), 3);
        assert_eq!(scroll_index(12, 0.0, 10), 10);
        assert_eq!(scroll_index(3, 1.0, 10), 4);
        assert_eq!(scroll_index(3, -1.0, 10), 2);
        assert_eq!(scroll_index(0, -1.0, 10), 0);
        assert_eq!(scroll_index(10, 1.0, 10), 10);
    }

    #[test]
    fn layout_state_preset_skips_prefixed_keys_and_submap_hud_handles_nan_scale() {
        let raw = "preset_version = 1\npreset_extra = 'foo'\npreset = \"zentui\"\n";
        assert_eq!(parse_layout_state_preset(raw).as_deref(), Some("zentui"));

        let style = default_theme_style();
        let (w_nan, h_nan, scene_nan) = render_submap_hud_scene(&style, "resize", f32::NAN);
        let (w_one, h_one, _) = render_submap_hud_scene(&style, "resize", 1.0);
        assert_eq!((w_nan, h_nan), (w_one, h_one));
        for cmd in &scene_nan.commands {
            if let kaze_render::RenderCommand::Text { position, size, .. } = cmd {
                assert!(position.x.is_finite());
                assert!(position.y.is_finite());
                assert!(size.is_finite() && *size > 0.0);
            }
        }
    }

    #[test]
    fn spawn_desktop_entry_empty_action_id_ignores_empty_id_desktop_action() {
        use kaze_system::desktop_entry::DesktopAction;
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let main_probe = dir.path().join("main.sh");
        let main_out = dir.path().join("main.txt");
        let main_tmp = dir.path().join("main.txt.tmp");
        let rogue_out = dir.path().join("rogue.txt");
        let rogue_probe = dir.path().join("rogue.sh");
        fs::write(
            &main_probe,
            format!(
                "#!/bin/sh\necho main > '{}' && mv '{}' '{}'\n",
                main_tmp.display(),
                main_tmp.display(),
                main_out.display()
            ),
        )
        .expect("write main probe");
        fs::set_permissions(&main_probe, fs::Permissions::from_mode(0o755)).expect("chmod main");
        fs::write(
            &rogue_probe,
            format!("#!/bin/sh\necho rogue > '{}'\n", rogue_out.display()),
        )
        .expect("write rogue probe");
        fs::set_permissions(&rogue_probe, fs::Permissions::from_mode(0o755)).expect("chmod rogue");

        let entry = DesktopEntry {
            id: "org.example.main".to_owned(),
            name: "Main".to_owned(),
            exec: main_probe.to_string_lossy().into_owned(),
            path: dir.path().join("main.desktop"),
            actions: vec![DesktopAction {
                id: String::new(),
                name: "EmptyId".to_owned(),
                exec: rogue_probe.to_string_lossy().into_owned(),
                icon: String::new(),
                name_lower: "emptyid".to_owned(),
                exec_lower: String::new(),
            }],
            ..DesktopEntry::default()
        };
        assert!(spawn_desktop_entry(&entry, "").is_ok());

        let deadline = Instant::now() + Duration::from_secs(2);
        while !main_out.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(main_out.exists(), "main exec should run");
        assert!(
            !rogue_out.exists(),
            "empty-id action must not hijack main launch"
        );
    }
}
