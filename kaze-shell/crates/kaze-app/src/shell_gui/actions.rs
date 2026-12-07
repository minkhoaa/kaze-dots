use super::*;

impl ShellGuiState {
    pub fn handle_action(&mut self, action: &str) -> Result<(), String> {
        let prev_panel = self.panel_manager.active().cloned();
        let was_launcher = prev_panel == Some(PanelId::Launcher);
        let trimmed = action.trim();
        let (verb, rest) = trimmed.split_once(' ').unwrap_or((trimmed, ""));
        let rest = rest.trim();
        let target = rest.split_whitespace().next().unwrap_or("");
        match verb {
            "bar-show" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                match parts.as_slice() {
                    [] => {
                        self.bar_visible = true;
                        self.hidden_bar_outputs.clear();
                    }
                    [first] => {
                        if matches!(*first, "default" | "main" | "bar")
                            || self
                                .settings
                                .config
                                .bars
                                .iter()
                                .any(|bar| bar.name == *first)
                        {
                            self.bar_visible = true;
                            self.hidden_bar_outputs.clear();
                        } else {
                            self.hidden_bar_outputs.remove(*first);
                        }
                    }
                    [first, monitor] => {
                        if !matches!(*first, "default" | "main" | "bar")
                            && !self
                                .settings
                                .config
                                .bars
                                .iter()
                                .any(|bar| bar.name == *first)
                        {
                            return Err(format!("bar-show: unknown bar '{first}'"));
                        }
                        self.hidden_bar_outputs.remove(*monitor);
                    }
                    _ => return Err("usage: bar-show [bar-name] [monitor-selector]".to_owned()),
                }
                self.mark_bar_dirty();
            }
            "bar-hide" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                match parts.as_slice() {
                    [] => {
                        self.bar_visible = false;
                    }
                    [first] => {
                        if matches!(*first, "default" | "main" | "bar")
                            || self
                                .settings
                                .config
                                .bars
                                .iter()
                                .any(|bar| bar.name == *first)
                        {
                            self.bar_visible = false;
                        } else if self.output_sizes.contains_key(*first)
                            || self.all_output_rects.iter().any(|(n, _)| n == *first)
                        {
                            self.hidden_bar_outputs.insert((*first).to_owned());
                        } else {
                            return Err(format!("bar-hide: unknown bar '{first}'"));
                        }
                    }
                    [first, monitor] => {
                        if !matches!(*first, "default" | "main" | "bar")
                            && !self
                                .settings
                                .config
                                .bars
                                .iter()
                                .any(|bar| bar.name == *first)
                        {
                            return Err(format!("bar-hide: unknown bar '{first}'"));
                        }
                        self.hidden_bar_outputs.insert((*monitor).to_owned());
                    }
                    _ => return Err("usage: bar-hide [bar-name] [monitor-selector]".to_owned()),
                }
                self.mark_bar_dirty();
            }
            "bar-toggle" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                match parts.as_slice() {
                    [first, monitor] => {
                        if !matches!(*first, "default" | "main" | "bar")
                            && !self
                                .settings
                                .config
                                .bars
                                .iter()
                                .any(|bar| bar.name == *first)
                        {
                            return Err(format!("bar-toggle: unknown bar '{first}'"));
                        }
                        if !self.hidden_bar_outputs.remove(*monitor) {
                            self.hidden_bar_outputs.insert((*monitor).to_owned());
                        }
                    }
                    _ => {
                        self.bar_visible = !self.bar_visible;
                        if self.bar_visible {
                            self.hidden_bar_outputs.clear();
                        }
                    }
                }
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
                self.dirty = true;
            }
            "bar-layer-set" => {
                if !matches!(target, "top" | "overlay" | "auto") {
                    return Err("bar-layer-set requires <top|overlay|auto>".to_owned());
                }
                if let Some(bar) = self.settings.config.bars.first_mut() {
                    bar.layer = target.to_owned();
                }
                self.dirty = true;
            }
            "bar-reserve-toggle" => {
                if let Some(bar) = self.settings.config.bars.first_mut() {
                    bar.reserve_space = !bar.reserve_space;
                }
                self.dirty = true;
            }
            "dock-reload" => {
                self.pending_config_reload = true;
                self.mark_dock_dirty();
            }
            "dock-show" => self.dock_visible = true,
            "dock-hide" => self.dock_visible = false,
            "dock-toggle" => self.dock_visible = !self.dock_visible,
            "panel-close" => {
                let should_close = target.is_empty()
                    || self.panel_manager.active() == Some(&parse_panel_id(target));
                if should_close {
                    self.panel_manager.close();
                    if self.dmenu_active {
                        self.dmenu_finished = Some(None);
                    }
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
                let widget_parts: Vec<_> = rest.split_whitespace().collect();
                if verb == "settings-open-widget"
                    && (widget_parts.is_empty() || widget_parts.len() > 2)
                {
                    return Err("settings-open-widget needs <bar-name> <widget-name> unless invoked from a bar widget".to_owned());
                }
                let trimmed = rest.trim();
                self.last_settings_target = (!trimmed.is_empty()).then(|| trimmed.to_owned());
                let widget_target = if verb == "settings-open-widget" {
                    widget_parts.last().map(|value| (*value).to_owned())
                } else {
                    trimmed
                        .strip_prefix("widget:")
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned)
                };
                self.settings_target_widget = widget_target;
                if let Some(widget_name) = self.settings_target_widget.as_deref() {
                    self.settings.open_widget(widget_name);
                    self.settings_page =
                        Some((self.settings.active_tab(), parity_session::SETTINGS_BAR_TAB));
                    self.settings_subview = 4;
                    self.settings_scroll = 0.0;
                    self.settings_text_input = None;
                } else if !trimmed.is_empty() {
                    if let Some((page_idx, subtab_idx)) = resolve_settings_context(trimmed) {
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
                    self.panel_manager.close();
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
                    let mut scope = "all";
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
                        self.switcher.selected = 0;
                        self.panel_manager.open(PanelId::Switcher);
                        if self.switcher.windows.len() > 1 {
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
                self.begin_lock(false);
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
                self.style = style;
                self.dark_mode = dark;
                self.trigger_theme_templates(generated, dark);
                self.pending_hooks
                    .push((kaze_hooks::HookKind::ColorsChanged, Vec::new()));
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
                self.style = style;
                self.dark_mode = dark;
                self.trigger_theme_templates(generated, dark);
                self.pending_settings_patches.push(SettingsPatch {
                    path: "theme.source".to_owned(),
                    value: serde_json::Value::String("wallpaper".to_owned()),
                });
                self.pending_settings_patches.push(SettingsPatch {
                    path: "theme.wallpaper_scheme".to_owned(),
                    value: serde_json::Value::String(scheme.to_owned()),
                });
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
                self.dark_mode = dark;
                self.style = style;
                self.trigger_theme_templates(generated, dark);
                self.pending_hooks.push((
                    kaze_hooks::HookKind::ThemeModeChanged,
                    vec![(
                        "KAZE_SHELL_THEME_MODE".to_owned(),
                        if dark { "dark" } else { "light" }.to_owned(),
                    )],
                ));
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
                let connector_opt = (!rest.trim().is_empty()).then(|| rest.trim().to_owned());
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
                    let path = candidates[next].clone();
                    if let Some(ref connector) = connector_opt {
                        self.per_monitor_wallpapers
                            .insert(connector.clone(), path.clone());
                    } else {
                        self.wallpaper_path = Some(path.clone());
                        self.wallpaper_panel.set_active(&path);
                    }
                    self.pending_wallpaper_writes
                        .push((connector_opt, path.clone()));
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
                }
            }
            "dnd" => {
                let enabled = matches!(target, "true" | "1" | "on");
                self.set_dnd_state(enabled, false);
            }
            "notifications-clear" => {
                self.notifications.clear_all();
                self.notification_history.clear();
                self.save_persisted_notifications();
                self.mark_toast_dirty();
            }
            "notifications-clear-active" => {
                self.notifications.clear_all();
                self.mark_toast_dirty();
            }
            "notifications-clear-history" => {
                self.notification_history.clear();
                self.save_persisted_notifications();
                if self.panel_manager.active() == Some(&PanelId::Notifications) {
                    self.mark_panel_dirty();
                }
            }
            "notification-dismiss" => {
                if let Ok(id) = rest.trim().parse::<u32>() {
                    self.notifications.dismiss(id);
                    self.toast_paused_remaining.remove(&id);
                    self.mark_toast_dirty();
                    if self.panel_manager.active() == Some(&PanelId::Notifications) {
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
                self.caffeine_active = matches!(target, "true" | "1" | "on");
                self.control_center.caffeine = self.caffeine_active;
                self.pending_power_commands
                    .push(LivePowerCommand::SetCaffeine(self.caffeine_active));
            }
            "caffeine-toggle" => {
                self.caffeine_active = !self.caffeine_active;
                self.control_center.caffeine = self.caffeine_active;
                self.pending_power_commands
                    .push(LivePowerCommand::SetCaffeine(self.caffeine_active));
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
                self.power_profile = target.to_owned();
                self.control_center.power_profile = target != "balanced";
                self.pending_power_commands
                    .push(LivePowerCommand::SetPowerProfile(target.to_owned()));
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
                self.nightlight_active = enabled;
                self.control_center.night_light = self.nightlight_active || self.nightlight_forced;
                self.pending_gamma_sync = true;
            }
            "nightlight-toggle" => {
                self.nightlight_active = !self.nightlight_active;
                self.control_center.night_light = self.nightlight_active || self.nightlight_forced;
                self.pending_gamma_sync = true;
            }
            "nightlight-force-toggle" => {
                self.nightlight_forced = !self.nightlight_forced;
                self.control_center.night_light = self.nightlight_active || self.nightlight_forced;
                self.pending_gamma_sync = true;
            }
            "theme-mode-toggle" => {
                self.dark_mode = !self.dark_mode;
                self.settings.config.theme.mode = if self.dark_mode {
                    kaze_config::config_types::ThemeMode::Dark
                } else {
                    kaze_config::config_types::ThemeMode::Light
                };
                let (style, dark) = theme_style_with_wallpaper(
                    &self.settings.config,
                    self.wallpaper_path.as_deref(),
                );
                self.style = style;
                self.dark_mode = dark;
                if self.live_mode {
                    LiveFeatures::sync_color_scheme_async(&self.settings.config, dark);
                }
                self.pending_hooks.push((
                    kaze_hooks::HookKind::ThemeModeChanged,
                    vec![(
                        "KAZE_SHELL_THEME_MODE".to_owned(),
                        if dark { "dark" } else { "light" }.to_owned(),
                    )],
                ));
            }
            "audio-volume-set" => {
                let value = parse_percent_arg(target, self.audio_volume);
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
            "mic-volume-osd" => {
                self.show_osd(
                    OsdKind::MicVolume,
                    self.control_center.mic_volume,
                    self.control_center.mic_muted,
                );
            }
            "audio-volume-osd" => {
                let val = rest
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(|v| (v / 100.0).clamp(0.0, 1.5))
                    .unwrap_or_else(|| f32::from(self.audio_volume) / 100.0);
                self.show_osd(OsdKind::Volume, val, self.audio_muted);
            }
            "brightness-osd" => {
                let val = rest
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(|v| (v / 100.0).clamp(0.0, 1.0))
                    .unwrap_or_else(|| f32::from(self.brightness_percent.unwrap_or(70)) / 100.0);
                self.show_osd(OsdKind::Brightness, val, false);
            }
            "keyboard-backlight-osd" => {
                let val = rest
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(|v| (v / 100.0).clamp(0.0, 1.0))
                    .unwrap_or_else(|| {
                        if self.keyboard_backlight_max > 0 {
                            self.keyboard_backlight_level as f32
                                / self.keyboard_backlight_max as f32
                        } else {
                            0.0
                        }
                    });
                self.show_osd(OsdKind::KeyboardBacklight, val, false);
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
                    "capslock" | "caps" => OsdKind::CapsLock,
                    "layout" | "keyboard-layout" => OsdKind::KeyboardLayout,
                    _ => OsdKind::Volume,
                };
                let val = match kind {
                    OsdKind::Brightness => f32::from(self.brightness_percent.unwrap_or(70)) / 100.0,
                    OsdKind::Microphone => self.control_center.mic_volume,
                    OsdKind::CapsLock => f32::from(u8::from(self.caps_lock)),
                    _ => f32::from(self.audio_volume) / 100.0,
                };
                self.show_osd(kind, val, self.audio_muted);
            }
            "osd-enable" => {
                self.settings.config.osd.enabled = true;
            }
            "osd-disable" => {
                self.settings.config.osd.enabled = false;
                self.osd.show_for_ms(0);
                if self.osd_absorbed_active {
                    self.osd_absorbed_active = false;
                    self.mark_bar_dirty();
                }
            }
            "osd-toggle" => {
                self.settings.config.osd.enabled = !self.settings.config.osd.enabled;
                if !self.settings.config.osd.enabled {
                    self.osd.show_for_ms(0);
                    if self.osd_absorbed_active {
                        self.osd_absorbed_active = false;
                        self.mark_bar_dirty();
                    }
                }
            }
            "notification-invoke-latest" => {
                if let Some(latest) = self.notifications.items.last().cloned() {
                    let action_key = latest
                        .data
                        .actions
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .find(|[k, _]| k == "default")
                        .or_else(|| latest.data.actions.as_chunks::<2>().0.first())
                        .map(|[k, _]| k.clone());
                    if let Some(key) = action_key {
                        self.pending_notif_actions.push((
                            latest.id,
                            key,
                            String::new(),
                            String::new(),
                        ));
                    }
                    self.dismiss_notification(latest.id);
                }
            }
            "brightness-set" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                let raw_value = match parts.as_slice() {
                    [val] => *val,
                    [_target, val] => *val,
                    [] => return Err("brightness-set requires <value>".to_owned()),
                    _ => return Err("usage: brightness-set [target] <value>".to_owned()),
                };
                let parsed = parse_percent_strict(raw_value)
                    .ok_or_else(|| format!("invalid brightness value: {raw_value}"))?;
                let min_b = min_brightness_percent(&self.settings.config.brightness);
                let value = parsed.clamp(min_b, 100);
                self.brightness_percent = Some(value);
                self.control_center.brightness = f32::from(value) / 100.0;
                self.pending_power_commands
                    .push(LivePowerCommand::SetBrightness(value));
                self.show_osd(OsdKind::Brightness, f32::from(value) / 100.0, false);
            }
            "brightness-up" | "brightness-down" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                let step = match parts.as_slice() {
                    [] => 5,
                    [one] => parse_percent_strict(one).unwrap_or(5),
                    [_target, step_arg] => parse_percent_strict(step_arg).unwrap_or(5),
                    _ => 5,
                };
                let current = self.brightness_percent.unwrap_or(70);
                let min_b = min_brightness_percent(&self.settings.config.brightness);
                let value = if verb == "brightness-up" {
                    current.saturating_add(step).clamp(min_b, 100)
                } else {
                    current.saturating_sub(step).clamp(min_b, 100)
                };
                self.brightness_percent = Some(value);
                self.control_center.brightness = f32::from(value) / 100.0;
                let delta = i32::from(step) * if verb == "brightness-up" { 1 } else { -1 };
                self.pending_power_commands
                    .push(LivePowerCommand::AdjustBrightness(delta));
                self.show_osd(OsdKind::Brightness, f32::from(value) / 100.0, false);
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
                        let value = parse_percent_arg(media_arg, self.audio_volume).min(max_vol);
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
                    .map(|p| p.trim().to_owned())
                    .filter(|p| !p.is_empty());
                if let Some(ap) = self
                    .access_points
                    .iter()
                    .find(|ap| ap.ssid == ssid)
                    .cloned()
                {
                    self.pending_media_net
                        .push(LiveMediaNetCommand::WifiConnect {
                            ap_path: ap.id,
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
                    let raw = rest.trim();
                    let unquoted = kaze_core::util::string_utils::split_shell_words(raw)
                        .ok()
                        .filter(|tokens| tokens.len() == 1)
                        .and_then(|mut tokens| tokens.pop())
                        .unwrap_or_else(|| raw.to_owned());
                    let path = Path::new(&unquoted);
                    let bytes = std::fs::read(path)
                        .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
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
                if matches!(
                    self.panel_manager.active(),
                    Some(PanelId::Custom(name)) if name == "vm"
                ) {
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
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(32)
                    .collect::<String>();
                let prev_restore = match &self.focus_timer {
                    FocusTimerState::Running {
                        dnd_restore_off, ..
                    }
                    | FocusTimerState::Paused {
                        dnd_restore_off, ..
                    } => *dnd_restore_off,
                    FocusTimerState::Idle => false,
                };
                let dnd_restore_off = if dnd {
                    if !self.notifications.dnd {
                        self.set_dnd_state(true, true);
                        true
                    } else {
                        prev_restore
                    }
                } else {
                    if prev_restore {
                        self.set_dnd_state(false, true);
                    }
                    false
                };
                let now = Instant::now();
                self.focus_timer = FocusTimerState::Running {
                    deadline: now + Duration::from_secs(secs),
                    total_secs: secs,
                    label,
                    dnd_restore_off,
                    last_displayed_secs: secs,
                };
                self.sync_timer_island_activity(now);
                self.mark_bar_dirty();
            }
            "timer-pause" => {
                let now = Instant::now();
                if let FocusTimerState::Running {
                    deadline,
                    total_secs,
                    label,
                    dnd_restore_off,
                    ..
                } = &self.focus_timer
                {
                    let remaining = deadline.saturating_duration_since(now);
                    if remaining.is_zero() {
                        let restore = *dnd_restore_off;
                        self.focus_timer = FocusTimerState::Idle;
                        if restore {
                            self.set_dnd_state(false, true);
                        }
                    } else {
                        self.focus_timer = FocusTimerState::Paused {
                            remaining,
                            total_secs: *total_secs,
                            label: label.clone(),
                            dnd_restore_off: *dnd_restore_off,
                        };
                    }
                    self.sync_timer_island_activity(now);
                    self.mark_bar_dirty();
                }
            }
            "timer-resume" => {
                let now = Instant::now();
                if let FocusTimerState::Paused {
                    remaining,
                    total_secs,
                    label,
                    dnd_restore_off,
                } = &self.focus_timer
                {
                    let rem_secs = remaining.as_millis().div_ceil(1000) as u64;
                    self.focus_timer = FocusTimerState::Running {
                        deadline: now + *remaining,
                        total_secs: *total_secs,
                        label: label.clone(),
                        dnd_restore_off: *dnd_restore_off,
                        last_displayed_secs: rem_secs,
                    };
                    self.sync_timer_island_activity(now);
                    self.mark_bar_dirty();
                }
            }
            "timer-stop" => {
                let prev = std::mem::replace(&mut self.focus_timer, FocusTimerState::Idle);
                if let FocusTimerState::Running {
                    dnd_restore_off: true,
                    ..
                }
                | FocusTimerState::Paused {
                    dnd_restore_off: true,
                    ..
                } = prev
                {
                    self.set_dnd_state(false, true);
                }
                self.island_activities.remove("timer");
                self.mark_bar_dirty();
            }
            "settings-open-plugin" => {
                self.settings_page = Some((
                    self.settings.active_tab(),
                    parity_session::SETTINGS_PLUGINS_TAB,
                ));
                self.panel_manager.open(PanelId::Custom("settings".into()));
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
                if self.locked {
                    return Err("color-pick refused while session is locked".to_owned());
                }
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
                    self.panel_manager.close();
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
                if !rest.is_empty() {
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
                        self.clipboard.entries.insert(
                            0,
                            ClipboardEntry {
                                text: rest.to_owned(),
                                pinned: false,
                            },
                        );
                    }
                }
            }
            "clipboard-clear" => {
                if self.live_mode {
                    spawn_detached_wl_copy_clear();
                    self.pending_clipboard_ops
                        .push(PendingClipboardOp::ClearUnpinned);
                } else if !clear_clipboard() {
                    return Err("failed to clear the clipboard selection".to_owned());
                }
                self.clipboard.entries.retain(|entry| entry.pinned);
                self.clipboard.selected = 0;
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
        self.sync_panel_lifecycle(prev_panel.as_ref());
        self.cancel_polkit_if_inactive();
        self.dirty = true;
        Ok(())
    }
}
