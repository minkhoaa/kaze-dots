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
        if self.locked {
            return;
        }
        if let Some(app_id) = active_menu.item_id.strip_prefix("__dock_menu__:") {
            let Some(idx) = menu_item_id
                .checked_sub(1)
                .and_then(|v| usize::try_from(v).ok())
            else {
                return;
            };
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
                            if !act.id.is_empty() {
                                let _ = spawn_desktop_entry(de, &act.id);
                            }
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
            let Some(idx) = menu_item_id
                .checked_sub(1)
                .and_then(|v| usize::try_from(v).ok())
            else {
                return;
            };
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
        if self.locked {
            return;
        }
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
                        if self.active_tray_menu.is_some() {
                            self.close_tray_menu();
                        }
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
                    let prev_panel = self.panel_manager.active().cloned();
                    self.open_or_toggle_panel(
                        verb == "panel-toggle",
                        panel,
                        page,
                        Some(screen_anchor),
                    );
                    if prev_panel.is_some() && self.panel_manager.active().is_none() {
                        self.cleanup_closed_panel_state();
                    } else {
                        self.cleanup_departing_panel_state(prev_panel.as_ref());
                    }
                    self.sync_panel_lifecycle(prev_panel.as_ref());
                    self.cancel_polkit_if_inactive();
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
                    let prev_panel = self.panel_manager.active().cloned();
                    self.open_or_toggle_panel(toggle, target, page, Some(screen_anchor));
                    if prev_panel.is_some() && self.panel_manager.active().is_none() {
                        self.cleanup_closed_panel_state();
                    } else {
                        self.cleanup_departing_panel_state(prev_panel.as_ref());
                    }
                    self.sync_panel_lifecycle(prev_panel.as_ref());
                    self.cancel_polkit_if_inactive();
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
                    self.last_bar_exec_command = None;
                    self.last_bar_exec_anchor = None;
                    self.suppress_bar_exec_dmenu_until = None;
                    self.close_active_panel_with_cleanup();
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
                    self.close_active_panel_with_cleanup();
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
        if self.locked {
            return;
        }
        let prev_menu_id = self
            .active_tray_menu
            .as_ref()
            .map(|menu| menu.item_id.clone());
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
        let bar_margin_ends = bar_cfg
            .margin_ends
            .resolve(extent)
            .clamp(0, (extent - 1).max(0) / 2);
        let bar_margin_edge = bar_cfg.margin_edge.max(0);
        let bar_height = kaze_config::schema::ranges::bar_thickness(bar_cfg.thickness) as u32;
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
                    width: bar_height as f32,
                    height: r.height.max(24.0),
                }
            } else {
                Rect {
                    x: r.x.max(0.0),
                    y: 0.0,
                    width: r.width.max(24.0),
                    height: bar_height as f32,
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
                let widget_type = self
                    .settings
                    .config
                    .widgets
                    .get(&widget_name)
                    .map(|w| w.r#type.as_str())
                    .filter(|t| !t.is_empty())
                    .unwrap_or(widget_name.as_str());
                let clicked_notifications = matches!(widget_type, "notifications" | "notif");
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
                if clicked_notifications
                    && matches!(
                        self.panel_manager.active(),
                        Some(PanelId::ControlCenter | PanelId::Notifications)
                    )
                {
                    self.notification_panel_latch = true;
                    self.mark_bar_dirty();
                }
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
                self.pending_workspace_switch = Some(
                    self.workspaces
                        .iter()
                        .find(|ws| ws.id == id)
                        .map_or_else(|| id.to_string(), Workspace::target),
                );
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
                let local_cx = clicked_rect.map_or(0.0, |r| r.x + r.width * 0.5);
                let local_cy = clicked_rect.map_or(0.0, |r| r.y + r.height * 0.5);
                let (ax, ay) = adjust_bar_anchor(local_cx, local_cy);
                if id == "__tray_drawer__" {
                    if prev_menu_id.as_deref() == Some("__tray_drawer__") {
                        return;
                    }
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
                        if self.panel_manager.active().is_some() {
                            self.close_active_panel_with_cleanup();
                        }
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
                if prev_menu_id.as_deref() == Some(id.as_str()) {
                    self.close_tray_menu();
                } else if id == "__tray_drawer__" {
                    if self.active_tray_menu.is_some() {
                        self.close_tray_menu();
                    }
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
                        if self.panel_manager.active().is_some() {
                            self.close_active_panel_with_cleanup();
                        }
                        let (ax, ay) = adjust_bar_anchor(x, y);
                        let rect = popup_anchor_rect(x, y);
                        let output = output_name
                            .filter(|n| !n.is_empty())
                            .map(str::to_owned)
                            .or_else(|| self.tooltip_output.clone())
                            .or_else(|| self.focused_output.clone())
                            .or_else(|| Some(self.default_output_name()));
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
                    if self.active_tray_menu.is_some() {
                        self.close_tray_menu();
                    }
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
                if prev_menu_id.as_deref() == Some("__screenshot__") {
                    self.close_tray_menu();
                    return;
                }
                if self.active_tray_menu.is_some() {
                    self.close_tray_menu();
                }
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

#[cfg(test)]
mod cycle5c_tests {
    use super::*;
    use kaze_config::config_types::{BarConfig, WidgetConfig};
    use kaze_config::widget_setting_value::WidgetSettingValue;
    use kaze_shell_bar::dock::{DockContextMenuEntry, DockMenuEntryId};
    use kaze_system::desktop_entry::DesktopAction;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn dock_desktop_action_uses_argv_launch_without_shell_injection() {
        let dir = tempfile::tempdir().expect("tempdir");
        let probe = dir.path().join("probe.sh");
        let argv_out = dir.path().join("argv.txt");
        let argv_tmp = dir.path().join("argv.txt.tmp");
        let pwned = dir.path().join("pwned");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}' && mv '{}' '{}'\n",
            argv_tmp.display(),
            argv_tmp.display(),
            argv_out.display()
        );
        fs::write(&probe, script).expect("write probe");
        fs::set_permissions(&probe, fs::Permissions::from_mode(0o755)).expect("chmod probe");

        let mut state = ShellGuiState::new();
        state.desktop_entries = vec![DesktopEntry {
            id: "org.example.safe".to_owned(),
            name: "Safe".to_owned(),
            exec: "true".to_owned(),
            path: dir.path().join("safe.desktop"),
            actions: vec![DesktopAction {
                id: "inject".to_owned(),
                name: "Inject".to_owned(),
                exec: format!("{} $(touch {}) %U", probe.display(), pwned.display()),
                icon: String::new(),
                name_lower: "inject".to_owned(),
                exec_lower: String::new(),
            }],
            ..DesktopEntry::default()
        }];
        state.dock_context_menu = Some((
            "org.example.safe".to_owned(),
            vec![DockContextMenuEntry {
                id: DockMenuEntryId::DesktopAction(0),
                label: "Inject".to_owned(),
                icon: None,
                enabled: true,
            }],
        ));
        let active_menu = ActiveTrayMenu {
            item_id: "__dock_menu__:org.example.safe".to_owned(),
            menu_path: String::new(),
            anchor_x: 0,
            anchor_y: 0,
            local_anchor_rect: None,
            output: None,
            serial: None,
            from_dock: true,
            view: TrayMenuView { items: Vec::new() },
        };
        state.dispatch_tray_menu_item(&active_menu, 1);

        let deadline = Instant::now() + Duration::from_secs(2);
        while !argv_out.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(argv_out.exists(), "desktop action should launch probe");
        assert!(!pwned.exists(), "shell command substitution must not run");
        let recorded = fs::read_to_string(&argv_out).expect("read argv");
        assert!(recorded.contains("$(touch"));
        assert!(!recorded.contains("%U"));
    }

    #[test]
    fn dispatch_tray_menu_item_rejects_non_positive_and_min_i32_ids() {
        let mut state = ShellGuiState::new();
        state.tray_meta = vec![LiveTrayItem {
            id: "app-1".to_owned(),
            title: "App 1".to_owned(),
            icon_name: String::new(),
            icon_theme_path: String::new(),
            tooltip: String::new(),
            has_menu: true,
            item_is_menu: false,
            attention: false,
            icon_rgba: None,
            attention_icon_rgba: None,
            overlay_icon_rgba: None,
        }];
        let mut tray_cfg = WidgetConfig::default();
        tray_cfg
            .settings
            .insert("drawer".to_owned(), WidgetSettingValue::Bool(true));
        state
            .settings
            .config
            .widgets
            .insert("tray".to_owned(), tray_cfg);

        let drawer_menu = ActiveTrayMenu {
            item_id: "__tray_drawer__".to_owned(),
            menu_path: String::new(),
            anchor_x: 10,
            anchor_y: 10,
            local_anchor_rect: None,
            output: None,
            serial: None,
            from_dock: false,
            view: TrayMenuView { items: Vec::new() },
        };
        for bad_id in [0, -1, i32::MIN] {
            state.dispatch_tray_menu_item(&drawer_menu, bad_id);
        }
        assert!(state.pending_tray_commands.is_empty());

        state.dock_context_menu = Some((
            "app:foot".to_owned(),
            vec![DockContextMenuEntry {
                id: DockMenuEntryId::CloseWindow("w1".to_owned()),
                label: "Close".to_owned(),
                icon: None,
                enabled: true,
            }],
        ));
        let dock_menu = ActiveTrayMenu {
            item_id: "__dock_menu__:app:foot".to_owned(),
            menu_path: String::new(),
            anchor_x: 0,
            anchor_y: 0,
            local_anchor_rect: None,
            output: None,
            serial: None,
            from_dock: true,
            view: TrayMenuView { items: Vec::new() },
        };
        for bad_id in [0, -1, i32::MIN] {
            state.dispatch_tray_menu_item(&dock_menu, bad_id);
        }
        assert!(state.pending_close_window.is_none());
        assert!(state.dock_context_menu.is_some());
    }

    #[test]
    fn tray_drawer_screenshot_and_context_menu_toggle_mutual_exclusion_and_close_menu() {
        let mut state = ShellGuiState::new();
        let bar_cfg = BarConfig::default();
        state.tray_meta = vec![LiveTrayItem {
            id: "drawer-app".to_owned(),
            title: "Drawer App".to_owned(),
            icon_name: String::new(),
            icon_theme_path: String::new(),
            tooltip: String::new(),
            has_menu: true,
            item_is_menu: false,
            attention: false,
            icon_rgba: None,
            attention_icon_rgba: None,
            overlay_icon_rgba: None,
        }];
        let mut tray_cfg = WidgetConfig::default();
        tray_cfg
            .settings
            .insert("drawer".to_owned(), WidgetSettingValue::Bool(true));
        state
            .settings
            .config
            .widgets
            .insert("tray".to_owned(), tray_cfg);

        assert!(state.handle_action("panel-open launcher").is_ok());
        assert_eq!(state.panel_manager.active(), Some(&PanelId::Launcher));

        state.apply_bar_event_for(
            &bar_cfg,
            None,
            BarEvent::TrayActivate("__tray_drawer__".to_owned()),
            None,
        );
        assert!(state.panel_manager.active().is_none());
        assert_eq!(
            state.active_tray_menu.as_ref().map(|m| m.item_id.as_str()),
            Some("__tray_drawer__")
        );

        state.apply_bar_event_for(
            &bar_cfg,
            None,
            BarEvent::TrayActivate("__tray_drawer__".to_owned()),
            None,
        );
        assert!(state.active_tray_menu.is_none());

        state.active_tray_menu = Some(ActiveTrayMenu {
            item_id: ":1.50/ItemA".to_owned(),
            menu_path: "/MenuA".to_owned(),
            anchor_x: 10,
            anchor_y: 10,
            local_anchor_rect: None,
            output: None,
            serial: None,
            from_dock: false,
            view: TrayMenuView { items: Vec::new() },
        });
        state.pending_tray_commands.clear();
        state.apply_bar_event_for(
            &bar_cfg,
            None,
            BarEvent::TrayContextMenu {
                id: ":1.60/ItemB".to_owned(),
                x: 20.0,
                y: 20.0,
            },
            None,
        );
        assert!(matches!(
            state.pending_tray_commands.first(),
            Some(LiveTrayCommand::CloseMenu { item_id, .. }) if item_id == ":1.50/ItemA"
        ));
        assert!(matches!(
            state.pending_tray_commands.get(1),
            Some(LiveTrayCommand::OpenMenu { id, .. }) if id == ":1.60/ItemB"
        ));

        state.active_tray_menu = Some(ActiveTrayMenu {
            item_id: ":1.60/ItemB".to_owned(),
            menu_path: "/MenuB".to_owned(),
            anchor_x: 10,
            anchor_y: 10,
            local_anchor_rect: None,
            output: None,
            serial: None,
            from_dock: false,
            view: TrayMenuView { items: Vec::new() },
        });
        state.pending_tray_commands.clear();
        state.apply_bar_event_for(
            &bar_cfg,
            None,
            BarEvent::ScreenshotMenu { x: 30.0, y: 10.0 },
            None,
        );
        assert!(matches!(
            state.pending_tray_commands.first(),
            Some(LiveTrayCommand::CloseMenu { item_id, .. }) if item_id == ":1.60/ItemB"
        ));
        assert_eq!(
            state.active_tray_menu.as_ref().map(|m| m.item_id.as_str()),
            Some("__screenshot__")
        );

        state.apply_bar_event_for(
            &bar_cfg,
            None,
            BarEvent::ScreenshotMenu { x: 30.0, y: 10.0 },
            None,
        );
        assert!(state.active_tray_menu.is_none());

        state.active_tray_menu = Some(ActiveTrayMenu {
            item_id: ":1.70/ItemC".to_owned(),
            menu_path: "/MenuC".to_owned(),
            anchor_x: 10,
            anchor_y: 10,
            local_anchor_rect: None,
            output: None,
            serial: None,
            from_dock: false,
            view: TrayMenuView { items: Vec::new() },
        });
        state.pending_tray_commands.clear();
        state.apply_bar_event_for(
            &bar_cfg,
            None,
            BarEvent::TrayContextMenu {
                id: "__tray_drawer__".to_owned(),
                x: 24.0,
                y: 12.0,
            },
            None,
        );
        assert!(matches!(
            state.pending_tray_commands.as_slice(),
            [LiveTrayCommand::CloseMenu { item_id, .. }] if item_id == ":1.70/ItemC"
        ));
        assert_eq!(
            state.active_tray_menu.as_ref().map(|m| m.item_id.as_str()),
            Some("__tray_drawer__")
        );

        state.apply_bar_event_for(
            &bar_cfg,
            None,
            BarEvent::TrayContextMenu {
                id: "__tray_drawer__".to_owned(),
                x: 24.0,
                y: 12.0,
            },
            None,
        );
        assert!(state.active_tray_menu.is_none());
    }

    #[test]
    fn bar_widget_panel_switch_cleans_departing_settings_and_wallpaper_state() {
        let mut state = ShellGuiState::new();
        let bar_cfg = BarConfig::default();
        assert!(state.handle_action("settings-open").is_ok());
        state.settings_scrollbar_drag.active_id = Some("settings-scrollbar".to_owned());
        state.settings_menu_open = true;
        state.settings_text_input = Some(("theme.mode".to_owned(), TextInput::new("dark")));

        state.apply_bar_widget_action(
            &bar_cfg,
            None,
            "launcher",
            WidgetAction::Ipc {
                verb: "panel-open".to_owned(),
                args: "launcher".to_owned(),
            },
            (12.0, 12.0),
            Rect {
                x: 0.0,
                y: 0.0,
                width: 24.0,
                height: 24.0,
            },
        );
        assert_eq!(state.panel_manager.active(), Some(&PanelId::Launcher));
        assert!(state.settings_scrollbar_drag.active_id.is_none());
        assert!(!state.settings_menu_open);
        assert!(state.settings_text_input.is_none());

        state.launcher_context_menu_index = Some(0);
        state.launcher_drag_source = Some(1);
        state.apply_bar_widget_action(
            &bar_cfg,
            None,
            "launcher",
            WidgetAction::Ipc {
                verb: "panel-toggle".to_owned(),
                args: "launcher".to_owned(),
            },
            (12.0, 12.0),
            Rect {
                x: 0.0,
                y: 0.0,
                width: 24.0,
                height: 24.0,
            },
        );
        assert!(state.panel_manager.active().is_none());
        assert!(state.launcher_context_menu_index.is_none());
        assert!(state.launcher_drag_source.is_none());
    }

    #[test]
    fn bar_and_tray_dispatch_helpers_noop_while_locked() {
        let mut state = ShellGuiState::new();
        let bar_cfg = BarConfig::default();
        assert!(state.begin_lock(false));

        state.apply_bar_event_for(&bar_cfg, None, BarEvent::SwitchWorkspace(3), None);
        assert!(state.pending_workspace_switch.is_none());

        state.apply_bar_widget_action(
            &bar_cfg,
            None,
            "launcher",
            WidgetAction::Ipc {
                verb: "panel-open".to_owned(),
                args: "launcher".to_owned(),
            },
            (10.0, 10.0),
            Rect {
                x: 0.0,
                y: 0.0,
                width: 24.0,
                height: 24.0,
            },
        );
        assert!(state.panel_manager.active().is_none());

        let screenshot_menu = ActiveTrayMenu {
            item_id: "__screenshot__".to_owned(),
            menu_path: String::new(),
            anchor_x: 0,
            anchor_y: 0,
            local_anchor_rect: None,
            output: None,
            serial: None,
            from_dock: false,
            view: TrayMenuView { items: Vec::new() },
        };
        state.dispatch_tray_menu_item(&screenshot_menu, 2);
        assert!(state.pending_screenshot.is_none());
    }
}
