use super::*;
use crate::deferred_call_poll_source::DeferredCallPollSource;
use kaze_core::core::poll_source::{readable, PollSource};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicI32, AtomicUsize};

static SIGNAL_STOP: AtomicBool = AtomicBool::new(false);
static SIGNAL_WAKE_FD: AtomicI32 = AtomicI32::new(-1);
static SIGNAL_WRITERS: AtomicUsize = AtomicUsize::new(0);

extern "C" fn handle_termination_signal(_sig: libc::c_int) {
    SIGNAL_WRITERS.fetch_add(1, Ordering::SeqCst);
    let fd = SIGNAL_WAKE_FD.load(Ordering::SeqCst);
    if fd >= 0 {
        SIGNAL_STOP.store(true, Ordering::Release);
        unsafe {
            let errno = libc::__errno_location();
            let saved = *errno;
            libc::write(fd, std::ptr::from_ref(&1u8).cast(), 1);
            *errno = saved;
        }
    }
    SIGNAL_WRITERS.fetch_sub(1, Ordering::SeqCst);
}

struct TerminationSignals {
    read: OwnedFd,
    _write: Arc<OwnedFd>,
    previous: Vec<(libc::c_int, libc::sigaction)>,
}

impl TerminationSignals {
    fn install() -> io::Result<Self> {
        let (read, write) = create_wakeup_pipe()?;
        SIGNAL_WAKE_FD
            .compare_exchange(-1, write.as_raw_fd(), Ordering::SeqCst, Ordering::Relaxed)
            .map_err(|_| io::Error::new(io::ErrorKind::AlreadyExists, "signal pipe active"))?;
        let mut guard = Self {
            read,
            _write: write,
            previous: Vec::with_capacity(2),
        };
        SIGNAL_STOP.store(false, Ordering::Release);
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = handle_termination_signal as *const () as libc::sighandler_t;
        if unsafe { libc::sigemptyset(&mut action.sa_mask) } != 0 {
            return Err(io::Error::last_os_error());
        }
        for signal in [libc::SIGINT, libc::SIGTERM] {
            let mut old = unsafe { std::mem::zeroed() };
            if unsafe { libc::sigaction(signal, &action, &mut old) } != 0 {
                return Err(io::Error::last_os_error());
            }
            guard.previous.push((signal, old));
        }
        Ok(guard)
    }
}

impl Drop for TerminationSignals {
    fn drop(&mut self) {
        for (signal, old) in self.previous.iter().rev() {
            if unsafe { libc::sigaction(*signal, old, std::ptr::null_mut()) } != 0 {
                let err = io::Error::last_os_error();
                eprintln!("kaze-shell: failed to restore signal {signal}: {err}");
            }
        }
        SIGNAL_WAKE_FD.store(-1, Ordering::SeqCst);
        while SIGNAL_WRITERS.load(Ordering::SeqCst) != 0 {
            std::thread::yield_now();
        }
    }
}

pub(super) struct SharedGuiHost {
    pub(super) gui: Arc<Mutex<ShellGuiState>>,
}

impl UiSurfaceHost for SharedGuiHost {
    fn dispatch_action(&self, action: &str) -> Result<(), String> {
        match self.gui.lock() {
            Ok(mut state) => state.handle_action(action),
            Err(_) => Err("shell GUI state lock poisoned".to_owned()),
        }
    }

    fn request_lock(&self) -> Result<(), String> {
        let mut state = self
            .gui
            .lock()
            .map_err(|_| "shell GUI state lock poisoned")?;
        state.handle_action("session lock")?;
        if !state.lock_confirmed {
            let (tx, rx) = std::sync::mpsc::channel();
            state.lock_replies.push(tx);
            state
                .lock_reply_deadline
                .get_or_insert(Instant::now() + Duration::from_secs(3));
            kaze_ipc::defer_current_reply(rx);
        }
        Ok(())
    }

