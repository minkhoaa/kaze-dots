use kaze_config::color_spec::{ColorRole, ColorSpec};
use kaze_config::config_types::{BarConfig, WidgetConfig};

use crate::{
    tray_menu::{MenuToggleKind, MenuToggleState, TrayMenuItem},
    widget::{
        BarEvent, BarSnapshot, BarWidget, CommonWidgetOptions, WidgetSubItem, WidgetSubItemKind,
        WidgetView, WindowSnapshot, WorkspaceSnapshot,
    },
    widget_action::{find_action_table, WidgetAction, WidgetActionBindings, WidgetActionInputs},
    widget_gesture::{widget_type_reserved_gestures, Gesture, GestureBinding},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskbarClickAction {
    Focus(String),
    Minimize(String),
    Restore(String),
    LaunchPinned(String),
}

pub fn window_matches_workspace(
    window: &WindowSnapshot,
    window_workspace_name: Option<&str>,
    workspace: &WorkspaceSnapshot,
) -> bool {
    if let Some(ws_name) = window_workspace_name.filter(|name| !name.is_empty()) {
        if ws_name == workspace.name
            || ws_name.strip_prefix("name:") == Some(&workspace.name)
            || ws_name == workspace.id.to_string()
        {
            return true;
        }
        if ws_name.contains(':') && workspace.name.contains(':') {
            return false;
        }
        if window.workspace_id != 0 && window.workspace_id == workspace.id {
            return true;
        }
        let digits = ws_name.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0
            && (digits == ws_name.len()
                || ws_name.as_bytes()[digits] == b':'
                || ws_name.as_bytes()[digits] == b' ')
            && ws_name[..digits] == workspace.id.to_string()
        {
            return true;
        }
        return false;
    }
    window.workspace_id == workspace.id
}

pub fn resolve_app_icon_name(snapshot: &BarSnapshot, app_id: &str) -> Option<String> {
    if app_id.is_empty() {
        return None;
    }
    if let Some(path) = snapshot.app_icon_paths.get(app_id) {
        if !path.is_empty() {
            return Some(path.clone());
        }
    }
    let lower = app_id.to_ascii_lowercase();
    if let Some((_, path)) = snapshot
        .app_icon_paths
        .iter()
        .find(|(key, path)| !path.is_empty() && key.eq_ignore_ascii_case(&lower))
    {
        return Some(path.clone());
    }
    Some(app_id.to_owned())
}

pub fn resolve_taskbar_click(
    snapshot: &BarSnapshot,
    sub_item_id: &str,
) -> Option<TaskbarClickAction> {
    if let Some(app_id) = sub_item_id.strip_prefix("pinned:") {
        return Some(TaskbarClickAction::LaunchPinned(app_id.to_owned()));
    }
    let window = snapshot.windows.iter().find(|w| w.id == sub_item_id)?;
    if window.minimized {
        Some(TaskbarClickAction::Restore(window.id.clone()))
    } else if window.active {
        Some(TaskbarClickAction::Minimize(window.id.clone()))
    } else {
        Some(TaskbarClickAction::Focus(window.id.clone()))
    }
}

pub fn taskbar_context_menu_entries(
    snapshot: &BarSnapshot,
    sub_item_id: &str,
    pinned: bool,
) -> Vec<TrayMenuItem> {
    if let Some(app_id) = sub_item_id.strip_prefix("pinned:") {
        return vec![
            TrayMenuItem::toggle_entry(
                1,
                format!("Open {app_id}"),
                true,
                MenuToggleKind::None,
                MenuToggleState::Off,
                Some("app-window".to_owned()),
                Vec::new(),
            ),
            TrayMenuItem::Separator,
            TrayMenuItem::toggle_entry(
                2,
                "Unpin from Taskbar",
                true,
                MenuToggleKind::None,
                MenuToggleState::Off,
                Some("pin".to_owned()),
                Vec::new(),
            ),
        ];
    }
    let Some(window) = snapshot.windows.iter().find(|w| w.id == sub_item_id) else {
        return Vec::new();
    };
    let mut items = vec![
        TrayMenuItem::toggle_entry(
            1,
            if window.minimized {
                "Restore"
            } else if window.active {
                "Minimize"
            } else {
                "Focus"
            },
            true,
            MenuToggleKind::None,
            MenuToggleState::Off,
            Some("app-window".to_owned()),
            Vec::new(),
        ),
        TrayMenuItem::toggle_entry(
            2,
            if window.minimized {
                "Unminimize"
            } else {
                "Minimize"
            },
            true,
            MenuToggleKind::Checkmark,
            if window.minimized {
                MenuToggleState::On
            } else {
                MenuToggleState::Off
            },
            None,
            Vec::new(),
        ),
    ];
    if !window.app_id.is_empty() {
        items.push(TrayMenuItem::Separator);
        items.push(TrayMenuItem::toggle_entry(
            3,
            if pinned {
                "Unpin from Taskbar"
            } else {
                "Pin to Taskbar"
            },
            true,
            MenuToggleKind::None,
            MenuToggleState::Off,
            Some("pin".to_owned()),
            Vec::new(),
        ));
    }
    items.push(TrayMenuItem::Separator);
    items.push(TrayMenuItem::toggle_entry(
        4,
        "Close",
        true,
        MenuToggleKind::None,
        MenuToggleState::Off,
        Some("x".to_owned()),
        Vec::new(),
    ));
    items
}

struct ShellWidget {
    name: String,
    widget_type: String,
    options: CommonWidgetOptions,
    bindings: WidgetActionBindings,
    config: Option<WidgetConfig>,
}

impl BarWidget for ShellWidget {
    fn config_name(&self) -> &str {
        &self.name
    }

    fn widget_type(&self) -> &str {
        &self.widget_type
    }

    fn options(&self) -> &CommonWidgetOptions {
        &self.options
    }

    fn bindings(&self) -> &WidgetActionBindings {
        &self.bindings
    }

    fn view(&self, snapshot: &BarSnapshot) -> WidgetView {
        let config = self.config.as_ref();
        let mut view = WidgetView {
            visible: true,
            ..WidgetView::default()
        };
        match self.widget_type.as_str() {
            "workspaces" => {
                let show_empty = config.is_none_or(|c| c.get_bool("show_empty", true));
                let only_monitor = config.is_some_and(|c| c.get_bool("only_monitor", false));
                view.wants_hover_highlight = false;
                view.sub_items = snapshot
                    .workspaces
                    .iter()
                    .filter(|workspace| {
                        (show_empty
                            || workspace.occupied
                            || workspace.active
                            || workspace.urgent
                            || workspace.alerted)
                            && (!only_monitor || workspace.monitor == snapshot.monitor_name)
                    })
                    .map(|workspace| {
                        let tooltip = if workspace.window_count > 0 && workspace.urgent {
                            format!(
                                "{} ({} {}, urgent)",
                                workspace.name,
                                workspace.window_count,
                                if workspace.window_count == 1 {
                                    "window"
                                } else {
                                    "windows"
                                }
                            )
                        } else if workspace.window_count > 0 {
                            format!(
                                "{} ({} {})",
                                workspace.name,
                                workspace.window_count,
                                if workspace.window_count == 1 {
                                    "window"
                                } else {
                                    "windows"
                                }
                            )
                        } else if workspace.urgent {
                            format!("{} (urgent)", workspace.name)
                        } else {
                            workspace.name.clone()
                        };
                        WidgetSubItem {
                            id: format!("ws:{}", workspace.id),
                            icon: None,
                            label: workspace.name.clone(),
                            tooltip,
                            kind: WidgetSubItemKind::Workspace {
                                id: workspace.id,
                                active: workspace.active,
                                occupied: workspace.occupied,
                                urgent: workspace.urgent,
                                alerted: workspace.alerted,
                            },
                        }
                    })
                    .collect();
            }
            "active_window" => {
                let explicit_max_chars = config
                    .and_then(|c| {
                        c.find_setting("window_title_max_width")
                            .or_else(|| c.find_setting("max_chars"))
                    })
                    .and_then(|v| v.as_i64())
                    .map(|v| v.max(0) as usize);
                let display_mode = config.map_or("icon_and_text", |c| {
                    let display = c.get_string("display", "");
                    if display.is_empty() {
                        c.get_string("display_mode", "icon_and_text")
                    } else {
                        display
                    }
                });
                let title_scroll = config.map_or("none", |c| c.get_string("title_scroll", "none"));
                let hide_when_empty = config.is_none_or(|c| c.get_bool("hide_when_empty", true));
                let show_empty_label =
                    config.is_some_and(|c| c.get_bool("show_empty_label", false));
                let empty_label = config.map_or("No active window", |c| {
                    let s = c.get_string("empty_label", "");
                    if s.is_empty() {
                        "No active window"
                    } else {
                        s
                    }
                });
                let title = if title_scroll == "none" {
                    match explicit_max_chars {
                        Some(max_chars) => truncate(&snapshot.active_window_title, max_chars),
                        None => snapshot.active_window_title.clone(),
                    }
                } else {
                    snapshot.active_window_title.clone()
                };
                let title = if config.is_some_and(|c| c.get_bool("show_class", false))
                    && !snapshot.active_window_class.is_empty()
                {
                    format!("{title} ({})", snapshot.active_window_class)
                } else {
                    title
                };
                let is_empty = title.is_empty() && snapshot.active_window_class.is_empty();
                if is_empty {
                    view.visible = !hide_when_empty || show_empty_label;
                    view.label = show_empty_label.then(|| empty_label.to_owned());
                    view.icon = (show_empty_label && display_mode != "text_only")
                        .then(|| "device-desktop".to_owned());
                } else {
                    view.visible = true;
                    if display_mode != "text_only" {
                        view.icon = resolve_app_icon_name(snapshot, &snapshot.active_window_class)
                            .or_else(|| Some("app-window".to_owned()));
                    }
                    if display_mode != "icon_only" {
                        view.label = Some(title);
                    }
                    view.tooltip = snapshot.active_window_title.clone();
                }
            }
            "taskbar" => {
                let only_current = config.is_some_and(|c| {
                    c.get_bool("only_current_workspace", false)
                        || c.get_bool("only_active_workspace", false)
                });
                let group_by_workspace =
                    config.is_some_and(|c| c.get_bool("group_by_workspace", false));
                let hide_empty_workspaces =
                    config.is_some_and(|c| c.get_bool("hide_empty_workspaces", false));
                let show_icons = config.is_none_or(|c| c.get_bool("show_icons", true));
                let max_chars = config
                    .and_then(|c| {
                        c.find_setting("window_title_max_width")
                            .or_else(|| c.find_setting("max_title_chars"))
                    })
                    .and_then(|v| v.as_i64())
                    .unwrap_or(22)
                    .max(0) as usize;
                let is_current = |ws: &WorkspaceSnapshot| {
                    ws.active
                        && (snapshot.monitor_name.is_empty()
                            || ws.monitor.is_empty()
                            || ws.monitor == snapshot.monitor_name)
                };
                let active_workspace = snapshot.workspaces.iter().find(|ws| is_current(ws));
                view.wants_hover_highlight = false;
                let make_task_item = |window: &WindowSnapshot| {
                    let icon = show_icons.then(|| {
                        resolve_app_icon_name(snapshot, &window.app_id)
                            .unwrap_or_else(|| "app-window".to_owned())
                    });
                    WidgetSubItem {
                        id: window.id.clone(),
                        icon,
                        label: truncate(&window.title, max_chars),
                        tooltip: window.title.clone(),
                        kind: WidgetSubItemKind::Task {
                            id: window.id.clone(),
                            active: window.active,
                            urgent: window.urgent,
                        },
                    }
                };
                if group_by_workspace && !snapshot.workspaces.is_empty() {
                    let mut grouped = Vec::new();
                    for ws in &snapshot.workspaces {
                        if only_current && !is_current(ws) {
                            continue;
                        }
                        let ws_windows: Vec<&WindowSnapshot> = snapshot
                            .windows
                            .iter()
                            .filter(|w| {
                                window_matches_workspace(
                                    w,
                                    snapshot.window_workspaces.get(&w.id).map(String::as_str),
                                    ws,
                                )
                            })
                            .collect();
                        if hide_empty_workspaces && ws_windows.is_empty() {
                            continue;
                        }
                        for window in ws_windows {
                            grouped.push(make_task_item(window));
                        }
                    }
                    for window in &snapshot.windows {
                        let matched_any = snapshot.workspaces.iter().any(|ws| {
                            window_matches_workspace(
                                window,
                                snapshot
                                    .window_workspaces
                                    .get(&window.id)
                                    .map(String::as_str),
                                ws,
                            )
                        });
                        if !matched_any && !only_current {
                            grouped.push(make_task_item(window));
                        }
                    }
                    view.sub_items = grouped;
                } else {
                    view.sub_items = snapshot
                        .windows
                        .iter()
                        .filter(|window| {
                            !only_current
                                || active_workspace.is_some_and(|ws| {
                                    window_matches_workspace(
                                        window,
                                        snapshot
                                            .window_workspaces
                                            .get(&window.id)
                                            .map(String::as_str),
                                        ws,
                                    )
                                })
                        })
                        .map(make_task_item)
                        .collect();
                }
                if !only_current {
                    for pinned_id in &snapshot.taskbar_pinned_apps {
                        let already_running = snapshot
                            .windows
                            .iter()
                            .any(|w| w.app_id.eq_ignore_ascii_case(pinned_id));
                        if !already_running {
                            let icon = show_icons.then(|| {
                                resolve_app_icon_name(snapshot, pinned_id)
                                    .unwrap_or_else(|| "app-window".to_owned())
                            });
                            view.sub_items.push(WidgetSubItem {
                                id: format!("pinned:{pinned_id}"),
                                icon,
                                label: truncate(pinned_id, max_chars),
                                tooltip: pinned_id.clone(),
                                kind: WidgetSubItemKind::Task {
                                    id: format!("pinned:{pinned_id}"),
                                    active: false,
                                    urgent: false,
                                },
                            });
                        }
                    }
                }
            }
            "launcher" => set_icon(&mut view, "apps", "Application Launcher"),
            "control-center" | "control_center" => set_icon(&mut view, "sliders", "Control Center"),
            "notifications" => {
                let unread = snapshot.notification_unread_count;
                let has_unread = unread > 0;
                view.icon = Some(if snapshot.do_not_disturb {
                    "bell-off".into()
                } else {
                    "bell".into()
                });
                view.badge = has_unread.then(|| unread.to_string());
                view.urgent = has_unread && !snapshot.do_not_disturb;
                view.active = snapshot.do_not_disturb;
                let hide_when_no_unread = config.is_some_and(|c| {
                    c.get_bool("hide_when_no_unread", c.get_bool("hide_when_zero", false))
                });
                view.visible =
                    snapshot.notifications_panel_open || !hide_when_no_unread || has_unread;
            }
            "session" => set_icon(&mut view, "power", "Session"),
            "settings" => set_icon(&mut view, "settings", "Settings"),
            "clipboard" => {
                view.icon = Some("clipboard".into());
                view.badge = (config.is_some_and(|c| c.get_bool("show_count", false))
                    && snapshot.clipboard_count > 0)
                    .then(|| snapshot.clipboard_count.to_string());
            }
            "color_picker" => set_icon(&mut view, "eyedropper", "Color Picker"),
            "screenshot" => {
                set_icon(&mut view, "camera", "Screenshot");
                view.sub_items.push(WidgetSubItem {
                    id: "screenshot".into(),
                    icon: Some("camera".into()),
                    label: String::new(),
                    tooltip: "Screenshot".into(),
                    kind: WidgetSubItemKind::Task {
                        id: "screenshot".into(),
                        active: false,
                        urgent: false,
                    },
                });
            }
            "wallpaper" => {
                view.icon = Some("image".into());
                if !snapshot.wallpaper_name.is_empty() {
                    view.tooltip = snapshot.wallpaper_name.clone();
                }
            }
            "theme_mode" => {
                view.icon = Some(if snapshot.dark_mode { "moon" } else { "sun" }.into());
                view.active = snapshot.dark_mode;
            }
            "nightlight" => {
                view.icon = Some("sunset".into());
                view.active = snapshot.nightlight_active || snapshot.nightlight_forced;
                view.badge = snapshot.nightlight_forced.then(|| "F".into());
                if snapshot.nightlight_forced {
                    view.tooltip = "Night Light forced".into();
                }
            }
            "idle_inhibitor" => {
                view.active = snapshot.idle_inhibited || snapshot.caffeine_active;
                view.icon = Some(if view.active { "eye" } else { "eye-off" }.into());
            }
            "caffeine" => {
                view.icon = Some("coffee".into());
                view.active = snapshot.caffeine_active || snapshot.idle_inhibited;
            }
            "spacer" => {
                let size = config
                    .and_then(|c| c.find_setting("size"))
                    .and_then(|v| v.as_f64())
                    .map(|n| n as f32);
                view.expands_in_lane = size.is_none();
                view.min_length = size;
                view.click_through = true;
                view.wants_hover_highlight = false;
                view.no_gap_around_me = true;
            }
            "text" => {
                view.label = Some(config.map_or("", |c| c.get_string("text", "")).to_owned());
                view.click_through = self.bindings.empty();
                view.wants_hover_highlight = !self.bindings.empty();
            }
            "custom_button" => {
                let default_visible = self.name != "present";
                view.visible =
                    config.map_or(default_visible, |c| c.get_bool("enabled", default_visible));
                let defaults = custom_button_defaults(&self.name);
                view.icon = config
                    .map(|c| {
                        let glyph = c.get_string("glyph", "");
                        if !glyph.is_empty() {
                            glyph.to_owned()
                        } else {
                            let icon = c.get_string("icon", "");
                            if !icon.is_empty() {
                                icon.to_owned()
                            } else {
                                defaults.map_or("heart", |(g, _)| g).to_owned()
                            }
                        }
                    })
                    .or_else(|| defaults.map(|(g, _)| g.to_owned()));
                let label = config
                    .map(|c| c.get_string("label", c.get_string("text", "")).to_owned())
                    .unwrap_or_default();
                if !label.is_empty() {
                    view.label = Some(label);
                }
                let configured_tooltip = config.map_or("", |c| c.get_string("tooltip", ""));
                view.tooltip = if self.name == "mirror"
                    && configured_tooltip == "Mirror Optimizer (Left: Menu, Right: TUI)"
                    && matches!(self.bindings.find(Gesture::Left), Some(WidgetAction::Ipc { verb, args }) if verb == "settings-open" && args == "mirror")
                {
                    MIRROR_SETTINGS_TOOLTIP.to_owned()
                } else if !configured_tooltip.is_empty() {
                    configured_tooltip.to_owned()
                } else {
                    defaults.map_or("", |(_, t)| t).to_owned()
                };
                if self.name == "record" {
                    let rec_act = snapshot.island_activities.iter().find(|a| a.id == "record");
                    let recording =
                        snapshot.display_status_mode == "recording" || rec_act.is_some();
                    if recording {
                        view.visible = true;
                        view.active = true;
                        view.urgent = true;
                        view.accent_override = Some(ColorSpec::Role(ColorRole::Error));
                        let prefix = if rec_act.is_some_and(|a| a.gif) {
                            "GIF"
                        } else {
                            "REC"
                        };
                        let custom_lbl = rec_act.map(|a| a.label.as_str()).unwrap_or("");
                        let text = if let Some(secs) = snapshot.recording_elapsed_secs {
                            let mins = secs / 60;
                            let rem = secs % 60;
                            format!("{prefix} {mins:02}:{rem:02}")
                        } else if !custom_lbl.is_empty() {
                            truncate(custom_lbl, 24)
                        } else {
                            prefix.to_owned()
                        };
                        view.label = Some(text);
                        view.tooltip = "Recording active (Left: Stop, Right: Menu)".to_owned();
                    }
                }
                if self.name == "present" {
                    let disp_act = snapshot
                        .island_activities
                        .iter()
                        .find(|a| a.id == "display");
                    let mode = if !snapshot.display_status_mode.is_empty()
                        && snapshot.display_status_mode != "idle"
                        && snapshot.display_status_mode != "recording"
                    {
                        snapshot.display_status_mode.as_str()
                    } else {
                        disp_act.map_or("", |a| a.mode.as_str())
                    };
                    let active = matches!(mode, "present" | "virtual-share" | "virtual-control")
                        || disp_act.is_some();
                    if active {
                        view.visible = true;
                        view.active = true;
                        view.accent_override = Some(ColorSpec::Role(ColorRole::Primary));
                        let custom_lbl = disp_act.map(|a| a.label.as_str()).unwrap_or("");
                        let detail = if !snapshot.display_status_detail.is_empty() {
                            snapshot.display_status_detail.as_str()
                        } else {
                            disp_act.map_or("", |a| a.detail.as_str())
                        };
                        let text = if !custom_lbl.is_empty() {
                            truncate(custom_lbl, 24)
                        } else {
                            let prefix = match mode {
                                "present" => "Present",
                                "virtual-share" => "Share",
                                "virtual-control" => "Control",
                                _ => "Display",
                            };
                            if detail.is_empty() {
                                prefix.to_owned()
                            } else {
                                truncate(&format!("{prefix} {detail}"), 24)
                            }
                        };
                        view.label = Some(text);
                        view.tooltip = "Display sharing active".to_owned();
                    }
                }
                if self.name == "vm" {
                    let vm_act = snapshot.island_activities.iter().find(|a| a.id == "vm");
                    let count = if snapshot.vm_running_count > 0 {
                        snapshot.vm_running_count
                    } else {
                        vm_act.map_or(0, |a| a.count)
                    };
                    let detail = if !snapshot.vm_status_detail.is_empty() {
                        snapshot.vm_status_detail.as_str()
                    } else {
                        vm_act.map_or("", |a| a.detail.as_str())
                    };
                    if count > 0 {
                        view.active = true;
                        view.label = Some(count.to_string());
                        view.accent_override = Some(ColorSpec::Role(ColorRole::Primary));
                        view.tooltip = if detail.is_empty() {
                            format!(
                                "Virtual Machines ({count} running) - Left: VM Hub, Right: Quick Menu"
                            )
                        } else {
                            format!(
                                "Virtual Machines ({count} running: {detail}) - Left: VM Hub, Right: Quick Menu"
                            )
                        };
                    }
                }
            }
            "timer" => {
                if snapshot.timer_active {
                    view.visible = true;
                    view.active = true;
                    view.icon = Some("clock".to_owned());
                    let mins = snapshot.timer_remaining_secs / 60;
                    let secs = snapshot.timer_remaining_secs % 60;
                    let clock_text = format!("{mins:02}:{secs:02}");
                    let prefix = if snapshot.timer_paused {
                        "PAUSE"
                    } else if !snapshot.timer_label.is_empty() {
                        snapshot.timer_label.as_str()
                    } else {
                        "FOCUS"
                    };
                    view.label = Some(truncate(&format!("{prefix} {clock_text}"), 24));
                    view.accent_override = Some(ColorSpec::Role(if snapshot.timer_paused {
                        ColorRole::Tertiary
                    } else {
                        ColorRole::Primary
                    }));
                    view.tooltip = format!(
                        "Focus timer: {prefix} ({clock_text}) - Left: Pause/Resume, Right: Controls, Middle: Stop"
                    );
                } else {
                    view.visible = false;
                }
            }
            "live_activity" => {
                if let Some(act) = snapshot.island_activities.iter().find(|a| {
                    !matches!(a.id.as_str(), "record" | "display" | "vm" | "timer")
                        && !a.label.is_empty()
                }) {
                    view.visible = true;
                    view.active = true;
                    view.icon = Some("bell".to_owned());
                    view.label = Some(truncate(&act.label, 24));
                    view.accent_override = Some(ColorSpec::Role(ColorRole::Primary));
                    view.tooltip = act.detail.clone();
                } else {
                    view.visible = false;
                }
            }
            _ => view.visible = false,
        }
        view
    }

    fn on_sub_item_gesture(
        &self,
        sub_item_id: &str,
        gesture: Gesture,
        x: f32,
        y: f32,
    ) -> Option<BarEvent> {
        match (self.widget_type.as_str(), gesture) {
            ("workspaces", Gesture::Left) => sub_item_id
                .strip_prefix("ws:")
                .and_then(|id| id.parse::<i32>().ok())
                .map(BarEvent::SwitchWorkspace),
            ("taskbar", Gesture::Left) => Some(BarEvent::FocusWindow(sub_item_id.into())),
            ("taskbar", Gesture::Middle) => Some(BarEvent::CloseWindow(sub_item_id.into())),
            ("taskbar", Gesture::Right) => Some(BarEvent::WidgetAction {
                widget_name: self.name.clone(),
                action: WidgetAction::Ipc {
                    verb: "taskbar-context-menu".to_owned(),
                    args: sub_item_id.to_owned(),
                },
                anchor_x: x,
                anchor_y: y,
            }),
            ("screenshot", Gesture::Right) => Some(BarEvent::ScreenshotMenu { x, y }),
            _ => None,
        }
    }
}

fn set_icon(view: &mut WidgetView, icon: &str, tooltip: &str) {
    view.icon = Some(icon.into());
    view.tooltip = tooltip.into();
}

fn truncate(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

const MIRROR_SETTINGS_TOOLTIP: &str = "Mirror Optimizer (Left: Settings, Right: TUI)";

fn custom_button_defaults(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "record" => Some(("video", "Screen Recorder (Left: Menu, Right: Toggle)")),
        "display" => Some((
            "device-desktop",
            "Display & Share (Left: Menu, Right: Push/Pull Window)",
        )),
        "present" => Some(("presentation", "Display Share Inactive")),
        "mirror" => Some(("server", MIRROR_SETTINGS_TOOLTIP)),
        "vm" => Some(("cpu", "Virtual Machines (Left: VM Hub, Right: Quick Menu)")),
        "theme" => Some((
            "palette",
            "Theme Hub (Left: Hub, Right: Visual Styles, Middle: Dark/Light)",
        )),
        _ => None,
    }
}

fn custom_button_default_gestures(name: &str) -> &'static [GestureBinding] {
    static RECORD: [GestureBinding; 2] = [
        GestureBinding {
            gesture: Gesture::Left,
            action: "exec kaze-record --bar",
        },
        GestureBinding {
            gesture: Gesture::Right,
            action: "exec kaze-record",
        },
    ];
    static DISPLAY: [GestureBinding; 2] = [
        GestureBinding {
            gesture: Gesture::Left,
            action: "exec kaze-display --menu",
        },
        GestureBinding {
            gesture: Gesture::Right,
            action: "exec kaze-display toggle-window-share",
        },
    ];
    static MIRROR: [GestureBinding; 2] = [
        GestureBinding {
            gesture: Gesture::Left,
            action: "settings-open mirror",
        },
        GestureBinding {
            gesture: Gesture::Right,
            action: "exec kaze-mirror --tui-window",
        },
    ];
    static VM: [GestureBinding; 2] = [
        GestureBinding {
            gesture: Gesture::Left,
            action: "panel-toggle vm",
        },
        GestureBinding {
            gesture: Gesture::Right,
            action: "exec kaze-vm --menu",
        },
    ];
    static THEME: [GestureBinding; 3] = [
        GestureBinding {
            gesture: Gesture::Left,
            action: "exec kaze-style --hub",
        },
        GestureBinding {
            gesture: Gesture::Right,
            action: "exec kaze-style --menu",
        },
        GestureBinding {
            gesture: Gesture::Middle,
            action: "exec kaze-shell msg theme-mode-toggle",
        },
    ];
    match name {
        "record" => &RECORD,
        "display" | "present" => &DISPLAY,
        "mirror" => &MIRROR,
        "vm" => &VM,
        "theme" => &THEME,
        _ => &[],
    }
}

