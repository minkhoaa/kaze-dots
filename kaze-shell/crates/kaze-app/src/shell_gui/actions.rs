use super::*;

fn bar_contains_widget(bar: &kaze_config::config_types::BarConfig, name: &str) -> bool {
    use kaze_shell_bar::widget_factory::expand_lane_tokens;
    let contains = |bar: &kaze_config::config_types::BarConfig| {
        [&bar.start_widgets, &bar.center_widgets, &bar.end_widgets]
            .into_iter()
            .any(|lane| {
                expand_lane_tokens(lane, bar)
                    .iter()
                    .any(|widget| widget == name)
            })
    };
    contains(bar)
        || bar.monitor_overrides.iter().any(|over| {
            contains(&kaze_config::config_types::resolve_bar_monitor_override(
                bar, over,
            ))
        })
}

impl ShellGuiState {
    pub fn handle_action(&mut self, action: &str) -> Result<(), String> {
        let prev_panel = self.panel_manager.active().cloned();
        let was_launcher = prev_panel == Some(PanelId::Launcher);
        let was_vm_settings = self.vm_settings_selected();
        let trimmed = action.trim();
        let (verb, rest) = trimmed.split_once(' ').unwrap_or((trimmed, ""));
        let rest = rest.trim();
        let target = rest.split_whitespace().next().unwrap_or("");
        if self.locked {
            let allowed = matches!((verb, target), ("session", "lock"))
                || matches!(
                    (verb, target),
                    ("window-switcher" | "switcher", "close" | "hide")
                )
                || matches!(
                    verb,
                    "panel-close"
                        | "settings-close"
                        | "window-switcher-close"
                        | "plugin-layer-close"
                        | "lockscreen-widgets-exit"
                        | "desktop-widgets-exit"
                        | "config-reload"
                        | "dpms-on"
                        | "dpms-off"
                        | "audio-volume-set"
                        | "audio-volume-up"
                        | "audio-volume-down"
                        | "audio-mute-toggle"
                        | "audio-unmute"
                        | "audio-volume-osd"
                        | "mic-mute"
                        | "mic-unmute"
                        | "mic-volume-set"
                        | "mic-volume-up"
                        | "mic-volume-down"
                        | "mic-volume-osd"
                        | "brightness-set"
                        | "brightness-up"
                        | "brightness-down"
                        | "brightness-osd"
                        | "keyboard-backlight-up"
                        | "keyboard-backlight-down"
                        | "keyboard-backlight-toggle"
                        | "keyboard-backlight-set"
                        | "keyboard-backlight-osd"
                        | "osd-show"
                        | "keyboard-layout-cycle"
                        | "media"
                        | "display-status"
                        | "vm-status"
                        | "island-activity"
                        | "island-clear"
                        | "notification-add"
                        | "notifications-clear-active"
                        | "dnd"
                );
            if !allowed {
                return Err(format!("{verb} refused while session is locked"));
            }
        }
        match verb {
            "bar-show" | "bar-hide" | "bar-toggle" => {
                let parts = rest.split_whitespace().collect::<Vec<_>>();
                let next = |visible: bool| match verb {
                    "bar-show" => true,
                    "bar-hide" => false,
                    _ => !visible,
                };
                if parts.is_empty() {
                    self.bar_visible = next(self.bar_visible);
                    self.bar_visibility.clear();
                } else {
                    if parts.len() > 2 {
                        return Err(format!("usage: {verb} [bar-name] [monitor-selector]"));
                    }
                    let mut names = self
                        .settings
                        .config
                        .bars
                        .iter()
                        .enumerate()
                        .map(|(idx, bar)| Self::bar_name(idx, bar))
                        .collect::<Vec<_>>();
                    if names.is_empty() {
                        names.push("default".to_owned());
                    }
                    let mut monitor = parts.get(1).copied();
                    if names.iter().any(|n| n == parts[0]) {
                        names.retain(|n| n == parts[0]);
                    } else if matches!(parts[0], "default" | "main" | "bar") {
                        names.truncate(1);
                    } else if monitor.is_none()
                        && (self.output_sizes.contains_key(parts[0])
                            || self.all_output_rects.iter().any(|(n, _)| n == parts[0]))
                    {
                        monitor = Some(parts[0]);
                    } else {
                        return Err(format!("{verb}: unknown bar '{}'", parts[0]));
                    }
                    for name in names {
                        let current = self.bar_ipc_visible(&name, monitor);
                        if monitor.is_none() {
                            self.bar_visibility.retain(|(n, _), _| *n != name);
                        }
                        self.bar_visibility
                            .insert((name, monitor.map(str::to_owned)), next(current));
                    }
                }
                self.prune_bar_instances();
                self.mark_bar_dirty();
            }
            "bar-auto-hide-set" => {
                if !matches!(
                    target,
                    "on" | "off" | "smart" | "true" | "false" | "1" | "0"
                ) {
                    return Err("usage: bar-auto-hide-set <on|off|smart|true|false|1|0> [bar-name] [monitor-selector]".to_owned());
                }
                if let Some(bar) = self.settings.config.bars.first_mut() {
                    bar.auto_hide = matches!(target, "on" | "smart" | "true" | "1");
                    bar.smart_auto_hide = target == "smart";
                }
                self.mark_bar_dirty();
            }
            "bar-layer-set" => {
                if !matches!(target, "top" | "overlay" | "auto") {
                    return Err("bar-layer-set requires <top|overlay|auto>".to_owned());
                }
                if let Some(bar) = self.settings.config.bars.first_mut() {
                    bar.layer = target.to_owned();
                }
                self.mark_bar_dirty();
            }
            "bar-reserve-toggle" => {
                if let Some(bar) = self.settings.config.bars.first_mut() {
                    bar.reserve_space = !bar.reserve_space;
                }
                self.mark_bar_dirty();
            }
            "dock-reload" => {
                self.pending_config_reload = true;
                self.mark_dock_dirty();
            }
            "dock-show" => {
                self.dock_visible = true;
                self.settings.config.dock.enabled = true;
                self.settings.config.dock.enabled = true;
                self.pending_settings_patches.push(SettingsPatch {
                    path: "dock.enabled".to_owned(),
                    value: serde_json::Value::Bool(true),
                });
                self.mark_dock_dirty();
            }
            "dock-hide" => {
                self.dock_visible = false;
                self.settings.config.dock.enabled = false;
                self.settings.config.dock.enabled = false;
                self.pending_settings_patches.push(SettingsPatch {
                    path: "dock.enabled".to_owned(),
                    value: serde_json::Value::Bool(false),
                });
                self.mark_dock_dirty();
            }
            "dock-toggle" => {
                self.dock_visible = !self.dock_visible;
                self.settings.config.dock.enabled = self.dock_visible;
                self.pending_settings_patches.push(SettingsPatch {
                    path: "dock.enabled".to_owned(),
                    value: serde_json::Value::Bool(self.dock_visible),
                });
                self.mark_dock_dirty();
            }
            "panel-close" => {
                let should_close = target.is_empty()
                    || (target == "vm" && self.vm_settings_selected())
                    || self.panel_manager.active() == Some(&parse_panel_id(target));
                if should_close {
                    self.close_active_panel_with_cleanup();
                }
            }
            "panel-open" => {
                let (panel, page) =
                    rest.split_once(char::is_whitespace)
                        .map_or((rest, None), |(p, r)| {
                            let r = r.trim();
                            (p, (!r.is_empty()).then_some(r))
                        });
                let anchor = self.take_fresh_bar_exec_anchor();
                self.open_or_toggle_panel(false, panel, page, anchor);
            }
            "panel-toggle" => {
                let (panel, page) =
                    rest.split_once(char::is_whitespace)
                        .map_or((rest, None), |(p, r)| {
                            let r = r.trim();
                            (p, (!r.is_empty()).then_some(r))
                        });
                let anchor = self.take_fresh_bar_exec_anchor();
                self.open_or_toggle_panel(true, panel, page, anchor);
            }
            "launcher" => {
                let anchor = self.take_fresh_bar_exec_anchor();
                self.open_or_toggle_panel(
                    true,
                    "launcher",
                    (!rest.is_empty()).then_some(rest),
                    anchor,
                );
            }
            "launcher-open" => {
                let anchor = self.take_fresh_bar_exec_anchor();
                self.open_or_toggle_panel(
                    false,
                    "launcher",
                    (!rest.is_empty()).then_some(rest),
                    anchor,
                );
            }
            "control-center" => {
                let anchor = self.take_fresh_bar_exec_anchor();
                self.open_or_toggle_panel(true, "control-center", None, anchor);
            }
            "notifications" => {
                let anchor = self.take_fresh_bar_exec_anchor();
                self.open_or_toggle_panel(true, "notifications", None, anchor);
            }
            "calendar" => {
                let anchor = self.take_fresh_bar_exec_anchor();
                self.open_or_toggle_panel(true, "calendar", None, anchor);
            }
            "settings" | "settings-toggle" => {
                self.panel_manager
                    .toggle(PanelId::Custom("settings".into()));
            }
            "settings-open" | "settings-open-widget" => {
                let widget_context = if verb == "settings-open-widget" {
                    Some(rest)
                } else {
                    rest.strip_prefix("widget:")
                };
                let page = resolve_settings_context(rest);
                let (bar, widget) = if let Some(context) = widget_context {
                    let mut parts = context.split_whitespace();
                    let pair = match (parts.next(), parts.next(), parts.next()) {
                        (Some(bar), Some(widget), None) => Some((bar, widget)),
                        (Some(pair), None, None) if verb == "settings-open" => pair.split_once(':'),
                        _ => None,
                    };
                    let (bar, widget) =
                        pair.ok_or("settings-open-widget requires <bar-name> <widget-name>")?;
                    let valid = self
                        .settings
                        .config
                        .bars
                        .iter()
                        .enumerate()
                        .any(|(i, cfg)| {
                            (Self::bar_name(i, cfg) == bar
                                || (cfg.name.is_empty() && bar == "main"))
                                && bar_contains_widget(cfg, widget)
                        });
                    if !valid {
                        return Err("unknown bar or widget".into());
                    }
                    (Some(bar.to_owned()), Some(widget.to_owned()))
                } else {
                    if !rest.is_empty() && page.is_none() {
                        return Err("unknown settings context".into());
                    }
                    (None, None)
                };
                self.pending_settings_reset = None;
                self.last_settings_target = (!rest.is_empty()).then(|| rest.to_owned());
                self.settings_target_bar = bar;
                self.settings_target_widget = widget;
                if let Some(widget_name) = self.settings_target_widget.as_deref() {
                    self.settings.open_widget(widget_name);
                    self.settings_page =
                        Some((self.settings.active_tab(), parity_session::SETTINGS_BAR_TAB));
                    self.settings_subview = 4;
                    self.settings_scroll = 0.0;
                    self.settings_text_input = None;
                } else if let Some((
                    page_idx @ (parity_session::SETTINGS_VM_TAB
                    | parity_session::SETTINGS_OPTIMIZER_TAB),
                    _,
                )) = page
                {
                    if page_idx == parity_session::SETTINGS_OPTIMIZER_TAB
                        && self.active_tray_menu.is_some()
                    {
                        self.close_tray_menu();
                    }
                    self.select_settings_page(page_idx);
                } else if let Some((page_idx, subtab_idx)) = page {
                    if let Some(tab) = SettingsTab::ALL
                        .into_iter()
                        .find(|&tab| settings_page(tab) == page_idx)
                    {
                        self.settings.select_tab(tab);
                    }
                    self.settings_page = Some((self.settings.active_tab(), page_idx));
                    self.settings_subtab = subtab_idx;
                    self.settings_expanded_groups = (subtab_idx > 0).then(|| vec![subtab_idx]);
                    self.settings_subview = 0;
                    self.settings_scroll = 0.0;
                    self.settings_text_input = None;
                } else {
                    self.settings_subview = 0;
                }
                self.panel_manager.open(PanelId::Custom("settings".into()));
                self.mark_panel_dirty();
            }
            "settings-close" => {
                if matches!(
                    self.panel_manager.active(),
                    Some(PanelId::Custom(name)) if name == "settings"
                ) {
                    self.close_active_panel_with_cleanup();
                }
            }
            "window-switcher" | "switcher" => {
                let parts: Vec<_> = rest.split_whitespace().collect();
                if parts.is_empty() {
                    self.switcher.selected = 0;
                    self.panel_manager.toggle(PanelId::Switcher);
                    self.dirty = true;
                } else if matches!(parts.as_slice(), ["close"] | ["hide"]) {
                    if self.panel_manager.active() == Some(&PanelId::Switcher) {
                        self.panel_manager.close();
                        self.dirty = true;
                    }
                } else if parts == ["reverse"] {
                    self.switcher.cycle(false);
                    self.dirty = true;
                } else if parts.first() == Some(&"hold") {
                    let mut reverse = false;
                    let mut scope = "";
                    for token in &parts[1..] {
                        match *token {
                            "all" | "output" | "workspace" | "current" => scope = *token,
                            "reverse" => reverse = true,
                            _ => return Err("invalid window-switcher argument".to_owned()),
                        }
                    }
                    self.switcher_scope = scope.to_owned();
                    self.rebuild_switcher_windows();
                    self.switcher_shortcut.expect_held_modifier();
                    if self.panel_manager.active() == Some(&PanelId::Switcher) {
                        self.switcher.cycle(!reverse);
                    } else {
                        let first_is_focused = if self.running_windows.is_empty() {
                            true
                        } else {
                            self.switcher.windows.first().is_some_and(|(front_id, _)| {
                                self.running_windows
                                    .iter()
                                    .any(|w| w.focused && &w.id == front_id)
                            })
                        };
                        self.switcher.selected = 0;
                        self.panel_manager.open(PanelId::Switcher);
                        if self.switcher.windows.len() > 1 && first_is_focused {
                            self.switcher.cycle(!reverse);
                        }
                    }
                    self.dirty = true;
                } else {
                    return Err("invalid window-switcher argument".to_owned());
                }
            }
            "window-switcher-close" => {
                if self.panel_manager.active() == Some(&PanelId::Switcher) {
                    self.panel_manager.close();
                    self.dirty = true;
                }
            }
            "lockscreen-widgets-edit" => {
                self.lockscreen_widgets_editing = true;
                self.mark_lock_dirty();
            }
            "lockscreen-widgets-exit" => {
                self.lockscreen_widgets_editing = false;
                self.mark_lock_dirty();
            }
            "lockscreen-widgets-toggle-edit" => {
                self.lockscreen_widgets_editing = !self.lockscreen_widgets_editing;
                self.mark_lock_dirty();
            }
            "session" if target == "lock" => {
                if !self.settings.config.lockscreen.enabled {
                    return Err("lockscreen disabled".into());
                }
                if self.live_mode && !self.lock_supported {
                    return Err("session lock protocol unavailable".into());
                }
                if !self.begin_lock(false) {
                    return Err("lock request failed".into());
                }
            }
            "session" if target == "lock_and_suspend" => {
                self.execute_session_entry("lock_and_suspend", None);
            }
            "session" if target == "reboot_uefi" => {
                self.execute_session_entry("reboot_uefi", None);
            }
            "session" if target == "suspend" => {
                self.run_session_action(SessionAction::Suspend)?;
            }
            "session" if target == "hibernate" => {
                self.run_session_action(SessionAction::Hibernate)?;
            }
            "session" if target == "reboot" => {
                self.run_session_action(SessionAction::Reboot)?;
            }
            "session" if target == "shutdown" => {
                self.run_session_action(SessionAction::Shutdown)?;
            }
            "session" if target == "logout" => {
                self.run_session_action(SessionAction::Logout)?;
            }
            "session" if target.is_empty() || target == "menu" => {
                let anchor = self.take_fresh_bar_exec_anchor();
                self.open_or_toggle_panel(true, "session", None, anchor);
            }
            "session" => {
                return Err(format!("invalid session action: {target}"));
            }
            "config-reload" => {
                if self.live_mode {
                    self.pending_config_reload = true;
                } else {
                    self.reload_from_disk();
                }
            }
            "apply-templates" | "templates-apply" => {
                let (style, generated, dark) = LiveFeatures::resolve_theme_style_with_wallpaper(
                    &self.settings.config,
                    self.wallpaper_path.as_deref(),
                );
                let app_dark = LiveFeatures::resolve_app_theme_dark(&self.settings.config);
                self.style = style;
                self.dark_mode = dark;
                self.trigger_theme_templates(generated, app_dark);
                self.pending_hooks
                    .push((kaze_hooks::HookKind::ColorsChanged, Vec::new()));
                self.motion.invalidate_panel_cache();
                self.mark_all_dirty();
            }
            "color-scheme-wallpaper-tonal" | "color-scheme-wallpaper-vibrant" => {
                let scheme = if verb == "color-scheme-wallpaper-vibrant" {
                    "vibrant"
                } else {
                    "m3-tonal-spot"
                };
                self.settings.config.theme.source =
                    kaze_config::config_types::PaletteSource::Wallpaper;
                self.settings.config.theme.wallpaper_scheme = scheme.to_owned();
                let (style, generated, dark) = LiveFeatures::resolve_theme_style_with_wallpaper(
                    &self.settings.config,
                    self.wallpaper_path.as_deref(),
                );
                let app_dark = LiveFeatures::resolve_app_theme_dark(&self.settings.config);
                self.style = style;
                self.dark_mode = dark;
                self.trigger_theme_templates(generated, app_dark);
                self.pending_settings_patches.push(SettingsPatch {
                    path: "theme.source".to_owned(),
                    value: serde_json::Value::String("wallpaper".to_owned()),
                });
                self.pending_settings_patches.push(SettingsPatch {
                    path: "theme.wallpaper_scheme".to_owned(),
                    value: serde_json::Value::String(scheme.to_owned()),
                });
                if !self.theme_hub_palettes.is_empty() {
                    self.populate_theme_hub();
                }
                self.motion.invalidate_panel_cache();
                self.mark_all_dirty();
            }
            "theme-mode" => {
                let mode = match target {
                    "light" => kaze_config::config_types::ThemeMode::Light,
                    "dark" => kaze_config::config_types::ThemeMode::Dark,
                    "auto" => kaze_config::config_types::ThemeMode::Auto,
                    _ => return Err(format!("invalid theme mode: {target}")),
                };
                self.settings.config.theme.mode = mode;
                let (style, generated, dark) = LiveFeatures::resolve_theme_style_with_wallpaper(
                    &self.settings.config,
                    self.wallpaper_path.as_deref(),
                );
                let app_dark = LiveFeatures::resolve_app_theme_dark(&self.settings.config);
                self.dark_mode = dark;
                self.style = style;
                self.trigger_theme_templates(generated, app_dark);
                self.pending_settings_patches.push(SettingsPatch {
                    path: "theme.mode".to_owned(),
                    value: serde_json::Value::String(target.to_owned()),
                });
                self.pending_hooks.push((
                    kaze_hooks::HookKind::ThemeModeChanged,
                    vec![(
                        "KAZE_SHELL_THEME_MODE".to_owned(),
                        if app_dark { "dark" } else { "light" }.to_owned(),
                    )],
                ));
                if !self.theme_hub_palettes.is_empty() {
                    self.populate_theme_hub();
                }
                self.motion.invalidate_panel_cache();
                self.mark_all_dirty();
            }
            "wallpaper-set" => {
                let (connector_opt, path_str) =
                    if let Some((first, second)) = rest.split_once(char::is_whitespace) {
                        let second_trimmed = second.trim();
                        let looks_like_connector = !first.is_empty()
                            && !first.contains('/')
                            && !first.starts_with('.')
                            && !first.starts_with('~')
                            && !first.starts_with("color:");
                        let known_connector = first == "ALL"
                            || self.output_sizes.contains_key(first)
                            || self.all_output_rects.iter().any(|(n, _)| n == first)
                            || (looks_like_connector
                                && !Path::new(rest).exists()
                                && !is_solid_color_spec(rest)
                                && !second_trimmed.is_empty());
                        if known_connector {
                            (Some(first), second_trimmed)
                        } else {
                            (None, rest)
                        }
                    } else {
                        (None, rest)
                    };
                if !path_str.is_empty() {
                    let path = path_str.to_owned();
                    match connector_opt {
                        Some("ALL") | None => {
                            if connector_opt == Some("ALL") {
                                self.per_monitor_wallpapers.clear();
                            }
                            self.wallpaper_path = Some(path.clone());
                            self.wallpaper_panel.set_active(&path);
                        }
                        Some(conn) => {
                            self.per_monitor_wallpapers
                                .insert(conn.to_owned(), path.clone());
                            if self.wallpaper_path.is_none()
                                || self.focused_output.as_deref() == Some(conn)
                            {
                                self.wallpaper_path = Some(path.clone());
                                self.wallpaper_panel.set_active(&path);
                            }
                        }
                    }
                    if self.settings.config.theme.source
                        == kaze_config::config_types::PaletteSource::Wallpaper
                    {
                        self.trigger_wallpaper_theme_extraction(&path);
                    }
                    self.pending_hooks.push((
                        kaze_hooks::HookKind::WallpaperChanged,
                        vec![("KAZE_SHELL_WALLPAPER_PATH".to_owned(), path)],
                    ));
                    self.mark_wallpaper_dirty();
                } else if connector_opt.is_none() {
                    self.wallpaper_path = None;
                }
            }
            "wallpaper-next" | "wallpaper-previous" | "wallpaper-random" => {
                if self.wallpaper_panel.items.is_empty() {
                    self.populate_wallpapers_sync();
                }
                let connector_opt =
                    (!matches!(rest.trim(), "" | "ALL")).then(|| rest.trim().to_owned());
                let candidates: Vec<String> = self
                    .wallpaper_panel
                    .items
                    .iter()
                    .filter(|item| !self.wallpaper_dirs.contains(&item.path))
                    .map(|item| item.path.clone())
                    .collect();
                let count = candidates.len();
                if count > 0 {
                    let current_path = connector_opt
                        .as_deref()
                        .and_then(|out| self.per_monitor_wallpapers.get(out).map(String::as_str))
                        .or(self.wallpaper_path.as_deref());
                    let cur = current_path
                        .and_then(|p| candidates.iter().position(|item| item == p))
                        .unwrap_or(0);
                    let next = match verb {
                        "wallpaper-previous" => (cur + count - 1) % count,
                        "wallpaper-random" => {
                            let seed = SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .map_or(1, |d| d.subsec_nanos() as usize);
                            let idx = seed % count;
                            if idx == cur && count > 1 {
                                (idx + 1) % count
                            } else {
                                idx
                            }
                        }
                        _ => (cur + 1) % count,
                    };
                    self.queue_wallpaper_selection(connector_opt, &candidates[next], false);
                }
            }
            "dnd" => {
                let enabled = matches!(target, "true" | "1" | "on");
                self.set_dnd_state(enabled, false);
            }
            "notifications-clear" => {
                self.notifications.clear_all();
                self.notification_history.clear();
                self.clear_all_toast_interactions();
                self.cc_reply_state = None;
                self.cc_expanded_notifications.clear();
                self.pending_notification_ops
                    .push(NotificationSyncOp::ClearHistory);
                self.pending_notification_ops
                    .push(NotificationSyncOp::ClearAll);
                self.mark_toast_dirty();
                self.mark_bar_dirty();
                if matches!(
                    self.panel_manager.active(),
                    Some(PanelId::Notifications | PanelId::ControlCenter)
                ) {
                    self.mark_panel_dirty();
                }
            }
            "notifications-clear-active" => {
                self.notifications.clear_all();
                self.clear_all_toast_interactions();
                self.pending_notification_ops
                    .push(NotificationSyncOp::ClearAll);
                self.mark_toast_dirty();
            }
            "notifications-clear-history" => {
                self.pending_notification_ops
                    .push(NotificationSyncOp::ClearHistory);
                self.notification_history.clear();
                self.cc_reply_state = None;
                self.cc_expanded_notifications.clear();
                self.mark_bar_dirty();
                if matches!(
                    self.panel_manager.active(),
                    Some(PanelId::Notifications | PanelId::ControlCenter)
                ) {
                    self.mark_panel_dirty();
                }
            }
            "notification-dismiss" => {
                if let Ok(id) = rest.trim().parse::<u32>() {
                    self.dismiss_notification(id);
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Notifications | PanelId::ControlCenter)
                    ) {
                        self.mark_panel_dirty();
                    }
                }
            }
            "notification-add" => {
                let mut fields = rest.splitn(3, '\t');
                let id = fields
                    .next()
                    .and_then(|value| value.parse::<u32>().ok())
                    .unwrap_or(1);
                let summary = fields.next().unwrap_or("").to_owned();
                let body = fields.next().unwrap_or("").to_owned();
                self.push_notification(id, "Kaze Shell".to_owned(), summary, body);
            }
            "caffeine" => {
                let next = matches!(target, "true" | "1" | "on");
                let changed = self.caffeine_active != next;
                self.caffeine_active = next;
                self.control_center.caffeine = self.caffeine_active;
                self.pending_power_commands
                    .push(LivePowerCommand::SetCaffeine(self.caffeine_active));
                if changed {
                    self.show_osd(OsdKind::Caffeine, f32::from(u8::from(next)), !next);
                }
            }
            "caffeine-toggle" => {
                self.caffeine_active = !self.caffeine_active;
                self.control_center.caffeine = self.caffeine_active;
                self.pending_power_commands
                    .push(LivePowerCommand::SetCaffeine(self.caffeine_active));
                self.show_osd(
                    OsdKind::Caffeine,
                    f32::from(u8::from(self.caffeine_active)),
                    !self.caffeine_active,
                );
            }
            "power-cycle" => {
                let direction = if target == "prev" { -1 } else { 1 };
                self.pending_power_commands
                    .push(LivePowerCommand::CyclePowerProfile(direction));
            }
            "power-set" => {
                if target.is_empty() {
                    return Err("power-set requires a profile name".to_owned());
                }
                let changed = self.power_profile != target;
                self.power_profile = target.to_owned();
                self.control_center.power_profile = target != "balanced";
                self.pending_power_commands
                    .push(LivePowerCommand::SetPowerProfile(target.to_owned()));
                if changed {
                    self.show_osd(OsdKind::PowerProfile, 1.0, false);
                }
            }
            "dpms-on" => {
                self.pending_dpms = Some(true);
            }
            "dpms-off" => {
                self.pending_dpms = Some(false);
            }
            "nightlight-temperature-set" => {
                let temperature = target
                    .parse::<i32>()
                    .map_err(|_| "nightlight-temperature-set requires <kelvin>".to_owned())?;
                if !(1000..=10000).contains(&temperature) {
                    return Err(
                        "nightlight temperature must be between 1000 and 10000 kelvin".to_owned(),
                    );
                }
                self.nightlight_temp_override = Some(temperature as u32);
                self.pending_gamma_sync = true;
            }
            "nightlight-temperature-clear" => {
                self.nightlight_temp_override = None;
                self.pending_gamma_sync = true;
            }
            "nightlight-set" => {
                let enabled = matches!(target, "on" | "true" | "1");
                let prev = self.nightlight_active || self.nightlight_forced;
                self.nightlight_active = enabled;
                let now_on = self.nightlight_active || self.nightlight_forced;
                self.control_center.night_light = now_on;
                self.pending_gamma_sync = true;
                if prev != now_on {
                    self.show_osd(OsdKind::NightLight, f32::from(u8::from(now_on)), !now_on);
                }
            }
            "nightlight-toggle" => {
                self.nightlight_active = !self.nightlight_active;
                let now_on = self.nightlight_active || self.nightlight_forced;
                self.control_center.night_light = now_on;
                self.pending_gamma_sync = true;
                self.show_osd(OsdKind::NightLight, f32::from(u8::from(now_on)), !now_on);
            }
            "nightlight-force-toggle" => {
                self.nightlight_forced = !self.nightlight_forced;
                let now_on = self.nightlight_active || self.nightlight_forced;
                self.control_center.night_light = now_on;
                self.pending_gamma_sync = true;
                self.show_osd(OsdKind::NightLight, f32::from(u8::from(now_on)), !now_on);
            }
            "theme-mode-toggle" => {
                let current_dark = self.effective_theme_mode_dark();
                let next_app_dark = !current_dark;
                let next_mode_str = if next_app_dark { "dark" } else { "light" };
                self.settings.config.theme.mode = if next_app_dark {
                    kaze_config::config_types::ThemeMode::Dark
                } else {
                    kaze_config::config_types::ThemeMode::Light
                };
                let (style, generated, dark) = LiveFeatures::resolve_theme_style_with_wallpaper(
                    &self.settings.config,
                    self.wallpaper_path.as_deref(),
                );
                self.style = style;
                self.dark_mode = dark;
                self.trigger_theme_templates(generated, next_app_dark);
                self.pending_settings_patches.push(SettingsPatch {
                    path: "theme.mode".to_owned(),
                    value: serde_json::Value::String(next_mode_str.to_owned()),
                });
                self.pending_hooks.push((
                    kaze_hooks::HookKind::ThemeModeChanged,
                    vec![("KAZE_SHELL_THEME_MODE".to_owned(), next_mode_str.to_owned())],
                ));
                if !self.theme_hub_palettes.is_empty() {
                    self.populate_theme_hub();
                }
                self.motion.invalidate_panel_cache();
                self.mark_all_dirty();
            }
            "audio-volume-set" => {
                let max_vol = if self.settings.config.audio.enable_overdrive {
                    150
                } else {
                    100
                };
                let value = parse_percent_arg_capped(target, self.audio_volume, max_vol);
                self.set_volume_live(value);
            }
            "audio-volume-up" => {
                let step = parse_percent_arg(target, 5);
                let max_vol = if self.settings.config.audio.enable_overdrive {
                    150
                } else {
                    100
                };
                self.set_volume_live(self.audio_volume.saturating_add(step).min(max_vol));
            }
            "audio-volume-down" => {
                let step = parse_percent_arg(target, 5);
                self.set_volume_live(self.audio_volume.saturating_sub(step));
            }
            "audio-mute-toggle" => {
                self.toggle_mute_live();
            }
            "audio-unmute" => {
                if self.audio_muted {
                    self.toggle_mute_live();
                }
            }
            "mic-mute" => {
                self.toggle_mic_mute_live();
                self.show_osd(
                    OsdKind::Microphone,
                    self.control_center.mic_volume,
                    self.control_center.mic_muted,
                );
            }
            "mic-unmute" => {
                if self.control_center.mic_muted {
                    self.toggle_mic_mute_live();
                }
            }
            "mic-volume-set" => {
                let current = (self.control_center.mic_volume * 100.0).round() as u8;
                let value = parse_percent_arg(target, current);
                self.set_mic_volume_live(value);
                self.show_osd(
                    OsdKind::MicVolume,
                    self.control_center.mic_volume,
                    self.control_center.mic_muted,
                );
            }
            "mic-volume-up" | "mic-volume-down" => {
                let step = parse_percent_arg(target, 5);
                let current = (self.control_center.mic_volume * 100.0).round() as u8;
                let value = if verb == "mic-volume-up" {
                    current.saturating_add(step).min(100)
                } else {
                    current.saturating_sub(step)
                };
                self.set_mic_volume_live(value);
                self.show_osd(
                    OsdKind::MicVolume,
                    self.control_center.mic_volume,
                    self.control_center.mic_muted,
                );
            }
            "audio-volume-osd" | "mic-volume-osd" | "brightness-osd" | "keyboard-backlight-osd" => {
                let (kind, current, muted) = match verb {
                    "audio-volume-osd" => (
                        OsdKind::Volume,
                        f32::from(self.audio_volume) / 100.0,
                        self.audio_muted,
                    ),
                    "mic-volume-osd" => (
                        OsdKind::MicVolume,
                        self.control_center.mic_volume,
                        self.control_center.mic_muted,
                    ),
                    "brightness-osd" => {
                        (OsdKind::Brightness, self.control_center.brightness, false)
                    }
                    _ => (
                        OsdKind::KeyboardBacklight,
                        self.keyboard_backlight_level as f32
                            / self.keyboard_backlight_max.max(1) as f32,
                        false,
                    ),
                };
                let max = if verb.ends_with("volume-osd")
                    && self.settings.config.audio.enable_overdrive
                {
                    150.0
                } else {
                    100.0
                };
                let value = if rest.is_empty() {
                    current
                } else {
                    crate::application_ipc::normalized_or_percent(rest, max)
                        .ok_or("invalid OSD value")?
                };
                self.show_osd(kind, value, muted);
            }
            "keyboard-backlight-up" | "keyboard-backlight-down" => {
                let step = parse_percent_arg(target, 10) as i32;
                let delta = if verb == "keyboard-backlight-up" {
                    step
                } else {
                    -step
                };
                self.pending_power_commands
                    .push(LivePowerCommand::KeyboardBacklightAdjust(delta));
                let cur = if self.keyboard_backlight_max > 0 {
                    (self.keyboard_backlight_level as f32 / self.keyboard_backlight_max as f32)
                        * 100.0
                } else {
                    0.0
                };
                let val = ((cur + delta as f32) / 100.0).clamp(0.0, 1.0);
                self.show_osd(OsdKind::KeyboardBacklight, val, false);
            }
            "keyboard-backlight-toggle" => {
                self.pending_power_commands
                    .push(LivePowerCommand::KeyboardBacklightToggle);
                let val = if self.keyboard_backlight_level > 0 {
                    0.0
                } else {
                    1.0
                };
                self.show_osd(OsdKind::KeyboardBacklight, val, false);
            }
            "keyboard-backlight-set" => {
                let value = parse_percent_arg(target, 50);
                self.pending_power_commands
                    .push(LivePowerCommand::KeyboardBacklightSet(i32::from(value)));
                self.show_osd(OsdKind::KeyboardBacklight, f32::from(value) / 100.0, false);
            }
            "osd-show" => {
                let kind = match target {
                    "brightness" => OsdKind::Brightness,
                    "mic" | "microphone" => OsdKind::Microphone,
                    "capslock" | "caps" => {
                        self.osd_lock_key = kaze_shell_panels::parity_extras::LockKey::Caps;
                        OsdKind::CapsLock
                    }
                    "numlock" | "num" => {
                        self.osd_lock_key = kaze_shell_panels::parity_extras::LockKey::Num;
                        OsdKind::LockKeys
                    }
                    "scrolllock" | "scroll" => {
                        self.osd_lock_key = kaze_shell_panels::parity_extras::LockKey::Scroll;
                        OsdKind::LockKeys
                    }
                    "layout" | "keyboard-layout" => OsdKind::KeyboardLayout,
                    "media" => OsdKind::Media,
                    "privacy" => OsdKind::Privacy,
                    "power" | "power-profile" => OsdKind::PowerProfile,
                    "wifi" | "network" => OsdKind::Wifi,
                    "kbd" | "keyboard-backlight" => OsdKind::KeyboardBacklight,
                    "bluetooth" => OsdKind::Bluetooth,
                    "caffeine" => OsdKind::Caffeine,
                    "nightlight" => OsdKind::NightLight,
                    "dnd" => OsdKind::Dnd,
                    "volume" => OsdKind::Volume,
                    _ => {
                        let content = OsdContent::parse(rest)?;
                        self.show_osd_content(
                            OsdKind::Media,
                            content.progress.unwrap_or_default(),
                            content.inactive,
                            Some(content),
                        );
                        return Ok(());
                    }
                };
                let val = match kind {
                    OsdKind::Brightness => f32::from(self.brightness_percent.unwrap_or(70)) / 100.0,
                    OsdKind::Microphone => self.control_center.mic_volume,
                    OsdKind::KeyboardBacklight => {
                        self.keyboard_backlight_level as f32
                            / self.keyboard_backlight_max.max(1) as f32
                    }
                    OsdKind::CapsLock => f32::from(u8::from(self.caps_lock)),
                    OsdKind::LockKeys => match self.osd_lock_key {
                        kaze_shell_panels::parity_extras::LockKey::Caps => {
                            f32::from(u8::from(self.caps_lock))
                        }
                        kaze_shell_panels::parity_extras::LockKey::Num => {
                            f32::from(u8::from(self.num_lock))
                        }
                        kaze_shell_panels::parity_extras::LockKey::Scroll => {
                            f32::from(u8::from(self.scroll_lock))
                        }
                    },
                    OsdKind::Wifi => f32::from(u8::from(self.wifi_enabled)),
                    OsdKind::Bluetooth => f32::from(u8::from(self.bluetooth_powered)),
                    OsdKind::Caffeine => f32::from(u8::from(self.caffeine_active)),
                    OsdKind::NightLight => {
                        f32::from(u8::from(self.nightlight_active || self.nightlight_forced))
                    }
                    OsdKind::Dnd => f32::from(u8::from(self.notifications.dnd)),
                    OsdKind::Privacy => f32::from(u8::from(
                        self.privacy_mic || self.privacy_camera || self.privacy_screen,
                    )),
                    OsdKind::Media => f32::from(u8::from(self.media_playing)),
                    OsdKind::PowerProfile | OsdKind::KeyboardLayout => 1.0,
                    _ => f32::from(self.audio_volume) / 100.0,
                };
                let muted = match kind {
                    OsdKind::Volume => self.audio_muted,
                    OsdKind::Microphone | OsdKind::MicVolume => self.control_center.mic_muted,
                    _ => false,
                };
                self.show_osd(kind, val, muted);
            }
            "osd-enable" | "osd-disable" | "osd-toggle" => {
                let enabled = verb == "osd-enable" || (verb == "osd-toggle" && !self.osd_enabled());
                self.osd_enabled_override = Some(enabled);
                if !enabled {
                    self.hide_osd();
                }
            }
            "notification-invoke-latest" => {
                if let Some(latest) = self
                    .notifications
                    .items
                    .iter()
                    .rev()
                    .find(|item| item.has_action("default"))
                {
                    self.pending_notif_actions.push((
                        latest.id,
                        "default".into(),
                        String::new(),
                        String::new(),
                    ));
                    if !latest.data.resident {
                        self.dismiss_notification(latest.id);
                    }
                }
            }
            "brightness-set" | "brightness-up" | "brightness-down" => {
                self.brightness_command(verb, rest)?
            }
            "workspace-switch" => {
                let parts: Vec<_> = rest.split_whitespace().collect();
                if parts.len() != 1 || !matches!(parts[0], "next" | "prev") {
                    return Err("workspace-switch requires <next|prev>".to_owned());
                }
                self.pending_workspace_switch = Some(parts[0].to_owned());
            }
            "taskbar-cycle" => {
                if !self.running_windows.is_empty() {
                    let active = self
                        .running_windows
                        .iter()
                        .position(|window| window.focused)
                        .unwrap_or(0);
                    let next = if target == "prev" {
                        (active + self.running_windows.len() - 1) % self.running_windows.len()
                    } else {
                        (active + 1) % self.running_windows.len()
                    };
                    self.pending_focus_window = Some(self.running_windows[next].id.clone());
                }
            }
            "media" => {
                let (media_sub, media_arg) = rest
                    .split_once(char::is_whitespace)
                    .map_or((rest, ""), |(a, b)| (a, b.trim()));
                match media_sub {
                    "toggle" | "play-pause" => self
                        .pending_media_net
                        .push(LiveMediaNetCommand::MediaPlayPause),
                    "play" => self.pending_media_net.push(LiveMediaNetCommand::MediaPlay),
                    "pause" => self.pending_media_net.push(LiveMediaNetCommand::MediaPause),
                    "stop" => self.pending_media_net.push(LiveMediaNetCommand::MediaStop),
                    "next" => self.pending_media_net.push(LiveMediaNetCommand::MediaNext),
                    "previous" | "prev" => {
                        self.pending_media_net.push(LiveMediaNetCommand::MediaPrev)
                    }
                    "shuffle" => self
                        .pending_media_net
                        .push(LiveMediaNetCommand::MediaToggleShuffle),
                    "loop" => self
                        .pending_media_net
                        .push(LiveMediaNetCommand::MediaCycleLoop),
                    "volume-set" => {
                        let max_vol = if self.settings.config.audio.enable_overdrive {
                            150
                        } else {
                            100
                        };
                        let value = parse_percent_arg_capped(media_arg, self.audio_volume, max_vol);
                        self.set_volume_live(value);
                        self.show_osd(
                            OsdKind::Volume,
                            f32::from(self.audio_volume) / 100.0,
                            self.audio_muted,
                        );
                    }
                    "volume-up" | "volume-down" => {
                        let step = parse_percent_arg(media_arg, 5);
                        let max_vol = if self.settings.config.audio.enable_overdrive {
                            150
                        } else {
                            100
                        };
                        let next = if media_sub == "volume-up" {
                            self.audio_volume.saturating_add(step).min(max_vol)
                        } else {
                            self.audio_volume.saturating_sub(step)
                        };
                        self.set_volume_live(next);
                        self.show_osd(
                            OsdKind::Volume,
                            f32::from(self.audio_volume) / 100.0,
                            self.audio_muted,
                        );
                    }
                    "next-player" | "previous-player" | "prev-player" => {
                        if !self.media_players.is_empty() {
                            let cur = self
                                .media_players
                                .iter()
                                .position(|p| p == &self.media_player)
                                .unwrap_or(0);
                            let len = self.media_players.len();
                            let idx = if media_sub == "next-player" {
                                (cur + 1) % len
                            } else {
                                (cur + len - 1) % len
                            };
                            if let Some(player) = self.media_players.get(idx).cloned() {
                                self.media_player = player.clone();
                                self.pending_media_net
                                    .push(LiveMediaNetCommand::MediaSelectPlayer(player));
                            }
                        }
                    }
                    _ => return Err(format!("invalid media action: {rest}")),
                }
            }
            "network-toggle" | "wifi-toggle" => self
                .pending_media_net
                .push(LiveMediaNetCommand::SetWifiEnabled(!self.wifi_enabled)),
            "wifi-enable" => self
                .pending_media_net
                .push(LiveMediaNetCommand::SetWifiEnabled(true)),
            "wifi-disable" => self
                .pending_media_net
                .push(LiveMediaNetCommand::SetWifiEnabled(false)),
            "wifi-scan" => self.pending_media_net.push(LiveMediaNetCommand::WifiScan),
            "wifi-disconnect" => self
                .pending_media_net
                .push(LiveMediaNetCommand::WifiDisconnect),
            "wifi-connect" => {
                let mut parts = rest.splitn(2, ' ');
                let ssid = parts.next().unwrap_or("").trim();
                let pw = parts
                    .next()
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .map(|p| kaze_security::SecureBuffer::from_bytes(p.as_bytes()));
                if let Some(ap) = self
                    .access_points
                    .iter()
                    .find(|ap| ap.ssid == ssid)
                    .cloned()
                {
                    self.pending_media_net
                        .push(LiveMediaNetCommand::WifiConnect {
                            ap_path: ap.id,
                            username: None,
                            password: pw,
                        });
                } else {
                    return Err(format!("unknown wifi network: {ssid}"));
                }
            }
            "bluetooth-toggle" => {
                if !self.bluetooth_available {
                    return Err("bluetooth state unavailable".to_owned());
                }
                self.bluetooth_powered = !self.bluetooth_powered;
                self.pending_media_net
                    .push(LiveMediaNetCommand::SetBluetoothPowered(
                        self.bluetooth_powered,
                    ));
            }
            "bluetooth-set" | "bluetooth-enable" | "bluetooth-disable" => {
                if !self.bluetooth_available {
                    return Err("bluetooth state unavailable".to_owned());
                }
                let enabled = match verb {
                    "bluetooth-enable" => true,
                    "bluetooth-disable" => false,
                    _ => match target {
                        "true" | "on" | "1" => true,
                        "false" | "off" | "0" => false,
                        _ => return Err("bluetooth-set requires <true|false>".to_owned()),
                    },
                };
                self.bluetooth_powered = enabled;
                self.pending_media_net
                    .push(LiveMediaNetCommand::SetBluetoothPowered(enabled));
            }
            "dnd-toggle" | "notification-dnd-toggle" => {
                let next = !self.notifications.dnd;
                self.set_dnd_state(next, true);
            }
            "notification-mute-app" => {
                let app = rest.trim();
                if app.is_empty() {
                    return Err("notification-mute-app requires <app-name>".to_owned());
                }
                self.toggle_mute_notification_app(app);
            }
            "screenshot-region" => {
                if self.live_mode {
                    self.pending_region_capture = true;
                } else {
                    self.pending_screenshot = Some("region".to_owned());
                }
            }
            "screenshot-fullscreen" => {
                self.pending_screenshot = Some("fullscreen".to_owned());
            }
            "screenshot-window" => {
                self.pending_screenshot = Some("window".to_owned());
            }
            "annotate" | "screenshot-annotate" => {
                if verb == "annotate" && !rest.trim().is_empty() {
                    use std::os::unix::fs::OpenOptionsExt;
                    const MAX_ANNOTATE_BYTES: u64 = 64 * 1024 * 1024;
                    let raw = rest.trim();
                    let unquoted = kaze_core::util::string_utils::split_shell_words(raw)
                        .ok()
                        .filter(|tokens| tokens.len() == 1)
                        .and_then(|mut tokens| tokens.pop())
                        .unwrap_or_else(|| raw.to_owned());
                    let path = Path::new(&unquoted);
                    let file = std::fs::OpenOptions::new()
                        .read(true)
                        .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
                        .open(path)
                        .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
                    let meta = file
                        .metadata()
                        .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
                    if !meta.is_file() {
                        return Err(format!(
                            "failed to read {}: not a regular file",
                            path.display()
                        ));
                    }
                    if meta.len() > MAX_ANNOTATE_BYTES {
                        return Err(format!(
                            "failed to read {}: file exceeds 64 MiB limit",
                            path.display()
                        ));
                    }
                    let mut bytes = Vec::with_capacity(meta.len().min(1024 * 1024) as usize);
                    file.take(MAX_ANNOTATE_BYTES + 1)
                        .read_to_end(&mut bytes)
                        .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
                    if bytes.len() as u64 > MAX_ANNOTATE_BYTES {
                        return Err(format!(
                            "failed to read {}: file exceeds 64 MiB limit",
                            path.display()
                        ));
                    }
                    let tex = kaze_render::codecs::image_codec::decode_image(&bytes)
                        .map_err(|err| format!("failed to decode {}: {err}", path.display()))?;
                    let image = kaze_capture::ScreencopyImage::from_raw(
                        tex.width,
                        tex.height,
                        tex.pixels.to_vec(),
                    )
                    .ok_or_else(|| "invalid image dimensions".to_owned())?;
                    self.open_annotation_overlay(Some(image));
                } else if self.live_mode {
                    self.pending_annotation_capture = true;
                } else {
                    self.open_annotation_overlay(None);
                }
            }
            "keyboard-layout-cycle" => {
                self.pending_layout_cycle = true;
            }
            "display-status" => {
                let mut parts = rest.splitn(2, char::is_whitespace);
                let mode = parts.next().unwrap_or("").trim();
                let detail = parts.next().unwrap_or("").trim();
                if mode.is_empty() || mode == "idle" {
                    self.display_status = None;
                    if !self.island_activities.contains_key("record") {
                        self.recording_started_at = None;
                        self.recording_last_secs = None;
                    }
                } else {
                    self.display_status = Some((mode.to_owned(), detail.to_owned()));
                    if mode == "recording" && self.recording_started_at.is_none() {
                        self.recording_started_at = Some(Instant::now());
                        self.recording_last_secs = Some(0);
                    } else if mode != "recording" && !self.island_activities.contains_key("record")
                    {
                        self.recording_started_at = None;
                        self.recording_last_secs = None;
                    }
                }
                self.mark_bar_dirty();
            }
            "vm-status" => {
                let mut parts = rest.splitn(2, char::is_whitespace);
                let count = parts
                    .next()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .unwrap_or(0);
                let detail = if count == 0 {
                    String::new()
                } else {
                    parts.next().unwrap_or("").trim().to_owned()
                };
                self.vm_running_count = count;
                self.vm_status_detail = detail;
                self.mark_bar_dirty();
                if self.vm_hub_open() {
                    self.vm_hub_status.clear();
                    self.populate_vm_hub();
                    self.mark_panel_dirty();
                }
            }
            "island-activity" => {
                let mut parts = rest.splitn(2, char::is_whitespace);
                let id = parts.next().unwrap_or("").trim();
                let payload = parts.next().unwrap_or("").trim();
                if !id.is_empty()
                    && id.len() <= 64
                    && (self.island_activities.contains_key(id)
                        || self.island_activities.len() < 16)
                {
                    let bounded = truncate_utf8_bytes(payload, 4096).to_owned();
                    self.island_activities.insert(id.to_owned(), bounded);
                    if id == "record" && self.recording_started_at.is_none() {
                        self.recording_started_at = Some(Instant::now());
                        self.recording_last_secs = Some(0);
                    }
                    self.mark_bar_dirty();
                }
            }
            "island-clear" => {
                let id = rest.trim();
                if id.is_empty() || id == "all" {
                    self.island_activities.clear();
                    self.recording_started_at = None;
                    self.recording_last_secs = None;
                } else {
                    self.island_activities.remove(id);
                    if id == "record" {
                        self.recording_started_at = None;
                        self.recording_last_secs = None;
                    }
                }
                self.mark_bar_dirty();
            }
            "island-toggle" => {
                self.bar_visible = !self.bar_visible;
                self.mark_bar_dirty();
            }
            "bar-peek" => {
                let next = match rest.trim().to_ascii_lowercase().as_str() {
                    "on" | "true" | "1" => true,
                    "off" | "false" | "0" => false,
                    _ => !self.bar_peek_forced,
                };
                self.bar_peek_forced = next;
                self.mark_bar_dirty();
            }
            "layout-next" => {
                let next_idx = (self.layout_preset_index + 1) % 4;
                let preset = match next_idx {
                    0 => "island",
                    1 => "zentui",
                    2 => "swiss",
                    _ => "ghost",
                };
                self.apply_layout_preset(preset, true, true);
            }
            "layout-set" => {
                let preset = rest.trim();
                if let Some(canonical) = crate::application_ipc::canonical_layout_preset(preset) {
                    self.apply_layout_preset(canonical, true, true);
                } else {
                    return Err(format!("unknown layout preset '{preset}'"));
                }
            }
            "timer-start" => {
                let parsed: serde_json::Value =
                    serde_json::from_str(rest.trim()).map_err(|e| e.to_string())?;
                let secs = parsed
                    .get("secs")
                    .and_then(serde_json::Value::as_u64)
                    .filter(|&s| (1..=86_400).contains(&s))
                    .ok_or_else(|| "invalid timer duration".to_owned())?;
                let dnd = parsed
                    .get("dnd")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                let label = parsed
                    .get("label")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                self.start_focus_timer(secs, dnd, label);
            }
            "timer-pause" => {
                self.pause_focus_timer();
            }
            "timer-resume" => {
                self.resume_focus_timer();
            }
            "timer-toggle" => {
                self.toggle_focus_timer();
            }
            "timer-stop" => {
                self.stop_focus_timer();
            }
            "settings-open-plugin" => {
                if !kaze_config::config_types::is_valid_plugin_id(rest) {
                    return Err("settings-open-plugin requires <author/plugin>".into());
                }
                let config = &self.settings.config.plugins;
                let index = config
                    .enabled
                    .iter()
                    .position(|id| id == rest)
                    .ok_or("plugin is not enabled")?;
                if !self.configurable_plugins.contains(rest) {
                    return Err("plugin is missing or has no settings".into());
                }
                self.pending_settings_reset = None;
                self.settings_target_bar = None;
                self.settings_target_widget = None;
                self.last_settings_target = Some(rest.to_owned());
                self.settings.select_tab(SettingsTab::Plugins);
                self.settings_page =
                    Some((SettingsTab::Plugins, parity_session::SETTINGS_PLUGINS_TAB));
                self.settings_subview = 3;
                self.settings_focus = Some(format!("plugin:{rest}:toggle"));
                self.settings_scroll = index as f32 * 64.0;
                self.settings_text_input = None;
                self.panel_manager.open(PanelId::Custom("settings".into()));
                self.mark_panel_dirty();
            }
            "effects-profile-set" => {
                let response = self.easyeffects.handle_ipc_effects_profile_set(rest, None);
                let trimmed = response.trim();
                if let Some(err) = trimmed.strip_prefix("error:") {
                    return Err(err.trim().to_owned());
                }
            }
            "plugin" => {
                let mut parts = rest.split_whitespace();
                let sub = parts.next().unwrap_or("");
                let pid = parts.next().unwrap_or("").trim();
                match sub {
                    "enable" | "disable" | "toggle" if !pid.is_empty() => {
                        let currently = self
                            .settings
                            .config
                            .plugins
                            .enabled
                            .iter()
                            .any(|id| id == pid);
                        let next = match sub {
                            "enable" => true,
                            "disable" => false,
                            _ => !currently,
                        };
                        if next && !currently {
                            self.settings.config.plugins.enabled.push(pid.to_owned());
                        } else if !next {
                            self.settings.config.plugins.enabled.retain(|id| id != pid);
                        }
                        self.pending_settings_patches.push(SettingsPatch {
                            path: "plugins.enabled".to_owned(),
                            value: serde_json::Value::Array(
                                self.settings
                                    .config
                                    .plugins
                                    .enabled
                                    .iter()
                                    .cloned()
                                    .map(serde_json::Value::String)
                                    .collect(),
                            ),
                        });
                        self.pending_config_reload = true;
                    }
                    "open" => {
                        return self.handle_action(&format!("plugin-layer-open {pid}"));
                    }
                    "" => {
                        self.pending_settings_reset = None;
                        self.settings_page = Some((
                            self.settings.active_tab(),
                            parity_session::SETTINGS_PLUGINS_TAB,
                        ));
                        self.panel_manager.open(PanelId::Custom("settings".into()));
                    }
                    entry if kaze_scripting::plugin_id::is_valid_plugin_entry_id(entry) => {
                        let mut router = kaze_scripting::plugin_ipc::PluginIpcRouter::default();
                        let outputs = self
                            .all_output_rects
                            .iter()
                            .map(|(name, _)| kaze_scripting::plugin_ipc::IpcOutput {
                                connector: name.clone(),
                                ..kaze_scripting::plugin_ipc::IpcOutput::default()
                            })
                            .collect();
                        router
                            .set_outputs(outputs, self.focused_output.clone().unwrap_or_default());
                        let reply = router.dispatch(rest);
                        let trimmed_reply = reply.trim();
                        if let Some(err) = trimmed_reply.strip_prefix("error:") {
                            return Err(err.trim().to_owned());
                        }
                    }
                    _ => return Err(format!("invalid plugin command: {rest}")),
                }
            }
            "color-pick" => {
                if self.live_mode && rest.trim() == "screen" {
                    self.pending_eyedropper_capture = true;
                } else {
                    self.open_or_toggle_panel(true, "color-picker", None, None);
                }
            }
            "setup-wizard" => {
                self.open_or_toggle_panel(false, "setup-wizard", None, None);
            }
            "plugin-layer-open" => {
                let title = if rest.is_empty() {
                    "Plugins".to_owned()
                } else {
                    rest.to_owned()
                };
                let mut root = UiTreeNode {
                    kind: "column".to_owned(),
                    key: "plugin-root".to_owned(),
                    props: std::collections::BTreeMap::new(),
                    children: Vec::new(),
                };
                let mut header = UiTreeNode {
                    kind: "label".to_owned(),
                    key: "plugin-title".to_owned(),
                    props: std::collections::BTreeMap::new(),
                    children: Vec::new(),
                };
                header
                    .props
                    .insert("text".to_owned(), UiTreeValue::String(title.clone()));
                root.children.push(header);
                if self.settings.config.plugins.enabled.is_empty() {
                    let mut empty = UiTreeNode {
                        kind: "label".to_owned(),
                        key: "plugin-empty".to_owned(),
                        props: std::collections::BTreeMap::new(),
                        children: Vec::new(),
                    };
                    empty.props.insert(
                        "text".to_owned(),
                        UiTreeValue::String("No enabled plugins".to_owned()),
                    );
                    root.children.push(empty);
                } else {
                    for plugin_id in &self.settings.config.plugins.enabled {
                        let mut row = UiTreeNode {
                            kind: "button".to_owned(),
                            key: format!("plugin:{plugin_id}"),
                            props: std::collections::BTreeMap::new(),
                            children: Vec::new(),
                        };
                        row.props
                            .insert("label".to_owned(), UiTreeValue::String(plugin_id.clone()));
                        root.children.push(row);
                    }
                }
                self.plugin_layer_title = title;
                self.plugin_layer_tree = Some(root);
                self.open_or_toggle_panel(false, "plugin-layer", None, None);
            }
            "plugin-layer-close" => {
                self.plugin_layer_tree = None;
                if matches!(
                    self.panel_manager.active(),
                    Some(PanelId::Custom(name)) if name == "plugin-layer"
                ) {
                    self.close_active_panel_with_cleanup();
                }
            }
            "confirm-open" => {
                let mut parts = rest.splitn(3, '|');
                let title = parts.next().filter(|s| !s.is_empty()).unwrap_or("Confirm");
                let message = parts
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Proceed with this action?");
                let action = parts.next().unwrap_or("").trim().to_owned();
                self.confirm_dialog = Some((ConfirmDialog::new(title, message), action));
                self.open_or_toggle_panel(false, "confirm", None, None);
            }
            "canvas-edit-toggle" | "desktop-widgets-toggle-edit" => {
                let next = !self.desktop_widgets.is_editing();
                self.desktop_widgets.set_edit_mode(next);
                self.sync_desktop_widgets_from_config();
            }
            "desktop-widgets-edit" => {
                self.desktop_widgets.set_edit_mode(true);
                self.sync_desktop_widgets_from_config();
            }
            "desktop-widgets-exit" => {
                self.desktop_widgets.set_edit_mode(false);
                self.sync_desktop_widgets_from_config();
            }
            "desktop-widgets-show" => {
                self.settings.config.desktop_widgets.enabled = true;
                self.sync_desktop_widgets_from_config();
            }
            "desktop-widgets-hide" => {
                self.settings.config.desktop_widgets.enabled = false;
                self.desktop_widgets.set_edit_mode(false);
                self.sync_desktop_widgets_from_config();
            }
            "desktop-widgets-toggle" => {
                let next = !self.settings.config.desktop_widgets.enabled;
                self.settings.config.desktop_widgets.enabled = next;
                if !next {
                    self.desktop_widgets.set_edit_mode(false);
                }
                self.sync_desktop_widgets_from_config();
            }
            "workspace-alert-add" => {
                if rest.is_empty() {
                    return Err("workspace-alert-add requires <workspace>".to_owned());
                }
                if !self
                    .workspaces
                    .iter()
                    .any(|workspace| workspace.name == rest || workspace.id.to_string() == rest)
                {
                    return Err(format!("unknown workspace '{}'", rest));
                }
                if !self.workspace_alerts.iter().any(|item| item == rest) {
                    self.workspace_alerts.push(rest.to_owned());
                }
                self.pending_workspace_alerts.push(trimmed.to_owned());
            }
            "workspace-alert-clear" => {
                if rest.is_empty() {
                    return Err("workspace-alert-clear requires <workspace>".to_owned());
                }
                if !rest.is_empty() {
                    self.workspace_alerts.retain(|item| item != rest);
                }
                self.pending_workspace_alerts.push(trimmed.to_owned());
            }
            "workspace-alert-clear-all" => {
                self.workspace_alerts.clear();
                self.pending_workspace_alerts.push(trimmed.to_owned());
            }
            "workspace-alert-add-window" => {
                let parts: Vec<_> = rest.split_whitespace().collect();
                if parts.len() != 1 {
                    return Err("workspace-alert-add-window requires <window-id>".to_owned());
                }
                if let Some(window) = self
                    .running_windows
                    .iter()
                    .find(|window| window.id == parts[0] || window.app_id == parts[0])
                {
                    self.pending_workspace_alerts
                        .push(format!("workspace-alert-add {}", window.workspace));
                } else {
                    return Err(format!(
                        "could not resolve workspace for window id '{}'",
                        parts[0]
                    ));
                }
            }
            "workspace-alert-status" => {
                if !rest.is_empty() {
                    return Err("workspace-alert-status takes no arguments".to_owned());
                }
                self.pending_workspace_alerts.push(trimmed.to_owned());
            }
            "clipboard-copy" => {
                if rest.is_empty() {
                    return Err("clipboard-copy requires text".into());
                } else {
                    if self.live_mode {
                        self.enqueue_copy_text(rest.to_owned());
                    } else if !copy_to_clipboard(rest) {
                        return Err("failed to set the clipboard selection".to_owned());
                    }
                    if !self.clipboard_paused
                        && !self
                            .clipboard
                            .entries
                            .iter()
                            .any(|entry| entry.text == rest)
                    {
                        self.push_clipboard_text_entry(rest.to_owned());
                    }
                }
            }
            "clipboard-clear" => {
                if self.live_mode {
                    self.pending_clipboard_ops
                        .push(PendingClipboardOp::ClearUnpinned);
                }
                let mut kept_entries = Vec::new();
                let mut kept_meta = Vec::new();
                for (idx, entry) in self.clipboard.entries.drain(..).enumerate() {
                    let meta = self.clipboard_meta.get(idx).cloned().unwrap_or_default();
                    if entry.pinned {
                        kept_entries.push(entry);
                        kept_meta.push(meta);
                    }
                }
                self.clipboard.entries = kept_entries;
                self.clipboard_meta = kept_meta;
                self.clipboard.selected = 0;
                self.clipboard_history_changed();
            }
            "clipboard-pause" => {
                let next = match rest.trim() {
                    "" | "toggle" => !self.clipboard_paused,
                    "on" | "true" | "1" => true,
                    "off" | "false" | "0" => false,
                    other => return Err(format!("invalid clipboard-pause argument: {other}")),
                };
                self.clipboard_paused = next;
                self.pending_clipboard_ops
                    .push(PendingClipboardOp::SetPaused(next));
                self.mark_panel_dirty();
            }
            _ => return Err(format!("unsupported GUI action: {trimmed}")),
        }
        if was_launcher
            && self.panel_manager.active() != Some(&PanelId::Launcher)
            && self.dmenu_active
        {
            self.dmenu_finished = Some(None);
        }
        if was_vm_settings
            && !self.vm_settings_selected()
            && prev_panel.as_ref() == self.panel_manager.active()
        {
            self.clear_vm_hub();
        }
        self.cleanup_departing_panel_state(prev_panel.as_ref());
        self.sync_panel_lifecycle(prev_panel.as_ref());
        self.cancel_polkit_if_inactive();
        self.dirty = true;
        Ok(())
    }
}