    fn request_region_geom(&self) -> Result<std::sync::mpsc::Receiver<String>, String> {
        let mut state = self
            .gui
            .lock()
            .map_err(|_| "shell GUI state lock poisoned".to_owned())?;
        if state.locked {
            return Err("screenshot refused while session is locked".to_owned());
        }
        if !state.live_mode {
            return Err("interactive region selection requires a live Wayland session".to_owned());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        state.pending_region_geom_tx = Some(tx);
        state.pending_region_capture = true;
        state.dirty = true;
        Ok(rx)
    }

    fn clipboard_request(
        &self,
        request: crate::application_ui::ClipboardRequest,
    ) -> Result<String, String> {
        let mut state = self
            .gui
            .lock()
            .map_err(|_| "shell GUI state lock poisoned")?;
        if state.locked {
            return Err("clipboard unavailable while locked".into());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        state
            .pending_clipboard_ops
            .push(PendingClipboardOp::Ipc(request, tx));
        kaze_ipc::defer_current_reply(rx);
        Ok(String::new())
    }

    fn clipboard_history_texts(&self) -> Vec<(String, bool)> {
        self.gui
            .lock()
            .ok()
            .map(|state| {
                state
                    .clipboard
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(idx, _)| {
                        !state
                            .clipboard_meta
                            .get(*idx)
                            .is_some_and(|meta| meta.mime.starts_with("image/"))
                    })
                    .map(|(_, entry)| (entry.text.clone(), entry.pinned))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn status_snapshot(&self) -> Result<crate::application_ui::UiStatusSnapshot, String> {
        let state = self
            .gui
            .lock()
            .map_err(|_| "shell GUI state lock poisoned".to_owned())?;
        let active_panel_id = state.panel_manager.active().map(format_panel_id);
        let mut animating_surfaces = 0usize;
        if state.motion.has_bar_animations()
            || state.has_bar_auto_hide_slide_animating()
            || state.bar_has_active_marquee()
        {
            animating_surfaces += 1;
        }
        if state.motion.has_panel_animations() {
            animating_surfaces += 1;
        }
        if state.motion.has_tooltip_animations() {
            animating_surfaces += 1;
        }
        if state.motion.has_tray_animations() {
            animating_surfaces += 1;
        }
        if state.motion.has_osd_animations() {
            animating_surfaces += 1;
        }
        if state.motion.has_toast_animations() {
            animating_surfaces += 1;
        }
        if state.motion.has_wallpaper_animations() {
            animating_surfaces += 1;
        }
        if state.motion.has_lock_animations() {
            animating_surfaces += 1;
        }
        if state.motion.has_idle_grace_animations() {
            animating_surfaces += 1;
        }
        if state.motion.has_dock_animations() || state.has_dock_auto_hide_slide_animating() {
            animating_surfaces += 1;
        }
        let mut outputs: Vec<String> = state
            .all_output_rects
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        outputs.sort();
        outputs.dedup();
        let workspaces: Vec<(i32, String, bool, usize)> = state
            .workspaces
            .iter()
            .map(|ws| {
                let ws_str = ws.id.to_string();
                let count = state
                    .running_windows
                    .iter()
                    .filter(|w| w.workspace == ws_str || w.workspace == ws.name)
                    .count();
                let urgent = state
                    .workspace_alerts
                    .iter()
                    .any(|a| a == &ws_str || a == &ws.name);
                (ws.id, ws.name.clone(), urgent, count)
            })
            .collect();
        let windows: Vec<(String, String, String, String, bool)> = state
            .running_windows
            .iter()
            .map(|w| {
                (
                    w.id.clone(),
                    w.app_id.clone(),
                    w.title.clone(),
                    w.workspace.clone(),
                    w.focused,
                )
            })
            .collect();
        let active_window_address = state
            .running_windows
            .iter()
            .find(|w| w.focused)
            .map(|w| w.id.clone())
            .unwrap_or_default();
        let layout_preset = match state.layout_preset_index % 4 {
            0 => "island",
            1 => "zentui",
            2 => "swiss",
            _ => "ghost",
        }
        .to_owned();
        Ok(crate::application_ui::UiStatusSnapshot {
            bar_visible: !state
                .matching_bars_for_output(
                    state.focused_output.as_deref(),
                    state.monitor_w,
                    state.monitor_h,
                )
                .is_empty(),
            panel_open: active_panel_id.is_some(),
            active_panel_id,
            locked: state.locked || state.lock_confirmed,
            workspace_alerts: state.workspace_alerts.clone(),
            bluetooth_available: state.bluetooth_available,
            bluetooth_powered: state.bluetooth_powered,
            bluetooth_connected: state.bluetooth_connected_count as usize,
            wifi_enabled: state.wifi_enabled,
            network_connected: state.network_connected,
            network_ssid: state.network_ssid.clone(),
            network_kind: state.network_kind.clone(),
            audio_volume: state.audio_volume,
            audio_muted: state.audio_muted,
            mic_volume: (state.control_center.mic_volume * 100.0).round() as u8,
            mic_muted: state.control_center.mic_muted,
            nightlight_active: state.nightlight_active,
            nightlight_forced: state.nightlight_forced,
            nightlight_kelvin: state.nightlight_kelvin,
            resolved_theme_mode: if LiveFeatures::resolve_app_theme_dark(&state.settings.config) {
                "dark".to_owned()
            } else {
                "light".to_owned()
            },
            render_telemetry: state.render_telemetry.clone(),
            animating_surfaces,
            wallpaper_path: state.wallpaper_path.clone().unwrap_or_default(),
            outputs,
            active_workspace_id: state.active_workspace,
            workspaces,
            windows,
            active_window_address,
            compositor_detected: state.compositor_detected.clone(),
            compositor_socket_connected: state.compositor_socket_connected,
            effective_font_scale_milli: (state.settings.config.accessibility.font_scale.max(0.1)
                * 1000.0)
                .round() as u32,
            last_settings_target: state.last_settings_target.clone(),
            layout_preset,
            display_status: state.display_status.clone(),
            island_activities: state.island_activities.clone(),
            timer_status: state.timer_status_snapshot(Instant::now()),
            clipboard_paused: state.clipboard_paused,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum LockPhase {
    #[default]
    Unlocked,
    Requested,
    Locked,
    Unlocking,
    Finished,
}

impl LockPhase {
    fn next(requested: bool, confirmed: bool, finished: bool) -> Self {
        match (requested, confirmed, finished) {
            (_, _, true) => Self::Finished,
            (true, true, _) => Self::Locked,
            (false, true, _) => Self::Unlocking,
            (true, false, _) => Self::Requested,
            _ => Self::Unlocked,
        }
    }

    fn sleep_ready(self, frames_ready: bool, deadline: &mut Option<Instant>, now: Instant) -> bool {
        if self != Self::Locked {
            *deadline = None;
            return false;
        }
        frames_ready || now >= *deadline.get_or_insert(now + Duration::from_secs(3))
    }
}

#[derive(Default)]
struct FrameFallback {
    deadline: Option<Instant>,
}

impl FrameFallback {
    fn timeout_ms(&mut self, now: Instant, interval: Option<Duration>) -> Option<i32> {
        let Some(interval) = interval else {
            self.deadline = None;
            return None;
        };
        let next = now + interval;
        let due = self.deadline.map_or(next, |deadline| deadline.min(next));
        self.deadline = Some(due);
        Some(
            due.saturating_duration_since(now)
                .as_nanos()
                .div_ceil(1_000_000) as i32,
        )
    }

    fn frame_due(&mut self, now: Instant, ready: bool) -> bool {
        if ready || self.deadline.is_some_and(|deadline| now >= deadline) {
            self.deadline = None;
            return true;
        }
        false
    }
}

pub fn run_live_wayland_shell() -> Result<(), String> {
    run_live_wayland_shell_with_ready(|| Ok(()))
}

pub fn run_live_wayland_shell_with_ready(
    ready: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    crate::shell_identity::shell_application_identity();
    let signals = TerminationSignals::install()
        .map_err(|err| format!("failed to install termination handlers: {err}"))?;

    let mut presenter = WaylandPresenter::connect()?;
    let (mut monitor_w, mut monitor_h) = presenter
        .outputs()
        .into_iter()
        .find(|output| output.width > 0 && output.height > 0)
        .map(|output| (output.width, output.height))
        .unwrap_or((1920, 1080));

    let mut initial_gui = ShellGuiState::new();
    initial_gui.live_mode = true;
    initial_gui.load_persisted_wallpaper_browser_state(
        crate::live_features::wallpaper_browser_state_path(),
    );
    initial_gui.lock_supported = presenter.supports_session_lock();
    initial_gui.click_on_release = true;
    initial_gui.use_focus_grab = presenter.supports_focus_grab();
    initial_gui.monitor_w = monitor_w;
    initial_gui.monitor_h = monitor_h;
    initial_gui.all_output_rects = presenter
        .outputs()
        .into_iter()
        .filter(|o| !o.name.is_empty() && o.width > 0 && o.height > 0)
        .map(|o| {
            (
                o.name,
                OutputRect {
                    x: o.x,
                    y: o.y,
                    width: o.width,
                    height: o.height,
                },
            )
        })
        .collect();
    let live_runtime = crate::live_runtime::LiveRuntime::new()?;
    let backends = Rc::new(RefCell::new(BackendServices::new_live()?));
    let mut live_backends = LiveBackends::new_with_runtime(
        &live_runtime,
        backends.borrow().config.config().notification.enable_daemon,
    );
    initial_gui.init_from_live_backends(&mut live_backends);
    let mut compositor = LiveCompositor::new();
    initial_gui.sync_from_compositor(&compositor);
    let mut lock_keys_service = kaze_system::lock_keys_service::LockKeysService::default();
    lock_keys_service.refresh_now();
    if lock_keys_service.has_cached_sysfs_leds() {
        initial_gui.apply_lock_keys_state(lock_keys_service.state());
    }
    initial_gui.lock_keys_available =
        lock_keys_service.has_cached_sysfs_leds() || presenter.keyboard_layout_count() > 0;
    let mut power_services = LivePowerServices::new_with_runtime(&live_runtime);
    let mut media_net = LiveMediaNet::new_with_runtime(&live_runtime);
    let mut live_features = LiveFeatures::new_headless();
    if let Err(err) = live_features.start_dmenu() {
        eprintln!("kaze-shell: failed to start dmenu ipc: {err}");
    }
    {
        let mut services = backends.borrow_mut();
        if services.needs_storage_key() {
            let provider = services.ensure_storage_key_provider();
            live_features.set_storage_key_provider(provider);
            let _ = services.sync_encrypted_notification_history();
        }
        let wallpaper = Some(
            services
                .config
                .wallpaper()
                .default_wallpaper_path(None)
                .to_owned(),
        )
        .filter(|path| is_solid_color_spec(path) || Path::new(path).is_file());
        live_features.sync_theme(services.config.config(), wallpaper.as_deref());
        live_features.reload_calendar(services.config.config());
        live_features.request_calendar_credentials(
            services.config.config(),
            services.calendar_credentials(),
        );
        live_features.reload_weather(services.config.config(), false);
        live_features.reload_launcher_providers(services.config.config());
        let _ = live_features.reload_plugins(services.config.config());
        initial_gui.calendar.events = live_features.calendar_events().to_vec();
        initial_gui.settings_overridden_paths = services.config.overridden_paths();
        initial_gui.settings_renameable_bars = services.config.override_only_bars();
        initial_gui.sync_wallpaper_favorites(services.config.wallpaper());
        initial_gui.apply_config(services.config.config().clone(), wallpaper);
        initial_gui.sync_plugin_widgets(&live_features);
        if let Some(saved_preset) = load_layout_state_preset() {
            initial_gui.apply_layout_preset(&saved_preset, false, false);
        }
        initial_gui.pending_monitor_refresh = true;
        power_services.send_command(LivePowerCommand::SetMinBrightness(min_brightness_percent(
            &services.config.config().brightness,
        )));
        power_services.send_command(LivePowerCommand::SetLockBeforeSuspend(
            services.config.config().lockscreen.enabled
                && services.config.config().lockscreen.lock_before_suspend,
        ));
        initial_gui.sync_notifications_from_config(&mut services);
        initial_gui.sync_notifications_from_backend(&services);
        initial_gui.sync_notification_unread_from_backend(&services);
        if !initial_gui.setup_wizard_checked {
            initial_gui.setup_wizard_checked = true;
            if services.config.should_run_setup_wizard()
                && !setup_complete_path().is_some_and(|path| path.is_file())
                && initial_gui.panel_manager.active().is_none()
            {
                initial_gui
                    .panel_manager
                    .open(PanelId::Custom("setup-wizard".to_owned()));
            }
        }
        if !services.config.config().shell.polkit_agent {
            media_net.send_command(LiveMediaNetCommand::SetPolkitEnabled(false));
        }
    }
    presenter.set_render_backend_config(kaze_shell_wayland::RenderBackendMode::parse(
        &initial_gui.settings.config.shell.render_backend,
    ));
    initial_gui.motion.enable_live(presenter.primary_scale());
    initial_gui
        .motion
        .set_gpu_transitions(presenter.prefers_gpu_transitions());
    initial_gui.motion.sync_config(
        initial_gui.settings.config.shell.animation.enabled,
        initial_gui.settings.config.shell.animation.speed,
        !initial_gui.settings.config.shell.animation.enabled,
    );
    let gui = Arc::new(Mutex::new(initial_gui));
    let shutdown = Arc::new(AtomicBool::new(false));
    let host: Arc<dyn UiSurfaceHost> = Arc::new(SharedGuiHost {
        gui: Arc::clone(&gui),
    });
    let socket_path = resolve_socket_path().unwrap_or_else(|| {
        kaze_ipc::ipc_client::runtime_dir_or_uid_fallback().join("kaze-shell.sock")
    });
    let ipc = ApplicationIpc::new(
        &socket_path,
        Rc::clone(&backends),
        Some(host),
        Arc::clone(&shutdown),
    )?;
    let mut dbus_to_mgr: HashMap<u32, u32> = HashMap::new();
    let mut notification_save_at: Option<Instant> = None;

    let mut active_ids: HashSet<String> = HashSet::new();
    let mut active_popups: HashSet<String> = HashSet::new();
    let mut cached_specs: HashMap<String, SurfaceSpec> = HashMap::new();
    let mut wallpaper_key: Option<WallpaperKey> = None;
    let mut session_lock_active = false;
    let mut sleep_deadline = None;
    let mut pending_sleep_cycle: Option<u64> = None;
    let mut preparing_for_sleep = false;
    let mut lock_auth =
        live_session::AsyncLockAuth::new_with_runtime(live_runtime.handle().clone());
    let mut monitor = SystemMonitorService::new(monitor_config_from(
        &backends.borrow().config.config().system.monitor,
    ));
    monitor.retain_cpu_temp();
    monitor.retain_cpu_cores();
    monitor.retain_gpu_usage();
    monitor.retain_gpu_temp();
    monitor.retain_gpu_vram();
    for mount in distinct_disk_mounts() {
        monitor.retain_disk_path(mount);
    }
    let initial_need_mon = gui
        .lock()
        .map(|state| state.needs_system_monitor())
        .unwrap_or(false);
    monitor.set_active(initial_need_mon);

    let mut hook_manager = build_hook_manager(backends.borrow().config.config());
    hook_manager.fire(kaze_hooks::HookKind::Started);
    let img_pipe = create_wakeup_pipe().ok();
    let _async_wakeup_guard = AsyncWakeupGuard {
        gui: Arc::clone(&gui),
    };
    if let Some((_, ref img_w)) = img_pipe {
        let render_wake = Arc::clone(img_w);
        kaze_render::set_async_image_wakeup(Some(Arc::new(move || {
            crate::live_runtime::notify_wakeup_fd(Some(&render_wake));
        })));
        if let Ok(mut state) = gui.lock() {
            let scan_wake = Arc::clone(img_w);
            state.wallpaper_scan_wakeup = Some(Arc::new(move || {
                crate::live_runtime::notify_wakeup_fd(Some(&scan_wake));
            }));
        }
    }
    let aux_compositor_kind = wayland_compositor_kind_from_name(compositor.detected_name());
    let mut aux_wayland: Option<(WaylandConnection, ShellWayland, u64)> = {
        let mut core = WaylandConnection::new(ConnectionPurpose::Primary);
        if core.connect().is_ok() {
            let _ = core.roundtrip();
            if let Some(mut shell) = ShellWayland::new(&core, aux_compositor_kind) {
                shell.synchronize(&mut core);
                let _ = shell.dispatch_pending();
                let _ = core.flush_nonblocking();
                let serial = shell.state.clipboard.change_serial();
                {
                    let cfg = backends.borrow().config.config().clone();
                    shell
                        .state
                        .clipboard
                        .set_history_retention(cfg.shell.clipboard_enabled);
                    shell
                        .state
                        .clipboard
                        .set_keep_from_closed_apps(cfg.shell.clipboard_keep_from_closed_apps);
                    let max_entries =
                        usize::try_from(cfg.shell.clipboard_history_max_entries.max(1))
                            .unwrap_or(100);
                    shell.state.clipboard.set_history_limits_split(
                        max_entries,
                        CLIPBOARD_HISTORY_MAX_BYTES,
                        CLIPBOARD_IMAGE_HISTORY_MAX_BYTES,
                    );
                    shell
                        .state
                        .clipboard
                        .set_archive_capture_enabled(cfg.shell.clipboard_text_archive);
                    let persistence = backends.borrow_mut().encrypted_clipboard_persistence();
                    shell.state.clipboard.set_persistence(persistence);
                    seed_clipboard_archive(&backends.borrow(), &shell.state.clipboard);
                }
                Some((core, shell, serial))
            } else {
                None
            }
        } else {
            None
        }
    };
    let screenshots_available = aux_wayland.as_ref().is_some_and(|(_, shell, _)| {
        shell.state.screencopy.manager.is_some()
            || shell.state.image_capture.copy_capture_manager.is_some()
    });
    if let Ok(mut state) = gui.lock() {
        state.screenshots_available = screenshots_available;
    }
    let mut clipboard_thumbnailer: Option<
        kaze_wayland::shell_wl::clipboard_thumbnailer::ClipboardThumbnailer,
    > = None;
    let mut gamma_service = kaze_system::gamma_service::GammaService::new(
        aux_wayland
            .as_ref()
            .is_some_and(|(_, shell, _)| shell.has_gamma_control()),
    );
    {
        let (nl_cfg, loc_cfg) = gamma_configs_from(backends.borrow().config.config());
        gamma_service.reload_at(nl_cfg, loc_cfg, SystemTime::now());
    }
    let mut applied_gamma_kelvin: Option<i32> = None;
    let mut next_gamma_check: Option<Instant> = None;
    let mut idle_tags: HashMap<u64, kaze_idle::Notification> = HashMap::new();
    let mut idle_rev: HashMap<kaze_idle::Notification, u64> = HashMap::new();
    let mut next_idle_tag: u64 = 0;
    let mut last_caffeine_idle = false;
    let mut last_screensaver_idle = false;
    let mut pre_dim_brightness: Option<u8> = None;
    let mut prev_wifi_hook: Option<bool> = None;
    let mut prev_bt_hook: Option<bool> = None;
    let mut prev_profile_hook: Option<String> = None;
    let mut prev_kbd_backlight: Option<i32> = None;
    if let Ok(mut services) = backends.try_borrow_mut() {
        services.aux_wayland_idle = aux_wayland.is_some();
    }
    if let Some((core, shell, _)) = aux_wayland.as_mut() {
        if let Ok(mut services) = backends.try_borrow_mut() {
            let idle_cfg = services.config.config().idle.clone();
            let behaviors = idle_behaviors_from_config(&idle_cfg);
            let fade = f64::from(idle_cfg.pre_action_fade_seconds);
            let mut notifier = AuxIdleNotifier {
                core,
                shell,
                tags: &mut idle_tags,
                reverse: &mut idle_rev,
                next_tag: &mut next_idle_tag,
            };
            services.idle.reload(behaviors, fade, &mut notifier);
        }
    }
    if let (Ok(mut state), Ok(services)) = (gui.lock(), backends.try_borrow()) {
        state.sync_storage_status(
            &services,
            aux_wayland
                .as_ref()
                .map(|(_, shell, _)| &shell.state.clipboard),
        );
    }
    let mut prev_mod_bits: u32 = 0;
    let mut idle_trim_needed = true;
    reconcile_surfaces(
        &mut presenter,
        &gui,
        &mut active_ids,
        &mut active_popups,
        &mut cached_specs,
        &mut wallpaper_key,
        monitor_w,
        monitor_h,
    )?;

    let mut deferred_calls = DeferredCallPollSource::new();
    let mut frame_fallback = FrameFallback::default();
    ready()?;
    while !shutdown.load(Ordering::Acquire) && !SIGNAL_STOP.load(Ordering::Acquire) {
        let loop_now = Instant::now();
        let finished = presenter.take_lock_finished();
        if let Ok(mut state) = gui.lock() {
            state.lock_supported = presenter.supports_session_lock();
            let phase = LockPhase::next(state.locked, presenter.is_session_locked(), finished);
            if finished {
                state.finish_unlock_cleanup();
                state.lockscreen.reset_for_lock();
                state.dirty = true;
            }
            let confirmed = phase == LockPhase::Locked;
            if phase != LockPhase::Unlocking && confirmed != session_lock_active {
                session_lock_active = confirmed;
                state.lock_confirmed = confirmed;
                state.sync_lock_dnd(confirmed, &mut backends.borrow_mut().notifications);
                power_services.send_command(LivePowerCommand::SetLockedHint(confirmed));
                hook_manager.fire(if confirmed {
                    kaze_hooks::HookKind::SessionLocked
                } else {
                    kaze_hooks::HookKind::SessionUnlocked
                });
                if let Some((core, shell, _)) = aux_wayland.as_mut() {
                    let mut services = backends.borrow_mut();
                    services.aux_wayland_idle = true;
                    let mut notifier = AuxIdleNotifier {
                        core,
                        shell,
                        tags: &mut idle_tags,
                        reverse: &mut idle_rev,
                        next_tag: &mut next_idle_tag,
                    };
                    services.idle.set_locked(confirmed, &mut notifier);
                }
                lock_auth.bump_generation();
                if confirmed && state.settings.config.lockscreen.fingerprint {
                    lock_auth.start_fingerprint(preparing_for_sleep);
                }
            }
            if confirmed {
                state.resolve_lock_requests("ok\n");
            } else if !state.locked || state.lock_reply_deadline.is_some_and(|at| at <= loop_now) {
                state.resolve_lock_requests("error: lock was not confirmed\n");
            }
            if !state.locked {
                pending_sleep_cycle = None;
                state.pending_suspend_after_lock = false;
                state.pending_suspend_action = None;
            }
            if pending_sleep_cycle.is_none() && !state.pending_suspend_after_lock {
                sleep_deadline = None;
            } else if phase.sleep_ready(
                presenter.lock_ready_for_sleep(),
                &mut sleep_deadline,
                loop_now,
            ) {
                sleep_deadline = None;
                if let Some(id) = pending_sleep_cycle.take() {
                    power_services.send_command(LivePowerCommand::AckSleepPrepared(id));
                }
                if std::mem::take(&mut state.pending_suspend_after_lock) {
                    let suspend = state.pending_suspend_action.take().map_or_else(
                        || (state.session_runner)(SessionAction::Suspend),
                        |action| (state.session_executor)(action),
                    );
                    if suspend.is_err()
                        && !preparing_for_sleep
                        && state.settings.config.lockscreen.fingerprint
                    {
                        lock_auth.start_fingerprint(false);
                    }
                }
            }
        }
        ipc.flush_deferred();
        let mut poll_fds = vec![
            readable(presenter.wayland_fd()),
            readable(signals.read.as_raw_fd()),
        ];
        let deferred_start = deferred_calls.add_poll_fds(&mut poll_fds);
        let mut ipc_pfds = Vec::new();
        ipc.append_poll_fds(&mut ipc_pfds);
        let ipc_start = poll_fds.len();
        let ipc_count = ipc_pfds.len();
        for pfd in &ipc_pfds {
            poll_fds.push(libc::pollfd {
                fd: pfd.fd,
                events: pfd.events,
                revents: 0,
            });
        }
        let ipc_timeout = ipc.poll_timeout_ms();
        let live_idx = live_backends.wakeup_fd().map(|fd| {
            let index = poll_fds.len();
            poll_fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            index
        });
        let comp_start = poll_fds.len();
        poll_fds.extend(compositor.poll_sources());
        let comp_range = comp_start..poll_fds.len();
        let power_idx = power_services.wakeup_fd().map(|fd| {
            let index = poll_fds.len();
            poll_fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            index
        });
        let media_idx = media_net.wakeup_fd().map(|fd| {
            let index = poll_fds.len();
            poll_fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            index
        });
        let dmenu_start = poll_fds.len();
        let (dmenu_count, dmenu_timeout) = live_features.append_dmenu_poll_fds(&mut poll_fds);
        let net_start = poll_fds.len();
        let (cal_net_count, http_net_count, net_timeout) =
            live_features.append_network_poll_fds(&mut poll_fds);
        let config_watch_fd = backends.borrow().config.watch_fd();
        let config_idx = config_watch_fd.map(|fd| {
            let index = poll_fds.len();
            poll_fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            index
        });
        if let Ok(mut state) = gui.lock() {
            state.sync_spectrum(&mut live_backends);
            live_backends.dispatch_notification_sound(&state.settings.config.audio, &live_runtime);
        }
        let pw_plan = live_backends.prepare_pipewire(loop_now);
        let pw_start = poll_fds.len();
        let pw_count = pw_plan.fds.len();
        for pfd in &pw_plan.fds {
            poll_fds.push(libc::pollfd {
                fd: pfd.fd,
                events: pfd.events as i16,
                revents: 0,
            });
        }
        let img_idx = img_pipe.as_ref().map(|(img_r, _)| {
            let index = poll_fds.len();
            poll_fds.push(libc::pollfd {
                fd: std::os::fd::AsRawFd::as_raw_fd(img_r),
                events: libc::POLLIN,
                revents: 0,
            });
            index
        });
        let lock_auth_idx = lock_auth.wakeup_fd().map(|fd| {
            let index = poll_fds.len();
            poll_fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            index
        });
        let storage_key_idx = backends.borrow().storage_key_poll_fd().map(|fd| {
            let index = poll_fds.len();
            poll_fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
            index
        });
        if let Some((_, shell, _)) = &aux_wayland {
            compositor.flush_wayland(&shell.state.workspaces);
        }
        let mut aux_wayland_broken = false;
        let (aux_wl_idx, clip_start, clip_count, clip_deadline) =
            if let Some((core, shell, _)) = aux_wayland.as_mut() {
                if core.flush_nonblocking().is_err() {
                    aux_wayland_broken = true;
                    (None, 0, 0, None)
                } else {
                    let wl_idx = core.poll_fd().map(|fd| {
                        let index = poll_fds.len();
                        let mut pfd = readable(fd);
                        if core.needs_flush() {
                            pfd.events |= libc::POLLOUT;
                        }
                        poll_fds.push(pfd);
                        index
                    });
                    let before = poll_fds.len();
                    let start = shell.append_clipboard_fds(&mut poll_fds);
                    let count = poll_fds.len().saturating_sub(before);
                    (wl_idx, start, count, shell.clipboard_deadline())
                }
            } else {
                (None, 0, 0, None)
            };
        if aux_wayland_broken {
            eprintln!("kaze-shell: auxiliary Wayland connection closed; disabling aux protocols");
            aux_wayland = None;
            idle_tags.clear();
            idle_rev.clear();
            if let Ok(mut state) = gui.lock() {
                state.owned_clipboard_selection = None;
                state.sync_clipboard_storage_status(None);
            }
            if let Ok(mut services) = backends.try_borrow_mut() {
                services.aux_wayland_idle = false;
            }
        }
        let thumb_start = poll_fds.len();
        if let Some(ref thumb) = clipboard_thumbnailer {
            for bfd in thumb.pending_fds() {
                poll_fds.push(libc::pollfd {
                    fd: bfd.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                });
            }
        }
        let thumb_count = poll_fds.len().saturating_sub(thumb_start);
        let mut need_monitor = false;
        let mut animating = false;
        let mut frame_interval = None;
        let mut timeout_ms = ms_until_next_minute();
        if backends.borrow().notification_history_changed() {
            notification_save_at.get_or_insert(loop_now + Duration::from_millis(150));
        }
        if let Some(at) = notification_save_at {
            timeout_ms = timeout_ms.min(at.saturating_duration_since(loop_now).as_millis() as i32);
        }
        if let Some(deadline) = compositor.deadline() {
            timeout_ms = timeout_ms.min(
                deadline
                    .saturating_duration_since(loop_now)
                    .as_millis()
                    .min(i32::MAX as u128) as i32,
            );
        }
        if let Some(deadline) = backends.borrow().notification_retention_deadline() {
            let remaining = deadline.saturating_sub(notification_wall_ms());
            timeout_ms = timeout_ms.min(remaining.clamp(0, i64::from(i32::MAX)) as i32);
        }
        let has_osd_surface = has_active_osd_surface(&active_ids);
        if let Ok(mut state) = gui.lock() {
            for deadline in [state.lock_reply_deadline, sleep_deadline]
                .into_iter()
                .flatten()
            {
                timeout_ms = timeout_ms.min(
                    deadline
                        .saturating_duration_since(loop_now)
                        .as_nanos()
                        .div_ceil(1_000_000) as i32,
                );
            }
            state.expire_notifications(loop_now);
            state.sync_toast_deadlines(&mut backends.borrow_mut(), loop_now);
            if let Some(deadline) = backends.borrow().notifications.next_expiry() {
                let rem = deadline.saturating_duration_since(loop_now).as_millis();
                timeout_ms = timeout_ms.min(rem.min(i32::MAX as u128) as i32);
            }
            need_monitor = state.needs_system_monitor();

            if state.bar_media_progress_active()
                || (state.panel_manager.active() == Some(&PanelId::ControlCenter)
                    && state.control_center.active_tab == ControlCenterTab::Media
                    && state.media_playing)
                || state.bluetooth_scanning
                || state.network_scanning
            {
                timeout_ms = timeout_ms.min(1000);
            }
            animating = state.motion.prepare_animation_frame();
            if !state.pending_clipboard_ops.is_empty()
                || state.pending_config_reload
                || state.pending_theme_templates.is_some()
                || state.storage_action.is_some()
                || !state.pending_notification_ops.is_empty()
                || state.has_pending_live_backends()
                || state.pending_eyedropper_capture
                || state.pending_region_capture
                || state.pending_annotation_capture
                || state.pending_region_post_capture.is_some()
                || state.pending_screenshot.is_some()
            {
                timeout_ms = 0;
            }
            if let Some(deadline) = state.screen_capture.next_deadline() {
                let clamped = if deadline <= loop_now {
                    0
                } else {
                    deadline
                        .saturating_duration_since(loop_now)
                        .as_nanos()
                        .div_ceil(1_000_000)
                        .min(i32::MAX as u128) as i32
                };
                timeout_ms = timeout_ms.min(clamped);
            }
            let osd_visible = !state.locked
                && !session_lock_active
                && (has_osd_surface || state.osd_absorbed_active);
            let osd_animating = state.motion.has_osd_animations() && !state.osd_absorbed_active;
            if let Some(osd_ms) =
                osd_poll_timeout_ms(&state.osd, osd_visible, osd_animating, loop_now)
            {
                timeout_ms = timeout_ms.min(osd_ms);
            }
            if let Some(timer_ms) = state.focus_timer_next_tick_ms(loop_now) {
                timeout_ms = timeout_ms.min(timer_ms);
            }
            if let Some(rec_ms) = state.recording_next_tick_ms(loop_now) {
                timeout_ms = timeout_ms.min(rec_ms);
            }
            if let Some((_, deadline)) = state.hot_corner_armed {
                let rem = deadline.saturating_duration_since(loop_now).as_millis();
                let clamped = rem.max(1).min(i32::MAX as u128) as i32;
                timeout_ms = timeout_ms.min(clamped);
            }
            if state.tooltip_shown.is_none() {
                if let Some((_, _, deadline)) = state.tooltip_candidate {
                    let rem = deadline.saturating_duration_since(loop_now).as_millis();
                    let clamped = rem.max(1).min(i32::MAX as u128) as i32;
                    timeout_ms = timeout_ms.min(clamped);
                }
            }
            if let Some(deadline) = state.tooltip_hide_deadline {
                let rem = deadline.saturating_duration_since(loop_now).as_millis();
                let clamped = rem.max(1).min(i32::MAX as u128) as i32;
                timeout_ms = timeout_ms.min(clamped);
            }
            if let Some(deadline) = state.wallpaper_next_slide_at {
                let rem = deadline.saturating_duration_since(loop_now).as_millis();
                let clamped = rem.max(1).min(i32::MAX as u128) as i32;
                timeout_ms = timeout_ms.min(clamped);
            }
            if let Some((_, deadline, _)) = state.session_countdown {
                let rem = deadline.saturating_duration_since(loop_now).as_millis();
                let clamped = rem.clamp(1, 100) as i32;
                timeout_ms = timeout_ms.min(clamped);
            }
            if let Some((_, deadline)) = state.panel_keyboard_relax_at {
                let rem = deadline.saturating_duration_since(loop_now).as_millis();
                let clamped = rem.max(1).min(i32::MAX as u128) as i32;
                timeout_ms = timeout_ms.min(clamped);
            }
            if let Some(ref drag) = state.dock_drag_press {
                if drag.active.is_none() {
                    let rem = drag
                        .hold_deadline
                        .saturating_duration_since(loop_now)
                        .as_millis();
                    let clamped = rem.max(1).min(i32::MAX as u128) as i32;
                    timeout_ms = timeout_ms.min(clamped);
                }
            }
            let now_ms = state.motion_elapsed_ms();
            for ctrl in state
                .bar_auto_hide_by_output
                .values()
                .chain(state.dock_auto_hide_by_output.values())
            {
                if let Some(deadline_ms) = ctrl.next_deadline_ms() {
                    let rem = deadline_ms.saturating_sub(now_ms).max(1);
                    timeout_ms = timeout_ms.min(rem.min(i32::MAX as u64) as i32);
                }
            }
            if state.bar_wants_second_ticks() {
                timeout_ms = timeout_ms.min(ms_until_next_second());
            }
            if state.bar_has_active_marquee()
                || state.has_bar_auto_hide_slide_animating()
                || state.has_dock_auto_hide_slide_animating()
            {
                frame_interval = Some(Duration::from_millis(16));
            }
            for item in &state.notifications.items {
                if state.managed_notifications.contains(&item.id)
                    || state.is_toast_interaction_paused(item.id)
                    || state.toast_paused_remaining.contains_key(&item.id)
                {
                    continue;
                }
                if let Some(deadline) = item.expiry_time {
                    if deadline > loop_now {
                        let rem = deadline.saturating_duration_since(loop_now).as_millis();
                        let clamped = rem.max(1).min(i32::MAX as u128) as i32;
                        timeout_ms = timeout_ms.min(clamped);
                    }
                }
            }
        }
        monitor.set_active(need_monitor);
        if need_monitor {
            if let Some(deadline) = monitor.deadline(loop_now) {
                let rem = deadline.saturating_duration_since(loop_now).as_millis();
                let clamped = rem.min(i32::MAX as u128) as i32;
                timeout_ms = timeout_ms.min(clamped);
            }
        }
        if let Some(repeat_dur) = presenter.next_repeat_timeout() {
            let ms = repeat_dur.as_millis().max(1).min(i32::MAX as u128) as i32;
            timeout_ms = timeout_ms.min(ms);
        }
        if animating {
            if !presenter.has_pending_frames() {
                presenter.request_frame();
            }
            frame_interval.get_or_insert(Duration::from_millis(50));
        } else if presenter.has_pending_frame_for("kaze-panel") {
            let region_dirty = gui.lock().is_ok_and(|state| {
                state.region_overlay.is_some() && (state.dirty || !state.dirty_surfaces.is_empty())
            });
            if region_dirty {
                timeout_ms = timeout_ms.min(33);
            }
        }
        for source_timeout in [
            ipc_timeout,
            dmenu_timeout,
            net_timeout,
            deferred_calls.poll_timeout_ms(),
        ] {
            if source_timeout >= 0 {
                timeout_ms = timeout_ms.min(source_timeout);
            }
        }
        let pw_timeout = pw_plan.timeout_ms(loop_now);
        if pw_timeout >= 0 {
            timeout_ms = timeout_ms.min(pw_timeout);
        }
        if let Some(deadline) = clip_deadline {
            let ms = deadline
                .saturating_duration_since(loop_now)
                .as_millis()
                .max(1)
                .min(i32::MAX as u128) as i32;
            timeout_ms = timeout_ms.min(ms);
        }
        if let Some(deadline) = backends.borrow().config.next_deadline() {
            let ms = deadline
                .saturating_duration_since(loop_now)
                .as_millis()
                .min(i32::MAX as u128) as i32;
            timeout_ms = timeout_ms.min(ms);
        }
        if let Some(deadline) = backends.borrow().idle.deadline() {
            let ms = deadline
                .saturating_duration_since(loop_now)
                .as_millis()
                .max(1)
                .min(i32::MAX as u128) as i32;
            timeout_ms = timeout_ms.min(ms);
        }
        if let Some(deadline) = next_gamma_check {
            let ms = deadline
                .saturating_duration_since(loop_now)
                .as_millis()
                .max(1)
                .min(i32::MAX as u128) as i32;
            timeout_ms = timeout_ms.min(ms);
        }
        if let Some(ms) = frame_fallback.timeout_ms(Instant::now(), frame_interval) {
            timeout_ms = timeout_ms.min(ms);
        }
        if presenter.dispatch_pending()? > 0 {
            timeout_ms = 0;
        }
        poll_fds[0].events = presenter.poll_events();
        let ready = unsafe {
            libc::poll(
                poll_fds.as_mut_ptr(),
                poll_fds.len() as libc::nfds_t,
                timeout_ms,
            )
        };
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err.to_string());
        }
        if poll_fds[1].revents & libc::POLLIN != 0 {
            drain_wakeup_pipe(signals.read.as_raw_fd());
        }
        if SIGNAL_STOP.load(Ordering::Acquire) {
            break;
        }
        deferred_calls.dispatch(&poll_fds, deferred_start);
        let revents = poll_fds[0].revents;
        if revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
            return Err("primary Wayland display socket error".to_owned());
        }
        if revents & libc::POLLOUT != 0 {
            presenter.flush()?;
        }
        if revents & (libc::POLLIN | libc::POLLHUP) != 0 {
            presenter.read_and_dispatch()?;
            if let Ok(mut state) = gui.lock() {
                state.render_telemetry = presenter.render_telemetry();
            }
            if presenter.take_focus_grab_cleared() {
                if let Ok(mut state) = gui.lock() {
                    let suppress_stale_clear = state
                        .focus_grab_transition_grace_until
                        .take()
                        .is_some_and(|until| Instant::now() < until);
                    let close_panel = !suppress_stale_clear
                        && state
                            .panel_manager
                            .active()
                            .is_some_and(panel_uses_focus_grab);
                    if close_panel {
                        state.close_panel_and_sync();
                        state.dirty = true;
                    }
                    if state.active_tray_menu.is_some() {
                        state.close_tray_menu();
                    }
                    state.flush_live_backends(
                        &mut live_backends,
                        &mut live_features,
                        &media_net,
                        &power_services,
                    );
                }
            }
            if presenter.outputs_changed() {
                wallpaper_key = None;
                let rects: Vec<(String, OutputRect)> = presenter
                    .outputs()
                    .into_iter()
                    .filter(|o| !o.name.is_empty() && o.width > 0 && o.height > 0)
                    .map(|o| {
                        (
                            o.name,
                            OutputRect {
                                x: o.x,
                                y: o.y,
                                width: o.width,
                                height: o.height,
                            },
                        )
                    })
                    .collect();
                if let Some((_, first)) = rects.first() {
                    monitor_w = first.width.max(1);
                    monitor_h = first.height.max(1);
                }
                if let Ok(mut state) = gui.lock() {
                    state.all_output_rects = rects;
                    state.sync_plugin_widgets(&live_features);
                    state.monitor_w = monitor_w;
                    state.monitor_h = monitor_h;
                    state.pending_monitor_refresh = true;
                    state.motion.set_scale(presenter.primary_scale());
                    state.mark_all_dirty();
                }
            }
            if presenter.take_wallpaper_redraw_needed() {
                if let Ok(mut state) = gui.lock() {
                    state.wallpaper_pending = true;
                    state.mark_dirty("kaze-wallpaper");
                    for (name, _) in state.all_output_rects.clone() {
                        state.mark_dirty(&format!("kaze-wallpaper:{name}"));
                    }
                }
            }
            let dismissed_popups = presenter.drain_dismissed_popups();
            if !dismissed_popups.is_empty() {
                if let Ok(mut state) = gui.lock() {
                    for pid in dismissed_popups {
                        if pid == "kaze-tray-menu" || pid.starts_with("kaze-tray-submenu-") {
                            state.close_tray_menu();
                        }
                    }
                }
            }
            let closed_toplevels = presenter.drain_closed_toplevels();
            if !closed_toplevels.is_empty() {
                if let Ok(mut state) = gui.lock() {
                    for closed_id in closed_toplevels {
                        if closed_id == "kaze-panel" {
                            state.close_panel_and_sync();
                            state.settings_window_size = None;
                            state.dirty = true;
                        }
                    }
                }
            }
            if let Some(configured_size) = presenter.surface_configured_size("kaze-panel") {
                if let Ok(mut state) = gui.lock() {
                    let is_settings = matches!(
                        state.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "settings"
                    );
                    if is_settings && state.settings_window_size != Some(configured_size) {
                        state.settings_window_size = Some(configured_size);
                        state.dirty = true;
                    }
                }
            }
            let _ = presenter.poll_key_repeat();
            let events = presenter.drain_input_events_with_origin();
            let input_serial = presenter.last_input_serial();
            let mods = presenter.modifiers();
            let mod_bits = (u32::from(mods.control) << 1)
                | (u32::from(mods.alt) << 2)
                | (u32::from(mods.super_key) << 3);
            let dropped_mods = prev_mod_bits & !mod_bits;
            prev_mod_bits = mod_bits;
            let kb_layout = presenter.keyboard_layout().to_owned();
            let focus_surface = presenter.pointer_focus_surface().map(str::to_owned);
            let kbd_focus_surface = presenter.keyboard_focus_surface().map(str::to_owned);
            let mut desired_cursor = None;
            let mut switcher_focus_after_reconcile = false;
            if let Ok(mut state) = gui.lock() {
                state.current_modifiers = mods;
                if input_serial.is_some() {
                    state.last_input_serial = input_serial;
                }
                if state.panel_manager.active() == Some(&PanelId::Switcher)
                    && kbd_focus_surface.as_deref() == Some("kaze-panel")
                {
                    if mod_bits != 0 {
                        state.switcher_shortcut.capture(mod_bits);
                    }
                    let fast_tap_released =
                        state.switcher_shortcut.complete_release_check(mod_bits);
                    let matching_drop = dropped_mods != 0
                        && (state.switcher_shortcut.modifiers() & dropped_mods != 0
                            || (state.switcher_shortcut.modifiers() == 0
                                && state.switcher_shortcut.has_pending_focus_check()));
                    if fast_tap_released || matching_drop {
                        if let Some((win_id, _)) =
                            state.switcher.windows.get(state.switcher.selected).cloned()
                        {
                            state.pending_focus_window = Some(win_id);
                        }
                        state.close_panel_and_sync();
                        state.switcher_shortcut.reset();
                        state.mark_panel_dirty();
                        switcher_focus_after_reconcile = true;
                    }
                }
                if let Some((caps_lock, num_lock, scroll_lock)) = presenter.lock_keys() {
                    if lock_keys_service.update_wayland(
                        kaze_system::lock_keys_service::LockKeysState {
                            caps_lock,
                            num_lock,
                            scroll_lock,
                        },
                    ) {
                        state.apply_lock_keys_state(lock_keys_service.state());
                    }
                }
                let lock_keys_available = lock_keys_service.has_cached_sysfs_leds()
                    || presenter.keyboard_layout_count() > 0;
                if state.lock_keys_available != lock_keys_available {
                    state.lock_keys_available = lock_keys_available;
                    state.mark_bar_dirty();
                }
                if compositor.active_layout().is_none()
                    && !kb_layout.is_empty()
                    && (state.keyboard_layout != kb_layout
                        || state.layout_count != presenter.keyboard_layout_count())
                {
                    let show_layout = state.layout_initialized
                        && state.keyboard_layout != kb_layout
                        && !state.input_method.available();
                    state.layout_initialized = true;
                    state.keyboard_layout = kb_layout;
                    state.layout_count = presenter.keyboard_layout_count();
                    if show_layout {
                        state.show_osd(OsdKind::KeyboardLayout, 1.0, false);
                    }
                    state.mark_bar_dirty();
                    if state.locked {
                        state.mark_lock_dirty();
                    }
                }
                let mut start_move = false;
                if !events.is_empty() {
                    let was_switcher = state.panel_manager.active() == Some(&PanelId::Switcher);
                    let events =
                        if state.region_overlay.is_some() || state.eyedropper_overlay.is_some() {
                            coalesce_pointer_moves(events)
                        } else {
                            events
                        };
                    for (surface_id, event, meta) in events {
                        let handled = state.handle_input_with_origin(&surface_id, event, meta);
                        if handled && surface_id == "kaze-panel" {
                            state.mark_panel_dirty();
                        } else if handled
                            && (surface_id == "kaze-lockscreen"
                                || surface_id.starts_with("kaze-lockscreen:"))
                        {
                            state.mark_lock_dirty();
                        } else if handled && surface_id == "kaze-pin" {
                            state.mark_dirty("kaze-pin");
                        }
                    }
                    state.apply_pending_pin_drag(monitor_w, monitor_h);
                    if state.pending_toplevel_move {
                        state.pending_toplevel_move = false;
                        start_move = true;
                    }
                    if let Some(pw) = state.pending_lock_password.take() {
                        lock_auth.start_pam(pw.into_inner());
                    }
                    state.flush_live_backends(
                        &mut live_backends,
                        &mut live_features,
                        &media_net,
                        &power_services,
                    );
                    if was_switcher
                        && state.panel_manager.active() != Some(&PanelId::Switcher)
                        && state.pending_focus_window.is_some()
                    {
                        switcher_focus_after_reconcile = true;
                    } else {
                        state.flush_compositor(&mut compositor);
                    }
                    if let Ok(mut services) = backends.try_borrow_mut() {
                        state.flush_backend_services(
                            &mut services,
                            Some(&mut dbus_to_mgr),
                            Some(&live_backends),
                        );
                    }
                    if state.request_shutdown {
                        shutdown.store(true, Ordering::Release);
                    }
                }
                desired_cursor = Some(state.desired_cursor_shape(focus_surface.as_deref()));
                drop(state);
                if switcher_focus_after_reconcile {
                    let _ = reconcile_surfaces(
                        &mut presenter,
                        &gui,
                        &mut active_ids,
                        &mut active_popups,
                        &mut cached_specs,
                        &mut wallpaper_key,
                        monitor_w,
                        monitor_h,
                    );
                    if let Ok(mut state) = gui.lock() {
                        state.flush_compositor(&mut compositor);
                    }
                }
                if start_move {
                    presenter.start_toplevel_move("kaze-panel");
                }
            }
            if let Some(shape) = desired_cursor {
                presenter.set_cursor_shape(shape);
            }
        } else if presenter.poll_key_repeat() {
            let repeated = presenter.drain_input_events_with_origin();
            if !repeated.is_empty() {
                if let Ok(mut state) = gui.lock() {
                    for (surface_id, event, meta) in repeated {
                        let handled = state.handle_input_with_origin(&surface_id, event, meta);
                        if handled && surface_id == "kaze-panel" {
                            state.mark_panel_dirty();
                        } else if handled
                            && (surface_id == "kaze-lockscreen"
                                || surface_id.starts_with("kaze-lockscreen:"))
                        {
                            state.mark_lock_dirty();
                        } else if handled && surface_id == "kaze-pin" {
                            state.mark_dirty("kaze-pin");
                        }
                    }
                    state.apply_pending_pin_drag(monitor_w, monitor_h);
                    state.flush_live_backends(
                        &mut live_backends,
                        &mut live_features,
                        &media_net,
                        &power_services,
                    );
                    state.flush_compositor(&mut compositor);
                    if state
                        .pending_notif_actions
                        .iter()
                        .any(|(_, _, _, tok)| tok.is_empty())
                    {
                        if let Some((core, _, _)) = aux_wayland.as_mut() {
                            if core.has_xdg_activation() {
                                let req = core.request_activation_token(None);
                                if !req.is_empty() {
                                    let _ = core.roundtrip();
                                    if let Some(tok) = core
                                        .take_activation_tokens()
                                        .find_map(|(r, t)| (r == req).then_some(t))
                                    {
                                        for (_, _, _, dst) in &mut state.pending_notif_actions {
                                            if dst.is_empty() {
                                                *dst = tok.clone();
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Ok(mut services) = backends.try_borrow_mut() {
                        state.flush_backend_services(
                            &mut services,
                            Some(&mut dbus_to_mgr),
                            Some(&live_backends),
                        );
                    }
                    if state.request_shutdown {
                        shutdown.store(true, Ordering::Release);
                    }
                }
            }
        }
        if thumb_count > 0 {
            if let Some(ref mut thumb) = clipboard_thumbnailer {
                let ready = poll_fds
                    .get(thumb_start..thumb_start + thumb_count)
                    .is_some_and(|s| s.iter().any(|p| p.revents != 0));
                if ready && thumb.dispatch_ready() {
                    if let Ok(mut state) = gui.lock() {
                        state.mark_panel_dirty();
                    }
                }
            }
        }
        let mut aux_wayland_drop = false;
        if let Some((core, shell, last_clip_serial)) = aux_wayland.as_mut() {
            let mut wl_dispatched = false;
            if let Some(revents) = aux_wl_idx
                .map(|index| poll_fds[index].revents)
                .filter(|&revents| revents != 0)
            {
                let read_ready = revents & (libc::POLLIN | libc::POLLHUP) != 0;
                if revents & (libc::POLLERR | libc::POLLNVAL) != 0
                    || (revents & libc::POLLOUT != 0 && core.flush_nonblocking().is_err())
                    || (read_ready
                        && (core.read_events_nonblocking().is_err()
                            || core.dispatch_pending().is_err()))
                {
                    aux_wayland_drop = true;
                } else if read_ready {
                    shell.synchronize(core);
                    if shell.dispatch_pending().is_err()
                        || ((revents & libc::POLLHUP) != 0
                            && core.read_events_nonblocking().is_err())
                    {
                        aux_wayland_drop = true;
                    } else {
                        wl_dispatched = true;
                    }
                }
            }
            if !aux_wayland_drop {
                if (wl_dispatched || !shell.state.workspaces.events.is_empty())
                    && compositor.sync_wayland(&mut shell.state)
                {
                    if let Ok(mut state) = gui.lock() {
                        state.sync_from_compositor(&compositor);
                    }
                }
                let clip_ready = clip_count > 0
                    && poll_fds
                        .get(clip_start..clip_start + clip_count)
                        .is_some_and(|slice| slice.iter().any(|pfd| pfd.revents != 0));
                let clip_due = clip_deadline.is_some_and(|d| Instant::now() >= d);
                if wl_dispatched || clip_ready || clip_due {
                    let _ = shell.dispatch_clipboard(&poll_fds, clip_start, Instant::now());
                }
                if shell.state.clipboard.has_pending_orphan_adopt() {
                    let qh = shell.queue_handle();
                    let globals = &shell.state.clipboard_globals;
                    let _ = shell.state.clipboard.adopt_orphan(globals, &qh);
                }
                let clip_ops = gui
                    .lock()
                    .map(|mut state| {
                        state.take_clipboard_ops(shell.state.clipboard.change_serial())
                    })
                    .unwrap_or_default();
                let mut pending_auto_paste: Option<(bool, bool)> = None;
                if !clip_ops.is_empty() {
                    let qh = shell.queue_handle();
                    let globals = &shell.state.clipboard_globals;
                    for op in clip_ops {
                        match op {
                            PendingClipboardOp::Copy(id, paste) => {
                                let entry = id.resolve(&shell.state.clipboard).and_then(|idx| {
                                    shell.state.clipboard.history().get(idx).cloned()
                                });
                                let is_image = entry
                                    .as_ref()
                                    .is_some_and(|e| e.mime_type.starts_with("image/"));
                                if copy_for_auto_paste(entry, |entry| {
                                    shell.state.clipboard.copy_entry(globals, entry, &qh)
                                }) && paste
                                {
                                    pending_auto_paste = Some((false, is_image));
                                } else {
                                    pending_auto_paste = None;
                                }
                            }
                            PendingClipboardOp::Ipc(request, reply) => {
                                use crate::application_ui::ClipboardRequest;
                                let result = if gui.lock().map_or(true, |s| s.locked) {
                                    "error: clipboard unavailable while locked\n".into()
                                } else {
                                    match request {
                                        ClipboardRequest::Copy(text) => {
                                            pending_auto_paste = None;
                                            clipboard_publication_reply(
                                                shell.state.clipboard.copy_text(globals, text, &qh),
                                            )
                                        }
                                        ClipboardRequest::Text => shell
                                            .state
                                            .clipboard
                                            .clipboard_text()
                                            .unwrap_or_default(),
                                        ClipboardRequest::Clear => {
                                            shell.state.clipboard.clear_unpinned_history();
                                            "ok\n".into()
                                        }
                                    }
                                };
                                let _ = reply.send(result);
                            }
                            PendingClipboardOp::CopyText(text) => {
                                pending_auto_paste = None;
                                let _ = shell.state.clipboard.copy_text(globals, text, &qh);
                            }
                            PendingClipboardOp::CopyLauncherText(text) => {
                                let copied = shell.state.clipboard.copy_text(globals, text, &qh);
                                pending_auto_paste = copied.then_some((true, false));
                            }
                            PendingClipboardOp::CopyImagePng(png) => {
                                pending_auto_paste = None;
                                let _ = shell.state.clipboard.copy_image_png(globals, png, &qh);
                            }
                            PendingClipboardOp::RunImageAction(id, command) => {
                                pending_auto_paste = None;
                                let entry = id.resolve(&shell.state.clipboard).and_then(|idx| {
                                    shell.state.clipboard.history().get(idx).cloned()
                                });
                                if let Some(entry) = entry {
                                    match crate::live_features::export_clipboard_image_temp(
                                        &entry.mime_type,
                                        &entry.data,
                                    ) {
                                        Ok(exported) => {
                                            let full_cmd = crate::live_features::build_clipboard_image_action_command(
                                                &command,
                                                &exported,
                                            );
                                            if !full_cmd.is_empty() {
                                                let _ = crate::live_features::spawn_detached_shell_command(&full_cmd);
                                            }
                                        }
                                        Err(err) => {
                                            eprintln!(
                                                "[kaze-shell] clipboard image action failed: {err}"
                                            );
                                        }
                                    }
                                }
                            }
                            PendingClipboardOp::TogglePin(id) => {
                                let Some(idx) = id.resolve(&shell.state.clipboard) else {
                                    continue;
                                };
                                let current = shell
                                    .state
                                    .clipboard
                                    .history()
                                    .get(idx)
                                    .is_some_and(|e| e.pinned);
                                shell.state.clipboard.set_entry_pinned(idx, !current);
                            }
                            PendingClipboardOp::Delete(id) => {
                                if let Some(idx) = id.resolve(&shell.state.clipboard) {
                                    shell.state.clipboard.remove_history_entry(idx);
                                }
                            }
                            PendingClipboardOp::ClearUnpinned => {
                                shell.state.clipboard.clear_unpinned_history();
                            }
                            PendingClipboardOp::ClearAll => {
                                shell.state.clipboard.clear_history();
                            }
                            PendingClipboardOp::SetPaused(paused) => {
                                shell.state.clipboard.set_paused(paused);
                            }
                        }
                    }
                    let _ = core.flush_nonblocking();
                    flush_clipboard_archive(&backends, &mut shell.state.clipboard);
                    shell.state.clipboard.sync_persistence();
                }
                if let Ok(mut state) = gui.lock() {
                    if state.pending_clipboard_ops.is_empty()
                        && (state.owned_clipboard_selection.is_some()
                            || shell.state.clipboard.owns_selection())
                    {
                        state.owned_clipboard_selection =
                            shell.state.clipboard.owned_clipboard_text();
                    }
                }
                if let Some((from_launcher, is_image)) = pending_auto_paste {
                    let paste_shortcut = gui.lock().ok().and_then(|mut s| {
                        s.pending_clipboard_auto_paste = false;
                        let mode = if from_launcher {
                            s.settings.config.shell.launcher.auto_paste
                        } else {
                            s.settings.config.shell.clipboard_auto_paste
                        };
                        resolve_virtual_paste_shortcut(mode, is_image)
                    });
                    if let Some(paste_shortcut) = paste_shortcut {
                        let _ = reconcile_surfaces(
                            &mut presenter,
                            &gui,
                            &mut active_ids,
                            &mut active_popups,
                            &mut cached_specs,
                            &mut wallpaper_key,
                            monitor_w,
                            monitor_h,
                        );
                        if let Some(conn) = core.live_connection() {
                            let qh = shell.queue_handle();
                            let _ = shell.state.virtual_keyboard.send_paste_shortcut(
                                paste_shortcut,
                                conn,
                                &qh,
                            );
                            let _ = core.flush_nonblocking();
                        }
                    }
                }
                let serial = shell.state.clipboard.change_serial();
                if serial != *last_clip_serial {
                    *last_clip_serial = serial;
                    idle_trim_needed = true;
                    let clipboard_open = gui
                        .lock()
                        .map(|mut state| {
                            state.sync_clipboard_from_wayland(&shell.state.clipboard);
                            shell.state.clipboard.history_retention()
                                && state.panel_manager.active() == Some(&PanelId::Clipboard)
                        })
                        .unwrap_or(false);
                    if clipboard_open {
                        if let Some(img_entry) = shell
                            .state
                            .clipboard
                            .history()
                            .iter()
                            .find(|e| e.is_image())
                        {
                            let thumb = clipboard_thumbnailer.get_or_insert_with(Default::default);
                            let id = clipboard_thumbnail_id(&img_entry.data);
                            if thumb.find(&id, 128).is_none() {
                                let _ = thumb.request(id, 128, Arc::clone(&img_entry.data));
                            }
                        }
                    }
                    flush_clipboard_archive(&backends, &mut shell.state.clipboard);
                    shell.state.clipboard.sync_persistence();
                }
                let idle_events = shell.drain_idle_events();
                if !idle_events.is_empty() {
                    if let Ok(mut services) = backends.try_borrow_mut() {
                        let now_idle = Instant::now();
                        for (tag, is_idle) in idle_events {
                            if let Some(&notif) = idle_tags.get(&tag) {
                                let mut notifier = AuxIdleNotifier {
                                    core,
                                    shell,
                                    tags: &mut idle_tags,
                                    reverse: &mut idle_rev,
                                    next_tag: &mut next_idle_tag,
                                };
                                services
                                    .idle
                                    .notification(notif, is_idle, now_idle, &mut notifier);
                            }
                        }
                    }
                }
            }
        }
        if aux_wayland_drop {
            eprintln!("kaze-shell: auxiliary Wayland connection closed; disabling aux protocols");
            aux_wayland = None;
            idle_tags.clear();
            idle_rev.clear();
            if let Ok(mut state) = gui.lock() {
                state.owned_clipboard_selection = None;
                state.sync_clipboard_storage_status(None);
            }
            if let Ok(mut services) = backends.try_borrow_mut() {
                services.aux_wayland_idle = false;
            }
        }
        if storage_key_idx.is_some_and(|index| poll_fds[index].revents != 0) {
            if let Ok(mut services) = backends.try_borrow_mut() {
                services.dispatch_storage_key_poll();
                live_features.apply_calendar_credentials();
                if let Some(provider) = services.storage_key_provider() {
                    live_features.set_storage_key_provider(provider);
                }
                let _ = services.sync_encrypted_notification_history();
                if let Ok(mut state) = gui.lock() {
                    state.sync_notifications_from_backend(&services);
                    if let Some((_, shell, last_clip_serial)) = aux_wayland.as_mut() {
                        let clipboard = &mut shell.state.clipboard;
                        clipboard.retry_persistence();
                        clipboard.sync_persistence();
                        seed_clipboard_archive(&services, clipboard);
                        *last_clip_serial = clipboard.change_serial();
                        state.sync_clipboard_from_wayland(clipboard);
                    }
                }
            }
        }
        if lock_auth_idx.is_some_and(|index| poll_fds[index].revents != 0) {
            let current_gen = lock_auth.generation();
            let auth_events = lock_auth.drain_events();
            let (unlocked_now, restart_fp) = if let Ok(mut state) = gui.lock() {
                apply_lock_auth_events(&mut state, current_gen, auth_events)
            } else {
                (false, false)
            };
            if unlocked_now {
                lock_auth.bump_generation();
                retry_storage_key_if_needed(&backends);
                let services = backends.borrow();
                live_features.request_calendar_credentials(
                    services.config.config(),
                    services.calendar_credentials(),
                );
                if let Ok(mut state) = gui.lock() {
                    state.sync_storage_status(
                        &services,
                        aux_wayland
                            .as_ref()
                            .map(|(_, shell, _)| &shell.state.clipboard),
                    );
                }
            } else if restart_fp && presenter.is_session_locked() {
                lock_auth.start_fingerprint(preparing_for_sleep);
            }
        }
        if img_idx.is_some_and(|index| poll_fds[index].revents != 0) {
            idle_trim_needed = true;
            if let Some((ref img_r, _)) = img_pipe {
                drain_wakeup_pipe(std::os::fd::AsRawFd::as_raw_fd(img_r));
            }
            if let Ok(mut state) = gui.lock() {
                let mut had_non_opt = false;
                let scanned = state
                    .wallpaper_scan_rx
                    .as_ref()
                    .and_then(|rx| rx.try_recv().ok());
                if let Some(entries) = scanned {
                    had_non_opt = true;
                    state.wallpaper_scan_rx = None;
                    state.apply_scanned_wallpapers(entries);
                }
                if let Some((wp_path, style, generated, dark)) = state
                    .wallpaper_palette_rx
                    .as_ref()
                    .and_then(|rx| rx.try_recv().ok())
                {
                    had_non_opt = true;
                    state.wallpaper_palette_rx = None;
                    if state.wallpaper_path.as_deref() == Some(wp_path.as_str()) {
                        state.style = style;
                        state.dark_mode = dark;
                        let app_dark = LiveFeatures::resolve_app_theme_dark(&state.settings.config);
                        state.trigger_theme_templates(generated, app_dark);
                        state
                            .pending_hooks
                            .push((kaze_hooks::HookKind::ColorsChanged, Vec::new()));
                        state.dirty = true;
                        if let Some((gen_pal, gen_dark)) = state.pending_theme_templates.take() {
                            live_features.sync_theme(
                                &state.settings.config,
                                state.wallpaper_path.as_deref(),
                            );
                            if let Some(pal) = gen_pal {
                                live_features.apply_theme_templates_service(
                                    &state.settings.config,
                                    &pal,
                                    gen_dark,
                                    state.wallpaper_path.as_deref(),
                                );
                            } else {
                                LiveFeatures::sync_color_scheme_async(
                                    &state.settings.config,
                                    gen_dark,
                                );
                            }
                        }
                    }
                }
                let mut had_capture_jobs = false;
                while let Ok(job) = state.capture_job_rx.try_recv() {
                    had_capture_jobs = true;
                    had_non_opt = true;
                    state.apply_background_job(job);
                }
                let opt_changed = state.drain_optimizer_events();
                if had_capture_jobs {
                    state.flush_live_backends(
                        &mut live_backends,
                        &mut live_features,
                        &media_net,
                        &power_services,
                    );
                }
                if !opt_changed || had_non_opt {
                    state.mark_panel_dirty();
                    state.mark_dock_dirty();
                    state.mark_toast_dirty();
                    state.mark_wallpaper_dirty();
                    if state.locked {
                        state.mark_lock_dirty();
                    }
                }
            }
        }
        if ipc_count > 0 {
            let mut ipc_dispatched = Vec::with_capacity(ipc_count);
            let mut ipc_ready = false;
            for offset in 0..ipc_count {
                let entry = poll_fds[ipc_start + offset];
                if entry.revents != 0 {
                    ipc_ready = true;
                }
                ipc_dispatched.push(kaze_core::core::poll_source::PollFd {
                    fd: entry.fd,
                    events: entry.events,
                    revents: entry.revents,
                });
            }
            if let Ok(mut state) = gui.lock() {
                if aux_wayland.is_none() {
                    for op in state.pending_clipboard_ops.drain(..) {
                        if let PendingClipboardOp::Ipc(_, reply) = op {
                            let _ = reply.send("error: clipboard unavailable\n".into());
                        }
                    }
                    state.owned_clipboard_selection = None;
                }
            }
            if ipc_ready || ipc_timeout == 0 {
                ipc.dispatch_poll(&ipc_dispatched);
                if let Ok(mut state) = gui.lock() {
                    state.flush_live_backends(
                        &mut live_backends,
                        &mut live_features,
                        &media_net,
                        &power_services,
                    );
                    state.flush_compositor(&mut compositor);
                    if let Ok(mut services) = backends.try_borrow_mut() {
                        state.flush_backend_services(
                            &mut services,
                            Some(&mut dbus_to_mgr),
                            Some(&live_backends),
                        );
                        state.sync_notifications_from_backend(&services);
                    }
                }
            }
        }
        if let Ok(mut state) = gui.lock() {
            if state.storage_action.is_some() {
                if let Ok(mut services) = backends.try_borrow_mut() {
                    if let Some((_, shell, last_clip_serial)) = aux_wayland.as_mut() {
                        state.apply_storage_action(&mut services, Some(&mut shell.state.clipboard));
                        *last_clip_serial = shell.state.clipboard.change_serial();
                    } else {
                        state.apply_storage_action(&mut services, None);
                    }
                    if let Some(provider) = services.storage_key_provider() {
                        live_features.set_storage_key_provider(provider);
                    }
                }
            }
            if state.has_pending_backend_work() {
                if let Ok(mut services) = backends.try_borrow_mut() {
                    state.flush_backend_services(
                        &mut services,
                        Some(&mut dbus_to_mgr),
                        Some(&live_backends),
                    );
                }
            }
        }
        ipc.flush_deferred();
        if let Some(index) = live_idx {
            if poll_fds[index].revents != 0 {
                let events = live_backends.drain_events();
                let secret_service_changed = events
                    .iter()
                    .any(|event| matches!(event, LiveBackendEvent::SecretServiceChanged));
                if events.iter().any(|event| {
                    matches!(
                        event,
                        LiveBackendEvent::NotificationAdded { .. }
                            | LiveBackendEvent::NotificationClosed(_)
                            | LiveBackendEvent::TrayMenuLoaded { .. }
                    )
                }) {
                    idle_trim_needed = true;
                }
                if let Ok(mut state) = gui.lock() {
                    if let Ok(mut services) = backends.try_borrow_mut() {
                        state.apply_live_events(events, Some(&mut services), &mut dbus_to_mgr);
                    } else {
                        state.apply_live_events(events, None, &mut dbus_to_mgr);
                    }
                }
                if secret_service_changed {
                    retry_storage_key_if_needed(&backends);
                    let services = backends.borrow();
                    live_features.request_calendar_credentials(
                        services.config.config(),
                        services.calendar_credentials(),
                    );
                    if let Ok(mut state) = gui.lock() {
                        state.sync_storage_status(
                            &services,
                            aux_wayland
                                .as_ref()
                                .map(|(_, shell, _)| &shell.state.clipboard),
                        );
                    }
                }
            }
        }
        {
            if compositor.dispatch_ready(&poll_fds[comp_range], Instant::now()) {
                let lock_keys_changed = compositor.take_lock_keys_dirty();
                if lock_keys_changed {
                    lock_keys_service.rescan_and_refresh();
                }
                if let Ok(mut state) = gui.lock() {
                    if lock_keys_changed {
                        state.apply_lock_keys_state(lock_keys_service.state());
                    }
                    state.sync_from_compositor(&compositor);
                    state.flush_compositor(&mut compositor);
                }
            }
        }
        if let Some(index) = power_idx {
            if poll_fds[index].revents != 0 {
                let events = power_services.drain_events();
                let brightness_done = power_services.drain_brightness_completions();
                let mut displays_updated = false;
                if !brightness_done.is_empty() {
                    let b_now = Instant::now();
                    let b_wall = SystemTime::now();
                    for done in brightness_done {
                        power_services.brightness.complete(done, b_now, b_wall);
                        displays_updated = true;
                    }
                    if let Some(next_job) = power_services.brightness.take_job(b_now) {
                        power_services.submit_brightness_job(next_job);
                    }
                }
                let mut sleep_cycle_to_lock: Option<u64> = None;
                let mut sleep_state_change: Option<bool> = None;
                let mut cancel_dmenu_now = false;
                if let Ok(mut state) = gui.lock() {
                    if displays_updated {
                        state.update_displays(power_services.brightness.displays());
                        state.mark_bar_dirty();
                        if state.panel_manager.active().is_some() {
                            state.mark_panel_dirty();
                        }
                    }
                    for event in events {
                        match event {
                            LivePowerEvent::PrepareForSleep {
                                cycle_id,
                                sleeping: true,
                            } => {
                                sleep_state_change = Some(true);
                                state.revoke_lock_grace();
                                if state.settings.config.lockscreen.enabled
                                    && state.settings.config.lockscreen.lock_before_suspend
                                {
                                    let had_dmenu =
                                        state.dmenu_active || state.dmenu_finished.is_some();
                                    state.begin_lock(true);
                                    if had_dmenu {
                                        state.dmenu_active = false;
                                        state.dmenu_finished = None;
                                        state.active_dmenu_source_command = None;
                                        state.last_bar_exec_command = None;
                                        state.suppress_bar_exec_dmenu_until = None;
                                        state.last_bar_exec_anchor = None;
                                        cancel_dmenu_now = true;
                                    }
                                    sleep_cycle_to_lock = Some(cycle_id);
                                } else {
                                    power_services
                                        .send_command(LivePowerCommand::AckSleepPrepared(cycle_id));
                                }
                            }
                            LivePowerEvent::PrepareForSleep {
                                sleeping: false, ..
                            } => {
                                sleep_state_change = Some(false);
                                sleep_cycle_to_lock = None;
                                pending_sleep_cycle = None;
                                state.revoke_lock_grace();
                                state.refresh_clock();
                                let cfg = state.settings.config.clone();
                                let wp = state.wallpaper_path.clone();
                                state.apply_config(cfg, wp);
                                state.pending_gamma_sync = true;
                                state
                                    .pending_media_net
                                    .push(LiveMediaNetCommand::RefreshBluetoothAfterResume);
                                state.cc_weather_refresh_requested = true;
                                state.dirty = true;
                            }
                            LivePowerEvent::BatteryChanged {
                                percent,
                                charging,
                                plugged,
                                on_battery,
                                time_remaining,
                                details,
                            } => {
                                let hook_state = kaze_hooks::battery_hook_state::UPowerState {
                                    percentage: f64::from(percent.unwrap_or(0)),
                                    state: if charging {
                                        kaze_hooks::battery_hook_state::BatteryState::Charging
                                    } else if plugged {
                                        kaze_hooks::battery_hook_state::BatteryState::FullyCharged
                                    } else {
                                        kaze_hooks::battery_hook_state::BatteryState::Discharging
                                    },
                                    is_present: percent.is_some(),
                                    on_battery: on_battery.unwrap_or(!plugged),
                                    ..Default::default()
                                };
                                for ev in state.battery_hook_state.update(&hook_state) {
                                    let pairs =
                                        ev.env.into_iter().map(|e| (e.name, e.value)).collect();
                                    state.pending_hooks.push((ev.kind, pairs));
                                }
                                if percent != state.battery_percent
                                    || charging != state.battery_charging
                                    || plugged != state.battery_plugged
                                    || time_remaining != state.battery_time_remaining
                                    || details != state.battery_details
                                {
                                    state.battery_percent = percent;
                                    state.battery_charging = charging;
                                    state.battery_plugged = plugged;
                                    state.battery_time_remaining = time_remaining;
                                    state.battery_details = details;
                                    state.mark_bar_dirty();
                                    state.mark_desktop_widgets_dirty();
                                    if state.panel_manager.active() == Some(&PanelId::ControlCenter)
                                    {
                                        state.mark_panel_dirty();
                                    }
                                }
                            }
                            LivePowerEvent::PowerProfilesList(list) => {
                                state.power_profiles = list;
                                if state.panel_manager.active() == Some(&PanelId::ControlCenter) {
                                    state.mark_panel_dirty();
                                }
                            }
                            LivePowerEvent::PowerProfilesInhibited(reason) => {
                                state.performance_inhibited = reason;
                                if state.panel_manager.active() == Some(&PanelId::ControlCenter) {
                                    state.mark_panel_dirty();
                                }
                            }
                            LivePowerEvent::BatteryExtrasChanged {
                                health_percent,
                                cycles,
                                charge_supported,
                                charge_enabled,
                                charge_percent,
                                battery_path,
                                peripherals,
                            } => {
                                state.battery_health_percent = health_percent;
                                state.battery_cycles = cycles;
                                state.charge_threshold_supported = charge_supported;
                                state.charge_threshold_enabled = charge_enabled;
                                state.charge_threshold_percent = charge_percent;
                                state.battery_sysfs_path = battery_path;
                                state.peripheral_batteries = peripherals;
                                if state.panel_manager.active() == Some(&PanelId::ControlCenter) {
                                    state.mark_panel_dirty();
                                }
                            }
                            LivePowerEvent::KeyboardBacklightChanged {
                                level,
                                max,
                                available,
                            } => {
                                let show_kbd_osd = available
                                    && max > 0
                                    && prev_kbd_backlight.is_some_and(|prev| prev != level);
                                prev_kbd_backlight = Some(level);
                                state.keyboard_backlight_level = level;
                                state.keyboard_backlight_max = max;
                                state.keyboard_backlight_available = available;
                                if show_kbd_osd {
                                    state.show_osd(
                                        OsdKind::KeyboardBacklight,
                                        (level as f32 / max as f32).clamp(0.0, 1.0),
                                        level <= 0,
                                    );
                                }
                                state.mark_bar_dirty();
                                if state.panel_manager.active() == Some(&PanelId::ControlCenter) {
                                    state.mark_panel_dirty();
                                }
                            }
                            LivePowerEvent::PowerProfileChanged(profile) => {
                                let profile_changed = prev_profile_hook
                                    .as_deref()
                                    .is_some_and(|prev| prev != profile);
                                if profile_changed {
                                    state.pending_hooks.push((
                                        kaze_hooks::HookKind::PowerProfileChanged,
                                        vec![(
                                            "KAZE_SHELL_POWER_PROFILE".to_owned(),
                                            profile.clone(),
                                        )],
                                    ));
                                }
                                prev_profile_hook = Some(profile.clone());
                                state.power_profile = profile;
                                state.control_center.power_profile =
                                    state.power_profile != "balanced";
                                if profile_changed {
                                    state.show_osd(OsdKind::PowerProfile, 1.0, false);
                                }
                                state.mark_bar_dirty();
                                if state.panel_manager.active() == Some(&PanelId::ControlCenter) {
                                    state.mark_panel_dirty();
                                }
                            }
                            LivePowerEvent::BrightnessChanged(percent) => {
                                state.passive_brightness(percent);
                                state.mark_bar_dirty();
                                state.mark_osd_dirty();
                                if state.panel_manager.active() == Some(&PanelId::ControlCenter) {
                                    state.mark_panel_dirty();
                                }
                            }
                            LivePowerEvent::CaffeineChanged(active) => {
                                state.caffeine_active = active;
                                state.control_center.caffeine = active;
                                state.mark_bar_dirty();
                                if state.panel_manager.active() == Some(&PanelId::ControlCenter) {
                                    state.mark_panel_dirty();
                                }
                            }
                            LivePowerEvent::SessionLockChanged(locked) => {
                                if locked {
                                    let had_dmenu =
                                        state.dmenu_active || state.dmenu_finished.is_some();
                                    if state.settings.config.lockscreen.enabled
                                        && state.begin_lock(false)
                                    {
                                        if had_dmenu {
                                            state.dmenu_active = false;
                                            state.dmenu_finished = None;
                                            state.active_dmenu_source_command = None;
                                            state.last_bar_exec_command = None;
                                            state.suppress_bar_exec_dmenu_until = None;
                                            state.last_bar_exec_anchor = None;
                                            cancel_dmenu_now = true;
                                        }
                                        state.close_panel_and_sync();
                                        state.cancel_polkit_if_inactive();
                                        state.dirty = true;
                                    }
                                } else if state.locked {
                                    state.locked = false;
                                    state.lock_confirmed = false;
                                    state.lockscreen.reset_for_lock();
                                    state.dirty = true;
                                }
                            }
                        }
                    }
                }
                if let Some(sleeping) = sleep_state_change {
                    preparing_for_sleep = sleeping;
                    if let Ok(mut services) = backends.try_borrow_mut() {
                        services.aux_wayland_idle = aux_wayland.is_some();
                    }
                    if let Some((core, shell, _)) = aux_wayland.as_mut() {
                        if let Ok(mut services) = backends.try_borrow_mut() {
                            let mut notifier = AuxIdleNotifier {
                                core,
                                shell,
                                tags: &mut idle_tags,
                                reverse: &mut idle_rev,
                                next_tag: &mut next_idle_tag,
                            };
                            services.idle.prepare_for_sleep(sleeping, &mut notifier);
                        }
                    }
                }
                if cancel_dmenu_now {
                    live_features.finish_dmenu(None);
                }
                if let Some(cycle_id) = sleep_cycle_to_lock {
                    pending_sleep_cycle = Some(cycle_id);
                    let _ = reconcile_surfaces(
                        &mut presenter,
                        &gui,
                        &mut active_ids,
                        &mut active_popups,
                        &mut cached_specs,
                        &mut wallpaper_key,
                        monitor_w,
                        monitor_h,
                    );
                }
            }
        }
        if let Some(index) = media_idx {
            if poll_fds[index].revents != 0 {
                let events = media_net.drain_events();
                let mut cancel_dmenu_now = false;
                if let Ok(mut state) = gui.lock() {
                    for event in events {
                        match event {
                            LiveMediaNetEvent::Snapshot(snap)
                            | LiveMediaNetEvent::BluetoothChanged(snap) => {
                                if prev_wifi_hook.is_some_and(|prev| prev != snap.wifi_enabled) {
                                    let kind = if snap.wifi_enabled {
                                        kaze_hooks::HookKind::WifiEnabled
                                    } else {
                                        kaze_hooks::HookKind::WifiDisabled
                                    };
                                    state.pending_hooks.push((kind, Vec::new()));
                                }
                                prev_wifi_hook = Some(snap.wifi_enabled);
                                if prev_bt_hook.is_some_and(|prev| prev != snap.bluetooth_powered) {
                                    let kind = if snap.bluetooth_powered {
                                        kaze_hooks::HookKind::BluetoothEnabled
                                    } else {
                                        kaze_hooks::HookKind::BluetoothDisabled
                                    };
                                    state.pending_hooks.push((kind, Vec::new()));
                                }
                                prev_bt_hook = Some(snap.bluetooth_powered);
                                state.apply_media_net_snapshot(snap);
                            }
                            LiveMediaNetEvent::NetworkSecretRequested {
                                id,
                                ssid,
                                subtitle,
                                is_enterprise,
                            } => {
                                apply_network_secret_requested(
                                    &mut state,
                                    id,
                                    ssid,
                                    subtitle,
                                    is_enterprise,
                                );
                            }
                            LiveMediaNetEvent::NetworkSecretCancelled => {
                                if state.cc_network_prompt.take().is_some() {
                                    state.mark_panel_dirty();
                                }
                            }
                            LiveMediaNetEvent::WifiConnectFailed {
                                ap_path,
                                ssid,
                                error,
                                needs_password,
                                is_enterprise,
                            } => {
                                if let Some(ref mut prompt) = state.cc_network_prompt {
                                    if prompt.title == ssid {
                                        prompt.error = error;
                                        state.mark_panel_dirty();
                                    }
                                } else if needs_password && !state.locked {
                                    let mut pw = TextInput::new("");
                                    pw.set_password(true);
                                    let mut un = TextInput::new("");
                                    if is_enterprise {
                                        un.focus(true, state.motion_elapsed_ms());
                                    } else {
                                        pw.focus(true, state.motion_elapsed_ms());
                                    }
                                    state.cc_network_prompt = Some(CcNetworkPrompt {
                                        id: String::new(),
                                        title: ssid,
                                        subtitle: if is_enterprise {
                                            "Enter enterprise Wi-Fi credentials".to_owned()
                                        } else {
                                            "Enter Wi-Fi password".to_owned()
                                        },
                                        ap_path: Some(ap_path),
                                        is_enterprise,
                                        username: un,
                                        password: pw,
                                        revealed: false,
                                        error,
                                        focus_identity: is_enterprise,
                                    });
                                    state.mark_panel_dirty();
                                }
                            }
                            LiveMediaNetEvent::BluetoothPairingRequested {
                                id,
                                device: _,
                                device_name,
                                kind,
                                pin,
                            } => {
                                apply_bluetooth_pairing_requested(
                                    &mut state,
                                    id,
                                    device_name,
                                    kind,
                                    pin,
                                );
                            }
                            LiveMediaNetEvent::BluetoothPairingCancelled => {
                                state.cc_bluetooth_pairing = None;
                                state.mark_panel_dirty();
                            }
                            LiveMediaNetEvent::PolkitRequested {
                                cookie,
                                action: _,
                                message,
                                icon,
                                identities,
                            } => {
                                if apply_polkit_requested(
                                    &mut state, cookie, message, icon, identities,
                                ) {
                                    cancel_dmenu_now = true;
                                }
                            }
                            LiveMediaNetEvent::PolkitPrompt {
                                cookie,
                                prompt,
                                echo,
                            } => {
                                if state.polkit_cookie.as_deref() == Some(cookie.as_str()) {
                                    state.polkit_authenticating = false;
                                    state.polkit.set_password("");
                                    state.polkit.echo = echo;
                                    state.polkit_challenge = if prompt.trim().is_empty() {
                                        "Response:".into()
                                    } else {
                                        prompt
                                    };
                                    state.refresh_polkit_prompt();
                                    state.mark_panel_dirty();
                                }
                            }
                            LiveMediaNetEvent::PolkitAttemptFailed { cookie, error } => {
                                if state.polkit_cookie.as_deref() == Some(cookie.as_str()) {
                                    state.polkit_authenticating = false;
                                    state.polkit.error_message = error;
                                    state.polkit.set_password("");
                                    if !state.polkit_challenge.is_empty() {
                                        state.begin_polkit_attempt();
                                    }
                                    state.mark_panel_dirty();
                                }
                            }
                            LiveMediaNetEvent::PolkitClosed { cookie, .. } => {
                                if state.polkit_cookie.as_deref() == Some(cookie.as_str()) {
                                    state.polkit_cookie = None;
                                    state.polkit_authenticating = false;
                                    state.polkit.error_message.clear();
                                    state.polkit.set_password("");
                                    let restore = state.polkit_return_panel.take();
                                    if matches!(
                                        state.panel_manager.active(),
                                        Some(PanelId::Custom(name)) if name == "polkit"
                                    ) {
                                        if let Some(prev_panel) = restore.filter(|_| !state.locked)
                                        {
                                            state.open_panel_and_sync(prev_panel);
                                        } else {
                                            state.close_panel_and_sync();
                                        }
                                    }
                                    state.mark_panel_dirty();
                                }
                            }
                        }
                    }
                }
                if cancel_dmenu_now {
                    live_features.finish_dmenu(None);
                }
            }
        }
        {
            let cal_slice = poll_fds
                .get(net_start..net_start + cal_net_count)
                .unwrap_or_default();
            let http_slice = poll_fds
                .get(net_start + cal_net_count..net_start + cal_net_count + http_net_count)
                .unwrap_or_default();
            let (cal_changed, weather_changed, reminders) =
                live_features.dispatch_network_poll(cal_slice, http_slice);
            let art_done = live_features.media_art_downloaded.take();
            let palette_ready = live_features.take_community_palette_ready();
            if cal_changed
                || weather_changed
                || !reminders.is_empty()
                || art_done.is_some()
                || palette_ready
            {
                let mut theme_apply_req = None;
                if let Ok(mut state) = gui.lock() {
                    if palette_ready {
                        let (style, generated, dark) =
                            LiveFeatures::resolve_theme_style_with_wallpaper(
                                &state.settings.config,
                                state.wallpaper_path.as_deref(),
                            );
                        apply_community_palette(&mut state, style, dark);
                        let app_dark = LiveFeatures::resolve_app_theme_dark(&state.settings.config);
                        state.trigger_theme_templates(generated, app_dark);
                        state
                            .pending_hooks
                            .push((kaze_hooks::HookKind::ColorsChanged, Vec::new()));
                        state.mark_all_dirty();
                        if let Some((gen_pal, gen_dark)) = state.pending_theme_templates.take() {
                            theme_apply_req = Some((
                                state.settings.config.clone(),
                                state.wallpaper_path.clone(),
                                gen_pal,
                                gen_dark,
                            ));
                        }
                    }
                    if cal_changed {
                        state.calendar.events = live_features.calendar_events().to_vec();
                        state.mark_bar_dirty();
                        state.mark_desktop_widgets_dirty();
                        if matches!(
                            state.panel_manager.active(),
                            Some(PanelId::ControlCenter | PanelId::Calendar)
                        ) {
                            state.mark_panel_dirty();
                        }
                    }
                    if weather_changed {
                        if let Some(snap) = live_features.weather_snapshot() {
                            let imp = live_features.weather_imperial();
                            let unit = if imp { "F" } else { "C" };
                            let wunit = if imp { "mph" } else { "km/h" };
                            let conv = |c: f64| if imp { c * 1.8 + 32.0 } else { c };
                            let conv_w = |k: f64| if imp { k * 0.621_371 } else { k };
                            state.cc_weather_location = snap.location_name.clone();
                            state.cc_weather_glyph =
                                kaze_system::weather_service::WeatherService::glyph_for_code(
                                    snap.current.weather_code,
                                    snap.current.is_day,
                                )
                                .to_owned();
                            state.cc_weather_temp =
                                format!("{:.0}{}", conv(snap.current.temperature_c), unit);
                            state.cc_weather_desc =
                                kaze_system::weather_service::WeatherService::short_description_for_code(
                                    snap.current.weather_code,
                                )
                                .to_owned();
                            state.control_center.weather_temp = state.cc_weather_temp.clone();
                            state.control_center.weather_desc = state.cc_weather_desc.clone();
                            state.cc_weather_feels_like = format!(
                                "{:.0}{}",
                                conv(
                                    snap.current
                                        .apparent_temperature_c
                                        .unwrap_or(snap.current.temperature_c)
                                ),
                                unit
                            );
                            state.cc_weather_humidity =
                                format!("{}%", snap.current.relative_humidity_percent);
                            state.cc_weather_wind =
                                format!("{:.0} {}", conv_w(snap.current.wind_speed_kmh), wunit);
                            state.cc_weather_daily = snap
                                .forecast_days
                                .iter()
                                .take(7)
                                .map(|d| {
                                    (
                                        d.date_iso.clone(),
                                        kaze_system::weather_service::WeatherService::glyph_for_code(
                                            d.weather_code,
                                            true,
                                        )
                                        .to_owned(),
                                        format!(
                                            "{:.0}/{:.0}{}",
                                            conv(d.temperature_max_c),
                                            conv(d.temperature_min_c),
                                            unit
                                        ),
                                        kaze_system::weather_service::WeatherService::short_description_for_code(
                                            d.weather_code,
                                        )
                                        .to_owned(),
                                    )
                                })
                                .collect();
                            state.cc_weather_hourly = snap
                                .forecast_hours
                                .iter()
                                .take(24)
                                .map(|h| {
                                    let lbl = h
                                        .time_iso
                                        .split('T')
                                        .nth(1)
                                        .unwrap_or(&h.time_iso)
                                        .to_owned();
                                    (
                                        lbl,
                                        kaze_system::weather_service::WeatherService::glyph_for_code(
                                            h.weather_code,
                                            h.is_day,
                                        )
                                        .to_owned(),
                                        format!("{:.0}{}", conv(h.temperature_c), unit),
                                        format!("{}%", h.precipitation_probability_percent),
                                    )
                                })
                                .collect();
                            state.mark_bar_dirty();
                            state.mark_desktop_widgets_dirty();
                            if matches!(
                                state.panel_manager.active(),
                                Some(PanelId::ControlCenter | PanelId::Calendar)
                            ) {
                                state.mark_panel_dirty();
                            }
                        }
                    }
                    if let Some((url, path)) = art_done {
                        if state.media_art_url.as_deref() == Some(url.as_str()) {
                            state.media_art_path = Some(path.to_string_lossy().into_owned());
                            state.mark_bar_dirty();
                            state.mark_desktop_widgets_dirty();
                            if state.panel_manager.active() == Some(&PanelId::ControlCenter) {
                                state.mark_panel_dirty();
                            }
                            if state.locked {
                                state.mark_lock_dirty();
                            }
                        }
                    }
                    for ev in reminders {
                        if let kaze_calendar::calendar_reminder_monitor::ReminderEvent::Show {
                            summary,
                            body,
                            ..
                        } = ev
                        {
                            let req = NotificationRequest {
                                app_name: "Calendar".to_owned(),
                                summary,
                                body,
                                icon: Some("calendar-event".to_owned()),
                                origin: Origin::Internal,
                                ..NotificationRequest::default()
                            };
                            if let Ok(mut services) = backends.try_borrow_mut() {
                                let _ = services.notifications.add_or_replace(
                                    req,
                                    Instant::now(),
                                    SystemTime::now()
                                        .duration_since(UNIX_EPOCH)
                                        .map_or(0, |d| d.as_millis() as i64),
                                );
                                state.sync_notifications_from_backend(&services);
                            }
                        }
                    }
                }
                if let Some((cfg_pal, wp_pal, gen_pal, gen_dark)) = theme_apply_req {
                    live_features.sync_theme(&cfg_pal, wp_pal.as_deref());
                    if let Some(pal) = gen_pal {
                        live_features.apply_theme_templates_service(
                            &cfg_pal,
                            &pal,
                            gen_dark,
                            wp_pal.as_deref(),
                        );
                    } else {
                        LiveFeatures::sync_color_scheme_async(&cfg_pal, gen_dark);
                    }
                }
            }
        }
        if dmenu_count > 0 {
            let dmenu_ready = poll_fds
                .get(dmenu_start..dmenu_start + dmenu_count)
                .is_some_and(|slice| slice.iter().any(|fd| fd.revents != 0));
            if dmenu_ready || dmenu_timeout == 0 {
                if let Some(prompt) = live_features.dispatch_dmenu_poll(&poll_fds, dmenu_start) {
                    let mut reject_dmenu = false;
                    if let Ok(mut state) = gui.lock() {
                        let suppressed = state
                            .suppress_bar_exec_dmenu_until
                            .take()
                            .is_some_and(|until| Instant::now() <= until);
                        if state.locked || suppressed {
                            reject_dmenu = true;
                        } else {
                            let prev_active = state.panel_manager.active().cloned();
                            let prev_anchor = (
                                state.panel_manager.context().anchor_x,
                                state.panel_manager.context().anchor_y,
                            );
                            state.dmenu_active = true;
                            state.active_dmenu_source_command = state.fresh_bar_exec_command();
                            state.launcher.prompt_title =
                                (!prompt.prompt.is_empty()).then_some(prompt.prompt);
                            state.launcher.set_results(prompt.items);
                            state.launcher.search("");
                            let mut context = PanelContext::default();
                            let anchor = state.fresh_bar_exec_anchor();
                            if let Some((ax, ay)) = anchor {
                                context.anchor_x = Some(ax);
                                context.anchor_y = Some(ay);
                            }
                            state.open_panel_with_context_and_sync(PanelId::Launcher, context);
                            state.finalize_panel_open_anchor(
                                &PanelId::Launcher,
                                prev_active.as_ref(),
                                prev_anchor,
                                anchor,
                            );
                            state.cancel_polkit_if_inactive();
                            state.dirty = true;
                        }
                    }
                    if reject_dmenu {
                        live_features.finish_dmenu(None);
                    }
                }
            }
        }
        let now = Instant::now();
        let has_osd_surface = has_active_osd_surface(&active_ids);
        if let Ok(mut state) = gui.lock() {
            if !state.osd.is_active_at(now) {
                if has_osd_surface && !state.locked && !session_lock_active {
                    state.mark_osd_dirty();
                }
                if state.osd_absorbed_active {
                    state.osd_absorbed_active = false;
                    if !state.locked && !session_lock_active {
                        state.mark_bar_dirty();
                    }
                }
            }
        }
        let mut relax_panel_focus = false;
        if let Ok(mut state) = gui.lock() {
            let expired_ui = state.expire_notifications(now);
            if !expired_ui.is_empty() {
                idle_trim_needed = true;
            }
            if let Ok(mut services) = backends.try_borrow_mut() {
                state.sync_toast_deadlines(&mut services, now);
                let count = services.notifications.all().len();
                let serial = services.notifications.history().change_serial;
                services.notifications.expire(now);
                services.prune_notification_history(notification_wall_ms());
                if count != services.notifications.all().len()
                    || serial != services.notifications.history().change_serial
                {
                    state.sync_notifications_from_backend(&services);
                    idle_trim_needed = true;
                }
                if notification_save_at.is_some_and(|deadline| now >= deadline) {
                    notification_save_at = None;
                    let _ = services.sync_encrypted_notification_history();
                    state.sync_notification_storage_status(&services);
                }
                ShellGuiState::forward_notification_events(
                    &mut services,
                    &mut dbus_to_mgr,
                    &live_backends,
                );
            }
            state.tick_tooltip(now);
            state.tick_session_countdown(now);
            state.tick_recording_activity(now);
            if let Some((timer_label, dnd_restore_off)) = state.tick_focus_timer(now) {
                let summary = if timer_label.is_empty() {
                    "Focus Timer Complete".to_owned()
                } else {
                    format!("Timer Complete: {timer_label}")
                };
                let body = "Your countdown has finished.".to_owned();
                if dnd_restore_off {
                    state.set_dnd_state(false, false);
                }
                if let Ok(mut services) = backends.try_borrow_mut() {
                    if dnd_restore_off {
                        services.notifications.set_dnd(false);
                    }
                    let wall_ms = SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    let req = NotificationRequest {
                        origin: Origin::Internal,
                        app_name: "Kaze Timer".to_owned(),
                        icon: Some("clock".to_owned()),
                        summary,
                        body,
                        urgency: kaze_notification::notification::Urgency::Normal,
                        timeout: 6000,
                        persist_in_history: true,
                        ..NotificationRequest::default()
                    };
                    let _ = services.notifications.add_or_replace(req, now, wall_ms);
                    state.sync_notifications_from_backend(&services);
                    state.mark_toast_dirty();
                }
            }
            if let Some(slide_at) = state.wallpaper_next_slide_at {
                if now >= slide_at {
                    let paused = state.should_pause_wallpaper_automation();
                    if paused {
                        let secs = state.settings.config.wallpaper.automation.interval_seconds;
                        state.wallpaper_next_slide_at =
                            if state.settings.config.wallpaper.automation.enabled && secs > 0 {
                                Some(now + Duration::from_secs(secs.max(5) as u64))
                            } else {
                                None
                            };
                    } else {
                        state.advance_wallpaper_slideshow();
                    }
                }
            }
            if let Some((ref panel_id, deadline)) = state.panel_keyboard_relax_at {
                if !state.use_focus_grab
                    || !panel_uses_focus_grab(panel_id)
                    || state.panel_manager.active() != Some(panel_id)
                {
                    state.panel_keyboard_relax_at = None;
                } else if now >= deadline {
                    state.panel_keyboard_relax_at = None;
                    state.panel_keyboard_relaxed = presenter.has_focus_grab();
                    relax_panel_focus = state.panel_keyboard_relaxed;
                }
            }
            let elapsed_ms = state.motion_elapsed_ms();
            let bar_expired: Vec<String> = state
                .bar_auto_hide_by_output
                .iter_mut()
                .filter_map(|(k, c)| c.poll_deadline(elapsed_ms).then(|| k.clone()))
                .collect();
            if !bar_expired.is_empty() {
                state.mark_bar_dirty();
            }
            let dock_expired: Vec<String> = state
                .dock_auto_hide_by_output
                .iter_mut()
                .filter_map(|(k, c)| c.poll_deadline(elapsed_ms).then(|| k.clone()))
                .collect();
            if !dock_expired.is_empty() {
                state.mark_dock_dirty();
            }
            if let Some(ref mut drag) = state.dock_drag_press {
                if drag.active.is_none() && now >= drag.hold_deadline {
                    let surf = drag.surface_id.clone();
                    let out_key = drag.output_key.clone();
                    let app_idx = drag.app_index;
                    let start_pos = drag.start_pos;
                    let mut dock = state.build_dock_for_output(Some(&out_key));
                    if dock.begin_drag(app_idx, start_pos) {
                        if let Some(ref mut d) = state.dock_drag_press {
                            d.active = dock.drag_state().cloned();
                        }
                        state.mark_dirty(&surf);
                    }
                }
            }
        }
        if relax_panel_focus
            && gui.lock().is_ok_and(|state| {
                state
                    .panel_manager
                    .active()
                    .is_some_and(|id| relaxed_keyboard_mode(id).is_some())
            })
        {
            presenter.set_layer_keyboard_mode("kaze-panel", KeyboardMode::OnDemand);
            presenter.recommit_focus_grab();
        }
        let explicit_reload = gui
            .lock()
            .map(|state| state.pending_config_reload)
            .unwrap_or(false);
        let config_watch_fired = config_idx.is_some_and(|index| poll_fds[index].revents != 0);
        let config_due = backends
            .borrow()
            .config
            .next_deadline()
            .is_some_and(|deadline| now >= deadline);
        if config_watch_fired || config_due || explicit_reload {
            if let Ok(mut services) = backends.try_borrow_mut() {
                if config_watch_fired || explicit_reload {
                    let _ = services.config.check_reload(now);
                }
                if config_due || explicit_reload {
                    if explicit_reload {
                        services.config.force_reload();
                    }
                    if config_due {
                        services.config.dispatch_deadline(now);
                    }
                    let cfg_clone = services.config.config().clone();
                    live_backends.set_notification_daemon(cfg_clone.notification.enable_daemon);
                    services.reconfigure_storage_key_provider();
                    if services.storage_key_provider().is_none() && services.needs_storage_key() {
                        let provider = services.ensure_storage_key_provider();
                        live_features.set_storage_key_provider(provider);
                    } else if let Some(provider) = services.storage_key_provider() {
                        live_features.set_storage_key_provider(provider);
                    }
                    let _ = services.sync_encrypted_notification_history();
                    let wallpaper = Some(
                        services
                            .config
                            .wallpaper()
                            .default_wallpaper_path(None)
                            .to_owned(),
                    )
                    .filter(|path| is_solid_color_spec(path) || Path::new(path).is_file());
                    live_features.sync_theme(&cfg_clone, wallpaper.as_deref());
                    live_features.reload_calendar(&cfg_clone);
                    live_features
                        .request_calendar_credentials(&cfg_clone, services.calendar_credentials());
                    live_features.reload_weather(&cfg_clone, false);
                    live_features.reload_launcher_providers(&cfg_clone);
                    let _ = live_features.reload_plugins(&cfg_clone);
                    hook_manager.reload(hooks_config_from(&cfg_clone.hooks));
                    monitor.apply_config(monitor_config_from(&cfg_clone.system.monitor));
                    services.aux_wayland_idle = aux_wayland.is_some();
                    if let Some((core, shell, last_clip_serial)) = aux_wayland.as_mut() {
                        shell
                            .state
                            .clipboard
                            .set_history_retention(cfg_clone.shell.clipboard_enabled);
                        shell.state.clipboard.set_keep_from_closed_apps(
                            cfg_clone.shell.clipboard_keep_from_closed_apps,
                        );
                        let max_entries =
                            usize::try_from(cfg_clone.shell.clipboard_history_max_entries.max(1))
                                .unwrap_or(100);
                        shell.state.clipboard.set_history_limits_split(
                            max_entries,
                            CLIPBOARD_HISTORY_MAX_BYTES,
                            CLIPBOARD_IMAGE_HISTORY_MAX_BYTES,
                        );
                        shell
                            .state
                            .clipboard
                            .set_archive_capture_enabled(cfg_clone.shell.clipboard_text_archive);
                        shell.state.clipboard.retry_persistence();
                        shell.state.clipboard.sync_persistence();
                        seed_clipboard_archive(&services, &shell.state.clipboard);
                        *last_clip_serial = shell.state.clipboard.change_serial();
                        if let Ok(mut state) = gui.lock() {
                            state.sync_clipboard_from_wayland(&shell.state.clipboard);
                        }
                        if !cfg_clone.shell.clipboard_enabled {
                            clipboard_thumbnailer = None;
                        }
                        let behaviors = idle_behaviors_from_config(&cfg_clone.idle);
                        let fade = f64::from(cfg_clone.idle.pre_action_fade_seconds);
                        let mut notifier = AuxIdleNotifier {
                            core,
                            shell,
                            tags: &mut idle_tags,
                            reverse: &mut idle_rev,
                            next_tag: &mut next_idle_tag,
                        };
                        services.idle.reload(behaviors, fade, &mut notifier);
                    }
                    if let Ok(mut state) = gui.lock() {
                        state.pending_config_reload = false;
                        state.settings_overridden_paths = services.config.overridden_paths();
                        state.settings_renameable_bars = services.config.override_only_bars();
                        state.calendar.events = live_features.calendar_events().to_vec();
                        state.sync_wallpaper_favorites(services.config.wallpaper());
                        let brightness_or_loc_changed = cfg_clone.brightness
                            != state.settings.config.brightness
                            || cfg_clone.location != state.settings.config.location;
                        let lock_dnd = state.lock_dnd_enabled();
                        state.apply_config(cfg_clone, wallpaper);
                        if brightness_or_loc_changed {
                            state.pending_monitor_refresh = true;
                        }
                        if state.lock_confirmed && lock_dnd != state.lock_dnd_enabled() {
                            state.sync_lock_dnd(true, &mut services.notifications);
                        }
                        state.sync_plugin_widgets(&live_features);
                        state.sync_notifications_from_config(&mut services);
                        state.sync_notifications_from_backend(&services);
                        state.pending_gamma_sync = true;
                        let problem_text = services.config.problem().map(|p| p.to_string());
                        if problem_text != state.last_config_problem {
                            state.last_config_problem = problem_text.clone();
                            if let Some(summary) = problem_text {
                                state.push_notification(
                                    9950,
                                    "Kaze Shell Config".to_owned(),
                                    "Configuration error (kept previous valid config)".to_owned(),
                                    summary,
                                );
                            } else {
                                state.remove_notification_from_history(9950);
                            }
                        }
                    }
                }
            }
        }
        let (
            caffeine_now,
            screensaver_now,
            gamma_requested,
            dpms_req,
            hooks_to_fire,
            blocking_session_req,
            capture_switcher,
            capture_annotate,
            capture_eyedropper,
            capture_region,
            capture_region_post,
            monitor_refresh,
            monitor_brightness_ops,
        ) = gui
            .lock()
            .map(|mut state| {
                let gamma_req = std::mem::take(&mut state.pending_gamma_sync);
                let dpms = state.pending_dpms.take();
                let hooks = std::mem::take(&mut state.pending_hooks);
                let blk_sess = state.pending_blocking_session.take();
                let sw_cap = std::mem::take(&mut state.pending_switcher_capture);
                let an_cap = std::mem::take(&mut state.pending_annotation_capture);
                let eye_cap = std::mem::take(&mut state.pending_eyedropper_capture);
                let reg_cap = std::mem::take(&mut state.pending_region_capture);
                let reg_post = state.pending_region_post_capture.take();
                let mon_ref = std::mem::take(&mut state.pending_monitor_refresh);
                let mon_ops = std::mem::take(&mut state.pending_monitor_brightness);
                (
                    state.caffeine_active,
                    state.screensaver_inhibited,
                    gamma_req,
                    dpms,
                    hooks,
                    blk_sess,
                    sw_cap,
                    an_cap,
                    eye_cap,
                    reg_cap,
                    reg_post,
                    mon_ref,
                    mon_ops,
                )
            })
            .unwrap_or((
                false,
                false,
                false,
                None,
                Vec::new(),
                None,
                false,
                false,
                false,
                false,
                None,
                false,
                Vec::new(),
            ));
        if monitor_refresh || !monitor_brightness_ops.is_empty() {
            let b_now = Instant::now();
            let b_wall = SystemTime::now();
            if monitor_refresh {
                let (b_cfg, loc_cfg) = gui
                    .lock()
                    .map(|state| {
                        (
                            brightness_config_from(&state.settings.config.brightness),
                            gamma_configs_from(&state.settings.config).1.schedule,
                        )
                    })
                    .unwrap_or_default();
                let b_outputs: Vec<BrightnessOutput> = presenter
                    .outputs()
                    .into_iter()
                    .map(|out| BrightnessOutput {
                        connector: out.name.clone(),
                        make: out.make,
                        model: out.model,
                        description: if out.description.is_empty() {
                            out.name
                        } else {
                            out.description
                        },
                        physical_size: (out.physical_width_mm, out.physical_height_mm),
                        logical_size: (out.width as i32, out.height as i32),
                        scale: out.scale.max(1),
                        ..BrightnessOutput::default()
                    })
                    .collect();
                power_services
                    .brightness
                    .reload(b_cfg, loc_cfg, b_now, b_wall);
                if let Ok(mut state) = gui.lock() {
                    state.brightness_outputs.clone_from(&b_outputs);
                }
                power_services
                    .brightness
                    .on_outputs_changed(b_outputs, b_now, b_wall);
            }
            for (disp_id, val) in monitor_brightness_ops {
                let _ = power_services
                    .brightness
                    .set_brightness(&disp_id, val, b_now, b_wall);
            }
            if let Some(job) = power_services.brightness.take_job(b_now) {
                power_services.submit_brightness_job(job);
            }
            if let Ok(mut state) = gui.lock() {
                state.update_displays(power_services.brightness.displays());
            }
        }
        for (kind, pairs) in hooks_to_fire {
            let mut env: Vec<kaze_hooks::EnvOverride> = pairs
                .into_iter()
                .map(|(name, value)| kaze_hooks::EnvOverride::new(name, value))
                .collect();
            if !env.iter().any(|item| item.name == "KAZE_HOOK_EVENT") {
                env.push(kaze_hooks::EnvOverride::new(
                    "KAZE_HOOK_EVENT",
                    kind.key().to_owned(),
                ));
            }
            hook_manager.fire_with_env(kind, &env);
        }
        if let Some((kind, sa)) = blocking_session_req {
            let _ = hook_manager.fire_blocking(kind);
            if let Ok(mut state) = gui.lock() {
                state.close_panel_and_sync();
                let _ = (state.session_executor)(sa);
            }
        }
        process_screen_captures(
            &mut presenter,
            &gui,
            &mut active_ids,
            &mut active_popups,
            &mut cached_specs,
            session_lock_active,
            aux_compositor_kind,
            monitor_w,
            monitor_h,
            capture_eyedropper,
            capture_region,
            capture_annotate,
            capture_region_post,
        )?;
        if let Ok(mut state) = gui.lock() {
            if state.has_pending_live_backends() {
                state.flush_live_backends(
                    &mut live_backends,
                    &mut live_features,
                    &media_net,
                    &power_services,
                );
            }
        }
        if capture_switcher {
            let mut aux_capture_broken = false;
            if let Some((core, shell, _)) = aux_wayland.as_mut() {
                if core.roundtrip().is_err() {
                    aux_capture_broken = true;
                } else {
                    shell.synchronize(core);
                    if core.roundtrip().is_err() || shell.dispatch_pending().is_err() {
                        aux_capture_broken = true;
                    } else {
                        let (windows, selected, ui_scale) = gui
                            .lock()
                            .map(|state| {
                                let filtered: Vec<LiveWindow> = if state.switcher.windows.is_empty()
                                {
                                    state.running_windows.clone()
                                } else {
                                    state
                                        .switcher
                                        .windows
                                        .iter()
                                        .filter_map(|(id, _)| {
                                            state
                                                .running_windows
                                                .iter()
                                                .find(|w| &w.id == id)
                                                .cloned()
                                        })
                                        .collect()
                                };
                                (
                                    filtered,
                                    state.switcher.selected,
                                    state.settings.config.accessibility.ui_scale,
                                )
                            })
                            .unwrap_or_else(|_| (Vec::new(), 0, 1.0));
                        let ordered = prioritize_switcher_capture_windows(&windows, selected);
                        let target_w = (320.0 * ui_scale.clamp(0.75, 2.5)).round() as u32;
                        let target_h = (200.0 * ui_scale.clamp(0.75, 2.5)).round() as u32;
                        let thumbs = capture_switcher_thumbnails(
                            core,
                            &shell.state,
                            &ordered,
                            (target_w.max(160), target_h.max(100)),
                        );
                        if core.flush_nonblocking().is_err() {
                            aux_capture_broken = true;
                        }
                        if !thumbs.is_empty() {
                            if let Ok(mut state) = gui.lock() {
                                if state.panel_manager.active() == Some(&PanelId::Switcher) {
                                    state.switcher_thumbnails = thumbs;
                                    state.mark_panel_dirty();
                                }
                            }
                        }
                    }
                }
            }
            if aux_capture_broken {
                eprintln!("[kaze-shell] auxiliary Wayland connection closed during switcher capture; disabling auxiliary helpers");
                aux_wayland = None;
                idle_tags.clear();
                idle_rev.clear();
                if let Ok(mut services) = backends.try_borrow_mut() {
                    services.aux_wayland_idle = false;
                }
            }
        }
        if let Ok(mut services) = backends.try_borrow_mut() {
            services.aux_wayland_idle = aux_wayland.is_some();
        }
        presenter.set_idle_inhibited(caffeine_now);
        if let Some((core, shell, _)) = aux_wayland.as_mut() {
            if let Some(power_on) = dpms_req {
                let _ = shell.set_output_power(core, power_on);
            }
            if let Ok(mut services) = backends.try_borrow_mut() {
                let effects = {
                    let mut notifier = AuxIdleNotifier {
                        core,
                        shell,
                        tags: &mut idle_tags,
                        reverse: &mut idle_rev,
                        next_tag: &mut next_idle_tag,
                    };
                    if caffeine_now != last_caffeine_idle {
                        last_caffeine_idle = caffeine_now;
                        services
                            .idle
                            .set_manual_inhibited(caffeine_now, now, &mut notifier);
                    }
                    if screensaver_now != last_screensaver_idle {
                        last_screensaver_idle = screensaver_now;
                        services.idle.set_screensaver_locks(
                            if screensaver_now { 1 } else { 0 },
                            now,
                            &mut notifier,
                        );
                    }
                    services.idle.dispatch_deadlines(now, &mut notifier);
                    services.idle.take_effects()
                };
                for effect in effects {
                    match effect {
                        kaze_idle::idle_manager::Effect::BeginGrace {
                            generation, fade, ..
                        } => {
                            if let Ok(mut state) = gui.lock() {
                                state
                                    .motion
                                    .begin_idle_grace(generation, Instant::now(), fade);
                                state.mark_dirty("kaze-idle-grace");
                            }
                        }
                        kaze_idle::idle_manager::Effect::EndGrace { generation, .. } => {
                            if let Ok(mut state) = gui.lock() {
                                if state.motion.end_idle_grace(generation) {
                                    state.mark_dirty("kaze-idle-grace");
                                }
                            }
                        }
                        kaze_idle::idle_manager::Effect::Action { action, .. } => match action {
                            kaze_idle::idle_manager::Action::Dim => {
                                if pre_dim_brightness.is_none() {
                                    if let Ok(mut state) = gui.lock() {
                                        let cur = state.brightness_percent.unwrap_or(70);
                                        pre_dim_brightness = Some(cur);
                                        let dim = min_brightness_percent(
                                            &state.settings.config.brightness,
                                        )
                                        .max(10)
                                        .min(cur);
                                        state.pending_brightness = Some(dim);
                                        state.flush_live_backends(
                                            &mut live_backends,
                                            &mut live_features,
                                            &media_net,
                                            &power_services,
                                        );
                                    }
                                }
                            }
                            kaze_idle::idle_manager::Action::Undim => {
                                if let Some(prev) = pre_dim_brightness.take() {
                                    if let Ok(mut state) = gui.lock() {
                                        state.pending_brightness = Some(prev);
                                        state.flush_live_backends(
                                            &mut live_backends,
                                            &mut live_features,
                                            &media_net,
                                            &power_services,
                                        );
                                    }
                                }
                            }
                            kaze_idle::idle_manager::Action::Lock => {
                                if let Ok(mut state) = gui.lock() {
                                    state.begin_lock(false);
                                }
                            }
                            kaze_idle::idle_manager::Action::DisplayOff => {
                                let _ = shell.set_output_power(core, false);
                            }
                            kaze_idle::idle_manager::Action::DisplayOn => {
                                let _ = shell.set_output_power(core, true);
                            }
                            kaze_idle::idle_manager::Action::Suspend => {
                                if let Ok(state) = gui.lock() {
                                    let _ = (state.session_runner)(SessionAction::Suspend);
                                }
                            }
                            kaze_idle::idle_manager::Action::LockAndSuspend => {
                                if let Ok(mut state) = gui.lock() {
                                    state.execute_session_entry("lock_and_suspend", None);
                                }
                            }
                            kaze_idle::idle_manager::Action::Command(cmd) => {
                                let _ = crate::live_features::spawn_detached_shell_command(&cmd);
                            }
                        },
                        _ => {}
                    }
                }
            }
            let gamma_due = next_gamma_check.is_some_and(|deadline| now >= deadline);
            if gamma_requested || gamma_due {
                let sys_now = SystemTime::now();
                let (cfg_snapshot, active, forced, temp_override) = gui
                    .lock()
                    .map(|state| {
                        (
                            state.settings.config.clone(),
                            state.nightlight_active,
                            state.nightlight_forced,
                            state.nightlight_temp_override,
                        )
                    })
                    .unwrap_or_default();
                let (nl_cfg, loc_cfg) = gamma_configs_from(&cfg_snapshot);
                gamma_service.set_gamma_available(shell.has_gamma_control());
                gamma_service.reload_at(nl_cfg, loc_cfg, sys_now);
                gamma_service.set_enabled_at(active, sys_now);
                gamma_service.set_force_enabled_at(forced, sys_now);
                gamma_service.set_temperature_override(temp_override.map(|k| k as i32), Some(1));
                let target_kelvin = if !active && !forced && temp_override.is_none() {
                    None
                } else {
                    let computed = gamma_service.compute_target(sys_now);
                    computed
                        .kelvin
                        .or_else(|| (active || forced).then(|| gamma_service.night_temperature()))
                };
                if target_kelvin != applied_gamma_kelvin {
                    applied_gamma_kelvin = target_kelvin;
                    let _ = shell.set_gamma_kelvin(core, target_kelvin);
                }
                if let Ok(mut state) = gui.lock() {
                    state.nightlight_kelvin = target_kelvin;
                }
                next_gamma_check = if gamma_service.transitioning() {
                    Some(now + gamma_service.transition_tick_interval())
                } else {
                    gamma_service
                        .next_schedule_delay(sys_now)
                        .map(|delay| now + delay)
                };
            }
        }
        let pw_revents: Vec<PollFd> = poll_fds
            .get(pw_start..pw_start + pw_count)
            .unwrap_or_default()
            .iter()
            .map(|pfd| PollFd {
                fd: pfd.fd,
                events: pfd.events as u16,
                revents: pfd.revents as u16,
            })
            .collect();
        if let Some(snap) = live_backends.dispatch_pipewire_snapshot(now, &pw_revents) {
            let captures = live_backends.privacy_captures();
            if let Ok(mut state) = gui.lock() {
                state.apply_audio_snapshot(snap);
                state.apply_privacy_captures(captures);
            }
        }
        if gui
            .lock()
            .map(|state| state.spectrum_listening)
            .unwrap_or(false)
        {
            let spec = live_backends.spectrum_values();
            if let Ok(mut state) = gui.lock() {
                let changed = if spec.is_empty() {
                    if !state.media_spectrum.is_empty() {
                        state.media_spectrum.clear();
                        true
                    } else {
                        false
                    }
                } else if state.media_spectrum != spec {
                    state.media_spectrum = spec;
                    true
                } else {
                    false
                };
                if changed {
                    if state.bar_has_audio_visualizer() {
                        state.mark_bar_dirty();
                    }
                    state.mark_panel_dirty();
                }
            }
        }
        let post_need_monitor = gui
            .lock()
            .map(|state| state.needs_system_monitor())
            .unwrap_or(false);
        monitor.set_active(post_need_monitor);
        if post_need_monitor
            && monitor
                .deadline(now)
                .is_some_and(|deadline| deadline <= now)
        {
            monitor.sample(now, SystemTime::now());
            if let Ok(mut state) = gui.lock() {
                apply_system_stats(&mut state, &monitor);
            }
        }
        if let Ok(mut state) = gui.lock() {
            state.refresh_clock();
        }
        let ready_frames = presenter.drain_ready_frames();
        let has_pending_frames = presenter.has_pending_frames();
        let frame_due = frame_fallback.frame_due(
            now,
            ready == 0 || !ready_frames.is_empty() || !has_pending_frames,
        );
        if let Ok(mut state) = gui.lock() {
            state.tick_hot_corners(now);
            if frame_due
                && (state.has_bar_auto_hide_slide_animating()
                    || state.has_dock_auto_hide_slide_animating())
            {
                state.tick_auto_hide_slides(now);
            }
            if frame_due && state.bar_has_active_marquee() {
                state.mark_bar_dirty();
            }
            let had_bar = state.motion.has_bar_animations();
            let had_dock = state.motion.has_dock_animations();
            let had_tooltip = state.motion.has_tooltip_animations();
            let had_tray = state.motion.has_tray_animations();
            let had_panel = state.motion.has_panel_animations();
            let had_osd = state.motion.has_osd_animations();
            let had_toast = state.motion.has_toast_animations();
            let had_wallpaper = state.motion.has_wallpaper_animations();
            let had_lock = state.motion.has_lock_animations();
            let had_idle_grace = state.motion.has_idle_grace_animations();
            if state.motion.has_active_animations() && frame_due && state.motion.tick(now) {
                if had_bar || state.motion.has_bar_animations() {
                    state.mark_bar_dirty();
                }
                if had_dock || state.motion.has_dock_animations() {
                    state.mark_dock_dirty();
                }
                if had_tooltip || state.motion.has_tooltip_animations() {
                    state.mark_tooltip_dirty();
                }
                if had_tray || state.motion.has_tray_animations() {
                    state.mark_tray_dirty();
                }
                if had_panel || state.motion.has_panel_animations() {
                    state.mark_dirty("kaze-panel");
                    state.mark_dirty("kaze-panel-closing");
                    state.mark_dirty("kaze-panel-shield");
                }
                if had_osd || state.motion.has_osd_animations() {
                    state.mark_osd_dirty();
                }
                if had_toast || state.motion.has_toast_animations() {
                    state.mark_toast_dirty();
                }
                if had_wallpaper || state.motion.has_wallpaper_animations() {
                    if had_wallpaper && !state.motion.has_wallpaper_animations() {
                        state.wallpaper_pending = true;
                    }
                    state.mark_wallpaper_dirty();
                }
                if had_lock || state.motion.has_lock_animations() {
                    state.mark_lock_dirty();
                }
                if had_idle_grace || state.motion.has_idle_grace_animations() {
                    state.mark_dirty("kaze-idle-grace");
                }
            }
        }
        let (needs_draw, defer_region_drag) = gui
            .lock()
            .map(|state| {
                let grab_ready = presenter.supports_focus_grab()
                    && !presenter.has_focus_grab()
                    && presenter.is_surface_mapped("kaze-panel")
                    && !state.locked
                    && state
                        .panel_manager
                        .active()
                        .is_some_and(panel_uses_focus_grab);
                let dirty = state.dirty
                    || state.dirty_all
                    || !state.dirty_surfaces.is_empty()
                    || grab_ready;
                let dragging = state.region_overlay.as_ref().is_some_and(|region| {
                    region.overlay.drag_mode()
                        != kaze_capture::screenshot_region_gesture::DragMode::None
                });
                let only_region_dirty = !state.dirty_all
                    && !state.dirty_surfaces.is_empty()
                    && state.dirty_surfaces.iter().all(|id| {
                        id == "kaze-panel"
                            || id == "kaze-panel-shield"
                            || id.starts_with("kaze-region-capture:")
                            || id.starts_with("kaze-eyedropper:")
                    });
                let defer = dirty
                    && dragging
                    && only_region_dirty
                    && state.panel_manager.active()
                        == Some(&PanelId::Custom("region-capture".to_owned()))
                    && state.rendered_panel == Some(PanelId::Custom("region-capture".to_owned()))
                    && presenter.has_pending_frame_for("kaze-panel")
                    && ready != 0
                    && ready_frames.is_empty();
                (dirty, defer)
            })
            .unwrap_or((false, false));
        if needs_draw && !defer_region_drag {
            let had_heavy_state = gui
                .lock()
                .map(|state| {
                    state.panel_manager.active().is_some()
                        || state.active_tray_menu.is_some()
                        || state.pin_overlay.is_some()
                        || state.pin_trim_pending
                        || state.locked
                        || state.wallpaper_pending
                        || state.last_panel_scene.is_some()
                        || !state.last_wallpaper_scenes.is_empty()
                        || !state.clipboard_tex_cache.is_empty()
                        || !state.switcher_thumbnails.is_empty()
                        || state.motion.has_panel_animations()
                        || state.motion.has_wallpaper_animations()
                        || state.motion.has_tray_animations()
                        || state.motion.has_lock_animations()
                        || state.motion.has_toast_animations()
                })
                .unwrap_or(false);
            if had_heavy_state {
                idle_trim_needed = true;
            }
            reconcile_surfaces(
                &mut presenter,
                &gui,
                &mut active_ids,
                &mut active_popups,
                &mut cached_specs,
                &mut wallpaper_key,
                monitor_w,
                monitor_h,
            )?;
            let still_animating = gui
                .lock()
                .map(|state| state.motion.has_active_animations())
                .unwrap_or(false);
            if still_animating && !presenter.has_pending_frames() {
                presenter.request_frame();
            }
        }
        if idle_trim_needed && presenter.is_idle_for_trim() {
            let should_trim = gui
                .lock()
                .map(|mut state| {
                    let idle = !state.motion.has_active_animations()
                        && !state.wallpaper_pending
                        && state.panel_manager.active().is_none()
                        && state.active_tray_menu.is_none()
                        && state.pin_overlay.is_none()
                        && state.screen_capture.next_deadline().is_none()
                        && !state.locked
                        && !state.dirty
                        && !state.dirty_all
                        && state.dirty_surfaces.is_empty();
                    if idle {
                        state.trim_idle_state();
                    }
                    idle
                })
                .unwrap_or(false);
            if should_trim {
                if let Some(ref mut thumb) = clipboard_thumbnailer {
                    thumb.clear();
                }
                if let Some((_, shell, _)) = aux_wayland.as_mut() {
                    shell.state.clipboard.trim_idle();
                }
                if let Ok(mut services) = backends.try_borrow_mut() {
                    services.notifications.trim_idle();
                }
                dbus_to_mgr.shrink_to_fit();
                presenter.trim_idle_caches();
                kaze_render::trim_image_caches();
                kaze_render::trim_exact_text_caches();
                trim_process_heap();
                idle_trim_needed = false;
            }
        }
    }

    drop(_async_wakeup_guard);
    for id in active_popups {
        presenter.remove_popup(&id);
    }
    for id in active_ids {
        presenter.remove_surface(&id);
    }
    let _ = presenter.flush();
    Ok(())
}

const CLIPBOARD_HISTORY_MAX_BYTES: usize = 48 * 1024 * 1024;
const CLIPBOARD_IMAGE_HISTORY_MAX_BYTES: usize = 32 * 1024 * 1024;

fn apply_community_palette(state: &mut ShellGuiState, style: ThemeStyle, dark: bool) {
    if state.style != style || state.dark_mode != dark {
        state.motion.invalidate_panel_cache();
    }
    state.style = style;
    state.dark_mode = dark;
}

fn notification_wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn clipboard_publication_reply(published: bool) -> String {
    if published {
        "ok\n"
    } else {
        "error: clipboard publication failed\n"
    }
    .into()
}

fn seed_clipboard_archive(
    services: &BackendServices,
    clipboard: &kaze_wayland::shell_wl::clipboard_service::ClipboardService,
) {
    let cfg = &services.config.config().shell;
    if cfg.clipboard_enabled
        && cfg.clipboard_text_archive
        && clipboard.history_retention()
        && clipboard.persistence_state()
            == kaze_wayland::shell_wl::clipboard_service::ClipboardPersistenceState::Ready
    {
        let _ = services
            .clipboard_archive()
            .seed_from_entries_if_missing(clipboard.history());
    }
}

fn flush_clipboard_archive(
    backends: &Rc<RefCell<BackendServices>>,
    clipboard: &mut kaze_wayland::shell_wl::clipboard_service::ClipboardService,
) {
    let recorded = clipboard.drain_archived_texts();
    if recorded.is_empty() {
        return;
    }
    let Ok(services) = backends.try_borrow() else {
        return;
    };
    let cfg = &services.config.config().shell;
    if !cfg.clipboard_enabled || !cfg.clipboard_text_archive || !clipboard.history_retention() {
        return;
    }
    let archive = services.clipboard_archive();
    for (captured_at, mime, text) in recorded {
        let _ = archive.append_entry(captured_at, &mime, &text);
    }
}

fn retry_storage_key_if_needed(backends: &Rc<RefCell<BackendServices>>) {
    let Ok(services) = backends.try_borrow() else {
        return;
    };
    if services.config.config().storage.key_source
        != kaze_config::config_types::StorageKeySource::SecretService
    {
        return;
    }
    if let Some(provider) = services.storage_key_provider() {
        if provider.state() != kaze_security::StorageKeyState::Ready {
            provider.retry();
        }
    }
}

fn trim_process_heap() {
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0);
    }
}

struct AsyncWakeupGuard {
    gui: Arc<Mutex<ShellGuiState>>,
}

impl Drop for AsyncWakeupGuard {
    fn drop(&mut self) {
        kaze_render::set_async_image_wakeup(None);
        if let Ok(mut state) = self.gui.lock() {
            state.wallpaper_scan_wakeup = None;
        }
    }
}

pub(super) fn wayland_compositor_kind_from_name(name: &str) -> CompositorKind {
    match name.trim().to_ascii_lowercase().as_str() {
        "hyprland" => CompositorKind::Hyprland,
        "niri" => CompositorKind::Niri,
        "sway" => CompositorKind::Sway,
        "kde" | "kwin" => CompositorKind::Kde,
        "umbriel" => CompositorKind::Umbriel,
        "labwc" => CompositorKind::Labwc,
        "mango" => CompositorKind::Mango,
        "dwl" => CompositorKind::Dwl,
        "wayfire" => CompositorKind::Wayfire,
        "gnome" => CompositorKind::Gnome,
        _ => CompositorKind::Unknown,
    }
}

pub(super) fn apply_lock_auth_events(
    state: &mut ShellGuiState,
    current_gen: u64,
    auth_events: Vec<live_session::LockAuthEvent>,
) -> (bool, bool) {
    let mut unlocked_now = false;
    let mut restart_fp = false;
    for ev in auth_events {
        match ev {
            live_session::LockAuthEvent::PamResult {
                generation,
                ok,
                message,
            } if generation == current_gen => {
                if ok {
                    if state.locked {
                        state.locked = false;
                        state.lock_confirmed = false;
                        state.lockscreen.reset_for_lock();
                        unlocked_now = true;
                        state.dirty = true;
                        break;
                    }
                } else if state.locked {
                    state.lockscreen.set_auth_failed(message);
                    if state.settings.config.lockscreen.fingerprint {
                        restart_fp = true;
                    }
                    state.dirty = true;
                }
            }
            live_session::LockAuthEvent::FingerprintStatus {
                generation,
                message,
                is_error,
            } if generation == current_gen && state.locked => {
                state.lockscreen.fingerprint_status = message;
                state.lockscreen.fingerprint_error = is_error;
                state.dirty = true;
            }
            live_session::LockAuthEvent::FingerprintAuthenticated { generation }
                if generation == current_gen && state.locked =>
            {
                state.locked = false;
                state.lock_confirmed = false;
                state.lockscreen.reset_for_lock();
                unlocked_now = true;
                state.dirty = true;
                break;
            }
            _ => {}
        }
    }
    (unlocked_now, restart_fp)
}

pub(super) fn apply_polkit_requested(
    state: &mut ShellGuiState,
    cookie: String,
    message: String,
    icon: String,
    identities: Vec<u32>,
) -> bool {
    if state.locked {
        state
            .pending_media_net
            .push(LiveMediaNetCommand::CancelPolkit { cookie });
        return false;
    }
    let mut cancel_dmenu = false;
    if state.dmenu_active {
        state.dmenu_active = false;
        state.dmenu_finished = None;
        state.active_dmenu_source_command = None;
        state.last_bar_exec_command = None;
        state.suppress_bar_exec_dmenu_until = None;
        state.last_bar_exec_anchor = None;
        cancel_dmenu = true;
    }
    if let Some(prev_cookie) = state.polkit_cookie.replace(cookie.clone()) {
        if prev_cookie != cookie {
            state
                .pending_media_net
                .push(LiveMediaNetCommand::CancelPolkit {
                    cookie: prev_cookie,
                });
        }
    }
    state.polkit_uids = identities.clone();
    state.polkit_icon_name = icon;
    state.polkit_prompt = "Password:".to_owned();
    state.polkit_authenticating = false;
    state.polkit.action_message = message;
    state.polkit.error_message.clear();
    state.polkit.set_password("");
    state.polkit.identities = identities.into_iter().map(resolve_uid_username).collect();
    state.polkit.select_identity(0);
    if let Some(active) = state.panel_manager.active() {
        if !matches!(active, PanelId::Custom(name) if name == "polkit") {
            state.polkit_return_panel = Some(active.clone());
        }
    }
    state.open_panel_and_sync(PanelId::Custom("polkit".into()));
    state.begin_polkit_attempt();
    state.mark_panel_dirty();
    cancel_dmenu
}

pub(super) fn apply_network_secret_requested(
    state: &mut ShellGuiState,
    id: String,
    ssid: String,
    subtitle: String,
    is_enterprise: bool,
) {
    if state.locked {
        if !id.is_empty() {
            state
                .pending_media_net
                .push(LiveMediaNetCommand::RespondNetworkSecret {
                    id,
                    username: String::new(),
                    password: None,
                });
        }
        return;
    }
    if let Some(prev) = state.cc_network_prompt.take() {
        if !prev.id.is_empty() && prev.id != id {
            state
                .pending_media_net
                .push(LiveMediaNetCommand::RespondNetworkSecret {
                    id: prev.id,
                    username: String::new(),
                    password: None,
                });
        }
    }
    let mut pw = TextInput::new("");
    pw.set_password(true);
    let mut un = TextInput::new("");
    if is_enterprise {
        un.focus(true, state.motion_elapsed_ms());
    } else {
        pw.focus(true, state.motion_elapsed_ms());
    }
    state.cc_network_prompt = Some(CcNetworkPrompt {
        id,
        title: ssid,
        subtitle,
        ap_path: None,
        is_enterprise,
        username: un,
        password: pw,
        revealed: false,
        error: String::new(),
        focus_identity: is_enterprise,
    });
    state.mark_panel_dirty();
}

pub(super) fn apply_bluetooth_pairing_requested(
    state: &mut ShellGuiState,
    id: String,
    device_name: String,
    kind: u8,
    pin: String,
) {
    if state.locked {
        state
            .pending_media_net
            .push(LiveMediaNetCommand::RespondBluetoothPairing {
                id,
                accepted: false,
                response: String::new(),
            });
        return;
    }
    if let Some(prev) = state.cc_bluetooth_pairing.take() {
        if prev.id != id {
            state
                .pending_media_net
                .push(LiveMediaNetCommand::RespondBluetoothPairing {
                    id: prev.id,
                    accepted: false,
                    response: String::new(),
                });
        }
    }
    let mut input = TextInput::new("");
    input.focus(true, state.motion_elapsed_ms());
    state.cc_bluetooth_pairing = Some(CcBluetoothPairing {
        id,
        device_name,
        kind,
        pin,
        input,
    });
    state.mark_panel_dirty();
}

pub(super) fn clipboard_thumbnail_id(data: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in data {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("clip:{}:{hash:016x}", data.len())
}

fn create_wakeup_pipe() -> io::Result<(OwnedFd, Arc<OwnedFd>)> {
    let mut fds = [0; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let read = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    let write = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    Ok((read, Arc::new(write)))
}

fn drain_wakeup_pipe(fd: libc::c_int) {
    let mut buf = [0_u8; 64];
    loop {
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        if n <= 0 {
            break;
        }
    }
}

fn ms_until_next_minute() -> i32 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() % 60);
    let rem_secs = (60 - secs).clamp(1, 60);
    (rem_secs * 1000 + 50) as i32
}

fn ms_until_next_second() -> i32 {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| (d.as_millis() % 1000) as u64);
    let rem = (1000 - ms).clamp(1, 1000);
    (rem + 15) as i32
}

fn brightness_config_from(
    cfg: &kaze_config::config_types::BrightnessConfig,
) -> SysBrightnessConfig {
    let min_b = f32::from(min_brightness_percent(cfg)) / 100.0;
    SysBrightnessConfig {
        enable_ddcutil: cfg.enable_ddcutil,
        sync_all_monitors: cfg.sync_brightness_of_all_monitors,
        ddcutil_ignore_mmids: cfg.ddcutil_ignore_mmids.clone(),
        minimum_brightness: min_b,
        enable_scheduled_brightness: cfg.enable_scheduled_brightness,
        scheduled_night_brightness: cfg.scheduled_night_brightness,
        scheduled_day_brightness: cfg.scheduled_day_brightness,
        ..SysBrightnessConfig::default()
    }
}

struct AuxIdleNotifier<'a> {
    core: &'a WaylandConnection,
    shell: &'a mut ShellWayland,
    tags: &'a mut HashMap<u64, kaze_idle::Notification>,
    reverse: &'a mut HashMap<kaze_idle::Notification, u64>,
    next_tag: &'a mut u64,
}

impl kaze_idle::IdleNotifier for AuxIdleNotifier<'_> {
    fn arm(
        &mut self,
        notification: kaze_idle::Notification,
        timeout_ms: u32,
        input_only: bool,
    ) -> bool {
        self.disarm(notification);
        *self.next_tag = self.next_tag.wrapping_add(1).max(1);
        let tag = *self.next_tag;
        if self
            .shell
            .arm_idle_watch(self.core, tag, timeout_ms, input_only)
        {
            self.tags.insert(tag, notification);
            self.reverse.insert(notification, tag);
            true
        } else {
            false
        }
    }

    fn disarm(&mut self, notification: kaze_idle::Notification) {
        if let Some(tag) = self.reverse.remove(&notification) {
            self.tags.remove(&tag);
            self.shell.disarm_idle_watch(tag);
        }
    }
}

fn idle_behaviors_from_config(
    cfg: &kaze_config::config_types::IdleConfig,
) -> Vec<kaze_idle::idle_manager::Behavior> {
    use kaze_idle::idle_manager::{Action, Behavior};

    let mut out = Vec::new();
    for item in &cfg.behaviors {
        let on_idle = match item.action.trim() {
            "lock" => Action::Lock,
            "screen_off" | "dpms" | "display_off" => Action::DisplayOff,
            "suspend" => {
                if item.lock_before_suspend {
                    Action::LockAndSuspend
                } else {
                    Action::Suspend
                }
            }
            "lock_and_suspend" => Action::LockAndSuspend,
            "dim" => Action::Dim,
            "command" if !item.command.trim().is_empty() => Action::Command(item.command.clone()),
            _ if !item.command.trim().is_empty() => Action::Command(item.command.clone()),
            _ => continue,
        };
        let on_resume = match on_idle {
            Action::Dim => Some(Action::Undim),
            Action::DisplayOff => Some(Action::DisplayOn),
            _ => None,
        };
        let resume_command =
            (!item.resume_command.trim().is_empty()).then(|| item.resume_command.clone());
        out.push(Behavior {
            name: item.name.clone(),
            enabled: item.enabled,
            timeout_seconds: item.timeout_seconds,
            locked_timeout_seconds: item.locked_timeout_seconds,
            on_idle,
            on_resume,
            resume_command,
        });
    }
    out
}

fn gamma_configs_from(
    cfg: &kaze_config::config_types::Config,
) -> (
    kaze_system::gamma_service::NightLightConfig,
    kaze_system::gamma_service::GammaLocationConfig,
) {
    let nl = kaze_system::gamma_service::NightLightConfig {
        enabled: cfg.nightlight.enabled,
        force: cfg.nightlight.force,
        day_temperature: cfg.nightlight.day_temperature,
        night_temperature: cfg.nightlight.night_temperature,
    };
    let loc = kaze_system::gamma_service::GammaLocationConfig {
        schedule: kaze_system::day_night_schedule::LocationConfig {
            coordinates: kaze_system::day_night_schedule::GeoCoordinates {
                latitude: cfg.location.latitude,
                longitude: cfg.location.longitude,
            },
            custom_schedule: cfg.location.custom_schedule,
            sunrise: cfg.location.sunrise.clone(),
            sunset: cfg.location.sunset.clone(),
        },
        auto_locate: cfg.location.auto_locate,
        address: cfg.location.address.clone(),
    };
    (nl, loc)
}

pub(super) fn monitor_config_from(
    cfg: &kaze_config::config_types::SystemMonitorConfig,
) -> MonitorConfig {
    MonitorConfig {
        enabled: true,
        cpu_temp_sensor_path: cfg.cpu_temp_sensor_path.clone(),
        cpu_poll_seconds: cfg.cpu_poll_seconds,
        gpu_poll_seconds: cfg.gpu_poll_seconds,
        memory_poll_seconds: cfg.memory_poll_seconds,
        network_poll_seconds: cfg.network_poll_seconds,
        disk_poll_seconds: cfg.disk_poll_seconds,
    }
}

fn hooks_config_from(cfg: &kaze_config::config_types::HooksConfig) -> kaze_hooks::HooksConfig {
    let mut out = kaze_hooks::HooksConfig::default();
    for (&kind, cmds) in &cfg.commands {
        if let Some(target) = kaze_hooks::HookKind::from_key(kind.as_str()) {
            out.set_commands(target, cmds.clone());
        }
    }
    out
}

const HOOK_COMMAND_TIMEOUT: Duration = Duration::from_secs(6);
const SWITCHER_THUMBNAIL_ATTEMPT_TIMEOUT: Duration = Duration::from_millis(250);
const SWITCHER_THUMBNAIL_BATCH_BUDGET: Duration = Duration::from_millis(1200);
const SWITCHER_THUMBNAIL_MAX_ATTEMPTS: usize = 2;

fn kill_process_group_and_reap(child: &mut std::process::Child, pid: libc::pid_t) {
    if pid > 0 {
        unsafe {
            let _ = libc::kill(-pid, libc::SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn wait_child_process_group_bounded(
    child: &mut std::process::Child,
    pid: libc::pid_t,
    timeout: Duration,
    allow_pidfd: bool,
) -> bool {
    let deadline = Instant::now() + timeout;
    let raw_pidfd = if allow_pidfd && pid > 0 {
        unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) }
    } else {
        -1
    };
    if raw_pidfd >= 0 {
        let pidfd = unsafe { OwnedFd::from_raw_fd(raw_pidfd as libc::c_int) };
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) => {}
                Err(_) => {
                    kill_process_group_and_reap(child, pid);
                    return false;
                }
            }
            let now = Instant::now();
            if now >= deadline {
                kill_process_group_and_reap(child, pid);
                return false;
            }
            let wait_ms = deadline
                .saturating_duration_since(now)
                .as_nanos()
                .div_ceil(1_000_000)
                .min(i32::MAX as u128) as i32;
            let mut pfd = libc::pollfd {
                fd: pidfd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let rc = unsafe { libc::poll(&mut pfd, 1, wait_ms) };
            if rc < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                kill_process_group_and_reap(child, pid);
                return false;
            }
            if rc == 0 {
                if Instant::now() >= deadline {
                    kill_process_group_and_reap(child, pid);
                    return false;
                }
                continue;
            }
            if (pfd.revents & libc::POLLIN) != 0 {
                return child.wait().is_ok_and(|s| s.success());
            }
            if (pfd.revents & (libc::POLLERR | libc::POLLNVAL)) != 0 {
                break;
            }
        }
    }
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                let now = Instant::now();
                if now >= deadline {
                    kill_process_group_and_reap(child, pid);
                    return false;
                }
                let sleep_for = deadline
                    .saturating_duration_since(now)
                    .min(Duration::from_millis(25));
                std::thread::sleep(sleep_for);
            }
            Err(_) => {
                kill_process_group_and_reap(child, pid);
                return false;
            }
        }
    }
}

fn run_blocking_hook_command_impl(
    command: &str,
    env: &[kaze_hooks::EnvOverride],
    timeout: Duration,
    allow_pidfd: bool,
) -> bool {
    use std::os::unix::process::CommandExt;

    let mut cmd = std::process::Command::new("sh");
    cmd.args(["-c", command])
        .process_group(0)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    for pair in env {
        cmd.env(&pair.name, &pair.value);
    }
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    let pid = libc::pid_t::try_from(child.id()).unwrap_or(0);
    wait_child_process_group_bounded(&mut child, pid, timeout, allow_pidfd)
}

pub(super) fn run_blocking_hook_command(
    command: &str,
    env: &[kaze_hooks::EnvOverride],
    timeout: Duration,
) -> bool {
    run_blocking_hook_command_impl(command, env, timeout, true)
}

#[cfg(test)]
pub(super) fn run_blocking_hook_command_fallback(
    command: &str,
    env: &[kaze_hooks::EnvOverride],
    timeout: Duration,
) -> bool {
    run_blocking_hook_command_impl(command, env, timeout, false)
}

pub(super) fn reap_hook_child_with_spawner<F>(
    child: std::process::Child,
    timeout: Duration,
    spawn_reaper: F,
) -> bool
where
    F: FnOnce(Box<dyn FnOnce() + Send>) -> std::io::Result<()>,
{
    let pid = libc::pid_t::try_from(child.id()).unwrap_or(0);
    let shared = Arc::new(Mutex::new(Some(child)));
    let thread_shared = Arc::clone(&shared);
    let job: Box<dyn FnOnce() + Send> = Box::new(move || {
        let maybe_child = thread_shared.lock().ok().and_then(|mut slot| slot.take());
        if let Some(mut child) = maybe_child {
            let _ = wait_child_process_group_bounded(&mut child, pid, timeout, true);
        }
    });
    if spawn_reaper(job).is_ok() {
        return true;
    }
    let fallback_child = shared.lock().ok().and_then(|mut slot| slot.take());
    if let Some(mut child) = fallback_child {
        kill_process_group_and_reap(&mut child, pid);
    }
    false
}

pub(super) fn build_hook_manager_with_blocking_timeout(
    cfg: &kaze_config::config_types::Config,
    blocking_timeout: Duration,
) -> kaze_hooks::HookManager {
    use std::os::unix::process::CommandExt;

    let mut manager = kaze_hooks::HookManager::new();
    manager.set_command_runner_fn(|command, env| {
        let mut cmd = std::process::Command::new("sh");
        cmd.args(["-c", command])
            .process_group(0)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        for pair in env {
            cmd.env(&pair.name, &pair.value);
        }
        match cmd.spawn() {
            Ok(child) => reap_hook_child_with_spawner(child, HOOK_COMMAND_TIMEOUT, |job| {
                std::thread::Builder::new()
                    .name("kaze-reap".to_owned())
                    .spawn(job)
                    .map(|_| ())
            }),
            Err(_) => false,
        }
    });
    manager.set_blocking_command_runner_fn(move |command, env| {
        run_blocking_hook_command(command, env, blocking_timeout)
    });
    manager.reload(hooks_config_from(&cfg.hooks));
    manager
}

fn build_hook_manager(cfg: &kaze_config::config_types::Config) -> kaze_hooks::HookManager {
    build_hook_manager_with_blocking_timeout(cfg, HOOK_COMMAND_TIMEOUT)
}

fn is_per_output_surface_id(id: &str) -> bool {
    matches!(
        id,
        "kaze-wallpaper"
            | "kaze-backdrop"
            | "kaze-bar"
            | "kaze-dock"
            | "kaze-osd"
            | "kaze-toast"
            | "kaze-panel-shield"
            | "kaze-tray-shield"
            | "kaze-screen-corner-tl"
            | "kaze-screen-corner-tr"
            | "kaze-screen-corner-bl"
            | "kaze-screen-corner-br"
            | "kaze-screen-frame-top"
            | "kaze-screen-frame-right"
            | "kaze-screen-frame-bottom"
            | "kaze-screen-frame-left"
            | "kaze-screen-frame-zone-top"
            | "kaze-screen-frame-zone-right"
            | "kaze-screen-frame-zone-bottom"
            | "kaze-screen-frame-zone-left"
            | "kaze-hot-corner-tl"
            | "kaze-hot-corner-tr"
            | "kaze-hot-corner-bl"
            | "kaze-hot-corner-br"
    ) || (id.starts_with("kaze-toast-") && !id.contains(':'))
}

pub(super) fn capture_toplevel_frame_with_retry<
    B: kaze_capture::screenshot_capture::CaptureBackend,
>(
    backend: &mut B,
    handle: &str,
    batch_deadline: Instant,
    per_attempt_timeout: Duration,
    max_attempts: usize,
) -> Option<kaze_capture::ScreencopyImage> {
    for attempt in 0..max_attempts.max(1) {
        let now = Instant::now();
        if now >= batch_deadline {
            break;
        }
        let deadline = (now + per_attempt_timeout).min(batch_deadline);
        match backend.toplevel_frame(handle, deadline) {
            Ok(frame) => return Some(frame),
            Err(kaze_capture::CaptureError::Timeout)
            | Err(kaze_capture::CaptureError::Protocol(_))
                if attempt + 1 < max_attempts => {}
            Err(_) => break,
        }
    }
    None
}

pub(super) fn prioritize_switcher_capture_windows(
    windows: &[LiveWindow],
    selected: usize,
) -> Vec<LiveWindow> {
    if windows.is_empty() {
        return Vec::new();
    }
    let len = windows.len();
    let mut queued = vec![false; len];
    let mut ordered = Vec::with_capacity(len);
    let mut push = |idx: usize| {
        if idx < len && !queued[idx] {
            queued[idx] = true;
            ordered.push(windows[idx].clone());
        }
    };
    let sel = selected.min(len - 1);
    push(sel);
    let visible_count = len.min(5);
    let center_slot = visible_count / 2;
    let start = (sel + len - center_slot) % len;
    for slot in 0..visible_count {
        push((start + slot) % len);
    }
    for idx in 0..len {
        push(idx);
    }
    ordered
}

pub(super) fn match_switcher_capture_handle<'a>(
    win: &LiveWindow,
    ext_windows: &'a [(String, String, String)],
    used_ids: &HashSet<String>,
) -> Option<&'a str> {
    ext_windows
        .iter()
        .find(|(ident, _, _)| ident == &win.id && !used_ids.contains(ident))
        .or_else(|| {
            (!win.title.is_empty()).then(|| {
                ext_windows.iter().find(|(ident, app_id, title)| {
                    !used_ids.contains(ident)
                        && app_id.eq_ignore_ascii_case(&win.app_id)
                        && title == &win.title
                })
            })?
        })
        .map(|(ident, _, _)| ident.as_str())
}

fn capture_switcher_thumbnails(
    core: &WaylandConnection,
    shell_state: &kaze_wayland::shell_wl::state::ShellState,
    windows: &[LiveWindow],
    target_size: (u32, u32),
) -> HashMap<String, kaze_render::core::Texture> {
    use kaze_capture::screencopy_util::Transform;
    use kaze_capture::screenshot_capture::ProtocolBackend;
    use kaze_capture::toplevel_thumbnail_capture::make_toplevel_thumbnail;
    use kaze_capture::wayland_capture::WaylandCaptureConnection;

    let mut out = HashMap::new();
    let Ok(conn) = WaylandCaptureConnection::new(core, shell_state) else {
        return out;
    };
    let mut backend = ProtocolBackend { connection: conn };
    let ext_windows: Vec<(String, String, String)> = shell_state
        .foreign_toplevels
        .ext
        .windows()
        .filter(|w| !w.properties.identifier.is_empty())
        .map(|w| {
            (
                w.properties.identifier.clone(),
                w.properties.app_id.clone(),
                w.properties.title.clone(),
            )
        })
        .collect();
    if ext_windows.is_empty() {
        return out;
    }
    let batch_deadline = Instant::now() + SWITCHER_THUMBNAIL_BATCH_BUDGET;
    let mut used_ids: HashSet<String> = HashSet::new();
    for win in windows {
        if Instant::now() >= batch_deadline {
            break;
        }
        let Some(handle) = match_switcher_capture_handle(win, &ext_windows, &used_ids) else {
            continue;
        };
        used_ids.insert(handle.to_owned());
        if let Some(frame) = capture_toplevel_frame_with_retry(
            &mut backend,
            handle,
            batch_deadline,
            SWITCHER_THUMBNAIL_ATTEMPT_TIMEOUT,
            SWITCHER_THUMBNAIL_MAX_ATTEMPTS,
        ) {
            if let Ok(thumb) = make_toplevel_thumbnail(frame, Transform::Normal, Some(target_size))
            {
                if let Some(tex) =
                    kaze_render::core::Texture::new(thumb.width(), thumb.height(), thumb.into_raw())
                {
                    out.insert(win.id.clone(), tex);
                }
            }
        }
    }
    out
}

fn is_toast_layer(spec: &SurfaceSpec) -> bool {
    spec.namespace == "kaze-toast"
}

fn layer_marked_dirty(spec: &SurfaceSpec, dirty: &HashSet<String>) -> bool {
    dirty.contains(&spec.id)
        || ((spec.namespace == "kaze-bar" || is_toast_layer(spec))
            && dirty.contains(&spec.namespace))
}

pub(super) fn has_active_osd_surface(active_ids: &HashSet<String>) -> bool {
    active_ids.contains("kaze-osd") || active_ids.iter().any(|id| id.starts_with("kaze-osd:"))
}

pub(super) fn osd_poll_timeout_ms(
    osd: &Osd,
    osd_visible: bool,
    osd_animating: bool,
    now: Instant,
) -> Option<i32> {
    if !osd_visible {
        return None;
    }
    let rem = osd.remaining_ms(now);
    if rem > 0 {
        Some(rem.min(i32::MAX as u64) as i32)
    } else if !osd_animating {
        Some(0)
    } else {
        None
    }
}

pub(super) fn coalesce_pointer_moves<M: PartialEq>(
    events: Vec<(String, InputEvent, M)>,
) -> Vec<(String, InputEvent, M)> {
    let mut out: Vec<(String, InputEvent, M)> = Vec::with_capacity(events.len());
    for item in events {
        if matches!(item.1, InputEvent::Move(_)) {
            if let Some(last) = out.last_mut() {
                if last.0 == item.0 && last.2 == item.2 && matches!(last.1, InputEvent::Move(_)) {
                    *last = item;
                    continue;
                }
            }
        }
        out.push(item);
    }
    out
}

pub(super) fn is_capture_hidden_surface_id(id: &str) -> bool {
    matches!(
        id,
        "kaze-panel"
            | "kaze-panel-shield"
            | "kaze-panel-closing"
            | "kaze-tray-menu"
            | "kaze-tray-menu-closing"
            | "kaze-tray-shield"
            | "kaze-tooltip"
    ) || id.starts_with("kaze-panel-shield:")
        || id.starts_with("kaze-tray-shield:")
        || id.starts_with("kaze-tray-submenu-")
        || id.starts_with("kaze-region-capture:")
        || id.starts_with("kaze-eyedropper:")
}

fn capture_popup_depth(id: &str) -> usize {
    if let Some(level) = id.strip_prefix("kaze-tray-submenu-") {
        10 + level.parse::<usize>().unwrap_or(1)
    } else if id == "kaze-tray-menu" {
        1
    } else {
        2
    }
}

fn hide_panel_surfaces_for_capture(
    presenter: &mut WaylandPresenter,
    active_ids: &mut HashSet<String>,
    active_popups: &mut HashSet<String>,
    cached_specs: &mut HashMap<String, SurfaceSpec>,
) -> Result<bool, String> {
    let mut popup_targets: Vec<String> = active_popups
        .iter()
        .filter(|id| is_capture_hidden_surface_id(id))
        .cloned()
        .collect();
    popup_targets.sort_by_key(|id| std::cmp::Reverse(capture_popup_depth(id)));
    let mut removed_popups = false;
    for id in &popup_targets {
        if active_popups.remove(id) {
            presenter.remove_popup(id);
            removed_popups = true;
        }
    }
    let mut targets: Vec<String> = active_ids
        .iter()
        .filter(|id| is_capture_hidden_surface_id(id))
        .cloned()
        .collect();
    for id in [
        "kaze-panel",
        "kaze-panel-shield",
        "kaze-panel-closing",
        "kaze-tray-menu",
        "kaze-tray-menu-closing",
        "kaze-tray-shield",
        "kaze-tooltip",
    ] {
        if !targets.iter().any(|existing| existing == id) {
            targets.push(id.to_owned());
        }
    }
    let panel_visible = removed_popups
        || targets
            .iter()
            .any(|id| presenter.surface_configured_size(id).is_some());
    let mut removed_any = removed_popups;
    for id in &targets {
        let was_active = active_ids.remove(id);
        let was_cached = cached_specs.remove(id).is_some();
        if was_active || was_cached || presenter.surface_configured_size(id).is_some() {
            presenter.remove_surface(id);
            removed_any = true;
        }
    }
    if panel_visible || removed_any {
        presenter.flush_nonblocking()?;
    }
    Ok(panel_visible)
}

#[allow(clippy::too_many_arguments)]
fn process_screen_captures(
    presenter: &mut WaylandPresenter,
    gui: &Arc<Mutex<ShellGuiState>>,
    active_ids: &mut HashSet<String>,
    active_popups: &mut HashSet<String>,
    cached_specs: &mut HashMap<String, SurfaceSpec>,
    session_lock_active: bool,
    compositor_kind: kaze_wayland::shell_wl::wayland_protocol_policy::CompositorKind,
    monitor_w: u32,
    monitor_h: u32,
    capture_eyedropper: bool,
    capture_region: bool,
    capture_annotate: bool,
    capture_region_post: Option<PendingRegionPostCapture>,
) -> Result<(), String> {
    let gui_locked = gui.lock().map(|s| s.locked).unwrap_or(false);
    if session_lock_active || gui_locked {
        if let Ok(mut state) = gui.lock() {
            state.cancel_pending_screen_capture();
        }
        return Ok(());
    }
    let has_request =
        capture_eyedropper || capture_region || capture_annotate || capture_region_post.is_some();
    if has_request {
        let panel_visible =
            hide_panel_surfaces_for_capture(presenter, active_ids, active_popups, cached_specs)?;
        let hide_delay = if panel_visible {
            SCREEN_CAPTURE_HIDE_DELAY
        } else {
            Duration::ZERO
        };
        let now = Instant::now();
        if let Ok(mut state) = gui.lock() {
            let request = if capture_eyedropper {
                let reopen_color_picker = matches!(
                    state.panel_manager.active(),
                    Some(PanelId::Custom(name)) if name == "color-picker"
                );
                Some(ScreenCaptureRequest::Eyedropper {
                    reopen_color_picker,
                    monitor_w,
                    monitor_h,
                })
            } else if capture_region {
                let sc = &state.settings.config.shell.screenshot;
                let desktop = state.desktop_capture_rect(monitor_w, monitor_h);
                Some(ScreenCaptureRequest::Region {
                    freeze: sc.freeze_screen,
                    confirm: sc.confirm_region,
                    remember: sc.remember_last_region,
                    last_region: state.last_region_rect,
                    desktop,
                    focused_output: state.focused_output.clone(),
                })
            } else if capture_annotate {
                Some(ScreenCaptureRequest::Annotate {
                    focused_output: state.focused_output.clone(),
                })
            } else {
                capture_region_post.map(|post| ScreenCaptureRequest::RegionPostSelect {
                    rect: post.rect,
                    confirm: post.confirm,
                    focused_output: post.focused_output,
                    show_cursor: post.show_cursor,
                })
            };
            if let Some(req) = request {
                let _ = state.schedule_screen_capture(req, hide_delay, now);
            }
        }
    }
    if let Ok(mut state) = gui.lock() {
        state.dispatch_due_screen_capture(compositor_kind, Instant::now());
    }
    Ok(())
}

type WallpaperKey = (
    Option<String>,
    Vec<(String, String)>,
    String,
    Vec<(String, i32, i32, u32, u32)>,
);

#[allow(clippy::too_many_arguments)]
fn reconcile_surfaces(
    presenter: &mut WaylandPresenter,
    gui: &Arc<Mutex<ShellGuiState>>,
    active_ids: &mut HashSet<String>,
    active_popups: &mut HashSet<String>,
    cached_specs: &mut HashMap<String, SurfaceSpec>,
    wallpaper_key: &mut Option<WallpaperKey>,
    monitor_w: u32,
    monitor_h: u32,
) -> Result<(), String> {
    let (locked, render_backend) = {
        let mut state = gui
            .lock()
            .map_err(|_| "shell GUI state lock poisoned".to_owned())?;
        let is_locked = state.locked;
        state.motion.notify_locked(is_locked);
        let mode = kaze_shell_wayland::RenderBackendMode::parse(
            &state.settings.config.shell.render_backend,
        );
        (is_locked, mode)
    };
    presenter.set_render_backend_config(render_backend);
    let gpu_transitions = presenter.prefers_gpu_transitions();
    if let Ok(mut state) = gui.lock() {
        state.motion.set_gpu_transitions(gpu_transitions);
    }
    if locked && !presenter.supports_session_lock() && !presenter.has_lock_state() {
        if let Ok(mut state) = gui.lock() {
            state.locked = false;
            state.lock_confirmed = false;
            state.pending_suspend_after_lock = false;
            state.dirty = true;
        }
    } else if locked {
        let outputs: Vec<OutputInfo> = presenter.outputs();
        let configured_lock_sizes: HashMap<String, (u32, u32)> = presenter
            .lock_surface_sizes()
            .into_iter()
            .map(|(name, w, h)| (name, (w, h)))
            .collect();
        let scenes: Vec<(String, Scene)> = {
            let mut state = gui
                .lock()
                .map_err(|_| "shell GUI state lock poisoned".to_owned())?;
            state.dirty = false;
            state.dirty_all = false;
            state.dirty_surfaces.clear();
            state.lock_output_sizes = configured_lock_sizes.clone();
            if outputs.is_empty() {
                vec![(
                    String::new(),
                    state.render_lock_scene_for(monitor_w, monitor_h),
                )]
            } else {
                outputs
                    .iter()
                    .map(|output| {
                        let (w, h) = configured_lock_sizes.get(&output.name).copied().unwrap_or((
                            if output.width > 0 {
                                output.width
                            } else {
                                monitor_w
                            },
                            if output.height > 0 {
                                output.height
                            } else {
                                monitor_h
                            },
                        ));
                        state.lock_output_sizes.insert(output.name.clone(), (w, h));
                        (
                            output.name.clone(),
                            state.render_lock_scene_for_output(Some(&output.name), w, h),
                        )
                    })
                    .collect()
            }
        };
        if !presenter.has_lock_state() {
            if !matches!(presenter.lock_session(&scenes), Ok(true)) {
                if let Ok(mut state) = gui.lock() {
                    state.resolve_lock_requests("error: compositor rejected lock\n");
                    state.finish_unlock_cleanup();
                }
            }
            return Ok(());
        } else {
            let _ = presenter.ensure_lock_surfaces(|output| {
                let w = if output.width > 0 {
                    output.width
                } else {
                    monitor_w
                };
                let h = if output.height > 0 {
                    output.height
                } else {
                    monitor_h
                };
                gui.lock()
                    .map(|mut state| {
                        state.lock_output_sizes.insert(output.name.clone(), (w, h));
                        state.render_lock_scene_for_output(Some(&output.name), w, h)
                    })
                    .unwrap_or_else(|_| Scene::new(w, h))
            });
            for (name, scene) in &scenes {
                let _ = presenter.update_lock_scene(name, scene);
            }
            if let Ok(mut state) = gui.lock() {
                state.render_telemetry = presenter.render_telemetry();
            }
            return Ok(());
        }
    }
    if !locked && presenter.has_lock_state() {
        presenter.unlock_session()?;
        if let Ok(mut state) = gui.lock() {
            state.lock_confirmed = false;
            state.dirty_all = true;
        }
    }
    let mut live_outputs: Vec<OutputInfo> = presenter
        .outputs()
        .into_iter()
        .filter(|out| !out.name.is_empty())
        .collect();
    live_outputs.sort_by(|a, b| a.name.cmp(&b.name));
    let presenter_focused = presenter.focused_output_name();
    let output_rects: Vec<(String, i32, i32, u32, u32)> = if live_outputs.is_empty() {
        vec![(String::new(), 0, 0, monitor_w, monitor_h)]
    } else {
        live_outputs
            .iter()
            .map(|out| {
                (
                    out.name.clone(),
                    out.x,
                    out.y,
                    if out.width > 0 { out.width } else { monitor_w },
                    if out.height > 0 {
                        out.height
                    } else {
                        monitor_h
                    },
                )
            })
            .collect()
    };
    type SurfaceUpdateBatch = Vec<(SurfaceSpec, Option<String>, Scene)>;
    let multi_output = live_outputs.len() > 1;
    let fast_region_updates: Option<(SurfaceUpdateBatch, bool)> = if wallpaper_key
        .as_ref()
        .is_some_and(|key| key.3 == output_rects)
        && active_ids.contains("kaze-panel")
        && cached_specs.contains_key("kaze-panel")
    {
        let mut state = gui
            .lock()
            .map_err(|_| "shell GUI state lock poisoned".to_owned())?;
        let is_region_panel = state.panel_manager.active()
            == Some(&PanelId::Custom("region-capture".to_owned()))
            && state.rendered_panel == Some(PanelId::Custom("region-capture".to_owned()))
            && state.region_overlay.is_some();
        let only_region_dirty = !state.dirty_all
            && !state.dirty_surfaces.is_empty()
            && state.dirty_surfaces.iter().all(|id| {
                id == "kaze-panel"
                    || id == "kaze-panel-shield"
                    || id.starts_with("kaze-region-capture:")
                    || id.starts_with("kaze-eyedropper:")
            });
        let no_animations = !state.motion.has_active_animations()
            && !state.bar_has_active_marquee()
            && !state.has_bar_auto_hide_slide_animating()
            && !state.has_dock_auto_hide_slide_animating();
        if is_region_panel && only_region_dirty && no_animations {
            let target_output: Option<String> = presenter_focused
                .clone()
                .filter(|name| output_rects.iter().any(|(n, _, _, _, _)| n == name))
                .or_else(|| {
                    state
                        .focused_output
                        .clone()
                        .filter(|name| output_rects.iter().any(|(n, _, _, _, _)| n == name))
                })
                .or_else(|| live_outputs.first().map(|out| out.name.clone()));
            let dragging = state.region_overlay.as_ref().is_some_and(|region| {
                region.overlay.drag_mode()
                    != kaze_capture::screenshot_region_gesture::DragMode::None
            });
            let mut updates = Vec::new();
            if let Some(spec) = cached_specs.get("kaze-panel").cloned() {
                let scene = state.render_region_capture_scene(
                    target_output.as_deref(),
                    spec.width,
                    spec.height,
                );
                updates.push((spec, target_output.clone(), scene));
            }
            for id in active_ids.iter() {
                if let Some(out_name) = id.strip_prefix("kaze-region-capture:") {
                    if let Some(spec) = cached_specs.get(id).cloned() {
                        let scene = state.render_region_capture_scene(
                            Some(out_name),
                            spec.width,
                            spec.height,
                        );
                        updates.push((spec, Some(out_name.to_owned()), scene));
                    }
                }
            }
            state.dirty = false;
            state.dirty_surfaces.clear();
            Some((updates, dragging))
        } else {
            None
        }
    } else {
        None
    };
    if let Some((updates, dragging)) = fast_region_updates {
        for (spec, output_name, scene) in updates {
            let damage = configured_surface_damage(presenter.surface_configured_size(&spec.id));
            presenter.upsert_surface_with_frame(
                spec,
                output_name.as_deref(),
                &scene,
                damage,
                dragging,
            )?;
        }
        if let Ok(mut state) = gui.lock() {
            state.render_telemetry = presenter.render_telemetry();
        }
        return presenter.flush();
    }
    let (
        desired,
        current_key,
        persistent_wp_ids,
        force_all,
        dirty_set,
        primary_output_name,
        use_focus_grab,
        tray_menu_meta,
        tooltip_meta,
        anim_flags,
        blur_meta,
    ) = {
        let mut state = gui
            .lock()
            .map_err(|_| "shell GUI state lock poisoned".to_owned())?;
        let force_all = std::mem::take(&mut state.dirty_all);
        let mut dirty_set = std::mem::take(&mut state.dirty_surfaces);
        state.output_sizes.clear();
        for (name, _, _, w, h) in &output_rects {
            if !name.is_empty() {
                state.output_sizes.insert(name.clone(), (*w, *h));
            }
        }
        state.prune_bar_instances();
        let target_output: Option<String> = state
            .panel_bar
            .as_ref()
            .map(|(o, _)| o.clone())
            .or_else(|| {
                state
                    .native_overview
                    .then(|| state.focused_output.clone())
                    .flatten()
            })
            .or(presenter_focused)
            .filter(|name| output_rects.iter().any(|(n, _, _, _, _)| n == name))
            .or_else(|| {
                state
                    .focused_output
                    .clone()
                    .filter(|name| output_rects.iter().any(|(n, _, _, _, _)| n == name))
            })
            .or_else(|| live_outputs.first().map(|out| out.name.clone()));
        let (target_w, target_h) = target_output
            .as_deref()
            .and_then(|name| {
                output_rects
                    .iter()
                    .find(|(n, _, _, _, _)| n == name)
                    .map(|(_, _, _, w, h)| (*w, *h))
            })
            .unwrap_or((monitor_w, monitor_h));
        let mut per_wp: Vec<(String, String)> = state
            .per_monitor_wallpapers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        per_wp.sort();
        let key = (
            state.wallpaper_path.clone(),
            per_wp,
            state.wallpaper_panel.fill_mode.clone(),
            output_rects.clone(),
        );
        let wallpaper_dirty = force_all
            || dirty_set
                .iter()
                .any(|id| id == "kaze-wallpaper" || id.starts_with("kaze-wallpaper:"));
        let changed = wallpaper_key.as_ref() != Some(&key);
        if changed {
            state.motion.reset_wallpaper_batch(&output_rects);
            state
                .last_wallpaper_scenes
                .retain(|out, _| output_rects.iter().any(|r| r.0 == *out));
            state
                .drawn_wallpaper_outputs
                .retain(|out| output_rects.iter().any(|r| r.0 == *out));
        }
        let include_wallpaper = changed
            || state.motion.is_wallpaper_animating()
            || (state.wallpaper_pending && wallpaper_dirty);
        if include_wallpaper {
            state.wallpaper_pending = false;
        }
        if state.active_tray_menu.is_none() && !presenter.has_committed_tray_frame() {
            state.motion.invalidate_tray_cache();
        }
        let primary_surfaces = state.render_surfaces(
            target_w,
            target_h,
            include_wallpaper,
            target_output.as_deref(),
        );
        dirty_set.extend(state.dirty_surfaces.drain());
        let mut desired: Vec<(SurfaceSpec, Option<String>, Scene)> = Vec::new();
        let mut persistent_wp_ids = Vec::new();
        if !multi_output {
            persistent_wp_ids.push("kaze-wallpaper".to_owned());
            for (spec, scene) in primary_surfaces {
                desired.push((spec, target_output.clone(), scene));
            }
        } else {
            let primary_name = target_output.clone().unwrap_or_default();
            for (mut spec, scene) in primary_surfaces {
                if let Some(rest) = spec.id.strip_prefix("kaze-bar::") {
                    if !primary_name.is_empty() {
                        spec.id = format!("kaze-bar:{primary_name}:{rest}");
                    }
                } else if is_per_output_surface_id(&spec.id) && !primary_name.is_empty() {
                    spec.id = format!("{}:{primary_name}", spec.id);
                }
                desired.push((spec, target_output.clone(), scene));
            }
            for (name, _, _, ow, oh) in &output_rects {
                persistent_wp_ids.push(format!("kaze-wallpaper:{name}"));
                if name == &primary_name {
                    continue;
                }
                for (spec, scene) in
                    state.render_secondary_output_surfaces(name, *ow, *oh, include_wallpaper)
                {
                    desired.push((spec, Some(name.clone()), scene));
                }
            }
        }
        for (spec, scene) in state.collect_exiting_toasts() {
            let output = spec
                .id
                .split_once(':')
                .map(|(_, name)| name.to_owned())
                .or_else(|| target_output.clone());
            if !desired.iter().any(|(other, _, _)| other.id == spec.id)
                && output
                    .as_ref()
                    .is_none_or(|name| state.output_sizes.contains_key(name))
            {
                desired.push((spec, output, scene));
            }
        }
        let bar_cfg =
            state.primary_bar_config_for_output(target_output.as_deref(), target_w, target_h);
        let panel_blur = state.settings.config.shell.panel.transparency_mode
            != kaze_config::config_types::PanelTransparencyMode::Solid;
        let settings_panel_active = matches!(
            state.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "settings"
        );
        let panel_blur_rect = state.panel_blur_rect;
        type SurfaceBlurRect = (i32, i32, i32, i32, f32);
        let mut surface_blur_map: HashMap<String, Option<SurfaceBlurRect>> = HashMap::new();
        for (spec, out_opt, _) in &desired {
            let (ow, oh) = out_opt
                .as_deref()
                .and_then(|o| state.output_sizes.get(o).copied())
                .unwrap_or((target_w, target_h));
            if spec.id == "kaze-bar" || spec.id.starts_with("kaze-bar:") {
                let bar_idx = spec
                    .id
                    .strip_prefix("kaze-bar:")
                    .and_then(|rest| rest.rsplit_once(':'))
                    .and_then(|(_, idx)| idx.parse::<usize>().ok())
                    .unwrap_or(0);
                let resolved_bar = state
                    .matching_bars_for_output(out_opt.as_deref(), ow, oh)
                    .into_iter()
                    .find(|(idx, _)| *idx == bar_idx)
                    .map(|(_, cfg)| cfg)
                    .unwrap_or_else(|| {
                        state.primary_bar_config_for_output(out_opt.as_deref(), ow, oh)
                    });
                let enabled = resolved_bar.compositor_blur
                    && resolved_bar.background_opacity > 0.01
                    && resolved_bar.background_opacity < 0.99;
                let radius = resolved_bar.radius.max(0) as f32;
                surface_blur_map.insert(
                    spec.id.clone(),
                    enabled.then_some((0, 0, spec.width as i32, spec.height as i32, radius)),
                );
            } else if spec.id == "kaze-dock" || spec.id.starts_with("kaze-dock:") {
                let resolved_dock = match out_opt.as_deref() {
                    Some(out) => ConfigService::resolve_dock_for_output(
                        &state.settings.config.dock,
                        &ShellGuiState::output_identity(out),
                    ),
                    None => state.settings.config.dock.clone(),
                };
                let enabled = resolved_dock.compositor_blur
                    && resolved_dock.background_opacity > 0.01
                    && resolved_dock.background_opacity < 0.99
                    && spec.width > 2
                    && spec.height > 2;
                let radius = resolved_dock.radius.max(0) as f32;
                surface_blur_map.insert(
                    spec.id.clone(),
                    enabled.then_some((0, 0, spec.width as i32, spec.height as i32, radius)),
                );
            } else if spec.id == "kaze-panel" {
                let enable_blur = if settings_panel_active {
                    state.settings.config.shell.settings_window_translucent
                } else {
                    panel_blur
                };
                surface_blur_map.insert(
                    spec.id.clone(),
                    if enable_blur {
                        panel_blur_rect.or_else(|| {
                            spec.input_rect
                                .map(|(bx, by, bw, bh)| (bx, by, bw, bh, 12.0))
                        })
                    } else {
                        None
                    },
                );
            }
        }
        let grabbed_panel = !state.locked
            && state
                .panel_manager
                .active()
                .is_some_and(panel_uses_focus_grab);
        let need_grab = !state.locked && (grabbed_panel || state.active_tray_menu.is_some());
        let (ime_en, ime_pw, ime_r) = state.ime_state();
        let tray_menu_meta = state.active_tray_menu.as_ref().map(|m| {
            (
                m.from_dock,
                m.output.clone(),
                m.local_anchor_rect,
                m.serial,
                state
                    .tray_bar
                    .as_ref()
                    .and_then(|(out, index)| {
                        let (width, height) = state
                            .output_sizes
                            .get(out)
                            .copied()
                            .unwrap_or((target_w, target_h));
                        state
                            .matching_bars_for_output(Some(out), width, height)
                            .into_iter()
                            .find(|(idx, _)| idx == index)
                            .map(|(idx, bar)| (idx, bar.position))
                    })
                    .unwrap_or_else(|| (0, bar_cfg.position.clone())),
                state.settings.config.dock.position,
                state.tray_submenu_path.clone(),
            )
        });
        let tooltip_meta = state.motion.active_tooltip_snapshot().map(|snap| {
            (
                snap.from_dock,
                snap.output.clone(),
                snap.anchor_rect,
                snap.edge.clone(),
                state
                    .tooltip_visible_bar
                    .as_ref()
                    .map_or(0, |(_, idx)| *idx),
            )
        });
        let anim_flags = (
            state.motion.has_bar_animations()
                || state.bar_has_active_marquee()
                || state.has_bar_auto_hide_slide_animating(),
            state.motion.has_panel_animations(),
            state.motion.has_osd_animations(),
            state.motion.has_toast_animations(),
            state.motion.has_wallpaper_animations(),
            state.motion.has_dock_animations() || state.has_dock_auto_hide_slide_animating(),
            state.motion.has_idle_grace_animations(),
            state.motion.has_tooltip_animations(),
            state.motion.has_tray_animations(),
        );
        (
            desired,
            key,
            persistent_wp_ids,
            force_all,
            dirty_set,
            target_output,
            state.use_focus_grab,
            tray_menu_meta,
            tooltip_meta,
            anim_flags,
            (
                surface_blur_map,
                panel_blur,
                need_grab,
                grabbed_panel,
                ime_en,
                ime_pw,
                ime_r,
                state
                    .ime_surrounding()
                    .map(|(s, c, a)| (s.to_owned(), c, a)),
            ),
        )
    };
    let (
        surface_blur_map,
        panel_blur,
        need_grab,
        grabbed_panel,
        ime_enabled,
        ime_password,
        ime_rect,
        surrounding,
    ) = blur_meta;
    let is_popup_surface = |id: &str| {
        id == "kaze-tray-menu" || id.starts_with("kaze-tray-submenu-") || id == "kaze-tooltip"
    };
    let mut layer_entries = Vec::new();
    let mut popup_entries = Vec::new();
    for entry in desired {
        if is_popup_surface(&entry.0.id) {
            popup_entries.push(entry);
        } else {
            layer_entries.push(entry);
        }
    }
    let mut desired_layer_ids: HashSet<String> = layer_entries
        .iter()
        .map(|(spec, _, _)| spec.id.clone())
        .collect();
    for wp_id in persistent_wp_ids {
        desired_layer_ids.insert(wp_id);
    }
    let mut fallback_popup_layers = Vec::new();
    let mut desired_popup_ids: HashSet<String> = HashSet::new();
    let tray_menu_size = popup_entries
        .iter()
        .find(|(s, _, _)| s.id == "kaze-tray-menu")
        .map(|(s, _, _)| (s.width, s.height));
    type PopupGeometryMap = HashMap<String, ((u32, u32), (i32, i32))>;
    let mut parent_popup_sizes: PopupGeometryMap = HashMap::new();
    for (spec, output_name, scene) in popup_entries {
        let popup_id = spec.id.clone();
        let positioned_spec: Option<PopupSpec> = if popup_id == "kaze-tray-menu" {
            tray_menu_meta.as_ref().and_then(
                |(from_dock, out_opt, local_rect, serial, (bar_index, bar_pos), dock_edge, _)| {
                    let p_out = out_opt.as_deref().or(primary_output_name.as_deref());
                    let parent_prefix = if *from_dock { "kaze-dock" } else { "kaze-bar" };
                    let parent_id = match p_out {
                        out if !from_dock && *bar_index > 0 => {
                            format!("kaze-bar:{}:{bar_index}", out.unwrap_or_default())
                        }
                        Some(o) if multi_output && !o.is_empty() => format!("{parent_prefix}:{o}"),
                        _ => parent_prefix.to_owned(),
                    };
                    if !desired_layer_ids.contains(&parent_id) {
                        return None;
                    }
                    let anchor_rect = local_rect.map_or_else(
                        || AnchorRect::new(spec.margins.3.max(0), 0, 28, 28),
                        |r| AnchorRect::from_rect(r, (0, 0)),
                    );
                    let edge = if *from_dock {
                        match dock_edge {
                            kaze_config::config_types::DockEdge::Top => "top",
                            kaze_config::config_types::DockEdge::Left => "left",
                            kaze_config::config_types::DockEdge::Right => "right",
                            kaze_config::config_types::DockEdge::Bottom => "bottom",
                        }
                    } else {
                        bar_pos.as_str()
                    };
                    let pos = TrayMenu::root_popup_positioning(
                        edge,
                        anchor_rect,
                        (spec.width, spec.height),
                        6,
                    );
                    parent_popup_sizes.insert(
                        popup_id.clone(),
                        ((spec.width, spec.height), (spec.margins.3, spec.margins.0)),
                    );
                    Some(PopupSpec {
                        id: popup_id.clone(),
                        parent_id,
                        is_parent_popup: false,
                        anchor_rect: (
                            pos.anchor_rect.x,
                            pos.anchor_rect.y,
                            pos.anchor_rect.width,
                            pos.anchor_rect.height,
                        ),
                        size: pos.size,
                        anchor: pos.anchor,
                        gravity: pos.gravity,
                        constraint_adjustment: pos.constraint_adjustment,
                        offset: pos.offset,
                        grab: !use_focus_grab && serial.is_some(),
                        serial: if use_focus_grab { None } else { *serial },
                        reactive: true,
                    })
                },
            )
        } else if let Some(level_str) = popup_id.strip_prefix("kaze-tray-submenu-") {
            let level = level_str.parse::<usize>().unwrap_or(1);
            let parent_id = if level <= 1 {
                "kaze-tray-menu".to_owned()
            } else {
                format!("kaze-tray-submenu-{}", level - 1)
            };
            parent_popup_sizes
                .get(&parent_id)
                .copied()
                .map(|(p_size, p_pos)| {
                    let row_y = (spec.margins.0 - p_pos.1).max(0);
                    let pos = TrayMenu::submenu_popup_positioning(
                        p_size,
                        row_y,
                        (spec.width, spec.height),
                    );
                    parent_popup_sizes.insert(
                        popup_id.clone(),
                        ((spec.width, spec.height), (spec.margins.3, spec.margins.0)),
                    );
                    PopupSpec {
                        id: popup_id.clone(),
                        parent_id,
                        is_parent_popup: true,
                        anchor_rect: (
                            pos.anchor_rect.x,
                            pos.anchor_rect.y,
                            pos.anchor_rect.width,
                            pos.anchor_rect.height,
                        ),
                        size: pos.size,
                        anchor: pos.anchor,
                        gravity: pos.gravity,
                        constraint_adjustment: pos.constraint_adjustment,
                        offset: pos.offset,
                        grab: false,
                        serial: None,
                        reactive: true,
                    }
                })
        } else if popup_id == "kaze-tooltip" {
            let _ = tray_menu_size;
            tooltip_meta
                .as_ref()
                .and_then(|(from_dock, out_opt, rect, edge, bar_index)| {
                    let p_out = out_opt.as_deref().or(primary_output_name.as_deref());
                    let parent_prefix = if *from_dock { "kaze-dock" } else { "kaze-bar" };
                    let parent_id = match p_out {
                        out if !from_dock && *bar_index > 0 => {
                            format!("kaze-bar:{}:{bar_index}", out.unwrap_or_default())
                        }
                        Some(o) if multi_output && !o.is_empty() => format!("{parent_prefix}:{o}"),
                        _ => parent_prefix.to_owned(),
                    };
                    if !desired_layer_ids.contains(&parent_id) {
                        return None;
                    }
                    let anchor_rect = AnchorRect::from_rect(*rect, (0, 0));
                    let pos =
                        Tooltip::popup_positioning(edge, anchor_rect, (spec.width, spec.height), 6);
                    Some(PopupSpec {
                        id: popup_id.clone(),
                        parent_id,
                        is_parent_popup: false,
                        anchor_rect: (
                            pos.anchor_rect.x,
                            pos.anchor_rect.y,
                            pos.anchor_rect.width,
                            pos.anchor_rect.height,
                        ),
                        size: pos.size,
                        anchor: pos.anchor,
                        gravity: pos.gravity,
                        constraint_adjustment: pos.constraint_adjustment,
                        offset: pos.offset,
                        grab: false,
                        serial: None,
                        reactive: false,
                    })
                })
        } else {
            None
        };
        if let Some(p_spec) = positioned_spec {
            let popup_wants_frame = if popup_id == "kaze-tooltip" {
                anim_flags.7
            } else {
                anim_flags.8
            };
            if presenter
                .upsert_popup_with_frame(p_spec, &scene, popup_wants_frame)
                .is_ok()
            {
                desired_popup_ids.insert(popup_id);
                continue;
            }
        }
        desired_layer_ids.insert(popup_id);
        fallback_popup_layers.push((spec, output_name, scene));
    }
    let mut stale_popups: Vec<String> = active_popups
        .difference(&desired_popup_ids)
        .cloned()
        .collect();
    let popup_depth = |id: &str| -> usize {
        if let Some(level) = id.strip_prefix("kaze-tray-submenu-") {
            10 + level.parse::<usize>().unwrap_or(1)
        } else if id == "kaze-tray-menu" {
            1
        } else {
            2
        }
    };
    stale_popups.sort_by_key(|id| std::cmp::Reverse(popup_depth(id)));
    for stale_popup in stale_popups {
        presenter.remove_popup(&stale_popup);
    }
    layer_entries.extend(fallback_popup_layers);
    for stale in active_ids.difference(&desired_layer_ids) {
        presenter.remove_surface(stale);
        cached_specs.remove(stale);
    }
    if presenter.supports_focus_grab() && !need_grab {
        presenter.clear_focus_grab();
    }
    let dirty_empty = dirty_set.is_empty();
    let supports_blur = presenter.supports_blur();
    let shield_holes = shield_exclusions(&layer_entries);
    for (spec, output_name, scene) in layer_entries {
        let surface_id = spec.id.clone();
        let is_dirty = force_all
            || dirty_empty
            || layer_marked_dirty(&spec, &dirty_set)
            || !active_ids.contains(&surface_id)
            || cached_specs.get(&surface_id) != Some(&spec);
        let blur_rect_for_surface = if supports_blur {
            surface_blur_map.get(&surface_id).copied()
        } else {
            None
        };
        let blur_prepared_before_draw = if is_dirty && active_ids.contains(&surface_id) {
            if let Some(rect) = blur_rect_for_surface {
                presenter.prepare_surface_blur_rect(&surface_id, rect, false);
                true
            } else {
                false
            }
        } else {
            false
        };
        if is_dirty {
            let wants_frame = if surface_id == "kaze-bar" || surface_id.starts_with("kaze-bar:") {
                anim_flags.0
            } else if surface_id == "kaze-panel" || surface_id == "kaze-panel-closing" {
                anim_flags.1
            } else if surface_id == "kaze-osd" || surface_id.starts_with("kaze-osd:") {
                anim_flags.2
            } else if is_toast_layer(&spec) {
                anim_flags.3
            } else if surface_id == "kaze-wallpaper" || surface_id.starts_with("kaze-wallpaper:") {
                anim_flags.4
            } else if surface_id == "kaze-dock" || surface_id.starts_with("kaze-dock:") {
                anim_flags.5
            } else if surface_id == "kaze-tooltip" {
                anim_flags.7
            } else if surface_id == "kaze-tray-menu"
                || surface_id == "kaze-tray-menu-closing"
                || surface_id.starts_with("kaze-tray-submenu-")
            {
                anim_flags.8
            } else {
                surface_id == "kaze-idle-grace" && anim_flags.6
            };
            let damage = if active_ids.contains(&surface_id)
                && cached_specs.get(&surface_id) == Some(&spec)
                && spec.width > 0
                && spec.height > 0
            {
                configured_surface_damage(presenter.surface_configured_size(&surface_id))
            } else {
                None
            };
            presenter.upsert_surface_with_frame(
                spec.clone(),
                output_name.as_deref(),
                &scene,
                damage,
                wants_frame,
            )?;
            cached_specs.insert(surface_id.clone(), spec.clone());
        }
        if let Some(holes) = shield_holes.get(&surface_id) {
            presenter.set_input_exclusions(&surface_id, holes);
        }
        if supports_blur && !blur_prepared_before_draw {
            if let Some(rect) = blur_rect_for_surface {
                presenter.set_surface_blur_rect(&surface_id, rect);
            } else if surface_id == "kaze-tray-menu"
                || surface_id == "kaze-tray-menu-closing"
                || surface_id.starts_with("kaze-tray-submenu-")
            {
                presenter.set_surface_blur(&surface_id, panel_blur);
            } else {
                presenter.set_surface_blur(&surface_id, false);
            }
        }
    }
    if presenter.supports_focus_grab() {
        let defer_panel_grab = grabbed_panel
            && desired_layer_ids.contains("kaze-panel")
            && !presenter.is_surface_mapped("kaze-panel");
        if need_grab && !defer_panel_grab {
            let mut grab_ids: Vec<String> = Vec::new();
            if desired_popup_ids.contains("kaze-tray-menu")
                || desired_layer_ids.contains("kaze-tray-menu")
            {
                grab_ids.push("kaze-tray-menu".to_owned());
            }
            let mut subs: Vec<String> = desired_popup_ids
                .iter()
                .chain(desired_layer_ids.iter())
                .filter(|id| id.starts_with("kaze-tray-submenu-"))
                .cloned()
                .collect();
            subs.sort();
            subs.dedup();
            grab_ids.extend(subs);
            if grabbed_panel && desired_layer_ids.contains("kaze-panel") {
                grab_ids.push("kaze-panel".to_owned());
            }
            let mut capture_ids: Vec<String> = desired_layer_ids
                .iter()
                .filter(|id| {
                    id.starts_with("kaze-region-capture:") || id.starts_with("kaze-eyedropper:")
                })
                .cloned()
                .collect();
            capture_ids.sort();
            capture_ids.dedup();
            grab_ids.extend(capture_ids);
            let mut bar_ids: Vec<String> = desired_layer_ids
                .iter()
                .filter(|id| *id == "kaze-bar" || id.starts_with("kaze-bar:"))
                .cloned()
                .collect();
            bar_ids.sort();
            bar_ids.dedup();
            grab_ids.extend(bar_ids);
            let grab_refs: Vec<&str> = grab_ids.iter().map(String::as_str).collect();
            presenter.set_focus_grab(&grab_refs);
        } else {
            presenter.clear_focus_grab();
        }
    }
    presenter.set_text_input_state_with_surrounding(
        ime_enabled,
        ime_password,
        ime_rect,
        surrounding.as_ref().map(|(s, c, a)| (s.as_str(), *c, *a)),
    );
    if let Ok(mut state) = gui.lock() {
        state.render_telemetry = presenter.render_telemetry();
    }
    *wallpaper_key = Some(current_key);
    *active_ids = desired_layer_ids;
    *active_popups = desired_popup_ids;
    presenter.flush()
}

pub(super) fn shield_exclusions(
    entries: &[(SurfaceSpec, Option<String>, Scene)],
) -> HashMap<String, Vec<(i32, i32, i32, i32)>> {
    entries
        .iter()
        .filter(|(shield, _, _)| shield.namespace == "kaze-panel-shield")
        .map(|(shield, output, _)| {
            let holes = entries
                .iter()
                .filter(|(spec, out, _)| {
                    output == out && (spec.namespace == "kaze-bar" || spec.id == "kaze-panel")
                })
                .map(|(spec, _, _)| surface_input_bounds(spec, shield.width, shield.height))
                .collect();
            (shield.id.clone(), holes)
        })
        .collect()
}

fn configured_surface_damage(size: Option<(u32, u32)>) -> Option<(i32, i32, i32, i32)> {
    let (w, h) = size?;
    Some((0, 0, i32::try_from(w).ok()?, i32::try_from(h).ok()?))
}

pub(super) fn surface_input_bounds(spec: &SurfaceSpec, w: u32, h: u32) -> (i32, i32, i32, i32) {
    let (top, right, bottom, left) = spec.margins;
    let pos = |extent: i32, start: bool, end: bool, a: i32, b: i32| match (start, end) {
        (true, false) => a,
        (false, true) => extent - b,
        _ => (extent + a - b) / 2,
    };
    let x = pos(
        w as i32 - spec.width as i32,
        spec.anchor.contains(Anchor::LEFT),
        spec.anchor.contains(Anchor::RIGHT),
        left,
        right,
    );
    let y = pos(
        h as i32 - spec.height as i32,
        spec.anchor.contains(Anchor::TOP),
        spec.anchor.contains(Anchor::BOTTOM),
        top,
        bottom,
    );
    let (dx, dy, width, height) =
        spec.input_rect
            .unwrap_or((0, 0, spec.width as i32, spec.height as i32));
    (x + dx, y + dy, width, height)
}

#[cfg(test)]
mod tests {
    use super::{has_active_osd_surface, osd_poll_timeout_ms};
    use kaze_shell_panels::osd::{Osd, OsdKind};
    use std::collections::HashSet;
    use std::time::{Duration, Instant};

