use super::*;

impl ShellGuiState {
    pub(super) fn tray_drawer_items(&self) -> Vec<LiveTrayItem> {
        let tray_cfg_raw = self.settings.config.widgets.get("tray");
        let tray_cfg = kaze_shell_bar::widgets_rich::resolve_tray_config(tray_cfg_raw);
        let explicit_passive = tray_cfg_raw
            .and_then(|w| w.find_setting("passive"))
            .and_then(|v| v.as_strings())
            .unwrap_or(&[]);
        self.tray_meta
            .iter()
            .filter(|item| {
                !tray_cfg
                    .hidden
                    .iter()
                    .any(|h| item.id.eq_ignore_ascii_case(h) || item.title.eq_ignore_ascii_case(h))
                    && !tray_cfg.pinned.iter().any(|p| {
                        item.id.eq_ignore_ascii_case(p) || item.title.eq_ignore_ascii_case(p)
                    })
                    && !(tray_cfg.hide_passive
                        && !item.attention
                        && explicit_passive.iter().any(|p| {
                            item.id.eq_ignore_ascii_case(p) || item.title.eq_ignore_ascii_case(p)
                        }))
                    && !item.attention
            })
            .cloned()
            .collect()
    }

    pub(super) fn dispatch_tray_menu_item(
        &mut self,
        active_menu: &ActiveTrayMenu,
        menu_item_id: i32,
    ) {
        if let Some(app_id) = active_menu.item_id.strip_prefix("__dock_menu__:") {
            let idx = (menu_item_id - 1).max(0) as usize;
            let Some((_, entries)) = self.dock_context_menu.take() else {
                return;
            };
            let Some(entry) = entries.get(idx).cloned() else {
                return;
            };
            let find_desktop = || {
                self.desktop_entries
                    .iter()
                    .find(|e| e.path == Path::new(app_id) || e.id == app_id)
            };
            match entry.id {
                kaze_shell_bar::dock::DockMenuEntryId::Open
                | kaze_shell_bar::dock::DockMenuEntryId::NewWindow => {
                    if let Some(de) = find_desktop() {
                        let _ = spawn_desktop_entry(de, "");
                    }
                }
                kaze_shell_bar::dock::DockMenuEntryId::DesktopAction(action_idx) => {
                    if let Some(de) = find_desktop() {
                        if let Some(act) = de.actions.get(action_idx) {
                            let _ = crate::live_features::spawn_detached_shell_command(&act.exec);
                        }
                    }
                }
                kaze_shell_bar::dock::DockMenuEntryId::FocusWindow(win_id) => {
                    self.pending_focus_window = Some(win_id);
                }
                kaze_shell_bar::dock::DockMenuEntryId::ToggleMinimizeWindow(win_id) => {
                    if self.minimized_windows.contains(&win_id) {
                        self.pending_focus_window = Some(win_id);
                    } else {
                        self.pending_minimize_window = Some(win_id);
                    }
                }
                kaze_shell_bar::dock::DockMenuEntryId::TogglePin => {
                    if let Some(de) = find_desktop() {
                        let canonical_id = de.id.clone();
                        if let Some(pos) = self.pinned_apps.iter().position(|p| p == &canonical_id)
                        {
                            self.pinned_apps.remove(pos);
                        } else {
                            self.pinned_apps.push(canonical_id);
                        }
                        self.settings.config.dock.pinned = self.pinned_apps.clone();
                        self.pending_settings_patches.push(SettingsPatch {
                            path: "dock.pinned".to_owned(),
                            value: serde_json::Value::Array(
                                self.pinned_apps
                                    .iter()
                                    .cloned()
                                    .map(serde_json::Value::String)
                                    .collect(),
                            ),
                        });
                        self.mark_dock_dirty();
                    }
                }
                kaze_shell_bar::dock::DockMenuEntryId::CloseWindow(win_id) => {
                    self.pending_close_window = Some(win_id);
                }
                kaze_shell_bar::dock::DockMenuEntryId::CloseAllWindows => {
                    if let Some(de) = find_desktop() {
                        let ids: Vec<String> = self
                            .running_windows
                            .iter()
                            .filter(|w| {
                                w.app_id.eq_ignore_ascii_case(&de.id)
                                    || w.app_id.eq_ignore_ascii_case(&de.name)
                                    || (!de.startup_wm_class.is_empty()
                                        && w.app_id.eq_ignore_ascii_case(&de.startup_wm_class))
                                    || w.title.eq_ignore_ascii_case(&de.name)
                            })
                            .map(|w| w.id.clone())
                            .collect();
                        self.pending_close_windows.extend(ids);
                    } else if let Some(bare) = app_id.strip_prefix("app:") {
                        let ids: Vec<String> = self
                            .running_windows
                            .iter()
                            .filter(|w| w.app_id.eq_ignore_ascii_case(bare))
                            .map(|w| w.id.clone())
                            .collect();
                        self.pending_close_windows.extend(ids);
                    }
                }
                kaze_shell_bar::dock::DockMenuEntryId::Separator => {}
            }
            return;
        }
        if active_menu.item_id == "__screenshot__" {
            let cmd = match menu_item_id {
                1 => "screenshot-region",
                2 => "screenshot-fullscreen",
                3 => "screenshot-window",
                _ => return,
            };
            let _ = self.handle_action(cmd);
            return;
        }
        if active_menu.item_id == "__tray_drawer__" {
            let idx = (menu_item_id - 1).max(0) as usize;
            let drawer_items = self.tray_drawer_items();
            if let Some(item) = drawer_items.get(idx) {
                self.pending_tray_commands.push(LiveTrayCommand::Activate {
                    id: item.id.clone(),
                    x: active_menu.anchor_x,
                    y: active_menu.anchor_y,
                });
            }
            return;
        }
        if let Some(sub_item_id) = active_menu.item_id.strip_prefix("__taskbar__:") {
            if let Some(app_id) = sub_item_id.strip_prefix("pinned:") {
                match menu_item_id {
                    1 => {
                        if let Some(de) = self.desktop_entries.iter().find(|e| {
                            e.id.eq_ignore_ascii_case(app_id)
                                || e.name.eq_ignore_ascii_case(app_id)
                                || (!e.startup_wm_class.is_empty()
                                    && e.startup_wm_class.eq_ignore_ascii_case(app_id))
                        }) {
                            let _ = spawn_desktop_entry(de, "");
                        }
                    }
                    2 => {
                        self.taskbar_pinned_apps
                            .retain(|p| !p.eq_ignore_ascii_case(app_id));
                        self.pending_settings_patches.push(SettingsPatch {
                            path: "widget.taskbar.pinned".to_owned(),
                            value: serde_json::Value::Array(
                                self.taskbar_pinned_apps
                                    .iter()
                                    .cloned()
                                    .map(serde_json::Value::String)
                                    .collect(),
                            ),
                        });
                        self.mark_bar_dirty();
                    }
                    _ => {}
                }
            } else {
                match menu_item_id {
                    1 => {
                        let snap = self.build_bar_snapshot();
                        match resolve_taskbar_click(&snap, sub_item_id) {
                            Some(TaskbarClickAction::Minimize(wid)) => {
                                self.pending_minimize_window = Some(wid);
                            }
                            Some(
                                TaskbarClickAction::Focus(wid) | TaskbarClickAction::Restore(wid),
                            ) => {
                                self.pending_focus_window = Some(wid);
                            }
                            _ => self.pending_focus_window = Some(sub_item_id.to_owned()),
                        }
                    }
                    2 => {
                        if self.minimized_windows.contains(sub_item_id) {
                            self.pending_focus_window = Some(sub_item_id.to_owned());
                        } else {
                            self.pending_minimize_window = Some(sub_item_id.to_owned());
                        }
                    }
                    3 => {
                        if let Some(win) = self
                            .running_windows
                            .iter()
                            .find(|w| w.id == sub_item_id)
                            .map(|w| w.app_id.clone())
                        {
                            if let Some(pos) = self
                                .taskbar_pinned_apps
                                .iter()
                                .position(|p| p.eq_ignore_ascii_case(&win))
                            {
                                self.taskbar_pinned_apps.remove(pos);
                            } else if !win.is_empty() {
                                self.taskbar_pinned_apps.push(win);
                            }
                            self.pending_settings_patches.push(SettingsPatch {
                                path: "widget.taskbar.pinned".to_owned(),
                                value: serde_json::Value::Array(
                                    self.taskbar_pinned_apps
                                        .iter()
                                        .cloned()
                                        .map(serde_json::Value::String)
                                        .collect(),
                                ),
                            });
                            self.mark_bar_dirty();
                        }
                    }
                    4 => {
                        self.pending_close_window = Some(sub_item_id.to_owned());
                    }
                    _ => {}
                }
            }
            return;
        }
        self.pending_tray_commands
            .push(LiveTrayCommand::ClickMenuItem {
                item_id: active_menu.item_id.clone(),
                menu_path: active_menu.menu_path.clone(),
                menu_item_id,
            });
    }