pub fn create_shell_widget(
    name: &str,
    widget_type: &str,
    bar: &BarConfig,
    config: Option<&WidgetConfig>,
) -> Option<Box<dyn BarWidget>> {
    let canonical_type = match widget_type {
        "control-center" | "control_center" => "control-center",
        "notification" => "notifications",
        other => other,
    };
    let widget_defaults = if canonical_type == "custom_button" {
        custom_button_default_gestures(name)
    } else {
        &[]
    };
    let mut bindings = WidgetActionBindings::resolve(WidgetActionInputs {
        widget_type: canonical_type,
        widget_config: config,
        widget_defaults,
        bar_actions: Some(&bar.actions),
        widget_actions: find_action_table(config),
        reserved: widget_type_reserved_gestures(canonical_type),
        ..WidgetActionInputs::default()
    });
    if canonical_type == "custom_button"
        && name == "mirror"
        && matches!(bindings.find(Gesture::Left), Some(WidgetAction::Exec(cmd)) if cmd == "kaze-mirror --menu")
    {
        bindings.bind(
            Gesture::Left,
            WidgetAction::Ipc {
                verb: "settings-open".into(),
                args: "mirror".into(),
            },
        );
    }
    build_shell_widget(
        name,
        canonical_type,
        crate::widget::resolve_common_options(bar, config),
        bindings,
        config,
    )
}