    #[test]
    fn community_palette_refreshes_opening_panel_only_when_appearance_changes() {
        use super::{
            apply_community_palette, PanelId, Scene, ShellGuiState, SurfaceSpec, ThemeStyle,
        };

        let panel = PanelId::ControlCenter;
        for gpu in [false, true] {
            let mut state = ShellGuiState::new();
            state.style = ThemeStyle::dark_default();
            state.dark_mode = true;
            state.motion.enable_live(1.25);
            state.motion.sync_config(true, 1.0, false);
            state.motion.set_gpu_transitions(gpu);
            state.motion.notify_panel_change(Some(&panel), None, None);
            let mut spec = SurfaceSpec {
                id: "kaze-panel".into(),
                width: 64,
                height: 48,
                ..Default::default()
            };
            for (next, dark, changed) in [
                (ThemeStyle::dark_default(), true, false),
                (ThemeStyle::light_default(), true, true),
                (ThemeStyle::light_default(), false, true),
                (ThemeStyle::light_default(), false, false),
            ] {
                let mut scene = Scene::new(spec.width, spec.height);
                state
                    .motion
                    .apply_panel_transition(&panel, &mut spec, &mut scene);
                assert!(state.motion.cached_panel_size(&panel).is_some());
                apply_community_palette(&mut state, next, dark);
                assert_eq!(state.motion.cached_panel_size(&panel).is_none(), changed);
                assert!(state.motion.is_panel_opening());
            }
        }
    }