    pub(super) fn apply_bar_widget_action(
        &mut self,
        bar_cfg: &kaze_config::config_types::BarConfig,
        output_name: Option<&str>,
        widget_name: &str,
        action: WidgetAction,
        screen_anchor: (f32, f32),
        popup_rect: Rect,
    ) {
        match action {
            WidgetAction::Ipc { verb, args } => {
                self.last_bar_exec_anchor = None;
                self.last_bar_exec_command = None;
                self.suppress_bar_exec_dmenu_until = None;
                if verb == "taskbar-context-menu" {
                    let snap = self.build_bar_snapshot();
                    let pinned = if let Some(app_id) = args.strip_prefix("pinned:") {
                        self.taskbar_pinned_apps
                            .iter()
                            .any(|p| p.eq_ignore_ascii_case(app_id))
                    } else {
                        self.running_windows
                            .iter()
                            .find(|w| w.id == args)
                            .is_some_and(|w| {
                                self.taskbar_pinned_apps
                                    .iter()
                                    .any(|p| p.eq_ignore_ascii_case(&w.app_id))
                            })
                    };
                    let entries = taskbar_context_menu_entries(&snap, &args, pinned);
                    if !entries.is_empty() {
                        if self.panel_manager.active().is_some() {
                            self.close_active_panel_with_cleanup();
                        }
                        self.dock_context_menu = None;
                        self.tray_menu_hovered = None;
                        self.tray_menu_scroll = 0.0;
                        self.tray_submenu_path.clear();
                        self.tray_submenu_hovered.clear();
                        self.tray_submenu_scroll.clear();
                        let output = output_name
                            .filter(|n| !n.is_empty())
                            .map(str::to_owned)
                            .or_else(|| self.tooltip_output.clone())
                            .or_else(|| self.focused_output.clone())
                            .or_else(|| Some(self.default_output_name()));
                        self.active_tray_menu = Some(ActiveTrayMenu {
                            item_id: format!("__taskbar__:{args}"),
                            menu_path: String::new(),
                            anchor_x: screen_anchor.0.round() as i32,
                            anchor_y: screen_anchor.1.round() as i32,
                            local_anchor_rect: Some(popup_rect),
                            output,
                            serial: self.last_input_serial.take(),
                            from_dock: false,
                            view: TrayMenuView { items: entries },
                        });
                        self.mark_tray_dirty();
                    }
                    return;
                }
                if verb == "panel-toggle" || verb == "panel-open" {
                    let (panel, page) = args.split_once(char::is_whitespace).map_or(
                        (args.as_str(), None),
                        |(p, r)| {
                            let r = r.trim();
                            (p, (!r.is_empty()).then_some(r))
                        },
                    );
                    self.open_or_toggle_panel(
                        verb == "panel-toggle",
                        panel,
                        page,
                        Some(screen_anchor),
                    );
                    self.mark_panel_dirty();
                    return;
                }
                if matches!(verb.as_str(), "launcher" | "launcher-open")
                    || (args.is_empty()
                        && matches!(
                            verb.as_str(),
                            "control-center" | "notifications" | "calendar" | "session"
                        ))
                    || (verb == "session" && args == "menu")
                {
                    let toggle = verb != "launcher-open";
                    let target = if verb == "launcher-open" {
                        "launcher"
                    } else {
                        verb.as_str()
                    };
                    let page = (matches!(verb.as_str(), "launcher" | "launcher-open")
                        && !args.is_empty())
                    .then_some(args.as_str());
                    self.open_or_toggle_panel(toggle, target, page, Some(screen_anchor));
                    self.mark_panel_dirty();
                    return;
                }
                let mapped = match (verb.as_str(), args.as_str()) {
                    ("volume-mute", _) => "audio-mute-toggle".to_owned(),
                    ("volume-up", rest) => {
                        if rest.is_empty() {
                            "audio-volume-up".to_owned()
                        } else {
                            format!("audio-volume-up {rest}")
                        }
                    }
                    ("volume-down", rest) => {
                        if rest.is_empty() {
                            "audio-volume-down".to_owned()
                        } else {
                            format!("audio-volume-down {rest}")
                        }
                    }
                    ("settings-open-widget", "") if !widget_name.is_empty() => {
                        let bar_name = if !bar_cfg.name.is_empty() {
                            bar_cfg.name.as_str()
                        } else {
                            "main"
                        };
                        format!("settings-open-widget {bar_name} {widget_name}")
                    }
                    (_, "") => verb,
                    (_, rest) => format!("{verb} {rest}"),
                };
                let _ = self.handle_action(&mapped);
            }
            WidgetAction::Exec(command) => {
                let same_active_dmenu = self.dmenu_active
                    && self.panel_manager.active() == Some(&PanelId::Launcher)
                    && (self
                        .active_dmenu_source_command
                        .as_deref()
                        .is_some_and(|src| is_same_bar_dmenu_command(src, &command))
                        || bar_exec_matches_dmenu_prompt(
                            &command,
                            self.launcher.prompt_title.as_deref(),
                        ));
                if same_active_dmenu {
                    self.dmenu_finished = Some(None);
                    self.active_dmenu_source_command = None;
                    self.last_bar_exec_command = None;
                    self.last_bar_exec_anchor = None;
                    self.suppress_bar_exec_dmenu_until = None;
                    self.panel_manager.close();
                    self.mark_panel_dirty();
                    return;
                }
                let rapid_repeat = !self.dmenu_active
                    && is_bar_dmenu_exec_command(&command)
                    && self
                        .last_bar_exec_command
                        .as_ref()
                        .is_some_and(|(prev, at)| {
                            at.elapsed() <= Duration::from_millis(600)
                                && is_same_bar_dmenu_command(prev, &command)
                        });
                if rapid_repeat {
                    self.last_bar_exec_command = None;
                    self.last_bar_exec_anchor = None;
                    self.suppress_bar_exec_dmenu_until =
                        Some(Instant::now() + Duration::from_millis(800));
                    return;
                }
                if self.dmenu_active {
                    self.dmenu_finished = Some(None);
                    self.active_dmenu_source_command = None;
                    self.panel_manager.close();
                    self.mark_panel_dirty();
                    self.last_bar_exec_anchor =
                        Some((screen_anchor.0, screen_anchor.1, Instant::now()));
                    self.last_bar_exec_command = Some((command.clone(), Instant::now()));
                    self.suppress_bar_exec_dmenu_until = None;
                    self.pending_bar_exec_commands.push(command);
                    return;
                }
                self.last_bar_exec_anchor =
                    Some((screen_anchor.0, screen_anchor.1, Instant::now()));
                self.last_bar_exec_command = Some((command.clone(), Instant::now()));
                self.suppress_bar_exec_dmenu_until = None;
                let _ = crate::live_features::spawn_detached_shell_command(&command);
            }
            WidgetAction::None => {}
        }
    }