#[cfg(test)]
mod cycle5c_tests {
    use super::*;

    #[test]
    fn settings_deep_links_validate_before_opening_and_keep_the_target(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut state = ShellGuiState::default();
        state.settings.config.bars = vec![kaze_config::config_types::BarConfig {
            name: "top".into(),
            ..Default::default()
        }];
        for action in [
            "settings-open-widget",
            "settings-open-widget clock",
            "settings-open widget:",
            "settings-open-widget wrong clock",
            "settings-open-widget top missing",
            "settings-open-plugin",
            "settings-open-plugin invalid",
            "settings-open-plugin test/demo",
            "settings-open-plugin test/demo extra",
        ] {
            assert!(state.handle_action(action).is_err(), "{action}");
            assert!(state.panel_manager.active().is_none());
        }
        state.handle_action("settings-open-widget top clock")?;
        assert_eq!(state.settings_target_bar.as_deref(), Some("top"));
        assert_eq!(state.settings_target_widget.as_deref(), Some("clock"));
        let dir = tempfile::tempdir()?;
        let plugin = dir.path().join("demo");
        std::fs::create_dir(&plugin)?;
        let plugins = &mut state.settings.config.plugins;
        plugins.enabled = vec!["test/demo".into()];
        plugins.sources = vec![kaze_config::config_types::PluginSourceConfig {
            name: "fixture".into(),
            location: dir.path().to_string_lossy().into_owned(),
            kind: kaze_config::config_types::PluginSourceKind::Path,
            enabled: true,
        }];
        let manifest = "id = 'test/demo'\nname = 'Demo'\nversion = '1.0.0'\nplugin_api = 60\n[[widget]]\nid = 'bar'\nentry = 'main.luau'\n";
        std::fs::write(plugin.join("plugin.toml"), manifest)?;
        let mut features = LiveFeatures::new_headless();
        features.reload_plugins(&state.settings.config);
        state.sync_plugin_widgets(&features);
        assert!(state
            .handle_action("settings-open-plugin test/demo")
            .is_err());
        std::fs::write(
            plugin.join("plugin.toml"),
            format!(
                "{manifest}[[setting]]\nkey='speed'\nlabel_key='speed'\ntype='int'\ndefault=2\n"
            ),
        )?;
        features.reload_plugins(&state.settings.config);
        state.sync_plugin_widgets(&features);
        state.handle_action("settings-open-plugin test/demo")?;
        assert_eq!(state.last_settings_target.as_deref(), Some("test/demo"));
        assert_eq!(state.settings.active_tab(), SettingsTab::Plugins);
        assert!(state.settings_target_bar.is_none());
        Ok(())
    }