    #[test]
    fn full_damage_covers_configured_buffer_after_layer_resize() {
        for (logical, buffer) in [
            ((280, 76), (350, 95)),
            ((350, 95), (438, 119)),
            ((308, 84), (462, 126)),
            ((276, 72), (345, 90)),
        ] {
            let full = super::configured_surface_damage(Some(logical)).expect("configured");
            assert_eq!(
                kaze_shell_wayland::compute_buffer_damage_rect(full, logical, buffer),
                Some((0, 0, buffer.0 as i32, buffer.1 as i32))
            );
        }
        assert_eq!(super::configured_surface_damage(None), None);
        assert_eq!(super::configured_surface_damage(Some((u32::MAX, 1))), None);
    }

    #[test]
    fn termination_pipe_wakes_and_restores_handlers() -> std::io::Result<()> {
        use super::{handle_termination_signal, TerminationSignals, SIGNAL_STOP, SIGNAL_WAKE_FD};
        use std::os::fd::AsRawFd;
        use std::sync::atomic::Ordering;

        fn disposition(signal: libc::c_int) -> libc::sigaction {
            let mut action = unsafe { std::mem::zeroed() };
            assert_eq!(
                unsafe { libc::sigaction(signal, std::ptr::null(), &mut action) },
                0
            );
            action
        }

        let signals = [libc::SIGINT, libc::SIGTERM];
        let previous = signals.map(disposition);
        let guard = TerminationSignals::install()?;
        for signal in signals {
            let action = disposition(signal);
            assert_eq!(
                action.sa_sigaction,
                handle_termination_signal as *const () as libc::sighandler_t
            );
            assert_eq!(action.sa_flags & libc::SA_RESTART, 0);
        }
        let mut fd = super::readable(guard.read.as_raw_fd());
        assert_eq!(unsafe { libc::poll(&mut fd, 1, 0) }, 0);
        handle_termination_signal(libc::SIGTERM);
        assert!(SIGNAL_STOP.load(Ordering::Acquire));
        assert_eq!(unsafe { libc::poll(&mut fd, 1, 0) }, 1);
        assert_ne!(fd.revents & libc::POLLIN, 0);
        super::drain_wakeup_pipe(fd.fd);
        assert_eq!(unsafe { libc::poll(&mut fd, 1, 0) }, 0);
        drop(guard);
        assert_eq!(SIGNAL_WAKE_FD.load(Ordering::Acquire), -1);
        for (signal, old) in signals.into_iter().zip(previous) {
            assert_eq!(disposition(signal).sa_sigaction, old.sa_sigaction);
        }
        Ok(())
    }