    pub(super) fn apply_bar_event_for(
        &mut self,
        bar_cfg: &kaze_config::config_types::BarConfig,
        output_name: Option<&str>,
        event: BarEvent,
        clicked_rect: Option<Rect>,
    ) {
        if !matches!(
            event,
            BarEvent::TrayContextMenu { .. } | BarEvent::ScreenshotMenu { .. }
        ) {
            self.close_tray_menu();
        }
        let vertical_bar = matches!(bar_cfg.position.as_str(), "left" | "right");
        let (ow, oh) = output_name
            .filter(|n| !n.is_empty())
            .and_then(|n| self.output_sizes.get(n).copied())
            .unwrap_or((self.monitor_w, self.monitor_h));
        let extent = if vertical_bar { oh as i32 } else { ow as i32 };
        let bar_margin_ends = if output_name.is_none() {
            self.bar_margin_ends
        } else {
            bar_cfg.margin_ends.resolve(extent).clamp(0, 512)
        };
        let bar_margin_edge = if output_name.is_none() {
            self.bar_margin_edge
        } else {
            bar_cfg.margin_edge.max(0)
        };
        let bar_height = if output_name.is_none() {
            self.bar_height
        } else {
            bar_cfg.thickness.clamp(28, 72) as u32
        };
        let adjust_bar_anchor = |ax: f32, ay: f32| -> (f32, f32) {
            match bar_cfg.position.as_str() {
                "bottom" => (
                    ax + bar_margin_ends as f32,
                    (oh as i32 - bar_margin_edge - bar_height as i32) as f32 + ay,
                ),
                "left" => (ax + bar_margin_edge as f32, ay + bar_margin_ends as f32),
                "right" => (
                    (ow as i32 - bar_margin_edge - bar_height as i32) as f32 + ax,
                    ay + bar_margin_ends as f32,
                ),
                _ => (ax + bar_margin_ends as f32, ay + bar_margin_edge as f32),
            }
        };
        let popup_anchor_rect = |fallback_x: f32, fallback_y: f32| -> Rect {
            let r = clicked_rect.unwrap_or(Rect {
                x: (fallback_x - 14.0).max(0.0),
                y: (fallback_y - 14.0).max(0.0),
                width: 28.0,
                height: 28.0,
            });
            if vertical_bar {
                Rect {
                    x: 0.0,
                    y: r.y.max(0.0),
                    width: bar_height.max(24) as f32,
                    height: r.height.max(24.0),
                }
            } else {
                Rect {
                    x: r.x.max(0.0),
                    y: 0.0,
                    width: r.width.max(24.0),
                    height: bar_height.max(24) as f32,
                }
            }
        };
        match event {
            BarEvent::WidgetAction {
                widget_name,
                action,
                anchor_x,
                anchor_y,
            } => {
                let screen_anchor = adjust_bar_anchor(anchor_x, anchor_y);
                let popup_rect = popup_anchor_rect(anchor_x, anchor_y);
                self.apply_bar_widget_action(
                    bar_cfg,
                    output_name,
                    &widget_name,
                    action,
                    screen_anchor,
                    popup_rect,
                );
            }
            BarEvent::DeadZoneAction {
                action,
                anchor_x,
                anchor_y,
            } => {
                let screen_anchor = adjust_bar_anchor(anchor_x, anchor_y);
                let popup_rect = popup_anchor_rect(anchor_x, anchor_y);
                self.apply_bar_widget_action(
                    bar_cfg,
                    output_name,
                    "",
                    action,
                    screen_anchor,
                    popup_rect,
                );
            }
            BarEvent::SwitchWorkspace(id) => {
                self.last_bar_exec_anchor = None;
                self.last_bar_exec_command = None;
                self.active_workspace = id;
                self.motion.notify_workspace(id);
                self.trigger_bar_workspace_peek();
                self.pending_workspace_switch = Some(id.to_string());
                self.mark_bar_dirty();
            }
            BarEvent::FocusWindow(id) => {
                self.last_bar_exec_anchor = None;
                self.last_bar_exec_command = None;
                let snap = self.build_bar_snapshot();
                match resolve_taskbar_click(&snap, &id) {
                    Some(TaskbarClickAction::LaunchPinned(app_id)) => {
                        if let Some(de) = self.desktop_entries.iter().find(|e| {
                            e.id.eq_ignore_ascii_case(&app_id)
                                || e.name.eq_ignore_ascii_case(&app_id)
                                || (!e.startup_wm_class.is_empty()
                                    && e.startup_wm_class.eq_ignore_ascii_case(&app_id))
                        }) {
                            let _ = spawn_desktop_entry(de, "");
                        }
                    }
                    Some(TaskbarClickAction::Minimize(wid)) => {
                        self.pending_minimize_window = Some(wid);
                    }
                    Some(TaskbarClickAction::Focus(wid) | TaskbarClickAction::Restore(wid)) => {
                        self.pending_focus_window = Some(wid);
                    }
                    None => {
                        self.pending_focus_window = Some(id);
                    }
                }
            }
            BarEvent::CloseWindow(id) => {
                self.last_bar_exec_anchor = None;
                self.pending_close_window = Some(id);
            }
            BarEvent::TrayActivate(id) => {
                self.last_bar_exec_anchor = None;
                self.close_tray_menu();
                let local_cx = clicked_rect.map_or(0.0, |r| r.x + r.width * 0.5);
                let local_cy = clicked_rect.map_or(0.0, |r| r.y + r.height * 0.5);
                let (ax, ay) = adjust_bar_anchor(local_cx, local_cy);
                if id == "__tray_drawer__" {
                    let items: Vec<TrayMenuItem> = self
                        .tray_drawer_items()
                        .into_iter()
                        .enumerate()
                        .map(|(i, item)| {
                            let icon = (!item.icon_name.is_empty()).then_some(item.icon_name);
                            TrayMenuItem::toggle_entry(
                                (i + 1) as i32,
                                item.title,
                                true,
                                MenuToggleKind::None,
                                MenuToggleState::Off,
                                icon,
                                Vec::new(),
                            )
                        })
                        .collect();
                    if !items.is_empty() {
                        let output = output_name
                            .filter(|n| !n.is_empty())
                            .map(str::to_owned)
                            .or_else(|| self.tooltip_output.clone())
                            .or_else(|| self.focused_output.clone())
                            .or_else(|| Some(self.default_output_name()));
                        let rect = popup_anchor_rect(local_cx, local_cy);
                        self.active_tray_menu = Some(ActiveTrayMenu {
                            item_id: "__tray_drawer__".to_owned(),
                            menu_path: String::new(),
                            anchor_x: ax.round() as i32,
                            anchor_y: ay.round() as i32,
                            local_anchor_rect: Some(rect),
                            output,
                            serial: self.last_input_serial.take(),
                            from_dock: false,
                            view: TrayMenuView { items },
                        });
                        self.mark_tray_dirty();
                    }
                } else {
                    self.pending_tray_commands.push(LiveTrayCommand::Activate {
                        id,
                        x: ax.round() as i32,
                        y: ay.round() as i32,
                    });
                }
            }
            BarEvent::TrayContextMenu { id, x, y } => {
                self.last_bar_exec_anchor = None;
                if self
                    .active_tray_menu
                    .as_ref()
                    .is_some_and(|menu| menu.item_id == id)
                {
                    self.close_tray_menu();
                } else {
                    if self.panel_manager.active().is_some() {
                        self.close_active_panel_with_cleanup();
                    }
                    let (ax, ay) = adjust_bar_anchor(x, y);
                    let rect = popup_anchor_rect(x, y);
                    self.pending_tray_commands.push(LiveTrayCommand::OpenMenu {
                        id,
                        x: ax.round() as i32,
                        y: ay.round() as i32,
                        local_anchor_rect: Some((
                            rect.x.round() as i32,
                            rect.y.round() as i32,
                            rect.width.round() as i32,
                            rect.height.round() as i32,
                        )),
                        serial: self.last_input_serial.take(),
                    });
                }
            }
            BarEvent::ScreenshotMenu { x, y } => {
                use kaze_shell_bar::tray_menu::TrayMenuItem;
                self.last_bar_exec_anchor = None;
                if self.panel_manager.active().is_some() {
                    self.close_active_panel_with_cleanup();
                }
                self.dock_context_menu = None;
                self.tray_menu_hovered = None;
                self.tray_menu_scroll = 0.0;
                self.tray_submenu_path.clear();
                self.tray_submenu_hovered.clear();
                self.tray_submenu_scroll.clear();
                let (ax, ay) = adjust_bar_anchor(x, y);
                let rect = popup_anchor_rect(x, y);
                let output = output_name
                    .filter(|n| !n.is_empty())
                    .map(str::to_owned)
                    .or_else(|| self.tooltip_output.clone())
                    .or_else(|| self.focused_output.clone())
                    .or_else(|| Some(self.default_output_name()));
                self.active_tray_menu = Some(ActiveTrayMenu {
                    item_id: "__screenshot__".to_owned(),
                    menu_path: String::new(),
                    anchor_x: ax.round() as i32,
                    anchor_y: ay.round() as i32,
                    local_anchor_rect: Some(rect),
                    output,
                    serial: self.last_input_serial.take(),
                    from_dock: false,
                    view: TrayMenuView {
                        items: vec![
                            TrayMenuItem::Entry {
                                id: 1,
                                label: "Capture Region".to_owned(),
                                enabled: true,
                                checked: None,
                                children: Vec::new(),
                            },
                            TrayMenuItem::Entry {
                                id: 2,
                                label: "Capture Fullscreen".to_owned(),
                                enabled: true,
                                checked: None,
                                children: Vec::new(),
                            },
                            TrayMenuItem::Entry {
                                id: 3,
                                label: "Capture Window".to_owned(),
                                enabled: true,
                                checked: None,
                                children: Vec::new(),
                            },
                        ],
                    },
                });
                self.mark_tray_dirty();
            }
        }
    }
}