    #[test]
    fn lockscreen_refuses_mutating_actions_and_allows_lock_safe_verbs() {
        let mut state = ShellGuiState::new();
        assert!(state.begin_lock(false));
        assert!(state.locked);

        let refused = [
            "panel-open launcher",
            "settings-open",
            "session shutdown",
            "session menu",
            "caffeine true",
            "dock-hide",
            "bar-hide",
            "clipboard-copy secret",
            "screenshot-fullscreen",
            "annotate",
            "timer-start {\"secs\":60}",
            "wifi-disable",
            "nightlight-toggle",
            "power-set performance",
            "notification-dismiss 1",
            "notifications-clear",
            "color-pick screen",
        ];
        for cmd in refused {
            let err = state
                .handle_action(cmd)
                .expect_err(&format!("expected lock refusal for '{cmd}'"));
            assert!(
                err.contains("locked"),
                "expected 'locked' in error for '{cmd}', got: {err}"
            );
        }

        let allowed = [
            "audio-volume-up 5",
            "notifications-clear-active",
            "keyboard-layout-cycle",
            "dpms-off",
            "session lock",
            "panel-close",
            "media play-pause",
            "window-switcher close",
            "osd-show volume",
            "dnd true",
        ];
        for cmd in allowed {
            assert!(
                state.handle_action(cmd).is_ok(),
                "expected '{cmd}' to be allowed while locked"
            );
        }
        assert!(state.pending_layout_cycle);
        assert_eq!(state.pending_dpms, Some(false));
    }

