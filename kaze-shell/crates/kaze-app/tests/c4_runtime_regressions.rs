#![deny(clippy::unwrap_used)]

use std::cell::RefCell;
use std::collections::HashSet;
use std::error::Error;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kaze_app::application_ipc::ApplicationIpc;
use kaze_app::application_services::BackendServices;
use kaze_app::application_ui::{UiStatusSnapshot, UiSurfaceHost};
use kaze_app::live_features::LiveFeatures;
use kaze_app::motion::ShellMotion;
use kaze_app::parity_bridge::{
    render_control_center_panel_parity, BarGeometry, ControlCenterMetadata,
};
use kaze_app::shell_gui::ShellGuiState;
use kaze_idle::idle_manager::{Action, Behavior, Effect, IdleManager};
use kaze_idle::{IdleNotifier, Notification as IdleNotification};
use kaze_ipc::IpcClient;
use kaze_notification::{NotificationRequest, Origin};
use kaze_pipewire::pipewire_spectrum::PipeWireSpectrum;
use kaze_render::core::async_cache::AsyncTextureCache as LazyAsyncTextureCache;
use kaze_render::core::AsyncTextureCache;
use kaze_render::Scene;
use kaze_shell_panels::panel_manager::PanelId;
use kaze_shell_panels::parity_panels::ControlCenterRenderState;
use kaze_shell_wayland::layer_spec::{Anchor, KeyboardMode, LayerRole, SurfaceSpec};
use kaze_ui::geometry::{Point, Rect};
use kaze_ui::input::InputEvent;
use kaze_wayland::shell_wl::clipboard_thumbnailer::ClipboardThumbnailer;

struct StaticUi {
    actions: Mutex<Vec<String>>,
    snapshot: UiStatusSnapshot,
}

impl UiSurfaceHost for StaticUi {
    fn dispatch_action(&self, action: &str) -> Result<(), String> {
        self.actions
            .lock()
            .map_err(|_| "actions lock poisoned".to_owned())?
            .push(action.to_owned());
        Ok(())
    }

    fn status_snapshot(&self) -> Result<UiStatusSnapshot, String> {
        Ok(self.snapshot.clone())
    }
}

struct SpyIdleNotifier {
    next_id: usize,
    armed: Vec<(IdleNotification, u32)>,
    disarmed: Vec<IdleNotification>,
}

impl SpyIdleNotifier {
    fn new() -> Self {
        Self {
            next_id: 0,
            armed: Vec::new(),
            disarmed: Vec::new(),
        }
    }
}

impl IdleNotifier for SpyIdleNotifier {
    fn arm(&mut self, notification: IdleNotification, timeout_ms: u32, _input_only: bool) -> bool {
        self.next_id += 1;
        self.armed.push((notification, timeout_ms));
        true
    }

    fn disarm(&mut self, notification: IdleNotification) {
        self.disarmed.push(notification);
    }
}

#[test]
fn cold_idle_services_stay_lazy_and_motion_settles_to_zero() {
    let features = LiveFeatures::new_headless();
    assert!(features.weather_snapshot().is_none());
    assert!(features.calendar_events().is_empty());

    let spectrum = PipeWireSpectrum::default();
    assert!(!spectrum.wants_frame());

    let thumbnailer = ClipboardThumbnailer::default();
    assert_eq!(thumbnailer.pending_fds().count(), 0);

    let tex_cache = AsyncTextureCache::new();
    assert!(tex_cache.cache().is_empty());
    let lazy_cache = LazyAsyncTextureCache::new();
    assert_eq!(lazy_cache.pending_count(), 0);
    assert_eq!(lazy_cache.resident_bytes(), 0);

    let mut motion = ShellMotion::new();
    motion.enable_live(1.0);
    motion.sync_config(true, 1.0, false);
    assert!(!motion.has_active_animations());

    motion.notify_workspace(2);
    motion.notify_bar_hover(Some(Rect {
        x: 10.0,
        y: 4.0,
        width: 80.0,
        height: 28.0,
    }));
    let spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Top,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 420,
        height: 520,
        exclusive_zone: 0,
        margins: (44, 12, 0, 0),
        keyboard_mode: KeyboardMode::OnDemand,
        input_rect: None,
    };
    let scene = Scene::new(420, 520);
    motion.notify_panel_change(Some(&PanelId::ControlCenter), None, None);
    let _ = motion.sync_osd(true, 0.5);
    motion.notify_locked(true);
    assert!(motion.has_active_animations());

    let mut now = Instant::now();
    for _ in 0..120 {
        now += Duration::from_millis(16);
        let _ = motion.tick(now);
    }
    motion.notify_bar_hover(None);
    motion.notify_panel_change(None, Some(spec), Some(&scene));
    let _ = motion.sync_osd(false, 0.5);
    motion.notify_locked(false);
    motion.collect_exiting_toasts(&HashSet::new(), &mut Vec::new());

    for _ in 0..120 {
        now += Duration::from_millis(16);
        let _ = motion.tick(now);
    }
    assert!(!motion.has_active_animations());
}