    #[test]
    fn deferred_call_wakes_poll_and_dispatches_without_wayland() {
        use super::{DeferredCallPollSource, PollSource};
        use kaze_core::core::deferred_call::DeferredCall;

        let mut source = DeferredCallPollSource::new();
        let mut fds = vec![super::readable(-1), super::readable(-1)];
        let start = source.add_poll_fds(&mut fds);
        assert_eq!(source.poll_timeout_ms(), -1);
        let (send, receive) = std::sync::mpsc::channel();
        DeferredCall::call_later(move || send.send(()).expect("deferred callback"));

        source.dispatch(&fds, start);
        assert!(receive.try_recv().is_err());
        assert_eq!(
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 0) },
            1
        );
        source.dispatch(&fds, start);
        assert_eq!(receive.try_recv(), Ok(()));
    }

    #[test]
    fn frame_deadline_survives_busy_fds_and_clears_when_idle() {
        let mut fallback = super::FrameFallback::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let interval = Some(Duration::from_millis(50));
        for ms in [0, 7, 14, 21, 28, 35, 42, 49] {
            assert_eq!(fallback.timeout_ms(at(ms), interval), Some(50 - ms as i32));
            assert!(!fallback.frame_due(at(ms), false));
        }
        assert!(fallback.frame_due(at(50), false));
        assert_eq!(fallback.timeout_ms(at(51), interval), Some(50));
        assert!(fallback.frame_due(at(60), true));
        assert_eq!(fallback.timeout_ms(at(61), interval), Some(50));
        assert_eq!(
            fallback.timeout_ms(at(62), Some(Duration::from_millis(16))),
            Some(16)
        );
        assert_eq!(fallback.timeout_ms(at(63), interval), Some(15));
        assert_eq!(fallback.timeout_ms(at(64), None), None);
        assert!(!fallback.frame_due(at(161), false));
        assert_eq!(fallback.timeout_ms(at(162), interval), Some(50));
    }

    #[test]
    fn requested_lock_and_unlock_never_ack_sleep_and_frame_fallback_is_bounded() {
        use super::LockPhase;
        let now = Instant::now();
        let mut deadline = None;
        assert_eq!(LockPhase::next(true, false, false), LockPhase::Requested);
        assert_eq!(LockPhase::next(true, false, true), LockPhase::Finished);
        assert!(!LockPhase::Requested.sleep_ready(true, &mut deadline, now));
        assert!(!LockPhase::Locked.sleep_ready(false, &mut deadline, now));
        assert!(LockPhase::Locked.sleep_ready(false, &mut deadline, now + Duration::from_secs(3)));
        assert!(!LockPhase::Unlocking.sleep_ready(true, &mut deadline, now));
        assert!(LockPhase::Locked.sleep_ready(true, &mut deadline, now));
    }

    #[test]
    fn clipboard_reply_follows_publication() {
        assert!(super::clipboard_publication_reply(false).starts_with("error:"));
        assert_eq!(super::clipboard_publication_reply(true), "ok\n");
    }

    #[test]
    fn lock_lifecycle_only_unlocks_after_confirmed_lock_and_rejects_unavailable_lock() {
        use super::{LockPhase, ShellGuiState};

        let mut active = false;
        let mut locked_hooks = 0usize;
        let mut unlocked_hooks = 0usize;
        let mut step = |requested: bool, confirmed: bool, finished: bool| {
            let phase = LockPhase::next(requested, confirmed, finished);
            let is_locked = phase == LockPhase::Locked;
            if phase != LockPhase::Unlocking && is_locked != active {
                active = is_locked;
                if is_locked {
                    locked_hooks += 1;
                } else {
                    unlocked_hooks += 1;
                }
            }
            (phase, locked_hooks, unlocked_hooks)
        };

        assert_eq!(step(true, false, false), (LockPhase::Requested, 0, 0));
        assert_eq!(step(true, false, true), (LockPhase::Finished, 0, 0));

        assert_eq!(step(true, true, false), (LockPhase::Locked, 1, 0));
        assert_eq!(step(false, true, false), (LockPhase::Unlocking, 1, 0));
        assert_eq!(step(false, false, false), (LockPhase::Unlocked, 1, 1));

        assert_eq!(step(true, true, false), (LockPhase::Locked, 2, 1));
        assert_eq!(step(true, true, true), (LockPhase::Finished, 2, 2));

        let mut state = ShellGuiState::new();
        state.live_mode = true;
        state.lock_supported = false;
        assert!(state.handle_action("session lock").is_err());
        assert!(!state.locked);

        state.lock_supported = true;
        state.settings.config.lockscreen.enabled = false;
        assert!(state.handle_action("session lock").is_err());
        assert!(!state.locked);

        state.settings.config.lockscreen.enabled = true;
        assert!(state.begin_lock(true));
        assert!(state.lock_grace_revoked);
        assert!(state.locked);
    }

    #[test]
    fn clipboard_deferred_copy_resolves_by_id_and_gates_auto_paste_on_publication() {
        use super::{copy_for_auto_paste, ShellGuiState};
        use kaze_wayland::shell_wl::clipboard_service::{
            ClipboardEntry, ClipboardPersistence, ClipboardPersistenceState, ClipboardService,
        };
        use std::collections::VecDeque;
        use std::time::SystemTime;

        struct Seed;
        impl ClipboardPersistence for Seed {
            fn load(&mut self) -> Result<Vec<ClipboardEntry>, ClipboardPersistenceState> {
                Ok(["second", "first"]
                    .into_iter()
                    .map(|text| ClipboardEntry {
                        mime_type: "text/plain;charset=utf-8".into(),
                        mime_types: vec!["text/plain;charset=utf-8".into()],
                        data: text.as_bytes().into(),
                        captured_at: SystemTime::now(),
                        pinned: false,
                    })
                    .collect())
            }
            fn save(
                &mut self,
                _entries: &VecDeque<ClipboardEntry>,
            ) -> Result<(), ClipboardPersistenceState> {
                Ok(())
            }
        }

        let mut service = ClipboardService::default();
        service.set_history_retention(true);
        service.set_persistence(Box::new(Seed));

        let mut state = ShellGuiState::new();
        state.sync_clipboard_from_wayland(&service);
        let first_id = state.clipboard_id(1);
        assert_eq!(first_id.resolve(&service), Some(1));

        assert!(service.promote_entry(1));
        assert_eq!(first_id.resolve(&service), Some(0));
        let moved_entry = first_id
            .resolve(&service)
            .and_then(|idx| service.history().get(idx).cloned());
        assert_eq!(
            moved_entry.as_ref().and_then(|e| e.plain_text()).as_deref(),
            Some("first")
        );

        assert!(!copy_for_auto_paste(moved_entry.clone(), |_| false));
        assert!(!copy_for_auto_paste(None::<ClipboardEntry>, |_| true));
        assert!(copy_for_auto_paste(moved_entry, |_| true));

        service.remove_history_entry(0);
        assert_eq!(first_id.resolve(&service), None);
    }

    #[test]
    fn disabled_clipboard_neither_restores_nor_seeds_and_clears_gui_until_reenabled(
    ) -> std::io::Result<()> {
        use super::{BackendServices, ShellGuiState};
        use kaze_wayland::shell_wl::clipboard_service::{ClipboardEntry, ClipboardService};
        let dir = tempfile::tempdir()?;
        let config = dir.path().join("config.toml");
        let key = dir.path().join("custom.key");
        std::fs::write(&key, "ab".repeat(32))?;
        let configure = |enabled| {
            std::fs::write(&config, format!("[storage]\nkey_source = 'file'\nkey_file = '{}'\n[shell]\nclipboard_enabled = {enabled}\nclipboard_text_archive = true\n", key.display()))
        };
        configure(true)?;
        let mut services = BackendServices::new_headless(dir.path()).expect("services");
        services.ensure_storage_key_provider();
        let mut persistence = services.encrypted_clipboard_persistence();
        persistence.load().expect("baseline");
        persistence
            .save(
                &[ClipboardEntry {
                    mime_type: "text/plain".into(),
                    mime_types: Vec::new(),
                    data: b"historical".as_slice().into(),
                    captured_at: std::time::SystemTime::now(),
                    pinned: false,
                }]
                .into(),
            )
            .expect("seed encrypted store");
        let original = std::fs::read(services.clipboard_history_path())?;
        configure(false)?;
        let mut services = BackendServices::new_headless(dir.path()).expect("restart");
        assert!(!services.needs_storage_key());
        let mut clipboard = ClipboardService::default();
        clipboard.set_history_retention(false);
        clipboard.set_persistence(services.encrypted_clipboard_persistence());
        assert!(services.storage_key_provider().is_none());
        assert!(clipboard.history().is_empty());
        super::seed_clipboard_archive(&services, &clipboard);
        let mut state = ShellGuiState::new();
        state.push_clipboard_text_entry("old".into());
        state.sync_clipboard_from_wayland(&clipboard);
        assert!(state.clipboard.entries.is_empty());
        assert!(state.clipboard_meta.is_empty());
        configure(true)?;
        services.config.force_reload();
        clipboard.set_history_retention(true);
        state.sync_clipboard_from_wayland(&clipboard);
        assert_eq!(state.clipboard.entries[0].text, "historical");
        configure(false)?;
        services.config.force_reload();
        clipboard.set_history_retention(false);
        clipboard.retry_persistence();
        clipboard.sync_persistence();
        super::seed_clipboard_archive(&services, &clipboard);
        assert!(!services.clipboard_archive_path().exists());
        assert_eq!(std::fs::read(services.clipboard_history_path())?, original);
        Ok(())
    }

    #[test]
    fn toast_layer_updates_cover_configured_depth_and_output_aliases() {
        use super::{is_toast_layer, layer_marked_dirty, Notification, ShellGuiState, SurfaceSpec};

        let mut state = ShellGuiState::new();
        let panel_dirty = HashSet::from(["kaze-panel".to_owned()]);
        state.settings.config.notification.follow_focused_output = false;
        state.settings.config.notification.group_by_app = false;
        state.settings.config.notification.scale = 0.5;
        state.notifications.items = (1..=20)
            .map(|id| Notification {
                id,
                ..Default::default()
            })
            .collect();
        state.dirty_surfaces.clear();
        state.mark_toast_dirty();
        assert_eq!(state.dirty_surfaces.len(), 1);
        for count in [1, 10, 12, 20] {
            state.settings.config.notification.max_visible = count;
            for output in [None, Some("DP-1"), Some("HDMI-A-1")] {
                let mut rows = Vec::new();
                state.render_toasts_for(output, "top", 38, 0, &mut rows);
                assert_eq!(rows.len(), count as usize);
                for (spec, _) in rows {
                    assert!(is_toast_layer(&spec));
                    assert!(
                        layer_marked_dirty(&spec, &state.dirty_surfaces),
                        "{}",
                        spec.id
                    );
                    assert!(!layer_marked_dirty(&spec, &panel_dirty));
                }
            }
        }
        let unrelated = SurfaceSpec {
            id: "kaze-toast-lookalike".into(),
            namespace: "plugin".into(),
            ..Default::default()
        };
        assert!(!is_toast_layer(&unrelated));
        assert!(!layer_marked_dirty(&unrelated, &state.dirty_surfaces));
        assert!(layer_marked_dirty(
            &unrelated,
            &HashSet::from([unrelated.id.clone()])
        ));
        let bar = SurfaceSpec {
            id: "kaze-bar:DP-1".into(),
            namespace: "kaze-bar".into(),
            ..Default::default()
        };
        assert!(!layer_marked_dirty(&bar, &state.dirty_surfaces));
        assert!(layer_marked_dirty(
            &bar,
            &HashSet::from(["kaze-bar".to_owned()])
        ));
    }

    #[test]
    fn osd_poll_timeout_handles_hidden_unexpired_and_expired_states() {
        let now = Instant::now();

        let mut hidden = Osd::new(OsdKind::Volume, 0.5, Duration::ZERO);
        hidden.deadline = now;
        assert_eq!(osd_poll_timeout_ms(&hidden, false, false, now), None);
        assert_eq!(
            osd_poll_timeout_ms(&hidden, false, false, now + Duration::from_millis(50)),
            None
        );

        hidden.deadline = now + Duration::from_millis(750);
        assert_eq!(osd_poll_timeout_ms(&hidden, false, false, now), None);
        assert_eq!(osd_poll_timeout_ms(&hidden, false, true, now), None);

        let mut active = Osd::new(OsdKind::Volume, 0.5, Duration::from_secs(2));
        active.deadline = now + Duration::from_millis(750);
        assert_eq!(osd_poll_timeout_ms(&active, true, false, now), Some(750));
        assert_eq!(osd_poll_timeout_ms(&active, true, true, now), Some(750));

        active.deadline = now + Duration::from_micros(250);
        assert_eq!(osd_poll_timeout_ms(&active, true, false, now), Some(1));

        if let Some(far_future) = now.checked_add(Duration::from_secs(3_000_000)) {
            active.deadline = far_future;
            assert_eq!(
                osd_poll_timeout_ms(&active, true, false, now),
                Some(i32::MAX)
            );
        }

        active.deadline = now;
        assert_eq!(osd_poll_timeout_ms(&active, true, false, now), Some(0));
        assert_eq!(
            osd_poll_timeout_ms(&active, true, false, now + Duration::from_millis(25)),
            Some(0)
        );
        assert_eq!(osd_poll_timeout_ms(&active, true, true, now), None);
        assert_eq!(
            osd_poll_timeout_ms(&active, true, true, now + Duration::from_millis(25)),
            None
        );
    }

    #[test]
    fn active_osd_surface_matches_primary_and_per_output_ids_only() {
        let mut ids = HashSet::new();
        ids.insert("kaze-wallpaper".to_owned());
        ids.insert("kaze-bar".to_owned());
        ids.insert("kaze-osd-other".to_owned());
        assert!(!has_active_osd_surface(&ids));

        ids.insert("kaze-osd".to_owned());
        assert!(has_active_osd_surface(&ids));

        ids.remove("kaze-osd");
        ids.insert("kaze-osd:DP-2".to_owned());
        assert!(has_active_osd_surface(&ids));
    }
}