pub fn build_shell_widget(
    name: &str,
    widget_type: &str,
    options: CommonWidgetOptions,
    bindings: WidgetActionBindings,
    config: Option<&WidgetConfig>,
) -> Option<Box<dyn BarWidget>> {
    let canonical_type = match widget_type {
        "control-center" | "control_center" => "control-center",
        "notification" => "notifications",
        other => other,
    };
    matches!(
        canonical_type,
        "workspaces"
            | "active_window"
            | "taskbar"
            | "launcher"
            | "control-center"
            | "notifications"
            | "session"
            | "settings"
            | "clipboard"
            | "color_picker"
            | "screenshot"
            | "wallpaper"
            | "theme_mode"
            | "nightlight"
            | "idle_inhibitor"
            | "caffeine"
            | "spacer"
            | "text"
            | "custom_button"
            | "timer"
            | "live_activity"
    )
    .then(|| {
        Box::new(ShellWidget {
            name: name.into(),
            widget_type: canonical_type.into(),
            options,
            bindings,
            config: config.cloned(),
        }) as Box<dyn BarWidget>
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget::{WindowSnapshot, WorkspaceSnapshot};
    use kaze_config::widget_setting_value::WidgetSettingValue;

    fn make(name: &str, config: Option<&WidgetConfig>) -> Box<dyn BarWidget> {
        build_shell_widget(
            name,
            name,
            CommonWidgetOptions::default(),
            WidgetActionBindings::default(),
            config,
        )
        .unwrap_or_else(|| panic!("widget missing"))
    }

    fn config(values: &[(&str, WidgetSettingValue)]) -> WidgetConfig {
        let mut config = WidgetConfig::default();
        for (key, value) in values {
            config.settings.insert((*key).into(), value.clone());
        }
        config
    }

    #[test]
    fn builds_all_nineteen_widget_types() {
        for name in [
            "workspaces",
            "active_window",
            "taskbar",
            "launcher",
            "control-center",
            "notifications",
            "session",
            "settings",
            "clipboard",
            "color_picker",
            "screenshot",
            "wallpaper",
            "theme_mode",
            "nightlight",
            "idle_inhibitor",
            "caffeine",
            "spacer",
            "text",
            "custom_button",
        ] {
            assert!(build_shell_widget(
                name,
                name,
                CommonWidgetOptions::default(),
                WidgetActionBindings::default(),
                None,
            )
            .is_some());
        }
        assert!(build_shell_widget(
            "control",
            "control_center",
            CommonWidgetOptions::default(),
            WidgetActionBindings::default(),
            None,
        )
        .is_some());
        assert!(build_shell_widget(
            "unknown",
            "unknown",
            CommonWidgetOptions::default(),
            WidgetActionBindings::default(),
            None,
        )
        .is_none());
    }

    #[test]
    fn workspace_items_keep_state_filter_and_click() {
        let widget = make(
            "workspaces",
            Some(&config(&[
                ("show_empty", WidgetSettingValue::Bool(false)),
                ("only_monitor", WidgetSettingValue::Bool(true)),
            ])),
        );
        let snapshot = BarSnapshot {
            monitor_name: "DP-1".into(),
            workspaces: vec![
                WorkspaceSnapshot {
                    id: 2,
                    name: "two".into(),
                    active: false,
                    occupied: true,
                    urgent: true,
                    alerted: true,
                    monitor: "DP-1".into(),
                    ..WorkspaceSnapshot::default()
                },
                WorkspaceSnapshot {
                    id: 3,
                    monitor: "DP-1".into(),
                    ..WorkspaceSnapshot::default()
                },
                WorkspaceSnapshot {
                    id: 4,
                    occupied: true,
                    monitor: "DP-2".into(),
                    ..WorkspaceSnapshot::default()
                },
            ],
            ..BarSnapshot::default()
        };
        let view = widget.view(&snapshot);
        assert!(!view.wants_hover_highlight);
        assert_eq!(view.sub_items.len(), 1);
        assert!(matches!(
            view.sub_items[0].kind,
            WidgetSubItemKind::Workspace {
                urgent: true,
                alerted: true,
                ..
            }
        ));
        assert_eq!(
            widget.on_sub_item_gesture("ws:2", Gesture::Left, 0.0, 0.0),
            Some(BarEvent::SwitchWorkspace(2))
        );
    }

    #[test]
    fn active_window_and_taskbar_truncate_and_dispatch() {
        let active = make("active_window", None);
        let active_view = active.view(&BarSnapshot {
            active_window_title: "x".repeat(50),
            ..BarSnapshot::default()
        });
        assert_eq!(active_view.label, Some("x".repeat(50)));
        assert!(!active.view(&BarSnapshot::default()).visible);
        let active_with_class = make(
            "active_window",
            Some(&config(&[("show_class", WidgetSettingValue::Bool(true))])),
        )
        .view(&BarSnapshot {
            active_window_title: "Terminal".into(),
            active_window_class: "foot".into(),
            ..BarSnapshot::default()
        });
        assert_eq!(active_with_class.label.as_deref(), Some("Terminal (foot)"));
        let taskbar = make("taskbar", None);
        let view = taskbar.view(&BarSnapshot {
            windows: vec![WindowSnapshot {
                id: "w1".into(),
                title: "y".repeat(25),
                active: true,
                urgent: true,
                ..WindowSnapshot::default()
            }],
            ..BarSnapshot::default()
        });
        assert!(!view.wants_hover_highlight);
        assert_eq!(view.sub_items[0].label, format!("{}...", "y".repeat(22)));
        assert_eq!(
            taskbar.on_sub_item_gesture("w1", Gesture::Left, 0.0, 0.0),
            Some(BarEvent::FocusWindow("w1".into()))
        );
        assert_eq!(
            taskbar.on_sub_item_gesture("w1", Gesture::Middle, 0.0, 0.0),
            Some(BarEvent::CloseWindow("w1".into()))
        );
    }

    #[test]
    fn fixed_widgets_reflect_snapshot_and_settings() {
        let notifications = make("notifications", None);
        let view = notifications.view(&BarSnapshot {
            notification_count: 5,
            notification_unread_count: 3,
            do_not_disturb: true,
            ..BarSnapshot::default()
        });
        assert_eq!(view.icon.as_deref(), Some("bell-off"));
        assert_eq!(view.badge.as_deref(), Some("3"));
        assert!(view.active && !view.urgent);
        let screenshot = make("screenshot", None);
        assert_eq!(
            screenshot.on_sub_item_gesture("screenshot", Gesture::Right, 4.0, 7.0),
            Some(BarEvent::ScreenshotMenu { x: 4.0, y: 7.0 })
        );
        assert!(
            make("spacer", None)
                .view(&BarSnapshot::default())
                .expands_in_lane
        );
        let button = make(
            "custom_button",
            Some(&config(&[
                ("icon", WidgetSettingValue::String("star".into())),
                ("label", WidgetSettingValue::String("Go".into())),
                ("tooltip", WidgetSettingValue::String("Launch".into())),
            ])),
        )
        .view(&BarSnapshot::default());
        assert_eq!(button.icon.as_deref(), Some("star"));
        assert_eq!(button.label.as_deref(), Some("Go"));
        assert_eq!(button.tooltip, "Launch");
        assert_eq!(
            make("control_center", None)
                .view(&BarSnapshot::default())
                .tooltip,
            "Control Center"
        );
    }

    #[test]
    fn constructor_resolves_common_options_and_action_buttons() {
        let bar = BarConfig::default();
        for (widget_type, expected) in [
            ("launcher", "panel-toggle launcher"),
            ("control-center", "panel-toggle control-center home"),
            ("notifications", "panel-toggle control-center notifications"),
            ("session", "panel-toggle session"),
            ("settings", "settings-open"),
            ("clipboard", "panel-toggle clipboard"),
            ("color_picker", "color-pick"),
            ("screenshot", "screenshot-region"),
            ("wallpaper", "panel-toggle wallpaper"),
            ("theme_mode", "theme-mode-toggle"),
            ("nightlight", "nightlight-toggle"),
            ("caffeine", "caffeine-toggle"),
        ] {
            let widget = create_shell_widget(widget_type, widget_type, &bar, None)
                .unwrap_or_else(|| panic!("widget missing: {widget_type}"));
            assert_eq!(
                widget
                    .bindings()
                    .find(Gesture::Left)
                    .and_then(crate::widget_action::WidgetAction::command_line)
                    .as_deref(),
                Some(expected),
                "{widget_type}"
            );
        }
        assert!(create_shell_widget("unknown", "unknown", &bar, None).is_none());
    }

    #[test]
    fn remaining_widgets_have_expected_display_state() {
        let snapshot = BarSnapshot {
            clipboard_count: 2,
            wallpaper_name: "wall".into(),
            dark_mode: true,
            nightlight_forced: true,
            idle_inhibited: true,
            caffeine_active: true,
            ..BarSnapshot::default()
        };
        assert_eq!(
            make("launcher", None).view(&snapshot).icon.as_deref(),
            Some("apps")
        );
        assert_eq!(
            make("session", None).view(&snapshot).icon.as_deref(),
            Some("power")
        );
        assert_eq!(
            make("settings", None).view(&snapshot).icon.as_deref(),
            Some("settings")
        );
        assert_eq!(
            make("color_picker", None).view(&snapshot).tooltip,
            "Color Picker"
        );
        assert_eq!(make("wallpaper", None).view(&snapshot).tooltip, "wall");
        assert_eq!(
            make("theme_mode", None).view(&snapshot).icon.as_deref(),
            Some("moon")
        );
        assert_eq!(
            make("nightlight", None).view(&snapshot).badge.as_deref(),
            Some("F")
        );
        assert_eq!(
            make("idle_inhibitor", None).view(&snapshot).icon.as_deref(),
            Some("eye")
        );
        assert!(make("caffeine", None).view(&snapshot).active);
        let clipboard = make(
            "clipboard",
            Some(&config(&[("show_count", WidgetSettingValue::Bool(true))])),
        )
        .view(&snapshot);
        assert_eq!(clipboard.badge.as_deref(), Some("2"));
        let text = make(
            "text",
            Some(&config(&[(
                "text",
                WidgetSettingValue::String("hello".into()),
            )])),
        )
        .view(&snapshot);
        assert_eq!(text.label.as_deref(), Some("hello"));
        assert!(text.click_through);
    }

    #[test]
    fn canonical_display_and_title_width_settings_take_precedence_with_fallbacks() {
        let snap = BarSnapshot {
            active_window_title: "Very Long Window Title Here".into(),
            active_window_class: "foot".into(),
            windows: vec![WindowSnapshot {
                id: "w1".into(),
                title: "Long Taskbar Title".into(),
                ..WindowSnapshot::default()
            }],
            ..BarSnapshot::default()
        };

        let text_only = make(
            "active_window",
            Some(&config(&[
                ("display", WidgetSettingValue::String("text_only".into())),
                (
                    "display_mode",
                    WidgetSettingValue::String("icon_only".into()),
                ),
                ("window_title_max_width", WidgetSettingValue::Integer(8)),
                ("max_chars", WidgetSettingValue::Integer(20)),
            ])),
        );
        let view = text_only.view(&snap);
        assert_eq!(view.icon, None);
        assert_eq!(view.label.as_deref(), Some("Very Lon..."));

        let fallback_aw = make(
            "active_window",
            Some(&config(&[(
                "display_mode",
                WidgetSettingValue::String("icon_only".into()),
            )])),
        );
        let fallback_view = fallback_aw.view(&snap);
        assert!(fallback_view.icon.is_some());
        assert_eq!(fallback_view.label, None);

        let scrolling_aw = make(
            "active_window",
            Some(&config(&[
                ("title_scroll", WidgetSettingValue::String("always".into())),
                ("max_chars", WidgetSettingValue::Integer(5)),
            ])),
        );
        assert_eq!(
            scrolling_aw.view(&snap).label.as_deref(),
            Some("Very Long Window Title Here")
        );

        let canonical_taskbar = make(
            "taskbar",
            Some(&config(&[
                ("window_title_max_width", WidgetSettingValue::Integer(6)),
                ("max_title_chars", WidgetSettingValue::Integer(14)),
            ])),
        );
        assert_eq!(
            canonical_taskbar.view(&snap).sub_items[0].label,
            "Long T..."
        );

        let fallback_taskbar = make(
            "taskbar",
            Some(&config(&[(
                "max_title_chars",
                WidgetSettingValue::Integer(9),
            )])),
        );
        assert_eq!(
            fallback_taskbar.view(&snap).sub_items[0].label,
            "Long Task..."
        );
    }

    #[test]
    fn vm_custom_button_reflects_running_vm_snapshot() {
        let cfg = config(&[
            ("glyph", WidgetSettingValue::String("cpu".into())),
            (
                "tooltip",
                WidgetSettingValue::String(
                    "Virtual Machines (Left: VM Hub, Right: Quick Menu)".into(),
                ),
            ),
        ]);
        let vm_widget =
            create_shell_widget("vm", "custom_button", &BarConfig::default(), Some(&cfg))
                .expect("vm widget missing");
        let idle_view = vm_widget.view(&BarSnapshot::default());
        assert!(!idle_view.active);
        assert_eq!(idle_view.label, None);
        assert_eq!(
            idle_view.tooltip,
            "Virtual Machines (Left: VM Hub, Right: Quick Menu)"
        );

        let running_snap = BarSnapshot {
            vm_running_count: 2,
            vm_status_detail: "alpine,debian".into(),
            ..BarSnapshot::default()
        };
        let active_view = vm_widget.view(&running_snap);
        assert!(active_view.active);
        assert_eq!(active_view.label.as_deref(), Some("2"));
        assert_eq!(
            active_view.accent_override,
            Some(ColorSpec::Role(ColorRole::Primary))
        );
        assert!(active_view.tooltip.contains("2 running: alpine,debian"));
    }

    #[test]
    fn workspaces_widget_formats_tooltips_and_filters_only_monitor() {
        let cfg = config(&[("only_monitor", WidgetSettingValue::Bool(true))]);
        let ws_widget = make("workspaces", Some(&cfg));
        let snap = BarSnapshot {
            monitor_name: "DP-1".into(),
            workspaces: vec![
                WorkspaceSnapshot {
                    id: 1,
                    name: "1".into(),
                    active: true,
                    occupied: true,
                    urgent: false,
                    alerted: false,
                    window_count: 1,
                    monitor: "DP-1".into(),
                },
                WorkspaceSnapshot {
                    id: 2,
                    name: "2".into(),
                    active: false,
                    occupied: true,
                    urgent: true,
                    alerted: true,
                    window_count: 3,
                    monitor: "DP-1".into(),
                },
                WorkspaceSnapshot {
                    id: 3,
                    name: "3".into(),
                    active: false,
                    occupied: false,
                    urgent: true,
                    alerted: true,
                    window_count: 0,
                    monitor: "DP-1".into(),
                },
                WorkspaceSnapshot {
                    id: 4,
                    name: "4".into(),
                    active: false,
                    occupied: false,
                    urgent: false,
                    alerted: false,
                    window_count: 0,
                    monitor: "DP-1".into(),
                },
                WorkspaceSnapshot {
                    id: 5,
                    name: "5".into(),
                    active: false,
                    occupied: true,
                    urgent: false,
                    alerted: false,
                    window_count: 2,
                    monitor: "HDMI-A-1".into(),
                },
            ],
            ..BarSnapshot::default()
        };
        let view = ws_widget.view(&snap);
        assert_eq!(view.sub_items.len(), 4);
        assert_eq!(view.sub_items[0].tooltip, "1 (1 window)");
        assert_eq!(view.sub_items[1].tooltip, "2 (3 windows, urgent)");
        assert_eq!(view.sub_items[2].tooltip, "3 (urgent)");
        assert_eq!(view.sub_items[3].tooltip, "4");
        let mut unnamed = snap;
        unnamed.monitor_name.clear();
        assert!(ws_widget.view(&unnamed).sub_items.is_empty());
    }

    #[test]
    fn named_custom_buttons_provide_default_actions_and_allow_overrides() {
        let record_cfg = config(&[
            ("enabled", WidgetSettingValue::Bool(true)),
            ("glyph", WidgetSettingValue::String("video".into())),
        ]);
        let record = create_shell_widget(
            "record",
            "custom_button",
            &BarConfig::default(),
            Some(&record_cfg),
        )
        .expect("record widget");
        assert_eq!(
            record.bindings().find(Gesture::Left),
            Some(&WidgetAction::Exec("kaze-record --bar".into()))
        );
        assert_eq!(
            record.bindings().find(Gesture::Right),
            Some(&WidgetAction::Exec("kaze-record".into()))
        );

        let display = create_shell_widget("display", "custom_button", &BarConfig::default(), None)
            .expect("display widget");
        let display_view = display.view(&BarSnapshot::default());
        assert!(display_view.visible);
        assert_eq!(display_view.icon.as_deref(), Some("device-desktop"));
        assert_eq!(
            display.bindings().find(Gesture::Left),
            Some(&WidgetAction::Exec("kaze-display --menu".into()))
        );
        assert_eq!(
            display.bindings().find(Gesture::Right),
            Some(&WidgetAction::Exec(
                "kaze-display toggle-window-share".into()
            ))
        );

        let mut overridden_cfg = record_cfg;
        let mut actions = std::collections::BTreeMap::new();
        actions.insert("left".into(), "none".into());
        actions.insert("right".into(), "exec custom-rec".into());
        overridden_cfg.tables.insert("actions".into(), actions);
        let overridden = create_shell_widget(
            "record",
            "custom_button",
            &BarConfig::default(),
            Some(&overridden_cfg),
        )
        .expect("overridden record widget");
        assert_eq!(overridden.bindings().find(Gesture::Left), None);
        assert_eq!(
            overridden.bindings().find(Gesture::Right),
            Some(&WidgetAction::Exec("custom-rec".into()))
        );
    }
}