#[test]
fn ipc_formats_distinguish_json_status_and_plain_text_getters() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let sock = dir.path().join("ipc.sock");
    let backends = Rc::new(RefCell::new(
        BackendServices::new_headless(dir.path().join("cfg")).map_err(std::io::Error::other)?,
    ));
    let ui = Arc::new(StaticUi {
        actions: Mutex::new(Vec::new()),
        snapshot: UiStatusSnapshot {
            bar_visible: true,
            panel_open: true,
            active_panel_id: Some("control-center".to_owned()),
            locked: false,
            workspace_alerts: Vec::new(),
            bluetooth_available: true,
            bluetooth_powered: false,
            bluetooth_connected: 0,
            wifi_enabled: true,
            network_connected: true,
            network_ssid: "LabNet".to_owned(),
            network_kind: "wifi".to_owned(),
            audio_volume: 60,
            audio_muted: false,
            mic_volume: 50,
            mic_muted: false,
            nightlight_active: true,
            nightlight_forced: false,
            nightlight_kelvin: Some(4200),
            resolved_theme_mode: "light".to_owned(),
            ..UiStatusSnapshot::default()
        },
    });
    let ui_dyn: Arc<dyn UiSurfaceHost> = ui;
    let ipc = ApplicationIpc::new(
        &sock,
        backends,
        Some(ui_dyn),
        Arc::new(AtomicBool::new(false)),
    )
    .map_err(std::io::Error::other)?;

    let client_sock = sock.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let client = std::thread::spawn(move || {
        let cmds = [
            "status",
            "network-status",
            "nightlight-status",
            "theme-mode-get",
            "theme-mode-set auto",
            "theme-mode-get",
            "config-get theme.mode",
            "wallpaper-set DP-1 color:#112233",
            "wallpaper-get DP-1",
            "wallpaper-get",
            "color-scheme-get",
            "plugins",
            "log-level-set invalid",
            "log-level-set warn",
            "log-level-status",
            "log-level-set info",
        ];
        let out = cmds
            .into_iter()
            .map(|c| IpcClient::send_to(&client_sock, c, Duration::from_secs(3)))
            .collect::<Result<Vec<_>, _>>();
        let _ = tx.send(out);
    });
    let responses = loop {
        ipc.dispatch();
        match rx.try_recv() {
            Ok(res) => break res?,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return Err("IPC client ended unexpectedly".into());
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    };
    client.join().map_err(|_| "IPC client panicked")?;

    let status_json: serde_json::Value = serde_json::from_str(responses[0].trim())?;
    assert_eq!(status_json["barVisible"], true);
    assert_eq!(status_json["panelOpen"], true);
    assert_eq!(status_json["activePanelId"], "control-center");
    assert_eq!(status_json["dnd"], false);

    let net_json: serde_json::Value = serde_json::from_str(responses[1].trim())?;
    assert_eq!(net_json["connected"], true);
    assert_eq!(net_json["kind"], "wifi");
    assert_eq!(net_json["ssid"], "LabNet");
    assert_eq!(net_json["wifiEnabled"], true);

    assert_eq!(responses[2], "on\n");
    assert_eq!(responses[3], "dark\n");
    assert_eq!(responses[4], "ok\n");
    assert_eq!(responses[5], "light\n");
    assert_eq!(responses[6], "\"auto\"\n");
    assert_eq!(responses[7], "ok\n");
    assert_eq!(responses[8], "color:#112233\n");
    assert_eq!(responses[9], "\n");
    assert_eq!(responses[10], "builtin Kaze Shell\n");
    assert_eq!(responses[11], "(no plugins installed)\n");
    assert_eq!(
        responses[12],
        "error: expected debug, info, warn, or error\n"
    );
    assert_eq!(responses[13], "ok\n");
    assert_eq!(responses[14], "warn\n");
    assert_eq!(responses[15], "ok\n");
    Ok(())
}

