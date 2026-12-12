use std::cell::RefCell;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use kaze_cli::schema_msg;
use kaze_ipc::{find_msg_command, IpcHandlerOptions, IpcService};
use serde_json::json;

use crate::application_services::BackendServices;
use crate::application_ui::UiSurfaceHost;

static SCREENSHOT_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

struct ScreenshotInFlightGuard;

impl Drop for ScreenshotInFlightGuard {
    fn drop(&mut self) {
        SCREENSHOT_IN_FLIGHT.store(false, Ordering::SeqCst);
    }
}

struct NoopIdleNotifier;

impl kaze_idle::IdleNotifier for NoopIdleNotifier {
    fn arm(
        &mut self,
        _notification: kaze_idle::Notification,
        _timeout_ms: u32,
        _input_only: bool,
    ) -> bool {
        false
    }
    fn disarm(&mut self, _notification: kaze_idle::Notification) {}
}

pub struct ApplicationIpc {
    service: IpcService,
    search_wake: Rc<RefCell<Option<UnixStream>>>,
    socket_path: PathBuf,
}

impl ApplicationIpc {
    pub fn new(
        path: impl AsRef<Path>,
        backends: Rc<RefCell<BackendServices>>,
        ui: Option<Arc<dyn UiSurfaceHost>>,
        shutdown: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let mut service = IpcService::new();
        service
            .start_at(path.as_ref())
            .map_err(|error| error.to_string())?;
        let socket_path = path.as_ref().to_owned();
        let names = [
            "status",
            "config-get",
            "config-set",
            "config-reload",
            "notification-dnd-status",
            "notification-dnd-set",
            "notification-dnd-toggle",
            "notification-clear-active",
            "notification-clear-history",
            "notification-show",
            "notification-list",
            "notification-dismiss",
            "wallpaper-get",
            "wallpaper-set",
            "caffeine-enable",
            "caffeine-disable",
            "caffeine-toggle",
            "power-cycle",
            "network-toggle",
            "bluetooth-toggle",
            "bluetooth-status",
            "bluetooth-set",
            "bluetooth-enable",
            "bluetooth-disable",
            "media",
            "taskbar-cycle",
            "settings-open-widget",
            "keyboard-layout-cycle",
            "keyboard-backlight-up",
            "keyboard-backlight-down",
            "keyboard-backlight-toggle",
            "keyboard-backlight-set",
            "keyboard-backlight-osd",
            "power-set",
            "color-pick",
            "nightlight-toggle",
            "nightlight-force-toggle",
            "log-level-set",
            "log-level-status",
            "settings-open",
            "settings-close",
            "settings-toggle",
            "clipboard-clear",
            "clipboard-copy",
            "clipboard-pause",
            "clipboard-search",
            "clipboard-text",
            "window-switcher",
            "panel-open",
            "panel-close",
            "panel-toggle",
            "bar-show",
            "bar-hide",
            "bar-toggle",
            "dock-show",
            "dock-hide",
            "dock-toggle",
            "dock-reload",
            "bar-auto-hide-set",
            "bar-layer-set",
            "bar-reserve-toggle",
            "desktop-widgets-hide",
            "desktop-widgets-show",
            "desktop-widgets-toggle",
            "desktop-widgets-edit",
            "desktop-widgets-toggle-edit",
            "desktop-widgets-exit",
            "lockscreen-widgets-edit",
            "lockscreen-widgets-toggle-edit",
            "lockscreen-widgets-exit",
            "dpms-on",
            "dpms-off",
            "osd-enable",
            "osd-disable",
            "osd-toggle",
            "get-color-scheme",
            "color-scheme-get",
            "color-scheme-set",
            "color-scheme-wallpaper-tonal",
            "color-scheme-wallpaper-vibrant",
            "set-color-scheme",
            "apply-templates",
            "templates-apply",
            "nightlight-enable",
            "nightlight-disable",
            "nightlight-status",
            "nightlight-set",
            "nightlight-temperature-set",
            "nightlight-temperature-clear",
            "caffeine-status",
            "plugins-list",
            "notification-invoke-latest",
            "theme-mode-get",
            "theme-mode-set",
            "theme-mode-toggle",
            "volume-down",
            "volume-mute",
            "volume-osd",
            "volume-set",
            "volume-up",
            "mic-mute",
            "mic-volume-down",
            "mic-volume-osd",
            "mic-volume-set",
            "mic-volume-up",
            "brightness-down",
            "brightness-list-backlight-devices",
            "brightness-osd",
            "brightness-set",
            "brightness-up",
            "workspace-alert-add",
            "workspace-alert-add-window",
            "workspace-alert-clear",
            "workspace-alert-clear-all",
            "workspace-alert-status",
            "workspace-switch",
            "screenshot-annotate",
            "screenshot-fullscreen",
            "screenshot-region",
            "screenshot-window",
            "annotate",
            "greeter-sync",
            "mic-get",
            "mic-unmute",
            "network-status",
            "osd-show",
            "settings-open-plugin",
            "volume-get",
            "volume-unmute",
            "wallpaper-next",
            "wallpaper-previous",
            "wallpaper-random",
            "wifi-connect",
            "wifi-disable",
            "wifi-disconnect",
            "wifi-enable",
            "wifi-scan",
            "wifi-status",
            "wifi-toggle",
            "display-status",
            "vm-status",
            "island-activity",
            "island-clear",
            "island-toggle",
            "bar-peek",
            "layout-next",
            "layout-set",
            "layout-status",
            "timer",
            "effects-profile-set",
            "plugin",
            "plugins",
            "session",
        ];
        let clipboard_text = Arc::new(std::sync::Mutex::new(String::new()));
        let search_wake = Rc::new(RefCell::new(None));
        for name in names {
            if let Some(command) = find_msg_command(name) {
                let search_wake = Rc::clone(&search_wake);
                let backends = Rc::clone(&backends);
                let ui = ui.clone();
                let shutdown = Arc::clone(&shutdown);
                let clipboard_text = Arc::clone(&clipboard_text);
                service.bind(command, move |args| {
                    let is_locked = || {
                        ui.as_deref().is_some_and(|host| {
                            host.status_snapshot()
                                .map_or(true, |snapshot| snapshot.locked)
                        })
                    };
                    let result = match name {
                        "status" => match ui.as_deref() {
                            Some(host) => match host.status_snapshot() {
                                Ok(snapshot) => match backends.try_borrow() {
                                    Ok(services) => {
                                        let mut namespaces: Vec<String> = snapshot
                                            .render_telemetry
                                            .gpu_surfaces
                                            .iter()
                                            .chain(snapshot.render_telemetry.shm_surfaces.iter())
                                            .cloned()
                                            .collect();
                                        namespaces.sort();
                                        namespaces.dedup();
                                        let wallpaper_count = namespaces
                                            .iter()
                                            .filter(|id| {
                                                *id == "kaze-wallpaper"
                                                    || id.starts_with("kaze-wallpaper:")
                                            })
                                            .count();
                                        let detected = if snapshot.compositor_detected.is_empty() {
                                            "unknown"
                                        } else {
                                            snapshot.compositor_detected.as_str()
                                        };
                                        let is_hypr = detected == "hyprland";
                                        let is_niri = detected == "niri";
                                        let is_sway = detected == "sway";
                                        let is_umbriel = detected == "umbriel";
                                        let is_dwl = detected == "dwl";
                                        let is_mango = detected == "mango";
                                        let is_labwc = detected == "labwc";
                                        let caps = json!({
                                            "workspaces": is_hypr || is_niri || is_sway || is_umbriel || is_dwl || is_mango,
                                            "toplevels": is_hypr || is_niri || is_sway || is_labwc || is_mango || is_umbriel,
                                            "window_focus": is_hypr || is_niri || is_sway || is_labwc || is_mango || is_umbriel,
                                            "window_close": is_hypr || is_niri || is_sway || is_labwc || is_mango || is_umbriel,
                                            "dynamic_layout_rules": is_hypr,
                                            "overview_events": is_hypr || is_niri,
                                            "window_preview": is_hypr || is_niri || is_sway || is_labwc || is_mango,
                                        });
                                        let locked = snapshot.locked;
                                        let workspaces_json: Vec<serde_json::Value> = if locked {
                                            Vec::new()
                                        } else {
                                            snapshot
                                                .workspaces
                                                .iter()
                                                .map(|(id, name, urgent, windows)| {
                                                    json!({
                                                        "id": id,
                                                        "name": name,
                                                        "urgent": urgent,
                                                        "windows": windows,
                                                    })
                                                })
                                                .collect()
                                        };
                                        let windows_json: Vec<serde_json::Value> = if locked {
                                            Vec::new()
                                        } else {
                                            snapshot
                                                .windows
                                                .iter()
                                                .map(|(address, app_id, title, workspace, focused)| {
                                                    json!({
                                                        "address": address,
                                                        "app_id": app_id,
                                                        "title": title,
                                                        "workspace": workspace,
                                                        "focused": focused,
                                                    })
                                                })
                                                .collect()
                                        };
                                        let plugins_list: Vec<serde_json::Value> = if locked {
                                            Vec::new()
                                        } else {
                                            let plugins_val = list_plugins_json(&services);
                                            plugins_val
                                                .get("plugins")
                                                .and_then(serde_json::Value::as_array)
                                                .map(|items| {
                                                    items
                                                        .iter()
                                                        .map(|p| {
                                                            let enabled = p
                                                                .get("enabled")
                                                                .and_then(serde_json::Value::as_bool)
                                                                .unwrap_or(false);
                                                            json!({
                                                                "id": p.get("id").and_then(serde_json::Value::as_str).unwrap_or(""),
                                                                "state": if enabled { "running" } else { "disabled" },
                                                                "reason": "",
                                                            })
                                                        })
                                                        .collect()
                                                })
                                                .unwrap_or_default()
                                        };
                                        let wallpaper_path = if locked {
                                            String::new()
                                        } else if snapshot.wallpaper_path.is_empty() {
                                            services
                                                .config
                                                .wallpaper()
                                                .default_wallpaper_path(None)
                                                .to_owned()
                                        } else {
                                            snapshot.wallpaper_path.clone()
                                        };
                                        let display_status = if locked {
                                            json!({ "mode": "idle", "detail": "" })
                                        } else {
                                            match snapshot.display_status.as_ref() {
                                                Some((mode, detail)) => {
                                                    json!({ "mode": mode, "detail": detail })
                                                }
                                                None => json!({ "mode": "idle", "detail": "" }),
                                            }
                                        };
                                        let island_activities = if locked {
                                            serde_json::Map::new()
                                        } else {
                                            snapshot
                                                .island_activities
                                                .iter()
                                                .map(|(k, raw)| {
                                                    let parsed = serde_json::from_str::<serde_json::Value>(raw)
                                                        .unwrap_or_else(|_| json!(raw));
                                                    (k.clone(), parsed)
                                                })
                                                .collect::<serde_json::Map<String, serde_json::Value>>()
                                        };
                                        let timer_json = if locked {
                                            json!({
                                                "state": "idle",
                                                "remaining_secs": 0,
                                                "total_secs": 0,
                                                "label": "",
                                                "dnd_managed": false,
                                            })
                                        } else {
                                            json!({
                                                "state": if snapshot.timer_status.state.is_empty() {
                                                    "idle"
                                                } else {
                                                    snapshot.timer_status.state.as_str()
                                                },
                                                "remaining_secs": snapshot.timer_status.remaining_secs,
                                                "total_secs": snapshot.timer_status.total_secs,
                                                "label": snapshot.timer_status.label,
                                                "dnd_managed": snapshot.timer_status.dnd_managed,
                                            })
                                        };
                                        Ok(json!({
                                            "pid": std::process::id(),
                                            "version": crate::build_info::display_version(),
                                            "barVisible": snapshot.bar_visible,
                                            "panelOpen": !locked && snapshot.panel_open,
                                            "activePanelId": if locked { None } else { snapshot.active_panel_id.as_deref() },
                                            "locked": locked,
                                            "dnd": services.notifications.dnd(),
                                            "animating_surfaces": snapshot.animating_surfaces,
                                            "wallpaper_count": wallpaper_count,
                                            "wallpaper_path": wallpaper_path,
                                            "namespaces": namespaces,
                                            "outputs": snapshot.outputs,
                                            "active_workspace_id": if locked { 0 } else { snapshot.active_workspace_id },
                                            "workspaces": workspaces_json,
                                            "windows": windows_json,
                                            "active_window_address": if locked { "" } else { snapshot.active_window_address.as_str() },
                                            "compositor": {
                                                "detected": detected,
                                                "socket_connected": snapshot.compositor_socket_connected,
                                                "capabilities": caps,
                                            },
                                            "hypr_connected": is_hypr && snapshot.compositor_socket_connected,
                                            "effective_font_scale": f64::from(snapshot.effective_font_scale_milli) / 1000.0,
                                            "last_settings_target": if locked { None } else { snapshot.last_settings_target.as_deref() },
                                            "layout_preset": snapshot.layout_preset,
                                            "display_status": display_status,
                                            "island_activities": island_activities,
                                            "timer": timer_json,
                                            "clipboard_paused": !locked && snapshot.clipboard_paused,
                                            "overview_backdrop": false,
                                            "template_status": [],
                                            "plugins": plugins_list,
                                            "render": {
                                                "backendMode": snapshot.render_telemetry.backend_mode,
                                                "gpuActive": snapshot.render_telemetry.gpu_active,
                                                "gpuRenderer": snapshot.render_telemetry.gpu_renderer,
                                                "gpuSurfaces": snapshot.render_telemetry.gpu_surfaces,
                                                "shmSurfaces": snapshot.render_telemetry.shm_surfaces,
                                                "gpuSwaps": snapshot.render_telemetry.gpu_swaps,
                                                "shmCommits": snapshot.render_telemetry.shm_commits,
                                                "gpuFallbacks": snapshot.render_telemetry.gpu_fallbacks,
                                                "lastFallbackReason": snapshot.render_telemetry.last_fallback_reason,
                                                "lastFrameUs": snapshot.render_telemetry.last_frame_us,
                                                "p95FrameUs": snapshot.render_telemetry.p95_frame_us,
                                            },
                                        }))
                                    }
                                    Err(_) => Err("backend services busy".to_owned()),
                                },
                                Err(error) => Err(error),
                            },
                            None => Err("UI status unavailable".to_owned()),
                        },
                        "session" => match args.trim() {
                            action @ ("shutdown"
                            | "logout"
                            | "reboot"
                            | "reboot-uefi"
                            | "reboot_uefi"
                            | "suspend"
                            | "lock-and-suspend"
                            | "lock_and_suspend"
                            | "hibernate") => {
                                let normalized = match action {
                                    "reboot-uefi" => "reboot_uefi",
                                    "lock-and-suspend" => "lock_and_suspend",
                                    other => other,
                                };
                                if is_locked() {
                                    Err("cannot perform session action while session is locked".to_owned())
                                } else if let Some(host) = ui.as_deref() {
                                    host.dispatch_action(&format!("session {normalized}"))
                                        .map(|_| json!({"action": normalized, "message": "action dispatched"}))
                                } else if matches!(normalized, "shutdown" | "logout") {
                                    shutdown.store(true, Ordering::Release);
                                    Ok(json!({"action": normalized, "message": "shutting down"}))
                                } else {
                                    Err("UI action requested without a UI delegate".to_owned())
                                }
                            }
                            "lock" => match ui.as_deref() {
                                Some(host) => host
                                    .dispatch_action("session lock")
                                    .map(|_| json!({"action": "lock", "message": "action dispatched"})),
                                None => Err("UI action requested without a UI delegate".to_owned()),
                            },
                            "menu" => {
                                if is_locked() {
                                    Err("cannot open session menu while session is locked".to_owned())
                                } else {
                                    match ui.as_deref() {
                                        Some(host) => host
                                            .dispatch_action("session menu")
                                            .map(|_| json!({"action": "menu", "message": "action dispatched"})),
                                        None => Err("UI action requested without a UI delegate".to_owned()),
                                    }
                                }
                            }
                            "" => Err("session requires an action".to_owned()),
                            other => Err(format!("invalid session action: {other}")),
                        },
                        "config-get" | "config-set" | "config-reload" => {
                            if matches!(name, "config-get" | "config-set") && is_locked() {
                                Err(format!("{name} refused while session is locked"))
                            } else {
                                match backends.try_borrow_mut() {
                                    Ok(mut services) => match services.config.handle_ipc(name, args) {
                                        Some(response) if response.starts_with("error: ") => {
                                            Err(response.trim().strip_prefix("error: ").unwrap_or(response.trim()).to_owned())
                                        }
                                        Some(response) => {
                                            if matches!(name, "config-set" | "config-reload") {
                                                if let Some(host) = ui.as_deref() {
                                                    let _ = host.dispatch_action("config-reload");
                                                }
                                            }
                                            Ok(json!({"response": response.trim()}))
                                        },
                                        None => Err("configuration handler unavailable".to_owned()),
                                    },
                                    Err(_) => Err("backend services busy".to_owned()),
                                }
                            }
                        }
                        "notification-dnd-status" => match backends.try_borrow() {
                            Ok(services) => Ok(json!({"enabled": services.notifications.dnd()})),
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "notification-dnd-set" => match backends.try_borrow_mut() {
                            Ok(mut services) => {
                                let parts: Vec<_> = args.split_whitespace().collect();
                                if parts.len() != 1 {
                                    return "error: notification-dnd-set requires <on|off|true|false|1|0>\n".to_owned();
                                }
                                let enabled = match parts[0] {
                                    "true" | "1" | "on" => true,
                                    "false" | "0" | "off" => false,
                                    _ => return "error: invalid value (use on/off, true/false, 1/0)\n".to_owned(),
                                };
                                services.notifications.set_dnd(enabled);
                                if let Some(host) = ui.as_deref() {
                                    let _ = host.dispatch_action(&format!("dnd {enabled}"));
                                }
                                Ok(json!({"enabled": services.notifications.dnd()}))
                            }
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "notification-dnd-toggle" => match backends.try_borrow_mut() {
                            Ok(mut services) => {
                                let enabled = !services.notifications.dnd();
                                services.notifications.set_dnd(enabled);
                                if let Some(host) = ui.as_deref() {
                                    let _ = host.dispatch_action(&format!("dnd {enabled}"));
                                }
                                Ok(json!({"enabled": enabled}))
                            }
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "notification-clear-active" => match backends.try_borrow_mut() {
                            Ok(mut services) => {
                                let ids: Vec<_> = services.notifications.all().iter().map(|notification| notification.id).collect();
                                let count = ids.iter().filter(|id| services.notifications.close(**id, kaze_notification::CloseReason::Dismissed)).count();
                                if let Some(host) = ui.as_deref() {
                                    let _ = host.dispatch_action("notifications-clear-active");
                                }
                                Ok(json!({"cleared": count}))
                            }
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "notification-clear-history" => {
                            if is_locked() {
                                Err("notification-clear-history refused while session is locked".to_owned())
                            } else {
                                match backends.try_borrow_mut() {
                                    Ok(mut services) => {
                                        services.notifications.clear_history();
                                        if let Some(host) = ui.as_deref() {
                                            let _ = host.dispatch_action("notifications-clear-history");
                                        }
                                        Ok(json!({"message": "notification history cleared"}))
                                    }
                                    Err(_) => Err("backend services busy".to_owned()),
                                }
                            }
                        }
                        "notification-show" => match backends.try_borrow_mut() {
                            Ok(mut services) => {
                                match parse_notification_show_args(args) {
                                    Err(error) => Err(error),
                                    Ok((app_name, summary, body, urgency, timeout)) => {
                                        let id = services.notifications.add_or_replace(kaze_notification::NotificationRequest {
                                            origin: kaze_notification::Origin::Internal,
                                            app_name,
                                            summary: summary.clone(),
                                            body: body.clone(),
                                            urgency,
                                            timeout,
                                            persist_in_history: true,
                                            ..Default::default()
                                        }, Instant::now(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64);
                                        let response = json!({"id": id});
                                        match ui.as_deref() {
                                            Some(host) => host.dispatch_action(&format!("notification-add {id}\t{summary}\t{body}")).map(|_| response),
                                            None => Ok(response),
                                        }
                                    }
                                }
                            }
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "notification-list" => {
                            if is_locked() {
                                Err("notification-list refused while session is locked".to_owned())
                            } else {
                                match backends.try_borrow_mut() {
                                    Ok(mut services) => {
                                        services.notifications.expire(Instant::now());
                                        Ok(json!({"notifications": services.notifications.all()}))
                                    }
                                    Err(_) => Err("backend services busy".to_owned()),
                                }
                            }
                        }
                        "notification-invoke-latest" => {
                            if is_locked() {
                                Err("notification-invoke-latest refused while session is locked".to_owned())
                            } else {
                                match ui.as_deref() {
                                    Some(host) => host
                                        .dispatch_action("notification-invoke-latest")
                                        .map(|_| json!({})),
                                    None => Ok(json!({})),
                                }
                            }
                        }
                        "notification-dismiss" => {
                            if is_locked() {
                                Err("notification-dismiss refused while session is locked".to_owned())
                            } else {
                                match (args.trim().parse::<u32>(), backends.try_borrow_mut()) {
                                    (Ok(id), Ok(mut services)) => {
                                        let dismissed = services.notifications.close(id, kaze_notification::CloseReason::Dismissed);
                                        if let Some(host) = ui.as_deref() {
                                            let _ = host.dispatch_action(&format!("notification-dismiss {id}"));
                                        }
                                        Ok(json!({"dismissed": dismissed}))
                                    }
                                    (Err(_), _) => Err("notification-dismiss requires an id".to_owned()),
                                    (_, Err(_)) => Err("backend services busy".to_owned()),
                                }
                            }
                        }
                        "wallpaper-get" => {
                            if is_locked() {
                                Err("wallpaper-get refused while session is locked".to_owned())
                            } else {
                                match backends.try_borrow() {
                                    Ok(services) => {
                                        let state = services.config.wallpaper();
                                        let connector = args.trim();
                                        let path = if connector.is_empty() {
                                            &state.default_path
                                        } else {
                                            state
                                                .monitor_paths
                                                .get(connector)
                                                .unwrap_or(&state.default_path)
                                        };
                                        Ok(json!({"path": path}))
                                    }
                                    Err(_) => Err("backend services busy".to_owned()),
                                }
                            }
                        }
                        "wallpaper-set" => {
                            if is_locked() {
                                Err("wallpaper-set refused while session is locked".to_owned())
                            } else {
                                match parse_wallpaper_set_args(args) {
                                    Err(err) => Err(err),
                                    Ok((connector, path)) => {
                                        if path.starts_with("color:")
                                            && kaze_shell_bar::wallpaper::parse_solid_color(&path).is_none()
                                        {
                                            Err("invalid solid color wallpaper".to_owned())
                                        } else {
                                            match backends.try_borrow_mut() {
                                                Ok(mut services) => services
                                                    .config
                                                    .set_wallpaper_path(connector.as_deref(), &path)
                                                    .map(|_| {
                                                        if let Some(host) = ui.as_deref() {
                                                            let action = match connector.as_deref() {
                                                                Some(conn) => format!("wallpaper-set {conn} {path}"),
                                                                None => format!("wallpaper-set {path}"),
                                                            };
                                                            let _ = host.dispatch_action(&action);
                                                        }
                                                        json!({"path": path})
                                                    })
                                                    .map_err(|error| error.to_string()),
                                                Err(_) => Err("backend services busy".to_owned()),
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        "caffeine-status" => match backends.try_borrow() {
                            Ok(services) => Ok(json!({"enabled": services.idle.inhibited()})),
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "caffeine-enable" | "caffeine-disable" | "caffeine-toggle" => {
                            if is_locked() {
                                Err(format!("{name} refused while session is locked"))
                            } else if !args.trim().is_empty() {
                                Err(format!("{name} takes no arguments"))
                            } else {
                                let desired = match name {
                                    "caffeine-enable" => Some(true),
                                    "caffeine-disable" => Some(false),
                                    _ => None,
                                };
                                let action = match desired {
                                    Some(true) => "caffeine true",
                                    Some(false) => "caffeine false",
                                    None => "caffeine-toggle",
                                };
                                let ui_result = if let Some(host) = ui.as_deref() {
                                    host.dispatch_action(action)
                                } else {
                                    Ok(())
                                };
                                match ui_result {
                                    Err(err) => Err(err),
                                    Ok(()) => match backends.try_borrow_mut() {
                                        Ok(mut services) => {
                                            let target = desired.unwrap_or_else(|| !services.idle.inhibited());
                                            if !services.aux_wayland_idle || ui.is_none() {
                                                services.idle.set_manual_inhibited(
                                                    target,
                                                    Instant::now(),
                                                    &mut NoopIdleNotifier,
                                                );
                                                Ok(json!({"enabled": services.idle.inhibited()}))
                                            } else {
                                                Ok(json!({"enabled": target}))
                                            }
                                        }
                                        Err(_) => Err("backend services busy".to_owned()),
                                    },
                                }
                            }
                        }
                        "log-level-set" | "log-level-status" => {
                            if name == "log-level-set" && is_locked() {
                                Err("log-level-set refused while session is locked".to_owned())
                            } else if name == "log-level-set" {
                                if let Some(level) = kaze_core::core::log::parse_log_level(args.trim()) {
                                    kaze_core::core::log::set_log_level(level);
                                    let current = kaze_core::core::log::log_level_name(
                                        kaze_core::core::log::current_log_level(),
                                    );
                                    Ok(json!({"level": current}))
                                } else {
                                    Err("expected debug, info, warn, or error".to_owned())
                                }
                            } else {
                                let current = kaze_core::core::log::log_level_name(
                                    kaze_core::core::log::current_log_level(),
                                );
                                Ok(json!({"level": current}))
                            }
                        },
                        "theme-mode-get" | "theme-mode-set" | "theme-mode-toggle" => if name != "theme-mode-get" && is_locked() {
                            Err(format!("{name} refused while session is locked"))
                        } else {
                            match backends.try_borrow_mut() {
                            Ok(mut services) => {
                                let current = format!("{:?}", services.config.config().theme.mode).to_ascii_lowercase();
                                let resolved_current = if current == "auto" {
                                    ui.as_deref()
                                        .and_then(|host| host.status_snapshot().ok())
                                        .map(|s| s.resolved_theme_mode)
                                        .filter(|m| matches!(m.as_str(), "dark" | "light"))
                                        .unwrap_or_else(|| {
                                            if crate::live_features::LiveFeatures::resolve_app_theme_dark(
                                                services.config.config(),
                                            ) {
                                                "dark".to_owned()
                                            } else {
                                                "light".to_owned()
                                            }
                                        })
                                } else {
                                    current
                                };
                                let next = match name {
                                    "theme-mode-get" => resolved_current,
                                    "theme-mode-set" => args.trim().to_owned(),
                                    _ if resolved_current == "light" => "dark".to_owned(),
                                    _ => "light".to_owned(),
                                };
                                if !matches!(next.as_str(), "dark" | "light" | "auto") {
                                    Err("invalid theme mode; expected dark, light, or auto".to_owned())
                                } else if name == "theme-mode-get" {
                                    Ok(json!({"mode": next}))
                                } else {
                                    services.config.set_override(&["theme", "mode"], toml::Value::String(next.clone())).map_err(|error| error.to_string()).map(|_| {
                                        if let Some(host) = ui.as_deref() {
                                            let _ = host.dispatch_action(&format!("theme-mode {next}"));
                                        }
                                        json!({"mode": next})
                                    })
                                }
                            }
                            Err(_) => Err("backend services busy".to_owned()),
                        }
                        },
                        "bluetooth-status" | "bluetooth-toggle" | "bluetooth-set" | "bluetooth-enable" | "bluetooth-disable" => {
                            if name != "bluetooth-status" && is_locked() {
                                Err(format!("{name} refused while session is locked"))
                            } else {
                            if name == "bluetooth-enable" && !args.trim().is_empty() {
                                return "error: bluetooth-enable takes no arguments\n".to_owned();
                            }
                            if name == "bluetooth-disable" && !args.trim().is_empty() {
                                return "error: bluetooth-disable takes no arguments\n".to_owned();
                            }
                            let enabled = match name {
                                "bluetooth-toggle" => None,
                                "bluetooth-enable" => Some(true),
                                "bluetooth-disable" => Some(false),
                                "bluetooth-set" => match args.trim() {
                                    "on" | "true" | "1" => Some(true),
                                    "off" | "false" | "0" => Some(false),
                                    _ => return "error: bluetooth-set requires <on|off>\n".to_owned(),
                                },
                                _ => None,
                            };
                            if name == "bluetooth-status" && !args.trim().is_empty() {
                                Err("bluetooth-status takes no arguments".to_owned())
                            } else if name == "bluetooth-toggle" && !args.trim().is_empty() {
                                Err("bluetooth-toggle takes no arguments".to_owned())
                            } else if name == "bluetooth-status" {
                                match ui.as_deref().and_then(|host| host.status_snapshot().ok()) {
                                    Some(snap) if snap.bluetooth_available => Ok(json!({
                                        "powered": snap.bluetooth_powered,
                                        "connected": snap.bluetooth_connected,
                                    })),
                                    _ => Err("bluetooth state unavailable".to_owned()),
                                }
                            } else if let Some(host) = ui.as_deref() {
                                let action = match enabled {
                                    Some(value) => format!("bluetooth-set {value}"),
                                    None => "bluetooth-toggle".to_owned(),
                                };
                                host.dispatch_action(&action).map(|_| json!({}))
                            } else {
                                Err("bluetooth state unavailable".to_owned())
                            }
                            }
                        }
                        "nightlight-status" => match ui.as_deref().and_then(|h| h.status_snapshot().ok()) {
                            Some(snap) => Ok(json!({
                                "enabled": snap.nightlight_active,
                                "forced": snap.nightlight_forced,
                                "kelvin": snap.nightlight_kelvin,
                            })),
                            None => match backends.try_borrow() {
                                Ok(services) => Ok(json!({"enabled": services.config.config().nightlight.enabled})),
                                Err(_) => Err("backend services busy".to_owned()),
                            },
                        },
                        "nightlight-temperature-set" => {
                            if is_locked() {
                                Err("nightlight-temperature-set refused while session is locked".to_owned())
                            } else {
                                match args.trim().parse::<u32>() {
                                    Ok(value) if (1000..=10000).contains(&value) => {
                                        if let Some(host) = ui.as_deref() {
                                            host.dispatch_action(&format!("nightlight-temperature-set {value}")).map(|_| json!({"temperature": value}))
                                        } else {
                                            Ok(json!({"temperature": value}))
                                        }
                                    }
                                    _ => Err("nightlight-temperature-set requires <kelvin> between 1000 and 10000".to_owned()),
                                }
                            }
                        }
                        "nightlight-set" | "nightlight-enable" | "nightlight-disable" => {
                            if is_locked() {
                                Err(format!("{name} refused while session is locked"))
                            } else {
                                let enabled = match name {
                                    "nightlight-enable" => Some(true),
                                    "nightlight-disable" => Some(false),
                                    _ => match args.trim() {
                                        "on" | "true" | "1" => Some(true),
                                        "off" | "false" | "0" => Some(false),
                                        _ => return "error: nightlight-set requires <on|off>\n".to_owned(),
                                    },
                                };
                                match ui.as_deref() {
                                    Some(host) => {
                                        let target_val = enabled.unwrap_or(false);
                                        let arg = if target_val { "on" } else { "off" };
                                        host.dispatch_action(&format!("nightlight-set {arg}"))
                                            .map(|_| json!({"enabled": target_val}))
                                    }
                                    None => Err("UI action requested without a UI delegate".to_owned()),
                                }
                            }
                        }
                        "nightlight-temperature-clear" => {
                            if is_locked() {
                                Err("nightlight-temperature-clear refused while session is locked".to_owned())
                            } else {
                                match ui.as_deref() {
                                    Some(host) => host.dispatch_action("nightlight-temperature-clear").map(|_| json!({})),
                                    None => Err("UI action requested without a UI delegate".to_owned()),
                                }
                            }
                        }
                        "get-color-scheme" | "color-scheme-get" => match backends.try_borrow() {
                            Ok(services) => {
                                let theme = &services.config.config().theme;
                                Ok(json!({"scheme": format!("{} {}", match theme.source {
                                    kaze_config::config_types::PaletteSource::Builtin => "builtin",
                                    kaze_config::config_types::PaletteSource::Wallpaper => "wallpaper",
                                    kaze_config::config_types::PaletteSource::Community => "community",
                                    kaze_config::config_types::PaletteSource::Custom => "custom",
                                }, match theme.source {
                                    kaze_config::config_types::PaletteSource::Builtin => &theme.builtin_palette,
                                    kaze_config::config_types::PaletteSource::Wallpaper => &theme.wallpaper_scheme,
                                    kaze_config::config_types::PaletteSource::Community => &theme.community_palette,
                                    kaze_config::config_types::PaletteSource::Custom => &theme.custom_palette,
                                })}))
                            }
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "color-scheme-set" | "set-color-scheme" => {
                            if is_locked() {
                                Err("color-scheme-set refused while session is locked".to_owned())
                            } else {
                                let mut parts = args.split_whitespace();
                                let source = parts.next().unwrap_or("");
                                let selection = parts.collect::<Vec<_>>().join(" ");
                                let palette_source = match source {
                                    "builtin" => Some(kaze_config::config_types::PaletteSource::Builtin),
                                    "wallpaper" => Some(kaze_config::config_types::PaletteSource::Wallpaper),
                                    "community" => Some(kaze_config::config_types::PaletteSource::Community),
                                    "custom" => Some(kaze_config::config_types::PaletteSource::Custom),
                                    _ => None,
                                };
                                match palette_source {
                                    None => Err("color-scheme-set requires <builtin|wallpaper|community|custom> <name>".to_owned()),
                                    Some(_) if selection.is_empty() => Err("color-scheme-set requires a scheme name".to_owned()),
                                    Some(palette_source) => match backends.try_borrow_mut() {
                                        Ok(mut services) => {
                                            let custom_dir = kaze_theme::custom_palettes::custom_palette_dir(&services.config_root);
                                            let candidate = services.config.override_context().set_theme_color_scheme(
                                                palette_source,
                                                &selection,
                                                &custom_dir,
                                            );
                                            match services.config.commit_override_candidate(candidate) {
                                                Ok(_) => {
                                                    if let Some(host) = ui.as_deref() {
                                                        let _ = host.dispatch_action("config-reload");
                                                    }
                                                    Ok(json!({"scheme": format!("{} {}", palette_source.as_str(), selection)}))
                                                }
                                                Err(error) => Err(error.to_string()),
                                            }
                                        }
                                        Err(_) => Err("backend services busy".to_owned()),
                                    },
                                }
                            }
                        }
                        "color-scheme-wallpaper-tonal" | "color-scheme-wallpaper-vibrant" | "apply-templates" | "templates-apply" => {
                            if is_locked() {
                                Err(format!("{name} refused while session is locked"))
                            } else if let Some(host) = ui.as_deref() {
                                host.dispatch_action(name).map(|_| json!({}))
                            } else {
                                Err("UI action requested without a UI delegate".to_owned())
                            }
                        },
                        "brightness-list-backlight-devices" => {
                            let mut devices: Vec<String> = std::fs::read_dir("/sys/class/backlight")
                                .ok()
                                .into_iter()
                                .flatten()
                                .filter_map(Result::ok)
                                .filter(|entry| {
                                    let p = entry.path();
                                    p.join("brightness").is_file() && p.join("max_brightness").is_file()
                                })
                                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                                .collect();
                            devices.sort();
                            Ok(json!({"devices": devices}))
                        }
                        "layout-status" => match ui.as_deref() {
                            Some(host) => host
                                .status_snapshot()
                                .map(|snapshot| json!({"preset": snapshot.layout_preset})),
                            None => Err("UI status unavailable".to_owned()),
                        },
                        "layout-set" => {
                            if is_locked() {
                                Err("layout-set refused while session is locked".to_owned())
                            } else {
                                let raw = args.trim();
                                match canonical_layout_preset(raw) {
                                    Some(canonical) => match ui.as_deref() {
                                        Some(host) => host
                                            .dispatch_action(&format!("layout-set {canonical}"))
                                            .map(|_| json!({"preset": canonical})),
                                        None => {
                                            Err("UI action requested without a UI delegate"
                                                .to_owned())
                                        }
                                    },
                                    None => Err(format!(
                                        "unknown layout preset '{raw}' (expected: island, zentui, swiss, ghost)"
                                    )),
                                }
                            }
                        }
                        "timer" => {
                            if is_locked() {
                                Err("timer refused while session is locked".to_owned())
                            } else {
                                match kaze_core::util::string_utils::split_shell_words(args) {
                                    Err(err) => Err(err.to_string()),
                                    Ok(words) => {
                                        let sub = words.first().map(String::as_str).unwrap_or("status");
                                        match sub {
                                            "status" => match ui.as_deref() {
                                                Some(host) => host.status_snapshot().map(|snapshot| {
                                                    let st = if snapshot.timer_status.state.is_empty() {
                                                        "idle"
                                                    } else {
                                                        snapshot.timer_status.state.as_str()
                                                    };
                                                    json!({
                                                        "state": st,
                                                        "remaining_secs": snapshot.timer_status.remaining_secs,
                                                        "total_secs": snapshot.timer_status.total_secs,
                                                        "label": snapshot.timer_status.label,
                                                        "dnd_managed": snapshot.timer_status.dnd_managed,
                                                    })
                                                }),
                                                None => Err("UI status unavailable".to_owned()),
                                            },
                                            "start" => match parse_timer_start_args(&words[1..]) {
                                                Ok((secs, dnd, label)) => {
                                                    let payload = json!({
                                                        "secs": secs,
                                                        "dnd": dnd,
                                                        "label": label,
                                                    });
                                                    match ui.as_deref() {
                                                        Some(host) => host
                                                            .dispatch_action(&format!(
                                                                "timer-start {payload}"
                                                            ))
                                                            .map(|_| {
                                                                json!({"message": "timer started"})
                                                            }),
                                                        None => Err(
                                                            "UI action requested without a UI delegate"
                                                                .to_owned(),
                                                        ),
                                                    }
                                                }
                                                Err(err) => Err(err),
                                            },
                                            "pause" | "resume" | "stop" => match ui.as_deref() {
                                                Some(host) => host
                                                    .dispatch_action(&format!("timer-{sub}"))
                                                    .map(|_| json!({"message": "ok"})),
                                                None => Err(
                                                    "UI action requested without a UI delegate"
                                                        .to_owned(),
                                                ),
                                            },
                                            _ => Err(format!(
                                                "unknown timer subcommand '{sub}' (expected: start, pause, resume, stop, status)"
                                            )),
                                        }
                                    }
                                }
                            }
                        }
                        "panel-open" | "panel-close" | "panel-toggle" | "bar-show" | "bar-hide" | "bar-toggle" | "bar-peek" | "dock-show" | "dock-hide" | "dock-toggle" | "dock-reload" | "bar-auto-hide-set" | "bar-layer-set" | "bar-reserve-toggle" | "desktop-widgets-hide" | "desktop-widgets-show" | "desktop-widgets-toggle" | "desktop-widgets-edit" | "desktop-widgets-toggle-edit" | "desktop-widgets-exit" | "lockscreen-widgets-edit" | "lockscreen-widgets-toggle-edit" | "lockscreen-widgets-exit" | "dpms-off" | "osd-enable" | "osd-disable" | "osd-toggle" | "settings-open" | "settings-close" | "settings-toggle" | "settings-open-widget" | "window-switcher" | "volume-down" | "volume-mute" | "volume-set" | "volume-up" | "brightness-down" | "brightness-set" | "brightness-up" | "workspace-switch" | "power-cycle" | "network-toggle" | "media" | "taskbar-cycle" | "keyboard-layout-cycle" | "color-pick" | "nightlight-toggle" | "nightlight-force-toggle" | "display-status" | "vm-status" | "island-activity" | "island-clear" | "island-toggle" | "layout-next" => {
                            let blocked_when_locked = (name == "window-switcher"
                                && !matches!(args.trim(), "close" | "hide"))
                                || matches!(
                                    name,
                                    "panel-open"
                                        | "panel-toggle"
                                        | "bar-show"
                                        | "bar-hide"
                                        | "bar-toggle"
                                        | "bar-peek"
                                        | "bar-auto-hide-set"
                                        | "bar-layer-set"
                                        | "bar-reserve-toggle"
                                        | "dock-show"
                                        | "dock-hide"
                                        | "dock-toggle"
                                        | "dock-reload"
                                        | "desktop-widgets-show"
                                        | "desktop-widgets-hide"
                                        | "desktop-widgets-toggle"
                                        | "desktop-widgets-edit"
                                        | "desktop-widgets-toggle-edit"
                                        | "lockscreen-widgets-edit"
                                        | "lockscreen-widgets-toggle-edit"
                                        | "osd-enable"
                                        | "osd-disable"
                                        | "osd-toggle"
                                        | "settings-open"
                                        | "settings-toggle"
                                        | "settings-open-widget"
                                        | "workspace-switch"
                                        | "power-cycle"
                                        | "network-toggle"
                                        | "taskbar-cycle"
                                        | "color-pick"
                                        | "nightlight-toggle"
                                        | "nightlight-force-toggle"
                                        | "island-toggle"
                                        | "layout-next"
                                );
                            if blocked_when_locked && is_locked() {
                                Err(format!("{name} refused while session is locked"))
                            } else {
                                let action_name = match name {
                                    "volume-set" => "audio-volume-set",
                                    "volume-mute" => "audio-mute-toggle",
                                    "volume-down" => "audio-volume-down",
                                    "volume-up" => "audio-volume-up",
                                    _ => name,
                                };
                                let action = if args.is_empty() { action_name.to_owned() } else { format!("{action_name} {args}") };
                                match ui.as_deref() {
                                    Some(host) => host.dispatch_action(&action).map(|_| json!({"message": "action dispatched"})),
                                    None => Err("UI action requested without a UI delegate".to_owned()),
                                }
                            }
                        }
                        "screenshot-annotate" | "annotate" => {
                            if is_locked() {
                                Err("screenshot refused while session is locked".to_owned())
                            } else {
                                let caller_cwd = IpcService::current_caller_cwd();
                                let caller_cwd_path = caller_cwd.as_deref().map(Path::new);
                                let defaults = backends
                                    .try_borrow()
                                    .map(|s| {
                                        crate::live_features::LiveFeatures::screenshot_output_options_from_config(
                                            s.config.config(),
                                        )
                                    })
                                    .unwrap_or_default();
                                match kaze_capture::screenshot_service::parse_screenshot_ipc_request(
                                    args,
                                    defaults,
                                    caller_cwd_path,
                                ) {
                                    Err(err) => Err(err.to_string()),
                                    Ok(request) => {
                                        if name == "screenshot-annotate" && !request.target.is_empty() {
                                            Err("screenshot-annotate does not accept positional arguments".to_owned())
                                        } else if let Some(host) = ui.as_deref() {
                                            let action = if name == "annotate" && !request.target.is_empty() {
                                                let target_path = Path::new(&request.target);
                                                let resolved = if target_path.is_relative() {
                                                    caller_cwd_path
                                                        .map_or_else(|| target_path.to_path_buf(), |cwd| cwd.join(target_path))
                                                } else {
                                                    target_path.to_path_buf()
                                                };
                                                format!("annotate {}", resolved.display())
                                            } else if args.trim().is_empty() {
                                                name.to_owned()
                                            } else {
                                                format!("{name} {}", args.trim())
                                            };
                                            host.dispatch_action(&action)
                                                .map(|_| json!({"message": "screenshot annotate dispatched"}))
                                        } else {
                                            Err("UI action requested without a UI delegate".to_owned())
                                        }
                                    }
                                }
                            }
                        }
                        "screenshot-fullscreen" | "screenshot-region" | "screenshot-window" => {
                            if is_locked() {
                                Err("screenshot refused while session is locked".to_owned())
                            } else {
                                let caller_cwd = IpcService::current_caller_cwd();
                                let caller_cwd_path = caller_cwd.as_deref().map(Path::new);
                                let defaults = backends
                                    .try_borrow()
                                    .map(|s| {
                                        crate::live_features::LiveFeatures::screenshot_output_options_from_config(
                                            s.config.config(),
                                        )
                                    })
                                    .unwrap_or_default();
                                match kaze_capture::screenshot_service::parse_screenshot_ipc_request(
                                    args,
                                    defaults,
                                    caller_cwd_path,
                                ) {
                                    Err(err) => Err(err.to_string()),
                                    Ok(request) => {
                                        let mode = name.strip_prefix("screenshot-").unwrap_or("fullscreen");
                                        if matches!(mode, "region" | "window") && !request.target.is_empty() {
                                            Err(format!("{name} does not accept positional arguments"))
                                        } else if mode == "region" && request.options.geom_only {
                                            match ui.as_deref() {
                                                Some(host) => match host.request_region_geom() {
                                                    Ok(rx) => {
                                                        kaze_ipc::defer_current_reply(rx);
                                                        Ok(json!({"message": "region geom deferred"}))
                                                    }
                                                    Err(err) => Err(err),
                                                },
                                                None => Err("UI action requested without a UI delegate".to_owned()),
                                            }
                                        } else if mode == "region" && ui.is_some() {
                                            let action = if args.trim().is_empty() {
                                                "screenshot-region".to_owned()
                                            } else {
                                                format!("screenshot-region {}", args.trim())
                                            };
                                            match ui.as_deref() {
                                                Some(host) => host
                                                    .dispatch_action(&action)
                                                    .map(|_| json!({"message": "screenshot region dispatched"})),
                                                None => Err("UI action requested without a UI delegate".to_owned()),
                                            }
                                        } else if request.options.save_only_path.is_some() {
                                            if SCREENSHOT_IN_FLIGHT
                                                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                                                .is_err()
                                            {
                                                Err("screenshot already in progress".to_owned())
                                            } else {
                                                let _guard = ScreenshotInFlightGuard;
                                                let mut features = crate::live_features::LiveFeatures::new_headless();
                                                features
                                                    .take_screenshot(mode, &request)
                                                    .map(|path| json!({"path": path.display().to_string()}))
                                            }
                                        } else if request.options.save_only_path.is_none()
                                            && args.trim().is_empty()
                                            && ui.is_some()
                                        {
                                            match ui.as_deref() {
                                                Some(host) => host
                                                    .dispatch_action(name)
                                                    .map(|_| json!({"message": "screenshot dispatched"})),
                                                None => Err("UI action requested without a UI delegate".to_owned()),
                                            }
                                        } else if SCREENSHOT_IN_FLIGHT
                                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                                            .is_err()
                                        {
                                            Err("screenshot already in progress".to_owned())
                                        } else {
                                            let mode = mode.to_owned();
                                            std::thread::spawn(move || {
                                                let _guard = ScreenshotInFlightGuard;
                                                let mut features = crate::live_features::LiveFeatures::new_headless();
                                                let _ = features.take_screenshot(&mode, &request);
                                            });
                                            Ok(json!({"message": "screenshot dispatched"}))
                                        }
                                    }
                                }
                            }
                        }
                        "workspace-alert-status" => {
                            if is_locked() {
                                Err("workspace-alert-status refused while session is locked".to_owned())
                            } else {
                                match args.trim().is_empty() {
                                    false => Err("workspace-alert-status takes no arguments".to_owned()),
                                    true => match ui.as_deref() {
                                        Some(host) => host.status_snapshot().map(|snapshot| json!({"alerts": snapshot.workspace_alerts})),
                                        None => Err("UI action requested without a UI delegate".to_owned()),
                                    },
                                }
                            }
                        }
                        "workspace-alert-add" | "workspace-alert-add-window" | "workspace-alert-clear" | "workspace-alert-clear-all" => {
                            if is_locked() {
                                Err(format!("{name} refused while session is locked"))
                            } else {
                                let parts: Vec<_> = args.split_whitespace().collect();
                                let validation = match name {
                                    "workspace-alert-add" if args.trim().is_empty() => Some("workspace-alert-add requires <workspace>"),
                                    "workspace-alert-add-window" if parts.len() != 1 => Some("workspace-alert-add-window requires <window-id>"),
                                    "workspace-alert-clear" if args.trim().is_empty() => Some("workspace-alert-clear requires <workspace>"),
                                    "workspace-alert-clear-all" if !parts.is_empty() => Some("workspace-alert-clear-all takes no arguments"),
                                    _ => None,
                                };
                                if let Some(message) = validation {
                                    Err(message.to_owned())
                                } else {
                                    let action = if args.is_empty() { name.to_owned() } else { format!("{name} {args}") };
                                    match ui.as_deref() {
                                        Some(host) => host.dispatch_action(&action).map(|_| json!({})),
                                        None => Err("UI action requested without a UI delegate".to_owned()),
                                    }
                                }
                            }
                        }
                        "volume-osd" => {
                            let parts: Vec<_> = args.split_whitespace().collect();
                            if parts.len() > 1 {
                                Err("volume-osd accepts at most one optional [value]".to_owned())
                            } else if parts
                                .first()
                                .is_some_and(|value| {
                                    !value
                                        .parse::<f32>()
                                        .is_ok_and(|n| n.is_finite() && (0.0..=150.0).contains(&n))
                                })
                            {
                                Err("invalid volume value".to_owned())
                            } else if let Some(host) = ui.as_deref() {
                                let act = if args.trim().is_empty() {
                                    "audio-volume-osd".to_owned()
                                } else {
                                    format!("audio-volume-osd {}", args.trim())
                                };
                                host.dispatch_action(&act).map(|_| json!({}))
                            } else {
                                Ok(json!({}))
                            }
                        }
                        "brightness-osd" => {
                            let parts: Vec<_> = args.split_whitespace().collect();
                            if parts.len() > 1 {
                                Err("brightness-osd accepts at most one optional [value]".to_owned())
                            } else if parts
                                .first()
                                .is_some_and(|v| !v.parse::<f32>().is_ok_and(|n| (0.0..=100.0).contains(&n)))
                            {
                                Err("invalid brightness value".to_owned())
                            } else if let Some(host) = ui.as_deref() {
                                let act = if args.trim().is_empty() {
                                    "brightness-osd".to_owned()
                                } else {
                                    format!("brightness-osd {}", args.trim())
                                };
                                host.dispatch_action(&act).map(|_| json!({}))
                            } else {
                                Ok(json!({}))
                            }
                        }
                        "dpms-on" => match ui.as_deref() {
                            Some(host) => host.dispatch_action("dpms-on").map(|_| json!({})),
                            None => Ok(json!({})),
                        },
                        "keyboard-backlight-up" | "keyboard-backlight-down" | "keyboard-backlight-toggle" | "keyboard-backlight-set" => {
                            let action = if args.trim().is_empty() {
                                name.to_owned()
                            } else {
                                format!("{name} {}", args.trim())
                            };
                            match ui.as_deref() {
                                Some(host) => host.dispatch_action(&action).map(|_| json!({})),
                                None => Err("UI action requested without a UI delegate".to_owned()),
                            }
                        }
                        "power-set" => {
                            if is_locked() {
                                Err("power-set refused while session is locked".to_owned())
                            } else {
                                let profile = args.trim();
                                if profile.is_empty() {
                                    Err("power-set requires a profile name".to_owned())
                                } else if let Some(host) = ui.as_deref() {
                                    host.dispatch_action(&format!("power-set {profile}"))
                                        .map(|_| json!({"profile": profile}))
                                } else {
                                    Err("power profile service unavailable".to_owned())
                                }
                            }
                        }
                        "volume-get" => match ui.as_deref().and_then(|h| h.status_snapshot().ok()) {
                            Some(snap) => Ok(json!({
                                "volume": snap.audio_volume,
                                "muted": snap.audio_muted,
                            })),
                            None => Err("UI status unavailable".to_owned()),
                        },
                        "volume-unmute" => match ui.as_deref() {
                            Some(host) => host.dispatch_action("audio-unmute").map(|_| json!({})),
                            None => Err("UI action requested without a UI delegate".to_owned()),
                        },
                        "mic-get" => match ui.as_deref().and_then(|h| h.status_snapshot().ok()) {
                            Some(snap) => Ok(json!({
                                "volume": snap.mic_volume,
                                "muted": snap.mic_muted,
                            })),
                            None => Err("UI status unavailable".to_owned()),
                        },
                        "mic-unmute" => match ui.as_deref() {
                            Some(host) => host.dispatch_action("mic-unmute").map(|_| json!({})),
                            None => Err("UI action requested without a UI delegate".to_owned()),
                        },
                        "network-status" => {
                            if is_locked() {
                                Err("network-status refused while session is locked".to_owned())
                            } else {
                                match ui.as_deref().and_then(|h| h.status_snapshot().ok()) {
                                    Some(snap) => Ok(json!({
                                        "connected": snap.network_connected,
                                        "kind": snap.network_kind,
                                        "ssid": snap.network_ssid,
                                        "wifiEnabled": snap.wifi_enabled,
                                    })),
                                    None => Err("UI status unavailable".to_owned()),
                                }
                            }
                        }
                        "wifi-status" => {
                            if is_locked() {
                                Err("wifi-status refused while session is locked".to_owned())
                            } else {
                                match ui.as_deref().and_then(|h| h.status_snapshot().ok()) {
                                    Some(snap) => Ok(json!({
                                        "enabled": snap.wifi_enabled,
                                        "connected": snap.network_connected,
                                        "ssid": snap.network_ssid,
                                    })),
                                    None => Err("UI status unavailable".to_owned()),
                                }
                            }
                        }
                        "wifi-enable" | "wifi-disable" | "wifi-toggle" | "wifi-scan"
                        | "wifi-disconnect" | "wifi-connect" | "wallpaper-next"
                        | "wallpaper-previous" | "wallpaper-random" | "osd-show"
                        | "settings-open-plugin" | "effects-profile-set" | "plugin" => {
                            if name != "osd-show" && is_locked() {
                                Err(format!("{name} refused while session is locked"))
                            } else {
                                let action = if args.is_empty() {
                                    name.to_owned()
                                } else {
                                    format!("{name} {args}")
                                };
                                match ui.as_deref() {
                                    Some(host) => host.dispatch_action(&action).map(|_| json!({})),
                                    None => Err("UI action requested without a UI delegate".to_owned()),
                                }
                            }
                        }
                        "greeter-sync" => {
                            if is_locked() {
                                Err("greeter-sync refused while session is locked".to_owned())
                            } else {
                                let target = if args.trim().is_empty() {
                                    PathBuf::from("/var/cache/kaze-greeter")
                                } else {
                                    PathBuf::from(args.trim())
                                };
                                crate::cli_dispatch::sync_greeter_to(&target)
                                    .map(|p| json!({"path": p.to_string_lossy()}))
                            }
                        }
                        "clipboard-copy" => {
                            if is_locked() {
                                Err("clipboard-copy refused while session is locked".to_owned())
                            } else {
                                match ui.as_deref() {
                                    Some(host) => host.dispatch_action(&format!("clipboard-copy {args}")).map(|_| {
                                        if let Ok(mut text) = clipboard_text.lock() {
                                            *text = args.to_owned();
                                        }
                                        json!({})
                                    }),
                                    None => Err("UI action requested without a UI delegate".to_owned()),
                                }
                            }
                        }
                        "keyboard-backlight-osd" => {
                            let parts: Vec<_> = args.split_whitespace().collect();
                            if parts.len() > 1 {
                                Err("keyboard-backlight-osd accepts at most one optional [value]".to_owned())
                            } else if parts
                                .first()
                                .is_some_and(|v| !v.parse::<f32>().is_ok_and(|n| (0.0..=100.0).contains(&n)))
                            {
                                Err("invalid keyboard backlight value".to_owned())
                            } else if let Some(host) = ui.as_deref() {
                                let act = if args.trim().is_empty() {
                                    "keyboard-backlight-osd".to_owned()
                                } else {
                                    format!("keyboard-backlight-osd {}", args.trim())
                                };
                                host.dispatch_action(&act).map(|_| json!({}))
                            } else {
                                Ok(json!({}))
                            }
                        },
                        "clipboard-search" => {
                            if is_locked() {
                                Err("clipboard-search refused while session is locked".to_owned())
                            } else {
                                ClipboardSearch::new(args, ui.as_deref(), &backends).and_then(|search| {
                                    if search.archive_enabled {
                                        search.defer(&search_wake, ui.clone())?;
                                        Ok(serde_json::Value::Null)
                                    } else {
                                        Ok(search.run())
                                    }
                                })
                            }
                        },
                        "clipboard-text" => {
                            if is_locked() {
                                Err("clipboard-text refused while session is locked".to_owned())
                            } else if let Some(owned) = ui
                                .as_deref()
                                .and_then(crate::application_ui::UiSurfaceHost::owned_clipboard_selection)
                            {
                                Ok(json!({"text": owned.unwrap_or_default()}))
                            } else {
                                let text = crate::live_features::read_clipboard_text_bounded(1024 * 1024, 500)
                                    .or_else(|| clipboard_text.lock().ok().map(|text| text.clone()))
                                    .unwrap_or_default();
                                Ok(json!({"text": text}))
                            }
                        },
                        "clipboard-clear" => {
                            if is_locked() {
                                Err("clipboard-clear refused while session is locked".to_owned())
                            } else {
                                match ui.as_deref() {
                                    Some(host) => host.dispatch_action("clipboard-clear").map(|_| {
                                        if let Ok(mut text) = clipboard_text.lock() {
                                            text.clear();
                                        }
                                        json!({})
                                    }),
                                    None => Err("UI action requested without a UI delegate".to_owned()),
                                }
                            }
                        },
                        "clipboard-pause" => {
                            if is_locked() {
                                Err("clipboard-pause refused while session is locked".to_owned())
                            } else {
                                let mode = args.trim();
                                match mode {
                                    "status" => match ui.as_deref() {
                                        Some(host) => host
                                            .status_snapshot()
                                            .map(|snap| json!({"paused": snap.clipboard_paused})),
                                        None => Err("UI status unavailable".to_owned()),
                                    },
                                    "" | "toggle" | "on" | "off" | "true" | "false" | "1" | "0" => {
                                        let act = if mode.is_empty() {
                                            "clipboard-pause toggle".to_owned()
                                        } else {
                                            format!("clipboard-pause {mode}")
                                        };
                                        match ui.as_deref() {
                                            Some(host) => host
                                                .dispatch_action(&act)
                                                .and_then(|_| host.status_snapshot())
                                                .map(|snap| json!({"paused": snap.clipboard_paused})),
                                            None => Err(
                                                "UI action requested without a UI delegate"
                                                    .to_owned(),
                                            ),
                                        }
                                    }
                                    _ => Err(format!("invalid clipboard-pause argument: {mode}")),
                                }
                            }
                        },
                        "mic-mute" | "mic-volume-down" | "mic-volume-osd" | "mic-volume-set" | "mic-volume-up" => {
                            let action = if args.is_empty() { name.to_owned() } else { format!("{name} {args}") };
                            match ui.as_deref() {
                                Some(host) => host.dispatch_action(&action).map(|_| json!({})),
                                None => Err("UI action requested without a UI delegate".to_owned()),
                            }
                        }
                        "plugins-list" => {
                            if is_locked() {
                                Err("plugins-list refused while session is locked".to_owned())
                            } else if !args.trim().is_empty() {
                                Err("plugins-list takes no arguments".to_owned())
                            } else {
                                match backends.try_borrow() {
                                    Ok(services) => Ok(list_plugins_json(&services)),
                                    Err(_) => Err("backend services busy".to_owned()),
                                }
                            }
                        }
                        "plugins" => {
                            if is_locked() {
                                Err("plugins refused while session is locked".to_owned())
                            } else {
                                handle_plugins_ipc(args, &backends, ui.as_deref())
                            }
                        }
                        _ => Err("unsupported command".to_owned()),
                    };
                    match result {
                        Ok(value) => match name {
                            "status" => format!("{}\n", value),
                            "layout-status" => format!(
                                "{}\n",
                                value
                                    .get("preset")
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or("island")
                            ),
                            "timer" => {
                                if value.get("state").is_some() {
                                    format!("{value}\n")
                                } else {
                                    "ok\n".to_owned()
                                }
                            }
                            "notification-dnd-status" | "caffeine-status" | "nightlight-status" => {
                                if value.get("enabled").and_then(serde_json::Value::as_bool).unwrap_or(false) { "on\n".to_owned() } else { "off\n".to_owned() }
                            }
                            "log-level-status" => format!("{}\n", value.get("level").and_then(serde_json::Value::as_str).map_or("info", |level| level)),
                            "log-level-set" => "ok\n".to_owned(),
                            "notification-list" => format!("{}\n", value),
                            "clipboard-pause" => {
                                if value
                                    .get("paused")
                                    .and_then(serde_json::Value::as_bool)
                                    .unwrap_or(false)
                                {
                                    "on\n".to_owned()
                                } else {
                                    "off\n".to_owned()
                                }
                            }
                            "clipboard-search" => format_clipboard_search(&value),
                            "clipboard-text" => value.get("text").and_then(serde_json::Value::as_str).unwrap_or("").to_owned(),
                            "brightness-list-backlight-devices" => {
                                let devices: Vec<&str> = value
                                    .get("devices")
                                    .and_then(serde_json::Value::as_array)
                                    .map(|items| {
                                        items
                                            .iter()
                                            .filter_map(serde_json::Value::as_str)
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                if devices.is_empty() {
                                    "(no backlight devices)\n".to_owned()
                                } else {
                                    format!("{}\n", devices.join("\n"))
                                }
                            }
                            "workspace-alert-status" => {
                                let alerts = value.get("alerts").and_then(serde_json::Value::as_array);
                                match alerts {
                                    Some(alerts) if !alerts.is_empty() => format!("{}\n", alerts.iter().filter_map(serde_json::Value::as_str).collect::<Vec<_>>().join("\n")),
                                    _ => "(no workspace alerts)\n".to_owned(),
                                }
                            }
                            "bluetooth-status" => {
                                if value.get("powered").and_then(serde_json::Value::as_bool).unwrap_or(false) {
                                    "on\n".to_owned()
                                } else {
                                    "off\n".to_owned()
                                }
                            }
                            "wifi-status" => {
                                if value.get("enabled").and_then(serde_json::Value::as_bool).unwrap_or(false) {
                                    "on\n".to_owned()
                                } else {
                                    "off\n".to_owned()
                                }
                            }
                            "volume-get" | "mic-get" => {
                                let vol = value.get("volume").and_then(serde_json::Value::as_u64).unwrap_or(0);
                                let muted = value.get("muted").and_then(serde_json::Value::as_bool).unwrap_or(false);
                                if muted {
                                    format!("{vol}% (muted)\n")
                                } else {
                                    format!("{vol}%\n")
                                }
                            }
                            "network-status" => format!("{}\n", value),
                            "config-get" => {
                                format!(
                                    "{}\n",
                                    value
                                        .get("response")
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("")
                                )
                            }
                            "theme-mode-get" => {
                                format!(
                                    "{}\n",
                                    value
                                        .get("mode")
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("dark")
                                )
                            }
                            "wallpaper-get" => {
                                format!(
                                    "{}\n",
                                    value
                                        .get("path")
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("")
                                )
                            }
                            "get-color-scheme" | "color-scheme-get" => {
                                format!(
                                    "{}\n",
                                    value
                                        .get("scheme")
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("")
                                )
                            }
                            "plugins" | "plugins-list" => {
                                if let Some(sources) = value.get("sources").and_then(serde_json::Value::as_array) {
                                    let lines: Vec<String> = sources
                                        .iter()
                                        .filter_map(|s| {
                                            let src_name = s.get("name").and_then(serde_json::Value::as_str)?;
                                            let kind = s.get("kind").and_then(serde_json::Value::as_str).unwrap_or("git");
                                            let location = s.get("location").and_then(serde_json::Value::as_str).unwrap_or("");
                                            let enabled = s.get("enabled").and_then(serde_json::Value::as_bool).unwrap_or(true);
                                            if enabled {
                                                Some(format!("{src_name}\t{kind}\t{location}"))
                                            } else {
                                                Some(format!("{src_name}\t{kind}\t{location}\tdisabled"))
                                            }
                                        })
                                        .collect();
                                    if lines.is_empty() {
                                        "(no plugin sources configured)\n".to_owned()
                                    } else {
                                        format!("{}\n", lines.join("\n"))
                                    }
                                } else if value.get("plugins").is_some() {
                                    let lines: Vec<String> = value
                                        .get("plugins")
                                        .and_then(serde_json::Value::as_array)
                                        .map(|items| {
                                            items
                                                .iter()
                                                .filter_map(|p| {
                                                    let id = p.get("id").and_then(serde_json::Value::as_str)?;
                                                    let enabled = p
                                                        .get("enabled")
                                                        .and_then(serde_json::Value::as_bool)
                                                        .unwrap_or(false);
                                                    let version = p
                                                        .get("version")
                                                        .and_then(serde_json::Value::as_str)
                                                        .unwrap_or("");
                                                    let state = if enabled { "enabled" } else { "disabled" };
                                                    Some(if version.is_empty() {
                                                        format!("{id}\t{state}")
                                                    } else {
                                                        format!("{id}\t{state}\t{version}")
                                                    })
                                                })
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    if lines.is_empty() {
                                        "(no plugins installed)\n".to_owned()
                                    } else {
                                        format!("{}\n", lines.join("\n"))
                                    }
                                } else {
                                    "ok\n".to_owned()
                                }
                            }
                            _ => "ok\n".to_owned(),
                        },
                        Err(message) => format!("error: {message}\n"),
                    }
                }, IpcHandlerOptions::default());
            }
        }
        let _ = schema_msg::msg_command();
        Ok(Self {
            service,
            search_wake,
            socket_path,
        })
    }

    pub fn service(&self) -> &IpcService {
        &self.service
    }
    pub fn service_mut(&mut self) -> &mut IpcService {
        &mut self.service
    }
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }
    pub fn dispatch(&self) {
        use std::io::Read;
        let mut pending = self.search_wake.borrow_mut();
        if pending
            .as_mut()
            .is_some_and(|wake| matches!(wake.read(&mut [0]), Ok(0)))
        {
            pending.take();
        }
        drop(pending);
        self.service.dispatch();
    }
    pub fn append_poll_fds(&self, fds: &mut Vec<kaze_core::core::poll_source::PollFd>) {
        self.service.append_poll_fds(fds);
        if let Some(wake) = self.search_wake.borrow().as_ref() {
            fds.push(kaze_core::core::poll_source::readable(wake.as_raw_fd()));
        }
    }
    pub fn poll_timeout_ms(&self) -> i32 {
        self.service.poll_timeout_ms()
    }
    pub fn dispatch_poll(&self, fds: &[kaze_core::core::poll_source::PollFd]) {
        if self.search_wake.borrow().as_ref().is_some_and(|wake| {
            fds.iter()
                .any(|fd| fd.fd == wake.as_raw_fd() && fd.revents != 0)
        }) {
            self.search_wake.borrow_mut().take();
            self.service.flush_deferred();
        }
        self.service.dispatch_poll(fds);
    }
    pub fn flush_deferred(&self) {
        self.service.flush_deferred();
    }
}

fn looks_like_wallpaper_connector(token: &str) -> bool {
    !token.is_empty()
        && !token.contains('/')
        && !token.starts_with('.')
        && !token.starts_with('~')
        && !token.starts_with("color:")
}

fn parse_wallpaper_set_args(args: &str) -> Result<(Option<String>, String), String> {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        return Err("wallpaper-set requires a path".to_owned());
    }
    let has_quotes = trimmed.contains(['\'', '"', '\\']);
    if let Ok(tokens) = kaze_core::util::string_utils::split_shell_words(trimmed) {
        match tokens.as_slice() {
            [] => return Err("wallpaper-set requires a path".to_owned()),
            [path] if !path.is_empty() => return Ok((None, path.clone())),
            [first, second]
                if !second.is_empty() && (has_quotes || looks_like_wallpaper_connector(first)) =>
            {
                return Ok((Some(first.clone()), second.clone()));
            }
            _ => {}
        }
    }
    if let Some((first, second)) = trimmed.split_once(char::is_whitespace) {
        let second = second.trim().trim_matches('\'');
        if looks_like_wallpaper_connector(first) && !second.is_empty() {
            return Ok((Some(first.to_owned()), second.to_owned()));
        }
    }
    let path = trimmed.trim_matches('\'');
    if path.is_empty() {
        Err("wallpaper-set requires a path".to_owned())
    } else {
        Ok((None, path.to_owned()))
    }
}

fn parse_notification_show_args(
    args: &str,
) -> Result<(String, String, String, kaze_notification::Urgency, i32), String> {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        return Err("notification-show requires <summary> or <json-payload>".to_owned());
    }
    if trimmed.starts_with('{') {
        let value = serde_json::from_str::<serde_json::Value>(trimmed)
            .map_err(|_| "notification-show JSON payload must be an object".to_owned())?;
        let object = value
            .as_object()
            .ok_or_else(|| "notification-show JSON payload must be an object".to_owned())?;
        let string_field = |key: &str| -> Result<Option<String>, String> {
            object
                .get(key)
                .map(|value| {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| format!("notification-show field '{key}' must be a string"))
                })
                .transpose()
        };
        let app_name = string_field("app_name")?.unwrap_or_else(|| "Kaze Shell".to_owned());
        let summary = string_field("summary")?.unwrap_or_default();
        let body = string_field("body")?.unwrap_or_default();
        let urgency = match string_field("urgency")?
            .unwrap_or_else(|| "normal".to_owned())
            .to_ascii_lowercase()
            .as_str()
        {
            "low" => kaze_notification::Urgency::Low,
            "normal" => kaze_notification::Urgency::Normal,
            "critical" => kaze_notification::Urgency::Critical,
            _ => {
                return Err(
                    "notification-show field 'urgency' must be low, normal, or critical".to_owned(),
                )
            }
        };
        let timeout = match object.get("timeout_ms") {
            None => 5000,
            Some(value) => {
                let timeout = value.as_i64().ok_or_else(|| {
                    "notification-show field 'timeout_ms' must be an integer".to_owned()
                })?;
                i32::try_from(timeout)
                    .ok()
                    .filter(|value| *value >= 0)
                    .ok_or_else(|| {
                        "notification-show field 'timeout_ms' must be between 0 and 2147483647"
                            .to_owned()
                    })?
            }
        };
        for key in ["icon", "category", "desktop_entry"] {
            if object.get(key).is_some_and(|value| !value.is_string()) {
                return Err(format!("notification-show field '{key}' must be a string"));
            }
        }
        if summary.trim().is_empty() {
            return Err("notification-show requires a non-empty summary".to_owned());
        }
        return Ok((app_name, summary.trim().to_owned(), body, urgency, timeout));
    }
    let (summary, body) = trimmed.split_once(" -- ").unwrap_or((trimmed, ""));
    if summary.trim().is_empty() {
        return Err("notification-show requires a non-empty summary".to_owned());
    }
    Ok((
        "Kaze Shell".to_owned(),
        summary.trim().to_owned(),
        body.trim().to_owned(),
        kaze_notification::Urgency::Normal,
        5000,
    ))
}

fn plugin_paths_for(
    services: &BackendServices,
) -> kaze_scripting::plugin_source_paths::PluginPaths {
    if services.is_live() {
        kaze_scripting::plugin_source_paths::PluginPaths::default()
    } else {
        kaze_scripting::plugin_source_paths::PluginPaths {
            state: services.state_dir(),
            local: services.config_root.join("plugins"),
        }
    }
}

fn parse_clipboard_search_args(raw: &str) -> Result<(usize, String), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok((25, String::new()));
    }
    let mut rest = trimmed;
    let mut limit = 25usize;
    if let Some(after) = rest
        .strip_prefix("--limit=")
        .or_else(|| rest.strip_prefix("-n="))
    {
        let (num_str, tail) = match after.find(char::is_whitespace) {
            Some(pos) => (&after[..pos], after[pos..].trim()),
            None => (after, ""),
        };
        let parsed = num_str
            .parse::<usize>()
            .map_err(|_| format!("invalid clipboard-search limit: {num_str}"))?;
        if parsed == 0 {
            return Err("clipboard-search limit must be at least 1".to_owned());
        }
        limit = parsed.min(200);
        rest = tail;
    } else if let Some(after) = rest
        .strip_prefix("--limit")
        .filter(|s| s.is_empty() || s.starts_with(char::is_whitespace))
        .or_else(|| {
            rest.strip_prefix("-n")
                .filter(|s| s.is_empty() || s.starts_with(char::is_whitespace))
        })
    {
        let after = after.trim_start();
        let (num_str, tail) = match after.find(char::is_whitespace) {
            Some(pos) => (&after[..pos], after[pos..].trim()),
            None => (after, ""),
        };
        if num_str.is_empty() {
            return Err("clipboard-search requires a number after --limit".to_owned());
        }
        let parsed = num_str
            .parse::<usize>()
            .map_err(|_| format!("invalid clipboard-search limit: {num_str}"))?;
        if parsed == 0 {
            return Err("clipboard-search limit must be at least 1".to_owned());
        }
        limit = parsed.min(200);
        rest = tail;
    }
    Ok((limit, rest.to_owned()))
}

struct ClipboardSearch {
    limit: usize,
    needle: String,
    archive_enabled: bool,
    archive: crate::clipboard_archive::ClipboardArchive,
    live: Vec<(String, bool)>,
}

impl ClipboardSearch {
    fn new(
        raw_args: &str,
        ui: Option<&dyn UiSurfaceHost>,
        backends: &RefCell<BackendServices>,
    ) -> Result<Self, String> {
        let (limit, query) = parse_clipboard_search_args(raw_args)?;
        let services = backends.try_borrow().map_err(|_| "backend services busy")?;
        let cfg = &services.config.config().shell;
        Ok(Self {
            limit,
            needle: query.to_ascii_lowercase(),
            archive_enabled: cfg.clipboard_enabled && cfg.clipboard_text_archive,
            archive: services.clipboard_archive(),
            live: ui
                .filter(|_| cfg.clipboard_enabled)
                .map(UiSurfaceHost::clipboard_history_texts)
                .unwrap_or_default(),
        })
    }

    fn defer(
        self,
        pending: &RefCell<Option<UnixStream>>,
        ui: Option<Arc<dyn UiSurfaceHost>>,
    ) -> Result<(), String> {
        let mut slot = pending.borrow_mut();
        if slot.is_some() {
            return Err("clipboard search already in progress".to_owned());
        }
        let (wake, done) = UnixStream::pair().map_err(|err| err.to_string())?;
        wake.set_nonblocking(true).map_err(|err| err.to_string())?;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("clipboard-search".into())
            .spawn(move || {
                let result = self.run();
                let reply =
                    if ui.is_some_and(|host| host.status_snapshot().map_or(true, |s| s.locked)) {
                        "error: clipboard-search refused while session is locked\n".to_owned()
                    } else {
                        format_clipboard_search(&result)
                    };
                let _ = tx.send(reply);
                drop(done);
            })
            .map_err(|err| err.to_string())?;
        *slot = Some(wake);
        kaze_ipc::defer_current_reply(rx);
        Ok(())
    }

    fn run(self) -> serde_json::Value {
        use crate::clipboard_archive::MAX_SEARCH_RESPONSE_BYTES;
        const _: () = assert!(MAX_SEARCH_RESPONSE_BYTES < kaze_ipc::MAX_IPC_RESPONSE_BYTES);
        let path = self.archive.path.to_string_lossy();
        let mut response = json!({
            "entries": [], "archive_enabled": self.archive_enabled,
            "archive_path": &path[..path.floor_char_boundary(4096)],
        });
        let mut remaining = MAX_SEARCH_RESPONSE_BYTES - response.to_string().len();
        let mut seen = std::collections::HashSet::new();
        let mut entries = Vec::new();
        let live = self
            .live
            .into_iter()
            .filter(|(text, _)| {
                self.needle.is_empty() || text.to_ascii_lowercase().contains(&self.needle)
            })
            .map(|(text, pinned)| (text, pinned, None));
        let archived = std::iter::once_with(|| {
            if !self.archive_enabled {
                return Vec::new();
            }
            self.archive
                .search_archive(&self.needle, (2 * self.limit).min(256))
                .unwrap_or_default()
        })
        .flatten()
        .map(|record| (record.text, false, Some(record.ts)));
        for (mut text, pinned, ts) in live.chain(archived) {
            let max_preview = MAX_SEARCH_RESPONSE_BYTES / 8;
            if text.len() > max_preview {
                text.truncate(text.floor_char_boundary(max_preview));
                text.push_str("...");
            }
            if !seen.insert(text.clone()) {
                continue;
            }
            let source = if ts.is_some() { "archive" } else { "live" };
            let row = json!({"source":source, "pinned":pinned, "ts":ts, "text":text});
            let bytes = row.to_string().len() + 1;
            if bytes >= remaining {
                break;
            }
            remaining -= bytes;
            entries.push(row);
            if entries.len() == self.limit {
                break;
            }
        }
        response["entries"] = serde_json::Value::Array(entries);
        response
    }
}

fn format_clipboard_search(value: &serde_json::Value) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for item in value["entries"].as_array().into_iter().flatten() {
        let source = item["source"].as_str().unwrap_or("live");
        let pin = if item["pinned"] == true { "|pin" } else { "" };
        let text = item["text"].as_str().unwrap_or_default();
        let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let _ = writeln!(out, "[{source}{pin}] {one_line}");
    }
    if out.is_empty() {
        out.push_str("(no matching clipboard entries)\n");
    }
    out
}

fn list_plugins_json(services: &BackendServices) -> serde_json::Value {
    let manager = kaze_scripting::plugin_manager::PluginManager::new(
        plugin_paths_for(services),
        services.config.config().plugins.clone(),
    );
    let (plugins, errors) = manager.list(kaze_scripting::plugin_catalog::CatalogAccess::LocalOnly);
    json!({
        "plugins": plugins.iter().map(|plugin| json!({
            "id": plugin.id,
            "name": plugin.name,
            "source": plugin.source,
            "enabled": plugin.enabled,
            "materialized": plugin.materialized,
            "version": plugin.version,
        })).collect::<Vec<_>>(),
        "errors": errors,
    })
}

fn infer_plugin_source_kind(location: &str) -> kaze_config::config_types::PluginSourceKind {
    if location.starts_with('/')
        || location.starts_with("./")
        || location.starts_with("../")
        || location.starts_with("~/")
        || Path::new(location).exists()
    {
        kaze_config::config_types::PluginSourceKind::Path
    } else {
        kaze_config::config_types::PluginSourceKind::Git
    }
}

fn derive_plugin_source_name(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    let raw = trimmed
        .rsplit('/')
        .next()
        .unwrap_or("source")
        .strip_suffix(".git")
        .unwrap_or_else(|| trimmed.rsplit('/').next().unwrap_or("source"));
    let mut name = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
            name.push(ch.to_ascii_lowercase());
        } else {
            name.push('-');
        }
    }
    let clean = name.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    if clean.is_empty()
        || !kaze_config::config_types::is_valid_plugin_source_name(clean)
        || clean == "local"
    {
        "custom-source".to_owned()
    } else {
        clean.to_owned()
    }
}

fn handle_plugins_ipc(
    args: &str,
    backends: &Rc<RefCell<BackendServices>>,
    ui: Option<&dyn UiSurfaceHost>,
) -> Result<serde_json::Value, String> {
    let tokens =
        kaze_core::util::string_utils::split_shell_words(args).map_err(|e| e.to_string())?;
    let refs: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let mut reload_ui = false;
    let outcome = {
        match refs.as_slice() {
            [] | ["list"] => {
                let services = backends
                    .try_borrow()
                    .map_err(|_| "backend services busy".to_owned())?;
                Ok(list_plugins_json(&services))
            }
            ["list", ..] => Err("plugins list takes no arguments".to_owned()),
            ["enable", id] => {
                let mut services = backends
                    .try_borrow_mut()
                    .map_err(|_| "backend services busy".to_owned())?;
                let mut manager = kaze_scripting::plugin_manager::PluginManager::new(
                    plugin_paths_for(&services),
                    services.config.config().plugins.clone(),
                );
                let _ = manager.enable(id)?;
                let candidate = services
                    .config
                    .override_context()
                    .set_plugin_enabled(id, true);
                services
                    .config
                    .commit_override_candidate(candidate)
                    .map_err(|e| e.to_string())?;
                reload_ui = true;
                Ok(json!({"action": "enable", "id": id}))
            }
            ["enable", ..] => Err("plugins enable requires <author/plugin>".to_owned()),
            ["disable", id] => {
                let mut services = backends
                    .try_borrow_mut()
                    .map_err(|_| "backend services busy".to_owned())?;
                let candidate = services
                    .config
                    .override_context()
                    .set_plugin_enabled(id, false);
                services
                    .config
                    .commit_override_candidate(candidate)
                    .map_err(|e| e.to_string())?;
                let mut manager = kaze_scripting::plugin_manager::PluginManager::new(
                    plugin_paths_for(&services),
                    services.config.config().plugins.clone(),
                );
                let _ = manager.disable(id);
                reload_ui = true;
                Ok(json!({"action": "disable", "id": id}))
            }
            ["disable", ..] => Err("plugins disable requires <author/plugin>".to_owned()),
            ["reload"] | ["reload", _] => {
                reload_ui = true;
                Ok(json!({"action": "reload"}))
            }
            ["reload", ..] => Err("plugins reload accepts at most one [target]".to_owned()),
            ["update"] => {
                let services = backends
                    .try_borrow()
                    .map_err(|_| "backend services busy".to_owned())?;
                let mut manager = kaze_scripting::plugin_manager::PluginManager::new(
                    plugin_paths_for(&services),
                    services.config.config().plugins.clone(),
                );
                let source_names: Vec<String> = services
                    .config
                    .config()
                    .plugins
                    .sources
                    .iter()
                    .filter(|s| s.enabled)
                    .map(|s| s.name.clone())
                    .collect();
                for name in source_names {
                    let _ = manager.update(&name)?;
                }
                reload_ui = true;
                Ok(json!({"action": "update"}))
            }
            ["update", source_name] => {
                let services = backends
                    .try_borrow()
                    .map_err(|_| "backend services busy".to_owned())?;
                let mut manager = kaze_scripting::plugin_manager::PluginManager::new(
                    plugin_paths_for(&services),
                    services.config.config().plugins.clone(),
                );
                let _ = manager.update(source_name)?;
                reload_ui = true;
                Ok(json!({"action": "update", "source": source_name}))
            }
            ["update", ..] => Err("plugins update accepts at most one [source-name]".to_owned()),
            ["source"] | ["source", "list"] => {
                let services = backends
                    .try_borrow()
                    .map_err(|_| "backend services busy".to_owned())?;
                let sources: Vec<serde_json::Value> = services
                    .config
                    .config()
                    .plugins
                    .sources
                    .iter()
                    .map(|s| {
                        json!({
                            "name": s.name,
                            "kind": match s.kind {
                                kaze_config::config_types::PluginSourceKind::Git => "git",
                                kaze_config::config_types::PluginSourceKind::Path => "path",
                            },
                            "location": s.location,
                            "enabled": s.enabled,
                        })
                    })
                    .collect();
                Ok(json!({"sources": sources}))
            }
            ["source", "list", ..] => Err("plugins source list takes no arguments".to_owned()),
            ["source", "add", url] => {
                let location = url.trim();
                if location.is_empty() {
                    return Err("plugins source add requires a non-empty location".to_owned());
                }
                let source = kaze_config::config_types::PluginSourceConfig {
                    name: derive_plugin_source_name(location),
                    kind: infer_plugin_source_kind(location),
                    location: location.to_owned(),
                    enabled: true,
                };
                let mut services = backends
                    .try_borrow_mut()
                    .map_err(|_| "backend services busy".to_owned())?;
                let candidate = services
                    .config
                    .override_context()
                    .add_plugin_source(&source);
                services
                    .config
                    .commit_override_candidate(candidate)
                    .map_err(|e| e.to_string())?;
                reload_ui = true;
                Ok(json!({"action": "source-add", "name": source.name}))
            }
            ["source", "add", name, url] => {
                let location = url.trim();
                if location.is_empty() {
                    return Err("plugins source add requires a non-empty location".to_owned());
                }
                let source = kaze_config::config_types::PluginSourceConfig {
                    name: (*name).to_owned(),
                    kind: infer_plugin_source_kind(location),
                    location: location.to_owned(),
                    enabled: true,
                };
                let mut services = backends
                    .try_borrow_mut()
                    .map_err(|_| "backend services busy".to_owned())?;
                let candidate = services
                    .config
                    .override_context()
                    .add_plugin_source(&source);
                services
                    .config
                    .commit_override_candidate(candidate)
                    .map_err(|e| e.to_string())?;
                reload_ui = true;
                Ok(json!({"action": "source-add", "name": name}))
            }
            ["source", "add", name, kind, location] => {
                let parsed_kind = match *kind {
                    "git" => kaze_config::config_types::PluginSourceKind::Git,
                    "path" => kaze_config::config_types::PluginSourceKind::Path,
                    _ => {
                        return Err(format!(
                            "invalid plugin source kind: {kind} (expected git or path)"
                        ))
                    }
                };
                if location.trim().is_empty() {
                    return Err("plugins source add requires a non-empty location".to_owned());
                }
                let source = kaze_config::config_types::PluginSourceConfig {
                    name: (*name).to_owned(),
                    kind: parsed_kind,
                    location: location.trim().to_owned(),
                    enabled: true,
                };
                let mut services = backends
                    .try_borrow_mut()
                    .map_err(|_| "backend services busy".to_owned())?;
                let candidate = services
                    .config
                    .override_context()
                    .add_plugin_source(&source);
                services
                    .config
                    .commit_override_candidate(candidate)
                    .map_err(|e| e.to_string())?;
                reload_ui = true;
                Ok(json!({"action": "source-add", "name": name}))
            }
            ["source", "add", ..] => {
                Err("plugins source add requires <url> or <name> <git|path> <location>".to_owned())
            }
            ["source", "remove", name] => {
                let mut services = backends
                    .try_borrow_mut()
                    .map_err(|_| "backend services busy".to_owned())?;
                let exists = services
                    .config
                    .config()
                    .plugins
                    .sources
                    .iter()
                    .any(|s| s.name == *name);
                if !exists {
                    return Err(format!("unknown plugin source: {name}"));
                }
                let mut manager = kaze_scripting::plugin_manager::PluginManager::new(
                    plugin_paths_for(&services),
                    services.config.config().plugins.clone(),
                );
                let _ = manager.remove_source(name);
                let candidate = services
                    .config
                    .override_context()
                    .remove_plugin_source(name);
                services
                    .config
                    .commit_override_candidate(candidate)
                    .map_err(|e| e.to_string())?;
                reload_ui = true;
                Ok(json!({"action": "source-remove", "name": name}))
            }
            ["source", "remove", ..] => Err("plugins source remove requires <name>".to_owned()),
            ["source", other, ..] => Err(format!("unknown plugins source command: {other}")),
            [other, ..] => Err(format!("unknown plugins command: {other}")),
        }
    };
    if outcome.is_ok() && reload_ui {
        if let Some(host) = ui {
            let _ = host.dispatch_action("config-reload");
        }
    }
    outcome
}

pub(crate) fn canonical_layout_preset(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "island" | "dynamic-island" | "hardware-notch" | "glass-studio" | "concave-notch"
        | "glass" | "macos" => Some("island"),
        "zentui" | "omarchy" | "omarchy-rail" | "rail" | "brutalist" | "tui-hacker"
        | "floating-rail" | "caelestia" | "caelestia-shell" | "m3-rail" | "material" => {
            Some("zentui")
        }
        "swiss" | "swiss-grid" | "notion" | "corner-hud" | "floating-islands" | "retro-90s"
        | "cinema-frame" => Some("swiss"),
        "ghost" | "ghost-zero" | "zero-bar" => Some("ghost"),
        _ => None,
    }
}

pub(crate) fn parse_duration_secs(raw: &str) -> Result<u64, String> {
    let text = raw.trim();
    if text.is_empty() {
        return Err("timer duration cannot be empty".to_owned());
    }
    if text.contains(':') {
        let parts: Vec<&str> = text.split(':').collect();
        if parts.len() != 2 && parts.len() != 3 {
            return Err(format!("invalid timer duration '{raw}'"));
        }
        let nums: Result<Vec<u64>, _> = parts.iter().map(|p| p.parse::<u64>()).collect();
        let nums = nums.map_err(|_| format!("invalid timer duration '{raw}'"))?;
        let total = if nums.len() == 2 {
            nums[0].checked_mul(60).and_then(|m| m.checked_add(nums[1]))
        } else {
            nums[0]
                .checked_mul(3600)
                .and_then(|h| nums[1].checked_mul(60).and_then(|m| h.checked_add(m)))
                .and_then(|hm| hm.checked_add(nums[2]))
        }
        .ok_or_else(|| format!("timer duration overflow '{raw}'"))?;
        if total == 0 || total > 86_400 {
            return Err("timer duration must be between 1s and 24h".to_owned());
        }
        return Ok(total);
    }
    if text.bytes().all(|b| b.is_ascii_digit()) {
        let secs = text
            .parse::<u64>()
            .map_err(|_| format!("invalid timer duration '{raw}'"))?;
        if secs == 0 || secs > 86_400 {
            return Err("timer duration must be between 1s and 24h".to_owned());
        }
        return Ok(secs);
    }
    let mut total: u64 = 0;
    let mut num: u64 = 0;
    let mut has_digits = false;
    let mut has_unit = false;
    for ch in text.chars() {
        if let Some(d) = ch.to_digit(10) {
            num = num
                .checked_mul(10)
                .and_then(|n| n.checked_add(u64::from(d)))
                .ok_or_else(|| format!("timer duration overflow '{raw}'"))?;
            has_digits = true;
        } else {
            if !has_digits {
                return Err(format!("invalid timer duration '{raw}'"));
            }
            let mult = match ch.to_ascii_lowercase() {
                's' => 1u64,
                'm' => 60u64,
                'h' => 3600u64,
                _ => return Err(format!("invalid timer duration unit '{ch}' in '{raw}'")),
            };
            let part = num
                .checked_mul(mult)
                .ok_or_else(|| format!("timer duration overflow '{raw}'"))?;
            total = total
                .checked_add(part)
                .ok_or_else(|| format!("timer duration overflow '{raw}'"))?;
            num = 0;
            has_digits = false;
            has_unit = true;
        }
    }
    if has_digits || !has_unit {
        return Err(format!("invalid timer duration '{raw}'"));
    }
    if total == 0 || total > 86_400 {
        return Err("timer duration must be between 1s and 24h".to_owned());
    }
    Ok(total)
}

fn sanitize_timer_label(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(32)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn parse_timer_start_args(args: &[String]) -> Result<(u64, bool, String), String> {
    let mut duration: Option<u64> = None;
    let mut dnd = false;
    let mut explicit_label: Option<String> = None;
    let mut positional_label: Vec<&str> = Vec::new();
    let mut end_of_flags = false;
    let mut idx = 0;
    while idx < args.len() {
        let token = args[idx].as_str();
        if !end_of_flags {
            match token {
                "--" => {
                    end_of_flags = true;
                    idx += 1;
                    continue;
                }
                "--dnd" => {
                    dnd = true;
                    idx += 1;
                    continue;
                }
                "--no-dnd" => {
                    dnd = false;
                    idx += 1;
                    continue;
                }
                "--label" => {
                    if let Some(extra) = positional_label.first() {
                        return Err(format!("unexpected extra argument '{extra}'"));
                    }
                    let value = args
                        .get(idx + 1)
                        .ok_or_else(|| "timer start --label requires a value".to_owned())?;
                    explicit_label = Some(sanitize_timer_label(value));
                    idx += 2;
                    continue;
                }
                other if other.starts_with("--label=") => {
                    if let Some(extra) = positional_label.first() {
                        return Err(format!("unexpected extra argument '{extra}'"));
                    }
                    let value = other.trim_start_matches("--label=");
                    explicit_label = Some(sanitize_timer_label(value));
                    idx += 1;
                    continue;
                }
                other if other.len() > 1 && other.starts_with('-') => {
                    return Err(format!("unknown flag '{other}' for timer start"));
                }
                _ => {}
            }
        }
        if duration.is_none() {
            duration = Some(parse_duration_secs(token)?);
        } else if explicit_label.is_some() {
            return Err(format!("unexpected extra argument '{token}'"));
        } else {
            positional_label.push(token);
        }
        idx += 1;
    }
    let secs = duration.ok_or_else(|| "timer start requires <duration>".to_owned())?;
    let label = explicit_label.unwrap_or_else(|| sanitize_timer_label(&positional_label.join(" ")));
    Ok((secs, dnd, label))
}

#[cfg(test)]
mod wave2_ipc_tests {
    use super::*;

    #[test]
    fn parses_durations_and_rejects_invalid_values() {
        assert_eq!(parse_duration_secs("25m"), Ok(1500));
        assert_eq!(parse_duration_secs("90s"), Ok(90));
        assert_eq!(parse_duration_secs("1h30m15s"), Ok(5415));
        assert_eq!(parse_duration_secs("05:00"), Ok(300));
        assert_eq!(parse_duration_secs("1:02:03"), Ok(3723));
        assert_eq!(parse_duration_secs("45"), Ok(45));
        assert!(parse_duration_secs("0").is_err());
        assert!(parse_duration_secs("0m").is_err());
        assert!(parse_duration_secs("-5m").is_err());
        assert!(parse_duration_secs("abc").is_err());
        assert!(parse_duration_secs("999h").is_err());
    }

    #[test]
    fn resolves_canonical_layout_presets_and_aliases() {
        assert_eq!(canonical_layout_preset("island"), Some("island"));
        assert_eq!(canonical_layout_preset("dynamic-island"), Some("island"));
        assert_eq!(canonical_layout_preset("omarchy-rail"), Some("zentui"));
        assert_eq!(canonical_layout_preset("swiss-grid"), Some("swiss"));
        assert_eq!(canonical_layout_preset("zero-bar"), Some("ghost"));
        assert_eq!(canonical_layout_preset("bogus"), None);
    }

    #[test]
    fn parses_timer_start_multiword_utf8_labels_and_dnd_flags() {
        let words = |raw: &str| {
            kaze_core::util::string_utils::split_shell_words(raw).expect("valid shell words")
        };

        assert_eq!(
            parse_timer_start_args(&words("5m 'T\u{1ead}p trung'")),
            Ok((300, false, "T\u{1ead}p trung".to_owned()))
        );
        assert_eq!(
            parse_timer_start_args(&words("5m T\u{1ead}p trung")),
            Ok((300, false, "T\u{1ead}p trung".to_owned()))
        );
        assert_eq!(
            parse_timer_start_args(&words("25m --dnd --label 'Deep Work Session'")),
            Ok((1500, true, "Deep Work Session".to_owned()))
        );
        assert_eq!(
            parse_timer_start_args(&words("--dnd 10m --no-dnd 'Short Break'")),
            Ok((600, false, "Short Break".to_owned()))
        );
        assert_eq!(
            parse_timer_start_args(&words("5m --label=Focus")),
            Ok((300, false, "Focus".to_owned()))
        );
        assert_eq!(
            parse_timer_start_args(&words("5m -- -dash- label")),
            Ok((300, false, "-dash- label".to_owned()))
        );
        assert_eq!(
            parse_timer_start_args(&words("5m Work - Part 2")),
            Ok((300, false, "Work - Part 2".to_owned()))
        );
        assert_eq!(
            parse_timer_start_args(&words("5m \"It's Focus Time\"")),
            Ok((300, false, "It's Focus Time".to_owned()))
        );
        assert_eq!(
            parse_timer_start_args(&words("5m")),
            Ok((300, false, String::new()))
        );
        assert!(parse_timer_start_args(&words("5m --unknown")).is_err());
        assert!(parse_timer_start_args(&words("5m --label A extra")).is_err());
        assert!(parse_timer_start_args(&words("5m extra --label A")).is_err());
        assert!(parse_timer_start_args(&words("5m extra --label=A")).is_err());
        assert!(parse_timer_start_args(&words("")).is_err());
    }

    #[test]
    fn clipboard_search_parses_limits_and_merges_live_with_archive() {
        use std::time::{Duration, UNIX_EPOCH};

        assert_eq!(parse_clipboard_search_args(""), Ok((25, String::new())));
        assert_eq!(
            parse_clipboard_search_args("--limit 5 hello world"),
            Ok((5, "hello world".to_owned()))
        );
        assert_eq!(
            parse_clipboard_search_args("-n=300 needle"),
            Ok((200, "needle".to_owned()))
        );
        assert!(parse_clipboard_search_args("--limit 0 foo").is_err());
        assert!(parse_clipboard_search_args("--limit").is_err());

        struct ClipHost(Vec<(String, bool)>);
        impl crate::application_ui::UiSurfaceHost for ClipHost {
            fn dispatch_action(&self, _action: &str) -> Result<(), String> {
                Ok(())
            }
            fn status_snapshot(&self) -> Result<crate::application_ui::UiStatusSnapshot, String> {
                Ok(crate::application_ui::UiStatusSnapshot::default())
            }
            fn clipboard_history_texts(&self) -> Vec<(String, bool)> {
                self.0.clone()
            }
        }

        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("config.toml"),
            "[shell]\nclipboard_text_archive = true\n",
        )
        .expect("write config");
        let services = BackendServices::new_headless(dir.path()).expect("services");
        let archive = services.clipboard_archive();
        archive
            .append_entry(
                UNIX_EPOCH + Duration::from_secs(10),
                "text/plain",
                "older archived token",
            )
            .expect("append archived 1");
        archive
            .append_entry(
                UNIX_EPOCH + Duration::from_secs(20),
                "text/plain",
                "shared token",
            )
            .expect("append archived 2");

        let host = ClipHost(vec![
            ("shared token".to_owned(), true),
            ("live only value".to_owned(), false),
        ]);
        let backends = Rc::new(RefCell::new(services));
        let res = ClipboardSearch::new("token", Some(&host), &backends)
            .expect("search")
            .run();
        assert_eq!(res["archive_enabled"], serde_json::Value::Bool(true));
        let rows = res["entries"].as_array().expect("entries array");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["source"], "live");
        assert_eq!(rows[0]["pinned"], serde_json::Value::Bool(true));
        assert_eq!(rows[0]["text"], "shared token");
        assert_eq!(rows[1]["source"], "archive");
        assert_eq!(rows[1]["text"], "older archived token");
        let huge = ClipHost(vec![
            ("\x01".repeat(4 * 1024 * 1024), true),
            ("\u{20ac}".repeat(1_398_101), false),
        ]);
        let result = ClipboardSearch::new("", Some(&huge), &backends)
            .expect("large search")
            .run();
        assert!(result["entries"][0]["text"]
            .as_str()
            .expect("preview")
            .ends_with("..."));
        assert!(result.to_string().len() < crate::clipboard_archive::MAX_SEARCH_RESPONSE_BYTES);
        assert!(
            format_clipboard_search(&result).len()
                < crate::clipboard_archive::MAX_SEARCH_RESPONSE_BYTES
        );
    }

    #[test]
    fn archive_search_defers_and_wakes_the_ipc_socket() -> std::io::Result<()> {
        use std::io::{Read, Write};
        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join("config.toml"),
            "[shell]\nclipboard_text_archive = true\n",
        )?;
        let services = BackendServices::new_headless(dir.path()).expect("services");
        services
            .clipboard_archive()
            .append_entry(UNIX_EPOCH, "text/plain", "result")?;
        let ipc = ApplicationIpc::new(
            dir.path().join("ipc.sock"),
            Rc::new(RefCell::new(services)),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .expect("ipc");
        let mut client = UnixStream::connect(ipc.socket_path())?;
        client.write_all(b"clipboard-search result")?;
        client.shutdown(std::net::Shutdown::Write)?;
        ipc.dispatch();
        assert!(ipc.search_wake.borrow().is_some());
        let mut fds = Vec::new();
        ipc.append_poll_fds(&mut fds);
        assert!(unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 2000) } > 0);
        ipc.dispatch_poll(&fds);
        assert!(ipc.search_wake.borrow().is_none());
        client.set_read_timeout(Some(std::time::Duration::from_secs(2)))?;
        let mut response = String::new();
        client.read_to_string(&mut response)?;
        assert_eq!(response, "[archive] result\n");
        Ok(())
    }
}