    #[test]
    fn volume_set_and_media_volume_set_respect_overdrive_and_ignore_nan() {
        let mut state = ShellGuiState::new();
        state.audio_volume = 50;
        state.settings.config.audio.enable_overdrive = false;

        assert!(state.handle_action("audio-volume-set 135").is_ok());
        assert_eq!(state.audio_volume, 100);
        assert!(state.handle_action("media volume-set 140").is_ok());
        assert_eq!(state.audio_volume, 100);

        state.settings.config.audio.enable_overdrive = true;
        assert!(state.handle_action("audio-volume-set 135").is_ok());
        assert_eq!(state.audio_volume, 135);
        assert!(state.handle_action("media volume-set 140").is_ok());
        assert_eq!(state.audio_volume, 140);
        assert!(state.handle_action("audio-volume-set NaN").is_ok());
        assert_eq!(state.audio_volume, 140);
        assert!(state.handle_action("media volume-set inf").is_ok());
        assert_eq!(state.audio_volume, 140);
    }

    #[test]
    fn annotate_rejects_dev_zero_directories_and_fifos_without_blocking() {
        let mut state = ShellGuiState::new();
        let err_zero = state
            .handle_action("annotate /dev/zero")
            .expect_err("/dev/zero must fail");
        assert!(err_zero.contains("not a regular file"));

        let err_dir = state
            .handle_action("annotate /tmp")
            .expect_err("/tmp must fail");
        assert!(err_dir.contains("not a regular file"));

        let tmp = tempfile::tempdir().expect("tempdir");
        let fifo = tmp.path().join("pipe.fifo");
        let c_fifo =
            std::ffi::CString::new(fifo.to_string_lossy().as_bytes()).expect("cstring fifo");
        let rc = unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) };
        assert_eq!(rc, 0, "mkfifo should succeed");
        let err_fifo = state
            .handle_action(&format!("annotate {}", fifo.display()))
            .expect_err("fifo must fail immediately");
        assert!(err_fifo.contains("not a regular file"));

        let oversized = tmp.path().join("huge.png");
        let huge = std::fs::File::create(&oversized).expect("create sparse file");
        huge.set_len(64 * 1024 * 1024 + 1)
            .expect("set sparse length");
        drop(huge);
        let err_huge = state
            .handle_action(&format!("annotate {}", oversized.display()))
            .expect_err("oversized file must fail");
        assert!(err_huge.contains("64 MiB"));
    }

    #[test]
    fn notification_actions_sync_backend_clean_reply_state_and_dirty_surfaces() {
        let mut state = ShellGuiState::new();
        state.settings.config.notification.keep_dismissed_in_history = false;
        state.panel_manager.open(PanelId::ControlCenter);
        state.push_notification(1, "App".to_owned(), "One".to_owned(), "Body".to_owned());
        state.push_notification(2, "App".to_owned(), "Two".to_owned(), "Body".to_owned());
        state.hovered_toast_id = Some(1);
        state
            .toast_paused_remaining
            .insert(1, Duration::from_secs(3));
        state.toast_reply_state = Some((1, TextInput::new("a"), "r".to_owned()));
        state.cc_reply_state = Some((1, TextInput::new("b"), "r".to_owned()));
        state.cc_expanded_notifications.insert(1);
        state.pending_notification_ops.clear();
        state.dirty_surfaces.clear();

        assert!(state.handle_action("notification-dismiss 1").is_ok());
        assert!(state.hovered_toast_id.is_none());
        assert!(!state.toast_paused_remaining.contains_key(&1));
        assert!(state.toast_reply_state.is_none());
        assert!(state.cc_reply_state.is_none());
        assert!(!state.cc_expanded_notifications.contains(&1));
        assert!(matches!(
            state.pending_notification_ops.last(),
            Some(NotificationSyncOp::Dismiss(1))
        ));
        assert!(state.dirty_surfaces.contains("kaze-toast"));
        assert!(state.dirty_surfaces.contains("kaze-bar"));
        assert!(state.dirty_surfaces.contains("kaze-panel"));

        state.hovered_toast_id = Some(2);
        state
            .toast_paused_remaining
            .insert(2, Duration::from_secs(2));
        state.toast_reply_state = Some((2, TextInput::new("x"), "r".to_owned()));
        state.pending_notification_ops.clear();
        state.dirty_surfaces.clear();
        assert!(state.handle_action("notifications-clear-active").is_ok());
        assert!(state.notifications.items.is_empty());
        assert!(state.hovered_toast_id.is_none());
        assert!(state.toast_paused_remaining.is_empty());
        assert!(state.toast_reply_state.is_none());
        assert!(matches!(
            state.pending_notification_ops.last(),
            Some(NotificationSyncOp::ClearAll)
        ));
        assert!(state.dirty_surfaces.contains("kaze-toast"));

        state.cc_reply_state = Some((2, TextInput::new("y"), "r".to_owned()));
        state.cc_expanded_notifications.insert(2);
        state.dirty_surfaces.clear();
        assert!(state.handle_action("notifications-clear-history").is_ok());
        assert!(state.notification_history.is_empty());
        assert!(state.cc_reply_state.is_none());
        assert!(state.cc_expanded_notifications.is_empty());
        assert!(state.dirty_surfaces.contains("kaze-bar"));
        assert!(state.dirty_surfaces.contains("kaze-panel"));

        state.push_notification(3, "App".to_owned(), "Three".to_owned(), "Body".to_owned());
        state.hovered_toast_id = Some(3);
        state.toast_reply_state = Some((3, TextInput::new("z"), "r".to_owned()));
        state.cc_reply_state = Some((3, TextInput::new("w"), "r".to_owned()));
        state.cc_expanded_notifications.insert(3);
        state.pending_notification_ops.clear();
        state.dirty_surfaces.clear();
        assert!(state.handle_action("notifications-clear").is_ok());
        assert!(state.notifications.items.is_empty());
        assert!(state.notification_history.is_empty());
        assert!(state.hovered_toast_id.is_none());
        assert!(state.toast_reply_state.is_none());
        assert!(state.cc_reply_state.is_none());
        assert!(state.cc_expanded_notifications.is_empty());
        assert!(matches!(
            state.pending_notification_ops.last(),
            Some(NotificationSyncOp::ClearAll)
        ));
        assert!(state.dirty_surfaces.contains("kaze-toast"));
        assert!(state.dirty_surfaces.contains("kaze-bar"));
        assert!(state.dirty_surfaces.contains("kaze-panel"));
    }

    #[test]
    fn panel_close_toggle_switch_cleans_departing_state_without_clobbering_confirm_open() {
        let mut state = ShellGuiState::new();
        assert!(state.handle_action("settings-open").is_ok());
        state.settings_scrollbar_drag.active_id = Some("settings-scrollbar".to_owned());
        state.settings_sidebar_drag.active_id = Some("sidebar-scroll".to_owned());
        state.settings_menu_open = true;
        state.settings_text_input = Some(("theme.mode".to_owned(), TextInput::new("dark")));

        assert!(state.handle_action("settings-close").is_ok());
        assert!(state.panel_manager.active().is_none());
        assert!(state.settings_scrollbar_drag.active_id.is_none());
        assert!(state.settings_sidebar_drag.active_id.is_none());
        assert!(!state.settings_menu_open);
        assert!(state.settings_text_input.is_none());

        assert!(state.handle_action("settings-open").is_ok());
        state.settings_menu_open = true;
        assert!(state.handle_action("settings-toggle").is_ok());
        assert!(state.panel_manager.active().is_none());
        assert!(!state.settings_menu_open);

        assert!(state.handle_action("settings-open").is_ok());
        state.settings_menu_open = true;
        assert!(state
            .handle_action("confirm-open Title|Proceed?|panel-close")
            .is_ok());
        assert!(!state.settings_menu_open);
        assert!(state.confirm_dialog.is_some());
        assert_eq!(
            state.panel_manager.active(),
            Some(&PanelId::Custom("confirm".to_owned()))
        );

        assert!(state.handle_action("panel-open launcher").is_ok());
        assert!(state.confirm_dialog.is_none());

        assert!(state.handle_action("plugin-layer-open demo").is_ok());
        assert!(state.plugin_layer_tree.is_some());
        assert!(state.handle_action("plugin-layer-close").is_ok());
        assert!(state.plugin_layer_tree.is_none());
        assert!(state.panel_manager.active().is_none());
    }

    #[test]
    fn osd_show_uses_kind_specific_mute_state() {
        let mut state = ShellGuiState::new();
        state.audio_muted = true;
        state.control_center.mic_muted = false;

        assert!(state.handle_action("osd-show volume").is_ok());
        assert_eq!(state.osd.kind, OsdKind::Volume);
        assert!(state.osd.muted);

        assert!(state.handle_action("osd-show mic").is_ok());
        assert_eq!(state.osd.kind, OsdKind::Microphone);
        assert!(!state.osd.muted);

        state.control_center.mic_muted = true;
        state.audio_muted = false;
        assert!(state.handle_action("osd-show microphone").is_ok());
        assert_eq!(state.osd.kind, OsdKind::Microphone);
        assert!(state.osd.muted);

        state.audio_muted = true;
        assert!(state.handle_action("osd-show brightness").is_ok());
        assert_eq!(state.osd.kind, OsdKind::Brightness);
        assert!(!state.osd.muted);

        assert!(state.handle_action("osd-show capslock").is_ok());
        assert_eq!(state.osd.kind, OsdKind::CapsLock);
        assert!(!state.osd.muted);
    }

    #[test]
    fn lock_keys_and_toggle_osds_suppress_startup_and_show_on_transitions() {
        let mut state = ShellGuiState::new();
        let now = std::time::Instant::now();
        assert!(!state.osd.is_active_at(now));

        state.apply_lock_keys_state(kaze_system::lock_keys_service::LockKeysState {
            caps_lock: false,
            num_lock: true,
            scroll_lock: false,
        });
        assert!(!state.osd.is_active_at(std::time::Instant::now()));
        assert!(!state.caps_lock);
        assert!(state.num_lock);
        assert!(!state.scroll_lock);

        state.apply_lock_keys_state(kaze_system::lock_keys_service::LockKeysState {
            caps_lock: true,
            num_lock: true,
            scroll_lock: false,
        });
        assert_eq!(state.osd.kind, OsdKind::LockKeys);
        assert_eq!(
            state.osd_lock_key,
            kaze_shell_panels::parity_extras::LockKey::Caps
        );
        assert!(state.osd.value > 0.5);
        assert!(state.osd.is_active_at(std::time::Instant::now()));

        state.apply_lock_keys_state(kaze_system::lock_keys_service::LockKeysState {
            caps_lock: true,
            num_lock: false,
            scroll_lock: false,
        });
        assert_eq!(state.osd.kind, OsdKind::LockKeys);
        assert_eq!(
            state.osd_lock_key,
            kaze_shell_panels::parity_extras::LockKey::Num
        );
        assert_eq!(state.osd.value, 0.0);

        state.apply_lock_keys_state(kaze_system::lock_keys_service::LockKeysState {
            caps_lock: true,
            num_lock: false,
            scroll_lock: true,
        });
        assert_eq!(state.osd.kind, OsdKind::LockKeys);
        assert_eq!(
            state.osd_lock_key,
            kaze_shell_panels::parity_extras::LockKey::Scroll
        );
        assert!(state.osd.value > 0.5);

        assert!(state.handle_action("caffeine-toggle").is_ok());
        assert_eq!(state.osd.kind, OsdKind::Caffeine);
        assert!(state.osd.value > 0.5);

        assert!(state.handle_action("nightlight-toggle").is_ok());
        assert_eq!(state.osd.kind, OsdKind::NightLight);
        assert!(state.osd.value > 0.5);

        assert!(state.handle_action("dnd on").is_ok());
        assert_eq!(state.osd.kind, OsdKind::Dnd);
        assert!(state.osd.value > 0.5);

        assert!(state.handle_action("power-set performance").is_ok());
        assert_eq!(state.osd.kind, OsdKind::PowerProfile);

        state.settings.config.osd.kinds.lock_keys = false;
        state.osd.show_for_ms(0);
        state.apply_lock_keys_state(kaze_system::lock_keys_service::LockKeysState {
            caps_lock: false,
            num_lock: false,
            scroll_lock: true,
        });
        assert!(!state.osd.is_active_at(std::time::Instant::now()));
    }

    #[test]
    fn privacy_wifi_bluetooth_and_media_osds_fire_after_initial_snapshot() {
        let mut state = ShellGuiState::new();

        let base_audio = LiveAudioSnapshot {
            volume: 50,
            muted: false,
            mic_volume: 50,
            mic_muted: false,
            output_device: None,
            input_device: None,
            sinks: Vec::new(),
            sources: Vec::new(),
            streams: Vec::new(),
            privacy_mic: false,
            privacy_camera: false,
            privacy_screen: false,
        };
        state.apply_audio_snapshot(base_audio.clone());
        assert!(!state.osd.is_active_at(std::time::Instant::now()));

        let mut cam_audio = base_audio;
        cam_audio.privacy_camera = true;
        state.apply_audio_snapshot(cam_audio);
        assert_eq!(state.osd.kind, OsdKind::Privacy);
        assert_eq!(
            state.osd_privacy_device,
            kaze_shell_panels::parity_extras::PrivacyDevice::Camera
        );
        assert!(state.osd.value > 0.5);

        state.osd.show_for_ms(0);
        let base_mn = LiveMediaNetSnapshot::default();
        state.apply_media_net_snapshot(base_mn.clone());
        assert!(!state.osd.is_active_at(std::time::Instant::now()));

        let mut wifi_mn = base_mn.clone();
        wifi_mn.wifi_enabled = true;
        state.apply_media_net_snapshot(wifi_mn.clone());
        assert_eq!(state.osd.kind, OsdKind::Wifi);
        assert!(state.osd.value > 0.5);

        let mut bt_mn = wifi_mn.clone();
        bt_mn.bluetooth_powered = true;
        state.apply_media_net_snapshot(bt_mn.clone());
        assert_eq!(state.osd.kind, OsdKind::Bluetooth);
        assert!(state.osd.value > 0.5);

        let mut media_mn = bt_mn;
        media_mn.media_playing = true;
        media_mn.media_title = "Nujabes - Feather".to_owned();
        state.apply_media_net_snapshot(media_mn);
        assert_eq!(state.osd.kind, OsdKind::Media);
        assert!(state.osd.value > 0.5);
    }
}