#[test]
fn caffeine_disable_and_toggle_rearm_idle_notifier_and_update_headless_status(
) -> Result<(), Box<dyn Error>> {
    let mut manager = IdleManager::default();
    let mut spy = SpyIdleNotifier::new();
    let t0 = Instant::now();
    manager.reload(
        vec![Behavior::new("lock", 30.0, Action::Lock)],
        0.0,
        &mut spy,
    );
    let initial_watch = spy
        .armed
        .iter()
        .find_map(|(n, _)| matches!(n, IdleNotification::Behavior { .. }).then_some(*n))
        .ok_or("missing initial behavior watch")?;

    manager.set_manual_inhibited(true, t0, &mut spy);
    assert!(manager.inhibited());
    manager.notification(initial_watch, true, t0 + Duration::from_secs(31), &mut spy);
    assert!(!manager
        .take_effects()
        .iter()
        .any(|e| matches!(e, Effect::Action { .. })));

    spy.armed.clear();
    spy.disarmed.clear();
    manager.set_manual_inhibited(false, t0 + Duration::from_secs(32), &mut spy);
    assert!(!manager.inhibited());
    assert!(spy.disarmed.contains(&initial_watch));
    let rearmed_watch = spy
        .armed
        .iter()
        .find_map(|(n, ms)| matches!(n, IdleNotification::Behavior { .. }).then_some((*n, *ms)))
        .ok_or("behavior watch was not rearmed on caffeine disable")?;
    assert_eq!(rearmed_watch.1, 30_000);

    manager.notification(
        rearmed_watch.0,
        true,
        t0 + Duration::from_secs(62),
        &mut spy,
    );
    assert!(manager.take_effects().iter().any(|e| matches!(
        e,
        Effect::Action {
            action: Action::Lock,
            ..
        }
    )));

    let dir = tempfile::tempdir()?;
    let sock = dir.path().join("caffeine.sock");
    let backends = Rc::new(RefCell::new(
        BackendServices::new_headless(dir.path().join("cfg")).map_err(std::io::Error::other)?,
    ));
    let ipc = ApplicationIpc::new(&sock, backends, None, Arc::new(AtomicBool::new(false)))
        .map_err(std::io::Error::other)?;
    assert_eq!(ipc.service().execute("caffeine-enable"), "ok\n");
    assert_eq!(ipc.service().execute("caffeine-disable"), "ok\n");
    assert_eq!(ipc.service().execute("caffeine-toggle"), "ok\n");
    assert_eq!(ipc.service().execute("caffeine-toggle"), "ok\n");
    Ok(())
}

#[test]
fn solid_color_wallpaper_survives_reload_and_expired_notifications_evict(
) -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let cfg_dir = dir.path().join("cfg");
    std::fs::create_dir_all(&cfg_dir)?;
    std::fs::write(cfg_dir.join("config.toml"), "[theme]\nmode = 'dark'\n")?;

    let mut services = BackendServices::new_headless(&cfg_dir).map_err(std::io::Error::other)?;
    let mut gui = ShellGuiState::new();

    services
        .config
        .set_wallpaper_path(None, "color:#112233")
        .map_err(std::io::Error::other)?;
    assert_eq!(
        services.config.handle_ipc("config-reload", ""),
        Some("ok\n".to_owned())
    );
    gui.handle_action("config-reload")
        .map_err(std::io::Error::other)?;
    gui.flush_backend_services(&mut services, None, None);
    assert_eq!(
        services.config.wallpaper().default_wallpaper_path(None),
        "color:#112233"
    );
    let specs = gui.render_surface_specs(1920, 1080);
    assert!(specs.iter().any(|(s, _)| s.id == "kaze-wallpaper"));

    std::fs::write(cfg_dir.join("config.toml"), "[theme\nmode = 'dark'\n")?;
    assert!(services
        .config
        .handle_ipc("config-reload", "")
        .is_some_and(|reply| reply.starts_with("error: ")));
    assert!(services.config.problem().is_some());

    std::fs::write(cfg_dir.join("config.toml"), "[theme]\nmode = 'dark'\n")?;
    assert_eq!(
        services.config.handle_ipc("config-reload", ""),
        Some("ok\n".to_owned())
    );
    assert!(services.config.problem().is_none());

    let t0 = Instant::now();
    let id = services.notifications.add_or_replace(
        NotificationRequest {
            origin: Origin::Internal,
            app_name: "Kaze Shell".to_owned(),
            summary: "Ephemeral".to_owned(),
            body: "Expires quickly".to_owned(),
            timeout: 50,
            persist_in_history: true,
            ..Default::default()
        },
        t0,
        1_700_000_000_000,
    );
    assert!(services.notifications.all().iter().any(|n| n.id == id));
    services
        .notifications
        .expire(t0 + Duration::from_millis(80));
    assert!(!services.notifications.all().iter().any(|n| n.id == id));
    Ok(())
}

