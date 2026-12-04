use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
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
            "display-status",
            "island-activity",
            "island-clear",
            "island-toggle",
            "layout-get",
            "layout-next",
            "layout-set",
            "theme-list",
            "theme-set",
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
            "plugins",
            "session",
        ];
        let log_level = Arc::new(AtomicU8::new(1));
        let clipboard_text = Arc::new(std::sync::Mutex::new(String::new()));
        for name in names {
            if let Some(command) = find_msg_command(name) {
                let backends = Rc::clone(&backends);
                let ui = ui.clone();
                let shutdown = Arc::clone(&shutdown);
                let log_level = Arc::clone(&log_level);
                let clipboard_text = Arc::clone(&clipboard_text);
                service.bind(command, move |args| {
                    let result = match name {
                        "status" => match ui.as_deref() {
                            Some(host) => match host.status_snapshot() {
                                Ok(snapshot) => match backends.try_borrow() {
                                    Ok(services) => Ok(json!({
                                        "version": crate::build_info::display_version(),
                                        "barVisible": snapshot.bar_visible,
                                        "panelOpen": snapshot.panel_open,
                                        "activePanelId": snapshot.active_panel_id,
                                        "locked": snapshot.locked,
                                        "dnd": services.notifications.dnd(),
                                    })),
                                    Err(_) => Err("backend services busy".to_owned()),
                                },
                                Err(error) => Err(error),
                            },
                            None => Err("UI status unavailable".to_owned()),
                        },
                        "session" => match args.trim() {
                            action @ ("shutdown" | "logout" | "reboot" | "suspend" | "hibernate") => {
                                if ui
                                    .as_deref()
                                    .and_then(|host| host.status_snapshot().ok())
                                    .is_some_and(|snapshot| snapshot.locked)
                                {
                                    Err("cannot perform session action while session is locked".to_owned())
                                } else if let Some(host) = ui.as_deref() {
                                    host.dispatch_action(&format!("session {action}"))
                                        .map(|_| json!({"action": action, "message": "action dispatched"}))
                                } else if matches!(action, "shutdown" | "logout") {
                                    shutdown.store(true, Ordering::Release);
                                    Ok(json!({"action": action, "message": "shutting down"}))
                                } else {
                                    Err("UI action requested without a UI delegate".to_owned())
                                }
                            }
                            action @ ("lock" | "menu") => {
                                match ui.as_deref() {
                                    Some(host) => host
                                        .dispatch_action(&format!("session {action}"))
                                        .map(|_| json!({"action": action, "message": "action dispatched"})),
                                    None => Err("UI action requested without a UI delegate".to_owned()),
                                }
                            }
                            "" => Err("session requires an action".to_owned()),
                            other => Err(format!("invalid session action: {other}")),
                        },
                        "config-get" | "config-set" | "config-reload" => match backends.try_borrow_mut() {
                            Ok(mut services) => match services.config.handle_ipc(name, args) {
                                Some(response) if response.starts_with("error: ") => Err(response.trim().to_owned()),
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
                        },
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
                                    let _ = host.dispatch_action("notifications-clear");
                                }
                                Ok(json!({"cleared": count}))
                            }
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "notification-clear-history" => match backends.try_borrow_mut() {
                            Ok(mut services) => {
                                services.notifications.clear_history();
                                Ok(json!({"message": "notification history cleared"}))
                            }
                            Err(_) => Err("backend services busy".to_owned()),
                        },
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
                        "notification-list" => match backends.try_borrow() {
                            Ok(services) => Ok(json!({"notifications": services.notifications.all()})),
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "notification-invoke-latest" => Ok(json!({})),
                        "notification-dismiss" => match (args.trim().parse::<u32>(), backends.try_borrow_mut()) {
                            (Ok(id), Ok(mut services)) => Ok(json!({"dismissed": services.notifications.close(id, kaze_notification::CloseReason::Dismissed)})),
                            (Err(_), _) => Err("notification-dismiss requires an id".to_owned()),
                            (_, Err(_)) => Err("backend services busy".to_owned()),
                        },
                        "wallpaper-get" => match backends.try_borrow() {
                            Ok(services) => {
                                let state = services.config.wallpaper();
                                let connector = args.trim();
                                let path = if connector.is_empty() { &state.default_path } else { state.monitor_paths.get(connector).unwrap_or(&state.default_path) };
                                Ok(json!({"path": path}))
                            }
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "wallpaper-set" => match backends.try_borrow_mut() {
                            Ok(mut services) => {
                                let mut parts = args.trim().splitn(2, ' ');
                                let first = parts.next().unwrap_or("");
                                let second = parts.next();
                                let (connector, path) = if let Some(path) = second { (Some(first), path.trim().trim_matches('\'')) } else { (None, first.trim_matches('\'')) };
                                if path.is_empty() { Err("wallpaper-set requires a path".to_owned()) } else {
                                    services.config.set_wallpaper_path(connector, path).map(|_| {
                                        if let Some(host) = ui.as_deref() {
                                            let _ = host.dispatch_action(&format!("wallpaper-set {path}"));
                                        }
                                        json!({"path": path})
                                    }).map_err(|error| error.to_string())
                                }
                            }
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "caffeine-status" => match backends.try_borrow() {
                            Ok(services) => Ok(json!({"enabled": services.idle.inhibited()})),
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "caffeine-enable" | "caffeine-disable" | "caffeine-toggle" => match backends.try_borrow_mut() {
                            Ok(mut services) => {
                                let enabled = match name { "caffeine-enable" => true, "caffeine-disable" => false, _ => !services.idle.inhibited() };
                                services.idle.set_manual_inhibited(enabled, Instant::now(), &mut NoopIdleNotifier);
                                let enabled = services.idle.inhibited();
                                if let Some(host) = ui.as_deref() {
                                    let _ = host.dispatch_action(&format!("caffeine {enabled}"));
                                }
                                Ok(json!({"enabled" : enabled}))
                            }
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "log-level-set" | "log-level-status" => {
                            let levels = ["debug", "info", "warn", "error"];
                            if name == "log-level-set" {
                                if let Some(index) = levels.iter().position(|level| *level == args.trim()) {
                                    log_level.store(index as u8, Ordering::Release);
                                } else {
                                    return format!("{}\n", json!({"ok": false, "error": {"code": "invalid_argument", "message": "expected debug, info, warn, or error"}}));
                                }
                            }
                            Ok(json!({"level": levels[log_level.load(Ordering::Acquire) as usize]}))
                        },
                        "theme-mode-get" | "theme-mode-set" | "theme-mode-toggle" => match backends.try_borrow_mut() {
                            Ok(mut services) => {
                                let current = format!("{:?}", services.config.config().theme.mode).to_ascii_lowercase();
                                let next = match name {
                                    "theme-mode-get" => current,
                                    "theme-mode-set" => args.trim().to_owned(),
                                    _ if current == "light" => "dark".to_owned(),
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
                        },
                        "bluetooth-status" | "bluetooth-toggle" | "bluetooth-set" | "bluetooth-enable" | "bluetooth-disable" => {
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
                                    Some(_) if std::path::Path::new("/sys/class/bluetooth").read_dir().is_ok() => Err("bluetooth state unavailable".to_owned()),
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
                        "nightlight-status" => match backends.try_borrow() {
                            Ok(services) => Ok(json!({"enabled": services.config.config().nightlight.enabled})),
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        "nightlight-temperature-set" => match args.trim().parse::<u32>() {
                            Ok(value) if (1000..=10000).contains(&value) => {
                                if let Some(host) = ui.as_deref() {
                                    host.dispatch_action(&format!("nightlight-temperature-set {value}")).map(|_| json!({"temperature": value}))
                                } else {
                                    Ok(json!({"temperature": value}))
                                }
                            }
                            _ => Err("nightlight-temperature-set requires <kelvin> between 1000 and 10000".to_owned()),
                        },
                        "nightlight-set" | "nightlight-enable" | "nightlight-disable" => {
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
                                    let current = backends.try_borrow().map(|services| services.config.config().nightlight.enabled).unwrap_or(false);
                                    let result = if enabled.is_some_and(|value| value != current) {
                                        host.dispatch_action("nightlight-toggle").map(|_| ())
                                    } else {
                                        Ok(())
                                    };
                                    result.map(|_| json!({"enabled": enabled.unwrap_or(current)}))
                                }
                                None => Err("UI action requested without a UI delegate".to_owned()),
                            }
                        }
                        "nightlight-temperature-clear" => match ui.as_deref() {
                            Some(host) => host.dispatch_action("nightlight-temperature-clear").map(|_| json!({})),
                            None => Err("UI action requested without a UI delegate".to_owned()),
                        },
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
                            let mut parts = args.split_whitespace();
                            let source = parts.next().unwrap_or("");
                            let selection = parts.collect::<Vec<_>>().join(" ");
                            let (source_name, field) = match source {
                                "builtin" => ("builtin", "builtin"),
                                "wallpaper" => ("wallpaper", "wallpaper_scheme"),
                                "community" => ("community", "community_palette"),
                                "custom" => ("custom", "custom_palette"),
                                _ => return "error: color-scheme-set requires <builtin|wallpaper|community|custom> <name>\n".to_owned(),
                            };
                            if selection.is_empty() {
                                Err("color-scheme-set requires a scheme name".to_owned())
                            } else {
                                match backends.try_borrow_mut() {
                                    Ok(mut services) => {
                                        if let Err(error) = services.config.set_override(&["theme", "source"], toml::Value::String(source_name.to_owned())) {
                                            return format!("error: {}\n", error);
                                        }
                                        if let Err(error) = services.config.set_override(&["theme", field], toml::Value::String(selection.clone())) {
                                            return format!("error: {}\n", error);
                                        }
                                        if let Some(host) = ui.as_deref() {
                                            let _ = host.dispatch_action("config-reload");
                                        }
                                        Ok(json!({"scheme": format!("{source_name} {selection}")}))
                                    }
                                    Err(_) => Err("backend services busy".to_owned()),
                                }
                            }
                        }
                        "color-scheme-wallpaper-tonal" | "color-scheme-wallpaper-vibrant" | "apply-templates" | "templates-apply" => {
                            if let Some(host) = ui.as_deref() {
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
                        "layout-get" => Ok(json!({
                            "preset": kaze_ui::LayoutPreset::load_persisted().as_str()
                        })),
                        "theme-list" => {
                            let names: Vec<String> = kaze_theme::builtin_palettes::builtin_palettes()
                                .iter()
                                .map(|p| p.name.to_owned())
                                .collect();
                            Ok(json!({ "palettes": names }))
                        }
                        "panel-open" | "panel-close" | "panel-toggle" | "bar-show" | "bar-hide" | "bar-toggle" | "dock-show" | "dock-hide" | "dock-toggle" | "dock-reload" | "display-status" | "island-activity" | "island-clear" | "island-toggle" | "layout-next" | "layout-set" | "theme-set" | "bar-auto-hide-set" | "bar-layer-set" | "bar-reserve-toggle" | "desktop-widgets-hide" | "desktop-widgets-show" | "desktop-widgets-toggle" | "desktop-widgets-edit" | "desktop-widgets-toggle-edit" | "desktop-widgets-exit" | "lockscreen-widgets-edit" | "lockscreen-widgets-toggle-edit" | "lockscreen-widgets-exit" | "dpms-off" | "osd-enable" | "osd-disable" | "osd-toggle" | "settings-open" | "settings-close" | "settings-toggle" | "settings-open-widget" | "window-switcher" | "volume-down" | "volume-mute" | "volume-set" | "volume-up" | "brightness-down" | "brightness-set" | "brightness-up" | "workspace-switch" | "power-cycle" | "network-toggle" | "media" | "taskbar-cycle" | "keyboard-layout-cycle" | "color-pick" | "nightlight-toggle" | "nightlight-force-toggle" => {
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
                        "screenshot-annotate" | "screenshot-fullscreen" | "screenshot-region" | "screenshot-window" => {
                            if ui
                                .as_deref()
                                .and_then(|host| host.status_snapshot().ok())
                                .is_some_and(|snapshot| snapshot.locked)
                            {
                                Err("screenshot refused while session is locked".to_owned())
                            } else {
                                if SCREENSHOT_IN_FLIGHT
                                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                                    .is_err()
                                {
                                    Err("screenshot already in progress".to_owned())
                                } else {
                                    let mode = name.strip_prefix("screenshot-").unwrap_or("fullscreen");
                                    let dir = std::env::var_os("HOME")
                                        .map(|home| PathBuf::from(home).join("Pictures/Screenshots"))
                                        .unwrap_or_else(std::env::temp_dir);
                                    let mode = mode.to_owned();
                                    std::thread::spawn(move || {
                                        let _guard = ScreenshotInFlightGuard;
                                        let mut features = crate::live_features::LiveFeatures::new_headless();
                                        let _ = features.take_screenshot(&mode, &dir);
                                    });
                                    Ok(json!({"message": "screenshot dispatched"}))
                                }
                            }
                        }
                        "workspace-alert-status" => match args.trim().is_empty() {
                            false => Err("workspace-alert-status takes no arguments".to_owned()),
                            true => match ui.as_deref() {
                                Some(host) => host.status_snapshot().map(|snapshot| json!({"alerts": snapshot.workspace_alerts})),
                                None => Err("UI action requested without a UI delegate".to_owned()),
                            },
                        },
                        "workspace-alert-add" | "workspace-alert-add-window" | "workspace-alert-clear" | "workspace-alert-clear-all" => {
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
                        "volume-osd" => {
                            let parts: Vec<_> = args.split_whitespace().collect();
                            if parts.len() > 1 { Err("volume-osd accepts at most one optional [value]".to_owned()) }
                            else if parts.first().is_some_and(|value| value.parse::<f32>().is_err()) { Err("invalid volume value".to_owned()) }
                            else { Ok(json!({})) }
                        }
                        "brightness-osd" => match args.trim().parse::<f32>() {
                            Ok(value) if (0.0..=100.0).contains(&value) => Ok(json!({})),
                            _ => Err("invalid brightness value".to_owned()),
                        },
                        "dpms-on" => Ok(json!({})),
                        "keyboard-backlight-up" | "keyboard-backlight-down" | "keyboard-backlight-toggle" | "keyboard-backlight-set" => Err("keyboard backlight unavailable".to_owned()),
                        "power-set" => Err("power profile service unavailable".to_owned()),
                        "clipboard-copy" => {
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
                        "keyboard-backlight-osd" => match args.trim().parse::<f32>() {
                            Ok(value) if (0.0..=100.0).contains(&value) => Ok(json!({})),
                            _ => Err("invalid keyboard backlight value".to_owned()),
                        },
                        "clipboard-text" => {
                            let text = crate::live_features::read_clipboard_text_bounded(1024 * 1024, 500)
                                .or_else(|| clipboard_text.lock().ok().map(|text| text.clone()))
                                .unwrap_or_default();
                            Ok(json!({"text": text}))
                        },
                        "clipboard-clear" => {
                            match ui.as_deref() {
                                Some(host) => host.dispatch_action("clipboard-clear").map(|_| {
                                    if let Ok(mut text) = clipboard_text.lock() {
                                        text.clear();
                                    }
                                    json!({})
                                }),
                                None => Err("UI action requested without a UI delegate".to_owned()),
                            }
                        },
                        "mic-mute" | "mic-volume-down" | "mic-volume-osd" | "mic-volume-set" | "mic-volume-up" => {
                            let action = if args.is_empty() { name.to_owned() } else { format!("{name} {args}") };
                            match ui.as_deref() {
                                Some(host) => host.dispatch_action(&action).map(|_| json!({})),
                                None => Err("UI action requested without a UI delegate".to_owned()),
                            }
                        }
                        "plugins" => match backends.try_borrow() {
                            Ok(services) => {
                                let manager = kaze_scripting::plugin_manager::PluginManager::new(
                                    kaze_scripting::plugin_source_paths::PluginPaths::default(),
                                    services.config.config().plugins.clone(),
                                );
                                let (plugins, errors) = manager.list(kaze_scripting::plugin_catalog::CatalogAccess::LocalOnly);
                                Ok(json!({"plugins": plugins.iter().map(|plugin| json!({
                                    "id": plugin.id,
                                    "name": plugin.name,
                                    "source": plugin.source,
                                    "enabled": plugin.enabled,
                                    "materialized": plugin.materialized,
                                    "version": plugin.version,
                                })).collect::<Vec<_>>(), "errors": errors}))
                            }
                            Err(_) => Err("backend services busy".to_owned()),
                        },
                        _ => Err("unsupported command".to_owned()),
                    };
                    match result {
                        Ok(value) => match name {
                            "status" => format!("{}\n", value),
                            "notification-dnd-status" | "caffeine-status" | "nightlight-status" => {
                                if value.get("enabled").and_then(serde_json::Value::as_bool).unwrap_or(false) { "on\n".to_owned() } else { "off\n".to_owned() }
                            }
                            "log-level-status" => format!("{}\n", value.get("level").and_then(serde_json::Value::as_str).map_or("info", |level| level)),
                            "log-level-set" => "ok\n".to_owned(),
                            "notification-list" => format!("{}\n", value),
                            "clipboard-text" => value.get("text").and_then(serde_json::Value::as_str).unwrap_or("").to_owned(),
                            "workspace-alert-status" => {
                                let alerts = value.get("alerts").and_then(serde_json::Value::as_array);
                                match alerts {
                                    Some(alerts) if !alerts.is_empty() => format!("{}\n", alerts.iter().filter_map(serde_json::Value::as_str).collect::<Vec<_>>().join("\n")),
                                    _ => "(no workspace alerts)\n".to_owned(),
                                }
                            }
                            "config-get" | "wallpaper-get" | "theme-mode-get" | "get-color-scheme" | "color-scheme-get" | "plugins" | "plugins-list" => format!("{}\n", value),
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
        self.service.dispatch();
    }
    pub fn append_poll_fds(&self, fds: &mut Vec<kaze_core::core::poll_source::PollFd>) {
        self.service.append_poll_fds(fds);
    }
    pub fn poll_timeout_ms(&self) -> i32 {
        self.service.poll_timeout_ms()
    }
    pub fn dispatch_poll(&self, fds: &[kaze_core::core::poll_source::PollFd]) {
        self.service.dispatch_poll(fds);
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