#[test]
fn home_nightlight_toggle_updates_nightlight_active() -> Result<(), Box<dyn Error>> {
    let mut gui = ShellGuiState::new();
    assert!(!gui.nightlight_active);
    assert!(gui.handle_action("panel-open control-center").is_ok());
    let _ = gui.render_surface_specs(1920, 1080);
    let rendered = render_control_center_panel_parity(
        &gui.settings.config,
        &gui.style,
        BarGeometry {
            bar_height: 38,
            bar_margin_edge: 0,
        },
        &ControlCenterRenderState {
            model: gui.control_center.clone(),
            ..ControlCenterRenderState::default()
        },
        ControlCenterMetadata::default(),
    );
    let toggle_hit = rendered
        .hits
        .iter()
        .find(|hit| hit.id == "toggle:4")
        .ok_or("missing toggle:4 hit region")?;
    let center = Point {
        x: toggle_hit.rect.x + toggle_hit.rect.width * 0.5,
        y: toggle_hit.rect.y + toggle_hit.rect.height * 0.5,
    };
    assert!(gui.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: center,
            button: 0x110,
        },
    ));
    assert!(gui.nightlight_active);
    assert!(gui.handle_input(
        "kaze-panel",
        InputEvent::Press {
            position: center,
            button: 0x110,
        },
    ));
    assert!(!gui.nightlight_active);
    Ok(())
}

#[test]
fn ipc_theme_mode_toggle_respects_resolved_auto_mode() -> Result<(), Box<dyn Error>> {
    for (resolved_auto, expected_toggled) in [("light", "dark"), ("dark", "light")] {
        let dir = tempfile::tempdir()?;
        let cfg_dir = dir.path().join("cfg");
        let sock = dir.path().join("kaze-auto-toggle.sock");
        let backends = Rc::new(RefCell::new(
            BackendServices::new_headless(&cfg_dir).map_err(std::io::Error::other)?,
        ));
        let ui = Arc::new(StaticUi {
            actions: Mutex::new(Vec::new()),
            snapshot: UiStatusSnapshot {
                resolved_theme_mode: resolved_auto.to_owned(),
                ..UiStatusSnapshot::default()
            },
        });
        let ui_dyn: Arc<dyn UiSurfaceHost> = ui;
        let ipc = ApplicationIpc::new(
            &sock,
            backends,
            Some(ui_dyn),
            Arc::new(AtomicBool::new(false)),
        )
        .map_err(std::io::Error::other)?;

        let client_sock = sock.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let client = std::thread::spawn(move || {
            let cmds = [
                "theme-mode-set auto",
                "theme-mode-get",
                "theme-mode-toggle",
                "theme-mode-get",
            ];
            let out = cmds
                .into_iter()
                .map(|c| IpcClient::send_to(&client_sock, c, Duration::from_secs(3)))
                .collect::<Result<Vec<_>, _>>();
            let _ = tx.send(out);
        });
        let responses = loop {
            ipc.dispatch();
            match rx.try_recv() {
                Ok(res) => break res?,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(2))
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err("client thread disconnected".into());
                }
            }
        };
        let _ = client.join();

        assert_eq!(responses[0], "ok\n");
        assert_eq!(responses[1], format!("{resolved_auto}\n"));
        assert_eq!(responses[2], "ok\n");
        assert_eq!(responses[3], format!("{expected_toggled}\n"));

        let restarted = BackendServices::new_headless(&cfg_dir).map_err(std::io::Error::other)?;
        assert_eq!(
            restarted.config.config().theme.mode.as_str(),
            expected_toggled
        );
    }
    Ok(())
}
