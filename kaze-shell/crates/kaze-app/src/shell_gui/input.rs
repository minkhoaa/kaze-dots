use super::*;

impl ShellGuiState {
    pub(super) fn ime_state(&self) -> (bool, bool, Option<ImeCursorRect>) {
        if self.locked {
            return (
                true,
                true,
                Some((
                    self.monitor_w as i32 / 2 - 120,
                    self.monitor_h as i32 / 2,
                    240,
                    36,
                )),
            );
        }
        match self.panel_manager.active() {
            Some(PanelId::Launcher) => (true, false, Some((24, 24, 320, 36))),
            Some(PanelId::Clipboard) => (true, false, Some((24, 24, 320, 36))),
            Some(PanelId::Custom(name)) if name == "wallpaper" => {
                (true, false, Some((24, 24, 300, 36)))
            }
            Some(PanelId::Custom(name)) if name == "keybinds" => {
                (true, false, Some((24, 60, 420, 36)))
            }
            Some(PanelId::Custom(name))
                if name == "vm" && self.vm_hub_tab == extras::VmHubTab::Create =>
            {
                (true, false, Some((24, 96, 420, 36)))
            }
            Some(PanelId::Custom(name)) if name == "polkit" => {
                (true, true, Some((40, 140, 280, 36)))
            }
            Some(PanelId::Custom(name)) if name == "settings" => {
                let text_focused = self.settings_focus.as_deref().is_some_and(|f| {
                    f == "search"
                        || f.strip_prefix("setting:")
                            .and_then(|s| s.parse::<usize>().ok())
                            .and_then(|i| {
                                parity_session::setting_resolved_path(i, &self.settings.config)
                            })
                            .is_some_and(|p| parity_session::setting_is_text(&p))
                });
                (
                    text_focused,
                    false,
                    text_focused.then_some((240, 64, 300, 36)),
                )
            }
            Some(PanelId::Custom(name)) if name == "color-picker" => (
                self.color_picker_state.focused_field.is_some(),
                false,
                self.color_picker_state
                    .focused_field
                    .is_some()
                    .then_some((24, 300, 200, 32)),
            ),
            _ => (false, false, None),
        }
    }

    pub fn handle_input(&mut self, surface_id: &str, event: InputEvent) -> bool {
        self.handle_input_with_meta(surface_id, event, None)
    }

    pub fn handle_input_with_meta(
        &mut self,
        surface_id: &str,
        event: InputEvent,
        scroll_meta: Option<ScrollMeta>,
    ) -> bool {
        let prev_panel = self.panel_manager.active().cloned();
        let handled = self.handle_input_inner(surface_id, event, scroll_meta);
        self.sync_panel_lifecycle(prev_panel.as_ref());
        handled
    }

    fn execute_dock_primary_click(&mut self, dock: Dock, app_id: &str) {
        if let Some(outcome) = dock.resolve_primary_click(app_id) {
            match outcome {
                DockClickOutcome::ToggleLauncher => {
                    self.panel_manager.toggle(PanelId::Launcher);
                }
                DockClickOutcome::Launch(id) => {
                    if let Some(entry) = self
                        .desktop_entries
                        .iter()
                        .find(|entry| entry.path == Path::new(&id) || entry.id == id)
                    {
                        let _ = spawn_desktop_entry(entry, "");
                    }
                }
                DockClickOutcome::FocusWindow(win_id) | DockClickOutcome::RestoreWindow(win_id) => {
                    self.pending_focus_window = Some(win_id);
                }
                DockClickOutcome::MinimizeWindow(win_id) => {
                    self.pending_minimize_window = Some(win_id);
                }
            }
            return;
        }
        match app_id {
            "launcher" => {
                self.panel_manager.toggle(PanelId::Launcher);
            }
            "control-center" => {
                self.panel_manager.toggle(PanelId::ControlCenter);
            }
            "settings" => {
                self.panel_manager
                    .toggle(PanelId::Custom("settings".into()));
            }
            _ => {}
        }
    }

    fn commit_dock_drag(&mut self, dock: &mut Dock) -> bool {
        let Some(new_pinned_ids) = dock.commit_drag() else {
            return false;
        };
        let mut resolved_ids = Vec::with_capacity(new_pinned_ids.len());
        for raw in new_pinned_ids {
            if let Some(entry) = self
                .desktop_entries
                .iter()
                .find(|e| e.path == Path::new(&raw) || e.id == raw)
            {
                resolved_ids.push(entry.id.clone());
            } else {
                resolved_ids.push(raw);
            }
        }
        self.pinned_apps = resolved_ids;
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
        true
    }

    fn handle_input_inner(
        &mut self,
        surface_id: &str,
        event: InputEvent,
        scroll_meta: Option<ScrollMeta>,
    ) -> bool {
        match surface_id {
            id if id == "kaze-bar" || id.starts_with("kaze-bar:") => {
                let raw_suffix = id.strip_prefix("kaze-bar:").unwrap_or("");
                let (out_name, bar_idx) = match raw_suffix.split_once(':') {
                    Some((out, idx_str)) => (out, idx_str.parse::<usize>().unwrap_or(0)),
                    None => (raw_suffix, 0),
                };
                if !out_name.is_empty() {
                    self.focused_output = Some(out_name.to_owned());
                }
                let out_key = if out_name.is_empty() {
                    "__primary__"
                } else {
                    out_name
                };
                let cache_key = if bar_idx == 0 {
                    out_key.to_owned()
                } else {
                    format!("{out_key}:{bar_idx}")
                };
                let (ow, oh) = if out_name.is_empty() {
                    (self.monitor_w, self.monitor_h)
                } else {
                    self.output_sizes
                        .get(out_name)
                        .copied()
                        .unwrap_or((self.monitor_w, self.monitor_h))
                };
                let bars = self.matching_bars_for_output(
                    (!out_name.is_empty()).then_some(out_name),
                    ow,
                    oh,
                );
                let mut bar_cfg = bars
                    .into_iter()
                    .find(|(idx, _)| *idx == bar_idx)
                    .map(|(_, cfg)| cfg)
                    .unwrap_or_else(|| {
                        self.primary_bar_config_for_output(
                            (!out_name.is_empty()).then_some(out_name),
                            ow,
                            oh,
                        )
                    });
                if out_name.is_empty() && bar_idx == 0 {
                    bar_cfg.background_opacity = self.bar_bg_opacity;
                }
                let (width, height) = if out_name.is_empty() && bar_idx == 0 {
                    if matches!(bar_cfg.position.as_str(), "left" | "right") {
                        (
                            self.bar_height,
                            oh.saturating_sub(
                                (self.bar_margin_ends.max(0) as u32).saturating_mul(2),
                            )
                            .max(320),
                        )
                    } else {
                        (self.bar_surface_width(ow), self.bar_height)
                    }
                } else {
                    self.bar_surface_dims(&bar_cfg, ow, oh)
                };
                match event {
                    InputEvent::Move(position) => {
                        let now_ms = self.motion_elapsed_ms();
                        let smart_keep = self.output_smart_auto_hide_keep(
                            (!out_name.is_empty()).then_some(out_name),
                        );
                        let panel_or_menu_open = self.panel_manager.active().is_some()
                            || self.active_tray_menu.is_some();
                        let auto_hide = bar_cfg.auto_hide || bar_cfg.smart_auto_hide;
                        let bar_smart_keep = bar_cfg.smart_auto_hide && smart_keep;
                        let was_visible =
                            self.bar_auto_hide_by_output.get(out_key).is_some_and(|c| {
                                c.is_visible_at(
                                    now_ms,
                                    auto_hide,
                                    bar_smart_keep,
                                    panel_or_menu_open,
                                )
                            });
                        let entered = self
                            .bar_auto_hide_by_output
                            .entry(out_key.to_owned())
                            .or_default()
                            .on_enter();
                        self.bar_hover_by_output
                            .insert(out_key.to_owned(), position);
                        self.tooltip_output = if out_name.is_empty() {
                            None
                        } else {
                            Some(out_name.to_owned())
                        };
                        let snapshot = self.build_bar_snapshot();
                        let widget_configs = &self.settings.config.widgets;
                        let size = if matches!(bar_cfg.position.as_str(), "left" | "right") {
                            (width.max(24), height.max(320))
                        } else {
                            (width.max(320), height.max(24))
                        };
                        let need_new = match self.bar_caches.get(&cache_key) {
                            Some(e) => {
                                e.config != bar_cfg
                                    || &e.widget_configs != widget_configs
                                    || e.size != size
                            }
                            None => true,
                        };
                        if need_new {
                            let mut bar =
                                build_configured_bar(&bar_cfg, widget_configs, size.0, size.1);
                            bar.set_motion(self.motion.bar_motion());
                            self.bar_caches.insert(
                                cache_key.clone(),
                                CachedBarEntry {
                                    config: bar_cfg.clone(),
                                    widget_configs: widget_configs.clone(),
                                    size,
                                    bar,
                                    layout_cache: None,
                                    hits: Vec::new(),
                                    hovered: None,
                                    has_marquee_overflow: false,
                                },
                            );
                        }
                        let motion = self.motion.bar_motion();
                        let entry = self
                            .bar_caches
                            .get_mut(&cache_key)
                            .expect("bar cache inserted");
                        if entry.hits.is_empty() {
                            let _ = render_cached_bar_entry(
                                entry,
                                &snapshot,
                                &self.style,
                                motion,
                                &self.tray_meta,
                                &self.icon_paths,
                                self.live_mode,
                            );
                        }
                        let next_hovered = entry
                            .hits
                            .iter()
                            .rev()
                            .find(|hit| hit.rect.contains(position))
                            .map(|hit| (hit.widget, hit.sub_item.clone()));
                        let hover_changed = next_hovered != entry.hovered;
                        if hover_changed {
                            entry.hovered = next_hovered;
                        }
                        let changed = hover_changed || entered || !was_visible;
                        let hovered_rect = entry.hovered.as_ref().and_then(|(w, s)| {
                            entry
                                .hits
                                .iter()
                                .find(|h| h.widget == *w && h.sub_item == *s)
                                .map(|h| h.rect)
                        });
                        let hovered_tip = entry.hovered.as_ref().and_then(|(w, s)| {
                            entry
                                .hits
                                .iter()
                                .find(|h| h.widget == *w && h.sub_item == *s)
                                .and_then(|h| {
                                    h.tooltip
                                        .as_deref()
                                        .map(str::trim)
                                        .filter(|t| !t.is_empty())
                                        .map(|t| (t.to_owned(), h.rect))
                                })
                        });
                        if self.panel_manager.active().is_none() && self.active_tray_menu.is_none()
                        {
                            self.update_tooltip_candidate(hovered_tip, false);
                        } else {
                            self.clear_tooltip();
                        }
                        if changed {
                            self.motion.notify_bar_hover(hovered_rect);
                            self.mark_dirty(id);
                        }
                        changed
                    }
                    InputEvent::Leave => {
                        self.clear_tooltip();
                        self.motion.notify_bar_press(false);
                        let now_ms = self.motion_elapsed_ms();
                        let delay_ms = effective_auto_hide_delay_ms(&bar_cfg);
                        let left = self
                            .bar_auto_hide_by_output
                            .entry(out_key.to_owned())
                            .or_default()
                            .on_leave(now_ms, delay_ms);
                        let hover_taken = self.bar_hover_by_output.remove(out_key).is_some();
                        if let Some(entry) = self.bar_caches.get_mut(&cache_key) {
                            entry.hovered = None;
                        }
                        let changed = hover_taken || left;
                        if changed {
                            self.motion.notify_bar_hover(None);
                            self.mark_dirty(id);
                        }
                        changed
                    }
                    InputEvent::Press { position, button } => {
                        self.clear_tooltip();
                        let hover_pos = self.bar_hover_by_output.get(out_key).copied();
                        let (mut bar, _snapshot) =
                            self.build_bar_with_config(&bar_cfg, width, height, hover_pos, true);
                        let _ = bar.set_hover(position.x, position.y);
                        let gesture = match button {
                            0x110 | 1 => Some(Gesture::Left),
                            0x111 | 3 => Some(Gesture::Right),
                            0x112 | 2 => Some(Gesture::Middle),
                            0x113 | 0x116 | 8 => Some(Gesture::Back),
                            0x114 | 0x115 | 9 => Some(Gesture::Forward),
                            _ => None,
                        };
                        let bar_event =
                            gesture.and_then(|g| bar.dispatch_gesture(position.x, position.y, g));
                        let clicked_rect = bar
                            .hits()
                            .iter()
                            .rev()
                            .find(|h| h.rect.contains(position))
                            .map(|h| h.rect);
                        if self.click_on_release && bar_event.is_some() {
                            let rect = clicked_rect.unwrap_or(Rect {
                                x: position.x - 12.0,
                                y: position.y - 12.0,
                                width: 24.0,
                                height: 24.0,
                            });
                            self.pressed_target = Some(PressedTarget {
                                surface_id: id.to_owned(),
                                button,
                                hit_id: "bar".to_owned(),
                                rect,
                            });
                            self.motion.notify_bar_press(true);
                            self.mark_dirty(id);
                            return true;
                        }
                        if let Some(bar_event) = bar_event {
                            self.tooltip_output =
                                (!out_name.is_empty()).then(|| out_name.to_owned());
                            self.apply_bar_event_for(
                                &bar_cfg,
                                (!out_name.is_empty()).then_some(out_name),
                                bar_event,
                                clicked_rect,
                            );
                            true
                        } else if self.panel_manager.active().is_some()
                            || self.active_tray_menu.is_some()
                        {
                            if self.dmenu_active {
                                self.dmenu_finished = Some(None);
                            }
                            if let Some(cookie) = self.polkit_cookie.take() {
                                self.pending_media_net
                                    .push(LiveMediaNetCommand::CancelPolkit { cookie });
                            }
                            self.panel_manager.close();
                            self.close_tray_menu();
                            self.mark_panel_dirty();
                            true
                        } else {
                            false
                        }
                    }
                    InputEvent::Release { position, button } if self.click_on_release => {
                        self.motion.notify_bar_press(false);
                        let Some(target) = self
                            .pressed_target
                            .take()
                            .filter(|t| t.surface_id == id && t.button == button)
                        else {
                            self.mark_dirty(id);
                            return false;
                        };
                        if !target.rect.contains(position) {
                            self.mark_dirty(id);
                            return false;
                        }
                        self.mark_dirty(id);
                        let hover_pos = self.bar_hover_by_output.get(out_key).copied();
                        let (mut bar, _snapshot) =
                            self.build_bar_with_config(&bar_cfg, width, height, hover_pos, true);
                        let _ = bar.set_hover(position.x, position.y);
                        let gesture = match button {
                            0x110 | 1 => Some(Gesture::Left),
                            0x111 | 3 => Some(Gesture::Right),
                            0x112 | 2 => Some(Gesture::Middle),
                            0x113 | 0x116 | 8 => Some(Gesture::Back),
                            0x114 | 0x115 | 9 => Some(Gesture::Forward),
                            _ => None,
                        };
                        if let Some(bar_event) =
                            gesture.and_then(|g| bar.dispatch_gesture(position.x, position.y, g))
                        {
                            let clicked_rect = bar
                                .hits()
                                .iter()
                                .rev()
                                .find(|h| h.rect.contains(position))
                                .map(|h| h.rect);
                            self.tooltip_output =
                                (!out_name.is_empty()).then(|| out_name.to_owned());
                            self.apply_bar_event_for(
                                &bar_cfg,
                                (!out_name.is_empty()).then_some(out_name),
                                bar_event,
                                clicked_rect,
                            );
                            true
                        } else {
                            false
                        }
                    }
                    InputEvent::Scroll { position, dy, .. } => {
                        if scroll_meta.is_some_and(|m| m.stop.1) {
                            self.bar_scroll_accum.remove(&cache_key);
                            if dy == 0.0 {
                                return false;
                            }
                        }
                        if dy == 0.0 {
                            return false;
                        }
                        let accum = self.bar_scroll_accum.entry(cache_key).or_insert(0.0);
                        if (*accum > 0.0 && dy < 0.0) || (*accum < 0.0 && dy > 0.0) {
                            *accum = 0.0;
                        }
                        *accum += dy;
                        if accum.abs() < 1.0 {
                            return false;
                        }
                        let dir = *accum;
                        if dir > 0.0 {
                            *accum -= 1.0;
                        } else {
                            *accum += 1.0;
                        }
                        let hover_pos = self.bar_hover_by_output.get(out_key).copied();
                        let (bar, _snapshot) =
                            self.build_bar_with_config(&bar_cfg, width, height, hover_pos, true);
                        let gesture = if dir < 0.0 {
                            Gesture::ScrollUp
                        } else {
                            Gesture::ScrollDown
                        };
                        if let Some(bar_event) =
                            bar.dispatch_gesture(position.x, position.y, gesture)
                        {
                            let clicked_rect = bar
                                .hits()
                                .iter()
                                .rev()
                                .find(|h| h.rect.contains(position))
                                .map(|h| h.rect);
                            self.apply_bar_event_for(
                                &bar_cfg,
                                (!out_name.is_empty()).then_some(out_name),
                                bar_event,
                                clicked_rect,
                            );
                            true
                        } else {
                            false
                        }
                    }
                    _ => false,
                }
            }
            "kaze-desktop-widgets" => {
                if matches!(event, InputEvent::KeyPress { ref key, .. } if key == "Escape")
                    && self.desktop_widgets.is_editing()
                {
                    self.desktop_widgets.set_edit_mode(false);
                    self.mark_desktop_widgets_dirty();
                    return true;
                }
                let bounds = Rect {
                    x: 0.0,
                    y: 0.0,
                    width: self.monitor_w.max(1) as f32,
                    height: self.monitor_h.max(1) as f32,
                };
                if matches!(event, InputEvent::Leave) {
                    if self.desktop_widgets.handle_pointer(&event, bounds) {
                        self.mark_desktop_widgets_dirty();
                        return true;
                    }
                    return false;
                }
                if self.desktop_widgets.handle_pointer(&event, bounds) {
                    self.mark_desktop_widgets_dirty();
                    return true;
                }
                false
            }
            id if id == "kaze-hot-corner-tl"
                || id.starts_with("kaze-hot-corner-tl:")
                || id == "kaze-hot-corner-tr"
                || id.starts_with("kaze-hot-corner-tr:")
                || id == "kaze-hot-corner-bl"
                || id.starts_with("kaze-hot-corner-bl:")
                || id == "kaze-hot-corner-br"
                || id.starts_with("kaze-hot-corner-br:") =>
            {
                let base = id.split(':').next().unwrap_or(id);
                let edge = match base {
                    "kaze-hot-corner-tl" => HotCornerEdge::TopLeft,
                    "kaze-hot-corner-tr" => HotCornerEdge::TopRight,
                    "kaze-hot-corner-bl" => HotCornerEdge::BottomLeft,
                    _ => HotCornerEdge::BottomRight,
                };
                match event {
                    InputEvent::Move(_) => {
                        if self.hot_corner_triggered != Some(edge) {
                            let delay = self.settings.config.hot_corners.delay_ms.max(0) as u64;
                            if delay == 0 {
                                self.trigger_hot_corner(edge);
                            } else if self.hot_corner_armed.map(|(e, _)| e) != Some(edge) {
                                self.hot_corner_armed =
                                    Some((edge, Instant::now() + Duration::from_millis(delay)));
                            }
                        }
                        true
                    }
                    InputEvent::Leave => {
                        if self.hot_corner_armed.map(|(e, _)| e) == Some(edge) {
                            self.hot_corner_armed = None;
                        }
                        if self.hot_corner_triggered == Some(edge) {
                            self.hot_corner_triggered = None;
                        }
                        false
                    }
                    _ => false,
                }
            }
            id if id == "kaze-tray-shield" || id.starts_with("kaze-tray-shield:") => {
                if matches!(event, InputEvent::Press { .. })
                    || matches!(&event, InputEvent::KeyPress { key, .. } if key == "Escape")
                {
                    self.close_tray_menu();
                    return true;
                }
                false
            }
            id if id == "kaze-tray-menu" || id.starts_with("kaze-tray-submenu-") => {
                let depth = id
                    .strip_prefix("kaze-tray-submenu-")
                    .and_then(|d| d.parse::<usize>().ok())
                    .unwrap_or(0);
                self.handle_tray_menu_input(id, depth, event, scroll_meta)
            }
            id if id == "kaze-panel-shield" || id.starts_with("kaze-panel-shield:") => {
                if matches!(event, InputEvent::Press { .. })
                    || matches!(&event, InputEvent::KeyPress { key, .. } if key == "Escape")
                {
                    if self.dmenu_active {
                        self.dmenu_finished = Some(None);
                    }
                    if let Some(cookie) = self.polkit_cookie.take() {
                        self.pending_media_net
                            .push(LiveMediaNetCommand::CancelPolkit { cookie });
                    }
                    self.panel_manager.close();
                    self.mark_panel_dirty();
                    return true;
                }
                false
            }
            id if id == "kaze-dock" || id.starts_with("kaze-dock:") => {
                let out_name = id.strip_prefix("kaze-dock:").unwrap_or("");
                let out_key = if out_name.is_empty() {
                    "__primary__"
                } else {
                    out_name
                };
                if !out_name.is_empty() {
                    self.focused_output = Some(out_name.to_owned());
                }
                if let InputEvent::Move(position) = event {
                    let now_ms = self.motion_elapsed_ms();
                    let dock_cfg = if !out_name.is_empty() {
                        ConfigService::resolve_dock_for_output(
                            &self.settings.config.dock,
                            &Self::output_identity(out_name),
                        )
                    } else {
                        self.settings.config.dock.clone()
                    };
                    let dock_auto = dock_cfg.auto_hide || dock_cfg.smart_auto_hide;
                    let dock_smart_keep = dock_cfg.smart_auto_hide
                        && self.output_smart_auto_hide_keep(
                            (!out_name.is_empty()).then_some(out_name),
                        );
                    let was_revealed =
                        self.dock_auto_hide_by_output.get(out_key).is_some_and(|c| {
                            c.is_visible_at(now_ms, dock_auto, dock_smart_keep, false)
                        });
                    let entered = self
                        .dock_auto_hide_by_output
                        .entry(out_key.to_owned())
                        .or_default()
                        .on_enter();
                    let prev_pos = self
                        .dock_hover_by_output
                        .insert(out_key.to_owned(), position);
                    if dock_cfg.magnification {
                        let ptr_main = if matches!(
                            dock_cfg.position,
                            kaze_config::config_types::DockEdge::Left
                                | kaze_config::config_types::DockEdge::Right
                        ) {
                            position.y
                        } else {
                            position.x
                        };
                        self.motion.notify_dock_hover(Some(ptr_main));
                    }
                    self.tooltip_output = (!out_name.is_empty()).then(|| out_name.to_owned());
                    let mut dock = self.build_dock_for_output(Some(out_key));
                    let mut drag_changed = false;
                    if let Some(drag_press) = self.dock_drag_press.as_mut() {
                        if drag_press.output_key == out_key {
                            if drag_press.active.is_none()
                                && Instant::now() >= drag_press.hold_deadline
                                && dock.begin_drag(drag_press.app_index, drag_press.start_pos)
                            {
                                drag_press.active = dock.drag_state().cloned();
                                drag_changed = true;
                            }
                            if drag_press.active.is_some() {
                                let _ = dock.begin_drag(drag_press.app_index, drag_press.start_pos);
                                if dock.update_drag(position).is_some() {
                                    drag_press.active = dock.drag_state().cloned();
                                    drag_changed = true;
                                }
                            }
                        }
                    }
                    if self.panel_manager.active().is_none() && self.active_tray_menu.is_none() {
                        let tip = dock
                            .hovered_title()
                            .zip(dock.hovered_hit_rect())
                            .map(|(title, (_, rect))| (title.to_owned(), rect));
                        self.update_tooltip_candidate(tip, true);
                    } else {
                        self.clear_tooltip();
                    }
                    let pos_changed = prev_pos != Some(position);
                    let changed = pos_changed || entered || !was_revealed || drag_changed;
                    if changed {
                        self.mark_dirty(id);
                    }
                    return changed;
                }
                if matches!(event, InputEvent::Leave) {
                    self.clear_tooltip();
                    if self
                        .dock_drag_press
                        .as_ref()
                        .is_some_and(|d| d.output_key == out_key)
                    {
                        self.dock_drag_press = None;
                    }
                    let now_ms = self.motion_elapsed_ms();
                    let delay_ms =
                        self.settings.config.dock.auto_hide_reveal_delay_ms.max(0) as u64;
                    let left = self
                        .dock_auto_hide_by_output
                        .entry(out_key.to_owned())
                        .or_default()
                        .on_leave(now_ms, delay_ms);
                    let hover_taken = self.dock_hover_by_output.remove(out_key).is_some();
                    self.motion.notify_dock_hover(None);
                    let changed = hover_taken || left || self.motion.has_dock_animations();
                    if changed {
                        self.mark_dirty(id);
                    }
                    return changed;
                }
                if let InputEvent::Release { position, button } = event {
                    let mut dock = self.build_dock_for_output(Some(out_key));
                    let _ = dock.set_hover(position);
                    if let Some(drag_press) = self.dock_drag_press.take() {
                        if drag_press.active.is_some()
                            && dock.begin_drag(drag_press.app_index, drag_press.start_pos)
                        {
                            let _ = dock.update_drag(position);
                            let _ = self.commit_dock_drag(&mut dock);
                            return true;
                        }
                    }
                    if self.click_on_release {
                        let Some(target) = self
                            .pressed_target
                            .take()
                            .filter(|t| t.surface_id == id && t.button == button)
                        else {
                            return false;
                        };
                        if !target.rect.contains(position) {
                            return false;
                        }
                        if let Some(action) = dock.click_button(position, button) {
                            match action {
                                kaze_shell_bar::dock::DockAction::LaunchOrFocus(app_id) => {
                                    self.execute_dock_primary_click(dock, &app_id);
                                }
                                kaze_shell_bar::dock::DockAction::CloseApp(app_id) => {
                                    let target_window = self
                                        .desktop_entries
                                        .iter()
                                        .find(|entry| entry.path == Path::new(&app_id))
                                        .and_then(|entry| {
                                            self.running_windows.iter().find(|w| {
                                                w.app_id.eq_ignore_ascii_case(&entry.id)
                                                    || w.app_id.eq_ignore_ascii_case(&entry.name)
                                                    || w.title.eq_ignore_ascii_case(&entry.name)
                                            })
                                        })
                                        .map(|w| w.id.clone())
                                        .or_else(|| {
                                            self.running_windows
                                                .iter()
                                                .find(|w| w.id == app_id || w.app_id == app_id)
                                                .map(|w| w.id.clone())
                                        });
                                    if let Some(window_id) = target_window {
                                        self.pending_close_window = Some(window_id);
                                    }
                                }
                                kaze_shell_bar::dock::DockAction::ContextMenu(app_id) => {
                                    if let Some(idx) =
                                        dock.state.apps.iter().position(|a| a.id == app_id)
                                    {
                                        let items = dock.context_menu_tray_items(idx);
                                        if !items.is_empty() {
                                            self.panel_manager.close();
                                            self.tray_menu_hovered = None;
                                            self.tray_menu_scroll = 0.0;
                                            self.tray_submenu_path.clear();
                                            self.tray_submenu_hovered.clear();
                                            self.tray_submenu_scroll.clear();
                                            let entries = dock.context_menu_entries(idx);
                                            self.dock_context_menu =
                                                Some((app_id.clone(), entries));
                                            self.active_tray_menu = Some(ActiveTrayMenu {
                                                item_id: format!("__dock_menu__:{app_id}"),
                                                menu_path: String::new(),
                                                anchor_x: position.x.round() as i32,
                                                anchor_y: position.y.round() as i32,
                                                local_anchor_rect: dock
                                                    .hovered_hit_rect()
                                                    .map(|(_, r)| r),
                                                output: (!out_name.is_empty())
                                                    .then(|| out_name.to_owned()),
                                                serial: self.last_input_serial.take(),
                                                from_dock: true,
                                                view: TrayMenuView { items },
                                            });
                                            self.mark_tray_dirty();
                                        }
                                    }
                                }
                                kaze_shell_bar::dock::DockAction::TogglePin(_)
                                | kaze_shell_bar::dock::DockAction::Focus(_)
                                | kaze_shell_bar::dock::DockAction::Launch(_) => {}
                            }
                            self.cancel_polkit_if_inactive();
                            self.mark_dirty(id);
                            return true;
                        }
                    }
                    return false;
                }
                if let InputEvent::Press { position, button } = event {
                    self.clear_tooltip();
                    let mut dock = self.build_dock_for_output(Some(out_key));
                    let _ = dock.set_hover(position);
                    if let Some((hit_id, hit_rect)) = dock.hovered_hit_rect() {
                        if matches!(button, 1 | 0x110) {
                            if let Some(slot_idx) = dock
                                .state
                                .apps
                                .iter()
                                .position(|a| a.id == hit_id && a.pinned)
                            {
                                self.dock_drag_press = Some(DockDragPress {
                                    surface_id: id.to_owned(),
                                    output_key: out_key.to_owned(),
                                    app_index: slot_idx,
                                    start_pos: position,
                                    hold_deadline: Instant::now() + Duration::from_millis(300),
                                    active: None,
                                });
                            }
                        }
                        if self.click_on_release {
                            self.pressed_target = Some(PressedTarget {
                                surface_id: id.to_owned(),
                                button,
                                hit_id,
                                rect: hit_rect,
                            });
                            return true;
                        }
                    }
                    if let Some(action) = dock.click_button(position, button) {
                        match action {
                            kaze_shell_bar::dock::DockAction::LaunchOrFocus(app_id) => {
                                self.execute_dock_primary_click(dock, &app_id);
                            }
                            kaze_shell_bar::dock::DockAction::TogglePin(app_id) => {
                                if let Some(entry) = self
                                    .desktop_entries
                                    .iter()
                                    .find(|entry| entry.path == Path::new(&app_id))
                                {
                                    if let Some(pos) =
                                        self.pinned_apps.iter().position(|p| p == &entry.id)
                                    {
                                        self.pinned_apps.remove(pos);
                                    } else {
                                        self.pinned_apps.push(entry.id.clone());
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
                                }
                            }
                            kaze_shell_bar::dock::DockAction::Focus(app_id) => {
                                self.pending_focus_window = Some(app_id);
                            }
                            kaze_shell_bar::dock::DockAction::CloseApp(app_id) => {
                                let target_window = self
                                    .desktop_entries
                                    .iter()
                                    .find(|entry| entry.path == Path::new(&app_id))
                                    .and_then(|entry| {
                                        self.running_windows.iter().find(|w| {
                                            w.app_id.eq_ignore_ascii_case(&entry.id)
                                                || w.app_id.eq_ignore_ascii_case(&entry.name)
                                                || w.title.eq_ignore_ascii_case(&entry.name)
                                        })
                                    })
                                    .map(|w| w.id.clone())
                                    .or_else(|| {
                                        self.running_windows
                                            .iter()
                                            .find(|w| w.id == app_id || w.app_id == app_id)
                                            .map(|w| w.id.clone())
                                    });
                                if let Some(window_id) = target_window {
                                    self.pending_close_window = Some(window_id);
                                }
                            }
                            kaze_shell_bar::dock::DockAction::ContextMenu(app_id) => {
                                if let Some(idx) =
                                    dock.state.apps.iter().position(|a| a.id == app_id)
                                {
                                    let items = dock.context_menu_tray_items(idx);
                                    if !items.is_empty() {
                                        self.panel_manager.close();
                                        self.tray_menu_hovered = None;
                                        self.tray_menu_scroll = 0.0;
                                        self.tray_submenu_path.clear();
                                        self.tray_submenu_hovered.clear();
                                        self.tray_submenu_scroll.clear();
                                        let entries = dock.context_menu_entries(idx);
                                        self.dock_context_menu = Some((app_id.clone(), entries));
                                        self.active_tray_menu = Some(ActiveTrayMenu {
                                            item_id: format!("__dock_menu__:{app_id}"),
                                            menu_path: String::new(),
                                            anchor_x: position.x.round() as i32,
                                            anchor_y: position.y.round() as i32,
                                            local_anchor_rect: dock
                                                .hovered_hit_rect()
                                                .map(|(_, r)| r),
                                            output: (!out_name.is_empty())
                                                .then(|| out_name.to_owned()),
                                            serial: self.last_input_serial.take(),
                                            from_dock: true,
                                            view: TrayMenuView { items },
                                        });
                                        self.mark_tray_dirty();
                                    }
                                }
                            }
                            kaze_shell_bar::dock::DockAction::Launch(_) => {}
                        }
                        self.cancel_polkit_if_inactive();
                        self.mark_dirty(id);
                        return true;
                    }
                }
                false
            }
            "kaze-panel" => {
                let is_escape = matches!(
                    &event,
                    InputEvent::KeyPress { key, .. } if key == "Escape"
                );
                if is_escape {
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "settings"
                    ) {
                        if self.settings_menu_open {
                            self.settings_menu_open = false;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.settings_text_input.is_some() {
                            self.settings_text_input = None;
                            self.settings_focus = None;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.settings_subview != 0 {
                            self.settings_subview = 0;
                            self.settings_target_widget = None;
                            self.settings_text_input = None;
                            self.settings_scroll = 0.0;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if !self.settings.query().is_empty() {
                            self.settings_search_input = TextInput::new("");
                            self.settings_preedit.clear();
                            self.settings.set_query("");
                            self.settings_scroll = 0.0;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self
                            .settings_focus
                            .as_deref()
                            .is_some_and(|f| f.starts_with("setting:") || f == "search")
                        {
                            self.settings_focus = None;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "color-picker"
                    ) && self.color_picker_state.focused_field.is_some()
                    {
                        self.color_picker_state.focused_field = None;
                        self.mark_panel_dirty();
                        return true;
                    }
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "session"
                    ) && (self.session_countdown.is_some()
                        || self.session_menu.confirming()
                        || self.session_menu.pending_confirm.is_some())
                    {
                        self.session_countdown = None;
                        self.session_pending_entry = None;
                        self.session_menu.cancel_confirmation();
                        self.mark_panel_dirty();
                        return true;
                    }
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "polkit"
                    ) {
                        if let Some(cookie) = self.polkit_cookie.take() {
                            self.pending_media_net
                                .push(LiveMediaNetCommand::CancelPolkit { cookie });
                        }
                        self.polkit_authenticating = false;
                        self.polkit.set_password("");
                    }
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::ControlCenter) | Some(PanelId::Notifications)
                    ) {
                        if self.cc_reply_state.take().is_some() {
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if let Some(prompt) = self.cc_network_prompt.take() {
                            if !prompt.id.is_empty() {
                                self.pending_media_net.push(
                                    LiveMediaNetCommand::RespondNetworkSecret {
                                        id: prompt.id,
                                        username: String::new(),
                                        password: None,
                                    },
                                );
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if let Some(pair) = self.cc_bluetooth_pairing.take() {
                            self.pending_media_net.push(
                                LiveMediaNetCommand::RespondBluetoothPairing {
                                    id: pair.id,
                                    accepted: false,
                                    response: String::new(),
                                },
                            );
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.cc_audio_menu.take().is_some() {
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.cc_keyboard_focused_hit.take().is_some() {
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "avatar-picker"
                    ) {
                        self.avatar_file_dialog = None;
                        self.panel_manager.open(PanelId::ControlCenter);
                        self.mark_panel_dirty();
                        return true;
                    }
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "annotate"
                    ) {
                        if let Some(overlay) = self.annotation_overlay.as_mut() {
                            if overlay.has_active_gesture() {
                                overlay.cancel_gesture();
                                self.annotation_preview_dirty = true;
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                        }
                        self.annotation_overlay = None;
                        self.annotation_preview = None;
                        self.annotation_preview_dirty = false;
                    }
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "keybinds"
                    ) {
                        if !self.keybinds_input.value().is_empty() {
                            self.keybinds_input.set_value("");
                            self.keybinds_input.set_preedit("");
                            self.keybinds_scroll = 0.0;
                            self.keybinds_status.clear();
                            self.sync_keybinds_selection();
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.keybinds_group.is_some() {
                            self.keybinds_group = None;
                            self.keybinds_scroll = 0.0;
                            self.keybinds_status.clear();
                            self.sync_keybinds_selection();
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    if matches!(self.panel_manager.active(), Some(PanelId::Clipboard)) {
                        if self.clipboard_confirm_clear || self.clipboard_confirm_delete.is_some() {
                            self.clipboard_confirm_clear = false;
                            self.clipboard_confirm_delete = None;
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if !self.clipboard_query.is_empty() {
                            self.clipboard_query.clear();
                            self.clipboard_preedit.clear();
                            self.clipboard_editor.reset();
                            self.clipboard_cursor = 0;
                            self.clipboard_scroll = 0.0;
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.clipboard_filter != extras::ClipboardFilter::All {
                            self.clipboard_filter = extras::ClipboardFilter::All;
                            self.clipboard_scroll = 0.0;
                            self.clipboard_preview_scroll = 0.0;
                            if let Some(&first) = self.clipboard_indices().first() {
                                self.clipboard.selected = first;
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "wallpaper"
                    ) {
                        if self.wallpaper_monitor_menu_open
                            || self.wallpaper_palette_menu_open
                            || self.wallpaper_color_picker_open
                        {
                            self.wallpaper_monitor_menu_open = false;
                            self.wallpaper_palette_menu_open = false;
                            self.wallpaper_color_picker_open = false;
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if !self.wallpaper_panel.query.is_empty()
                            || !self.wallpaper_panel.preedit.is_empty()
                        {
                            self.wallpaper_panel.query.clear();
                            self.wallpaper_panel.preedit.clear();
                            self.wallpaper_panel.selected = 0;
                            self.wallpaper_panel.scroll_offset = 0;
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.wallpaper_favorites_only {
                            self.wallpaper_favorites_only = false;
                            self.wallpaper_panel.selected = 0;
                            self.wallpaper_panel.scroll_offset = 0;
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.wallpaper_subdir.is_some() {
                            let _ = self.parity_wallpaper_action("navigate-up");
                            self.wallpaper_panel.selected = 0;
                            self.wallpaper_panel.scroll_offset = 0;
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    if matches!(self.panel_manager.active(), Some(PanelId::Overview))
                        && (!self.overview_capture.query().is_empty()
                            || !self.overview_capture.preedit.is_empty())
                    {
                        self.overview_capture.reset();
                        self.overview.selected = 0;
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return true;
                    }
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "theme-hub"
                    ) && !self.theme_hub_input.value().is_empty()
                    {
                        self.theme_hub_input.set_value("");
                        self.theme_hub_input.set_preedit("");
                        self.theme_hub_scroll = 0.0;
                        self.theme_hub_selected =
                            (self.theme_hub_filtered_count() > 0).then_some(0);
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return true;
                    }
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "vm"
                    ) {
                        if self.vm_hub_armed_snap_delete.take().is_some() {
                            self.vm_hub_status.clear();
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.vm_hub_armed_delete.take().is_some() {
                            self.vm_hub_status.clear();
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.vm_hub_snaps_vm.is_some() {
                            self.reset_vm_hub_snapshots();
                            self.vm_hub_status.clear();
                            let max = self.vm_hub_max_scroll();
                            self.vm_hub_scroll = self.vm_hub_scroll.clamp(0.0, max);
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.vm_hub_tab == extras::VmHubTab::Create
                            && !self.vm_hub_name_input.value().is_empty()
                        {
                            self.vm_hub_name_input.set_value("");
                            self.vm_hub_name_input.set_preedit("");
                            self.vm_hub_status.clear();
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "setup-wizard"
                    ) && self.setup_file_dialog_open
                    {
                        self.setup_file_dialog_open = false;
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return true;
                    }
                }
                if self.panel_manager.dispatch(&event) {
                    if self.dmenu_active {
                        self.dmenu_finished = Some(None);
                    }
                    self.session_menu.cancel_confirmation();
                    self.cancel_polkit_if_inactive();
                    self.mark_panel_dirty();
                    return true;
                }
                if let Some(handled) = self.handle_panel_input(&event) {
                    return handled;
                }
                let parity = self.rendered_panel.is_some()
                    && self.rendered_panel.as_ref() == self.panel_manager.active();
                if parity
                    && matches!(event, InputEvent::Release { .. })
                    && self.panel_slider.take().is_some()
                {
                    if self.slider_dirty_pending {
                        self.slider_dirty_pending = false;
                        self.last_slider_commit_at = Some(Instant::now());
                        self.persist_settings_patches();
                    }
                    self.mark_panel_dirty();
                    return true;
                }
                let mut released_right: Option<(HitRegion, Point)> = None;
                let (pressed, parity_press) = if parity {
                    match event {
                        InputEvent::Press {
                            position,
                            button: 1 | 0x110,
                        } => {
                            if let Some(hit) = self.panel_hit(position).cloned() {
                                if self.try_press_scrollbar(&hit, position) {
                                    return true;
                                }
                                let native_press_release = matches!(
                                    self.panel_manager.active(),
                                    Some(PanelId::Custom(name))
                                        if name == "color-picker" || name == "confirm" || name == "annotate"
                                );
                                let allow_slider = !native_press_release
                                    && (matches!(
                                        self.panel_manager.active(),
                                        Some(PanelId::ControlCenter)
                                    ) || matches!(
                                        self.panel_manager.active(),
                                        Some(PanelId::Custom(name)) if name == "settings"
                                    ));
                                if allow_slider && self.set_panel_slider(&hit, position) {
                                    self.panel_slider = Some(hit);
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                let is_text_hit = matches!(
                                    hit.id.as_str(),
                                    "search"
                                        | "input"
                                        | "filter"
                                        | "password"
                                        | "hex"
                                        | "network-identity-input"
                                        | "network-password-input"
                                        | "bluetooth-pair-input"
                                        | "notification-reply-input"
                                ) || hit.id.starts_with("text:");
                                if self.click_on_release
                                    && !native_press_release
                                    && !is_text_hit
                                    && !hit.id.starts_with("pinned-drag:")
                                {
                                    self.pressed_target = Some(PressedTarget {
                                        surface_id: "kaze-panel".to_owned(),
                                        button: 0x110,
                                        hit_id: hit.id,
                                        rect: hit.rect,
                                    });
                                    self.motion.notify_panel_press(true);
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                (Some((hit, position)), true)
                            } else {
                                (None, true)
                            }
                        }
                        InputEvent::Press {
                            position,
                            button: 3 | 0x111,
                        } => {
                            let native_press_release = matches!(
                                self.panel_manager.active(),
                                Some(PanelId::Custom(name))
                                    if name == "color-picker" || name == "confirm" || name == "annotate"
                            );
                            if self.click_on_release && !native_press_release {
                                if let Some(hit) = self.panel_hit(position).cloned() {
                                    self.pressed_target = Some(PressedTarget {
                                        surface_id: "kaze-panel".to_owned(),
                                        button: 0x111,
                                        hit_id: hit.id,
                                        rect: hit.rect,
                                    });
                                    self.motion.notify_panel_press(true);
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                (None, true)
                            } else {
                                (None, true)
                            }
                        }
                        InputEvent::Release {
                            position,
                            button: 1 | 0x110,
                        } if self.click_on_release
                            && !matches!(
                                self.panel_manager.active(),
                                Some(PanelId::Custom(name))
                                    if name == "color-picker" || name == "confirm" || name == "annotate"
                            ) =>
                        {
                            self.motion.notify_panel_press(false);
                            self.mark_panel_dirty();
                            let target = self
                                .pressed_target
                                .take()
                                .filter(|t| t.surface_id == "kaze-panel" && t.button == 0x110);
                            if let Some(target) = target.filter(|t| t.rect.contains(position)) {
                                (
                                    Some((
                                        HitRegion {
                                            id: target.hit_id,
                                            rect: target.rect,
                                        },
                                        position,
                                    )),
                                    true,
                                )
                            } else {
                                (None, false)
                            }
                        }
                        InputEvent::Release {
                            position,
                            button: 3 | 0x111,
                        } if self.click_on_release
                            && !matches!(
                                self.panel_manager.active(),
                                Some(PanelId::Custom(name))
                                    if name == "color-picker" || name == "confirm" || name == "annotate"
                            ) =>
                        {
                            self.motion.notify_panel_press(false);
                            self.mark_panel_dirty();
                            let target = self
                                .pressed_target
                                .take()
                                .filter(|t| t.surface_id == "kaze-panel" && t.button == 0x111);
                            if let Some(target) = target.filter(|t| t.rect.contains(position)) {
                                released_right = Some((
                                    HitRegion {
                                        id: target.hit_id,
                                        rect: target.rect,
                                    },
                                    position,
                                ));
                                (None, true)
                            } else {
                                (None, false)
                            }
                        }
                        _ => (None, false),
                    }
                } else {
                    (None, false)
                };
                let hit_id = pressed.as_ref().map_or("", |(hit, _)| hit.id.as_str());
                if hit_id == "close" {
                    return self.handle_action("panel-close").is_ok();
                }
                if let Some((hit, position)) = &pressed {
                    let allow_slider =
                        matches!(self.panel_manager.active(), Some(PanelId::ControlCenter))
                            || matches!(
                                self.panel_manager.active(),
                                Some(PanelId::Custom(name)) if name == "settings"
                            );
                    if allow_slider && self.set_panel_slider(hit, *position) {
                        self.panel_slider = Some(hit.clone());
                        self.mark_panel_dirty();
                        return true;
                    }
                }
                match self.panel_manager.active().cloned() {
                    Some(PanelId::ControlCenter) | Some(PanelId::Notifications) if parity_press => {
                        if let Some((hit, _)) = released_right.as_ref() {
                            match hit.id.as_str() {
                                "audio-device:volume" => {
                                    self.pending_audio_ops.push(PendingAudioOp::CycleOutput);
                                    self.dirty = true;
                                    return true;
                                }
                                "audio-device:mic" => {
                                    self.pending_audio_ops.push(PendingAudioOp::CycleInput);
                                    self.dirty = true;
                                    return true;
                                }
                                _ => {}
                            }
                            let tab = match hit.id.as_str() {
                                "toggle:0" | "wifi" => Some(ControlCenterTab::Network),
                                "toggle:1" | "bluetooth" => Some(ControlCenterTab::Bluetooth),
                                "toggle:2" | "dnd" => Some(ControlCenterTab::Notifications),
                                "toggle:3" | "toggle:5" => Some(ControlCenterTab::Power),
                                "toggle:4" => Some(ControlCenterTab::Monitor),
                                _ => None,
                            };
                            if let Some(tab) = tab {
                                self.apply_control_center_action(ControlCenterAction::SwitchTab(
                                    tab,
                                ));
                                return true;
                            }
                            return false;
                        }
                        if let InputEvent::Press {
                            position,
                            button: 3 | 0x111,
                        } = event
                        {
                            if let Some(hit) = self.panel_hit(position) {
                                let tab = match hit.id.as_str() {
                                    "toggle:0" | "wifi" => Some(ControlCenterTab::Network),
                                    "toggle:1" | "bluetooth" => Some(ControlCenterTab::Bluetooth),
                                    "toggle:2" | "dnd" => Some(ControlCenterTab::Notifications),
                                    "toggle:3" | "toggle:5" => Some(ControlCenterTab::Power),
                                    "toggle:4" => Some(ControlCenterTab::Monitor),
                                    _ => None,
                                };
                                if let Some(tab) = tab {
                                    self.apply_control_center_action(
                                        ControlCenterAction::SwitchTab(tab),
                                    );
                                    return true;
                                }
                            }
                            return false;
                        }
                        if let Some(action) = self.parity_control_action(hit_id) {
                            self.apply_control_center_action(action);
                            return true;
                        }
                        if let Some(id) = hit_id
                            .strip_prefix("notification:")
                            .and_then(|id| id.parse::<u32>().ok())
                        {
                            self.remove_notification_from_history(id);
                            return true;
                        }
                        return false;
                    }
                    Some(PanelId::ControlCenter) | Some(PanelId::Notifications)
                        if parity
                            && matches!(
                                &event,
                                InputEvent::Scroll { .. }
                                    | InputEvent::KeyPress { .. }
                                    | InputEvent::TextInput(_)
                            ) =>
                    {
                        let now_ms = self.motion_elapsed_ms();
                        if let Some(ref mut prompt) = self.cc_network_prompt {
                            if matches!(
                                &event,
                                InputEvent::KeyPress { key, .. } if key == "Tab" && prompt.is_enterprise
                            ) {
                                prompt.focus_identity = !prompt.focus_identity;
                                prompt.username.focus(prompt.focus_identity, now_ms);
                                prompt.password.focus(!prompt.focus_identity, now_ms);
                                self.mark_panel_dirty();
                                return true;
                            }
                            let target = if prompt.is_enterprise && prompt.focus_identity {
                                &mut prompt.username
                            } else {
                                &mut prompt.password
                            };
                            if let Some(changed) = drive_text_input(target, &event, now_ms) {
                                if matches!(
                                    &event,
                                    InputEvent::KeyPress { key, .. }
                                        if matches!(key.as_str(), "Return" | "Enter" | "KP_Enter")
                                ) {
                                    let _ = self.parity_control_action("network-password-submit");
                                    return true;
                                }
                                if changed {
                                    self.mark_panel_dirty();
                                }
                                return true;
                            }
                        }
                        if let Some(ref mut pair) = self.cc_bluetooth_pairing {
                            if matches!(
                                &event,
                                InputEvent::KeyPress { key, .. }
                                    if matches!(key.as_str(), "Return" | "Enter" | "KP_Enter")
                            ) {
                                let _ = self.parity_control_action("bluetooth-pair-accept");
                                return true;
                            }
                            if let Some(changed) = drive_text_input(&mut pair.input, &event, now_ms)
                            {
                                if changed {
                                    self.mark_panel_dirty();
                                }
                                return true;
                            }
                        }
                        if self.cc_reply_state.is_some() {
                            if matches!(
                                &event,
                                InputEvent::KeyPress { key, .. } if key == "Escape"
                            ) {
                                self.cc_reply_state = None;
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            if matches!(
                                &event,
                                InputEvent::KeyPress { key, .. }
                                    if matches!(key.as_str(), "Return" | "Enter" | "KP_Enter")
                            ) {
                                let submit =
                                    self.cc_reply_state.as_ref().and_then(|(nid, input, key)| {
                                        let val = input.value();
                                        (!val.trim().is_empty())
                                            .then(|| (*nid, key.clone(), val.to_owned()))
                                    });
                                if let Some((nid, key, val)) = submit {
                                    self.pending_notif_actions
                                        .push((nid, key, val, String::new()));
                                    self.cc_reply_state = None;
                                    self.remove_notification_from_history(nid);
                                }
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            if let Some((_, ref mut active_input, _)) = self.cc_reply_state {
                                if let Some(changed) =
                                    drive_text_input(active_input, &event, now_ms)
                                {
                                    if changed {
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                    }
                                    return true;
                                }
                            }
                        }
                        match &event {
                            InputEvent::Scroll { position, dy, .. } if *dy != 0.0 => {
                                if let Some(hit) = self.panel_hit(*position).cloned() {
                                    let delta: i32 = if *dy < 0.0 { 5 } else { -5 };
                                    if self.adjust_cc_slider_by_delta(hit.id.as_str(), delta) {
                                        return true;
                                    }
                                    if hit.id.as_str() == "toggle:5" {
                                        let step = if *dy < 0.0 { 1 } else { -1 };
                                        self.pending_power_commands
                                            .push(LivePowerCommand::CyclePowerProfile(step));
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                }
                                let sidebar_limit = match self
                                    .settings
                                    .config
                                    .control_center
                                    .sidebar_mode
                                {
                                    kaze_config::config_types::ControlCenterSidebarMode::None => {
                                        0.0
                                    }
                                    kaze_config::config_types::ControlCenterSidebarMode::Compact => {
                                        76.0
                                    }
                                    kaze_config::config_types::ControlCenterSidebarMode::Full => {
                                        168.0
                                    }
                                };
                                let step = Self::scroll_step_px(*dy, scroll_meta, 48.0);
                                if position.x < sidebar_limit {
                                    self.cc_sidebar_scroll =
                                        (self.cc_sidebar_scroll + step).clamp(0.0, 600.0);
                                } else {
                                    self.cc_scroll = (self.cc_scroll + step).clamp(0.0, 2000.0);
                                }
                                self.mark_panel_dirty();
                                return true;
                            }
                            InputEvent::KeyPress { key, modifiers } => {
                                let is_cc =
                                    self.panel_manager.active() == Some(&PanelId::ControlCenter);
                                let no_prompt = self.cc_network_prompt.is_none()
                                    && self.cc_bluetooth_pairing.is_none()
                                    && self.cc_reply_state.is_none();
                                let tabs = self.control_center_visible_tabs();
                                let cur = tabs
                                    .iter()
                                    .position(|t| *t == self.control_center.active_tab)
                                    .unwrap_or(0);
                                if is_cc
                                    && no_prompt
                                    && (modifiers.control || modifiers.alt)
                                    && !modifiers.shift
                                {
                                    let d = key.strip_prefix("KP_").unwrap_or(key.as_str());
                                    if d.len() == 1 && matches!(d.as_bytes()[0], b'1'..=b'9') {
                                        let idx = (d.as_bytes()[0] - b'1') as usize;
                                        if let Some(&tab) = tabs.get(idx) {
                                            self.cc_keyboard_focused_hit = None;
                                            self.cc_scroll = 0.0;
                                            self.apply_control_center_action(
                                                ControlCenterAction::SwitchTab(tab),
                                            );
                                            self.dirty = true;
                                            self.mark_panel_dirty();
                                            return true;
                                        }
                                    }
                                }
                                match key.as_str() {
                                    "Tab" if is_cc => {
                                        if !tabs.is_empty() {
                                            let next = if modifiers.shift {
                                                (cur + tabs.len() - 1) % tabs.len()
                                            } else {
                                                (cur + 1) % tabs.len()
                                            };
                                            self.cc_keyboard_focused_hit = None;
                                            self.apply_control_center_action(
                                                ControlCenterAction::SwitchTab(tabs[next]),
                                            );
                                            return true;
                                        }
                                    }
                                    "ISO_Left_Tab" | "BackTab" if is_cc => {
                                        if !tabs.is_empty() {
                                            let next = (cur + tabs.len() - 1) % tabs.len();
                                            self.cc_keyboard_focused_hit = None;
                                            self.apply_control_center_action(
                                                ControlCenterAction::SwitchTab(tabs[next]),
                                            );
                                            return true;
                                        }
                                    }
                                    "Page_Down" | "PageDown" => {
                                        if is_cc && !modifiers.shift {
                                            if !tabs.is_empty() {
                                                let next = (cur + 1) % tabs.len();
                                                self.cc_keyboard_focused_hit = None;
                                                self.apply_control_center_action(
                                                    ControlCenterAction::SwitchTab(tabs[next]),
                                                );
                                                return true;
                                            }
                                        } else {
                                            self.cc_scroll =
                                                (self.cc_scroll + 180.0).clamp(0.0, 2000.0);
                                            self.mark_panel_dirty();
                                            return true;
                                        }
                                    }
                                    "Page_Up" | "PageUp" => {
                                        if is_cc && !modifiers.shift {
                                            if !tabs.is_empty() {
                                                let next = (cur + tabs.len() - 1) % tabs.len();
                                                self.cc_keyboard_focused_hit = None;
                                                self.apply_control_center_action(
                                                    ControlCenterAction::SwitchTab(tabs[next]),
                                                );
                                                return true;
                                            }
                                        } else {
                                            self.cc_scroll =
                                                (self.cc_scroll - 180.0).clamp(0.0, 2000.0);
                                            self.mark_panel_dirty();
                                            return true;
                                        }
                                    }
                                    "Left" | "ArrowLeft" | "Right" | "ArrowRight"
                                        if is_cc
                                            && no_prompt
                                            && !modifiers.control
                                            && !modifiers.alt =>
                                    {
                                        if let Some(fid) = self.cc_keyboard_focused_hit.clone() {
                                            let step = if modifiers.shift { 1 } else { 5 };
                                            let delta =
                                                if matches!(key.as_str(), "Left" | "ArrowLeft") {
                                                    -step
                                                } else {
                                                    step
                                                };
                                            if self.adjust_cc_slider_by_delta(&fid, delta) {
                                                return true;
                                            }
                                        }
                                    }
                                    "m" | "M"
                                        if is_cc
                                            && no_prompt
                                            && !modifiers.control
                                            && !modifiers.alt =>
                                    {
                                        if self.cc_keyboard_focused_hit.as_deref()
                                            == Some("slider:mic")
                                        {
                                            self.apply_control_center_action(
                                                ControlCenterAction::ToggleMicMute,
                                            );
                                            self.dirty = true;
                                            self.mark_panel_dirty();
                                            return true;
                                        }
                                        if self.cc_keyboard_focused_hit.as_deref()
                                            == Some("slider:volume")
                                            || self.control_center.active_tab
                                                == ControlCenterTab::Audio
                                        {
                                            self.apply_control_center_action(
                                                ControlCenterAction::ToggleMute,
                                            );
                                            self.dirty = true;
                                            self.mark_panel_dirty();
                                            return true;
                                        }
                                    }
                                    "Down" | "ArrowDown" => {
                                        if is_cc {
                                            if let Some(next_id) = ControlCenter::roving_focus_step(
                                                &self.last_panel_hits,
                                                self.cc_keyboard_focused_hit.as_deref(),
                                                true,
                                            ) {
                                                self.cc_keyboard_focused_hit = Some(next_id);
                                            } else {
                                                self.cc_scroll =
                                                    (self.cc_scroll + 48.0).clamp(0.0, 2000.0);
                                            }
                                        } else {
                                            self.cc_scroll =
                                                (self.cc_scroll + 48.0).clamp(0.0, 2000.0);
                                        }
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Up" | "ArrowUp" => {
                                        if is_cc {
                                            if let Some(next_id) = ControlCenter::roving_focus_step(
                                                &self.last_panel_hits,
                                                self.cc_keyboard_focused_hit.as_deref(),
                                                false,
                                            ) {
                                                self.cc_keyboard_focused_hit = Some(next_id);
                                            } else {
                                                self.cc_scroll =
                                                    (self.cc_scroll - 48.0).clamp(0.0, 2000.0);
                                            }
                                        } else {
                                            self.cc_scroll =
                                                (self.cc_scroll - 48.0).clamp(0.0, 2000.0);
                                        }
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Return" | "Enter" | "KP_Enter" | "space" | " " => {
                                        if let Some(fid) = self.cc_keyboard_focused_hit.clone() {
                                            if let Some(act) = self.parity_control_action(&fid) {
                                                self.apply_control_center_action(act);
                                            }
                                            self.mark_panel_dirty();
                                            return true;
                                        }
                                    }
                                    "Home" if no_prompt => {
                                        self.cc_scroll = 0.0;
                                        self.cc_keyboard_focused_hit = None;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "End" if no_prompt => {
                                        self.cc_scroll = 2000.0;
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    _ => {}
                                }
                            }
                            _ => {}
                        }
                    }
                    Some(PanelId::ControlCenter) => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 420.0,
                            height: 520.0,
                        };
                        let prev_tab = self.control_center.active_tab;
                        let power_profile = match &event {
                            InputEvent::Press { position, button }
                                if (*button == 1 || *button == 0x110)
                                    && prev_tab == ControlCenterTab::Home
                                    && (196.0..250.0).contains(&position.y)
                                    && position.x >= 210.0 =>
                            {
                                Some(self.control_center.toggle(QuickToggle::PowerProfile))
                            }
                            _ => None,
                        };
                        if let Some(action) = power_profile
                            .or_else(|| self.control_center.handle_pointer(event.clone(), bounds))
                        {
                            self.apply_control_center_action(action);
                            return true;
                        }
                        if self.control_center.active_tab != prev_tab {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Clipboard) => {
                        if matches!(&event, InputEvent::KeyPress { key, .. } if key == "Escape")
                            && (self.clipboard_confirm_clear
                                || self.clipboard_confirm_delete.is_some())
                        {
                            self.clipboard_confirm_clear = false;
                            self.clipboard_confirm_delete = None;
                            self.dirty = true;
                            return true;
                        }
                        let prev_selected = self.clipboard.selected;
                        let action = if parity_press {
                            self.parity_clipboard_action(hit_id)
                        } else if parity {
                            self.parity_clipboard_input(&event, scroll_meta)
                        } else {
                            self.clipboard.handle_input(event.clone())
                        };
                        if let Some(action) = action {
                            match action {
                                ClipboardAction::Select(index) => {
                                    let auto_paste = self
                                        .settings
                                        .config
                                        .shell
                                        .clipboard_auto_paste
                                        != kaze_config::config_types::ClipboardAutoPasteMode::Off;
                                    if auto_paste {
                                        self.pending_clipboard_auto_paste = true;
                                        self.pending_clipboard_ops
                                            .push(PendingClipboardOp::CopyIndexAndPaste(index));
                                    } else {
                                        self.pending_clipboard_ops
                                            .push(PendingClipboardOp::CopyIndex(index));
                                    }
                                    if let Some(entry) = self.clipboard.entries.get(index) {
                                        let is_image = self
                                            .clipboard_meta
                                            .get(index)
                                            .is_some_and(|m| m.image_bytes.is_some());
                                        if !is_image && self.live_mode {
                                            spawn_detached_wl_copy_text(entry.text.clone());
                                        }
                                    }
                                    self.panel_manager.close();
                                }
                                ClipboardAction::Close => {
                                    self.panel_manager.close();
                                }
                                ClipboardAction::Pin(_)
                                | ClipboardAction::Delete(_)
                                | ClipboardAction::Clear => {}
                            }
                            self.dirty = true;
                            return true;
                        }
                        if self.clipboard.selected != prev_selected || (parity && self.dirty) {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "wallpaper" => {
                        let before = (
                            self.wallpaper_panel.query.clone(),
                            self.wallpaper_panel.preedit.clone(),
                            self.wallpaper_panel.selected,
                            self.wallpaper_panel.scroll_offset,
                        );
                        let action = if parity_press {
                            self.parity_wallpaper_action(hit_id)
                        } else if let InputEvent::Scroll { dy, .. } = event {
                            if parity {
                                let max = self
                                    .wallpaper_filtered_indices()
                                    .len()
                                    .div_ceil(5)
                                    .saturating_sub(1);
                                self.wallpaper_panel.scroll_offset =
                                    scroll_index(self.wallpaper_panel.scroll_offset, dy, max);
                            }
                            None
                        } else if let InputEvent::KeyPress {
                            ref key, modifiers, ..
                        } = event
                        {
                            self.wallpaper_keyboard_selected = true;
                            match key.as_str() {
                                "r" | "R" if modifiers.control && !modifiers.alt => {
                                    Some(WallpaperPanelAction::Shuffle)
                                }
                                "f" | "F"
                                    if modifiers.control && !modifiers.shift && !modifiers.alt =>
                                {
                                    self.wallpaper_favorites_only = !self.wallpaper_favorites_only;
                                    self.wallpaper_panel.selected = 0;
                                    self.wallpaper_panel.scroll_offset = 0;
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                "ArrowUp" | "Up" => {
                                    self.wallpaper_panel.selected =
                                        self.wallpaper_panel.selected.saturating_sub(5);
                                    self.wallpaper_panel.sync_scroll_to_selection();
                                    None
                                }
                                "ArrowDown" | "Down" => {
                                    let count = self.wallpaper_filtered_indices().len();
                                    if count > 0 {
                                        self.wallpaper_panel.selected =
                                            (self.wallpaper_panel.selected + 5).min(count - 1);
                                        self.wallpaper_panel.sync_scroll_to_selection();
                                    }
                                    None
                                }
                                "ArrowLeft" | "Left" => {
                                    self.wallpaper_panel.selected =
                                        self.wallpaper_panel.selected.saturating_sub(1);
                                    self.wallpaper_panel.sync_scroll_to_selection();
                                    None
                                }
                                "ArrowRight" | "Right" => {
                                    let count = self.wallpaper_filtered_indices().len();
                                    if count > 0 {
                                        self.wallpaper_panel.selected =
                                            (self.wallpaper_panel.selected + 1).min(count - 1);
                                        self.wallpaper_panel.sync_scroll_to_selection();
                                    }
                                    None
                                }
                                "Enter" | "Return" | "KP_Enter" => self
                                    .wallpaper_filtered_indices()
                                    .get(self.wallpaper_panel.selected)
                                    .and_then(|&idx| self.wallpaper_panel.items.get(idx))
                                    .map(|item| WallpaperPanelAction::Select(item.path.clone())),
                                _ => self.wallpaper_panel.handle_input(event.clone()),
                            }
                        } else {
                            self.wallpaper_panel.handle_input(event.clone())
                        };
                        if let Some(action) = action {
                            match action {
                                WallpaperPanelAction::Select(path) => {
                                    if self.wallpaper_dirs.contains(&path) {
                                        self.wallpaper_subdir = Some(PathBuf::from(&path));
                                        self.wallpaper_panel.query.clear();
                                        self.wallpaper_panel.preedit.clear();
                                        self.wallpaper_panel.selected = 0;
                                        self.wallpaper_panel.scroll_offset = 0;
                                        self.wallpaper_panel.items.clear();
                                        self.populate_wallpapers_if_needed();
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    self.apply_selected_wallpaper(&path);
                                }
                                WallpaperPanelAction::Shuffle => {
                                    let filtered = self.wallpaper_filtered_indices();
                                    let candidates: Vec<String> = if self.wallpaper_favorites_only {
                                        filtered
                                            .iter()
                                            .filter_map(|&idx| self.wallpaper_panel.items.get(idx))
                                            .filter(|item| {
                                                !self.wallpaper_dirs.contains(&item.path)
                                            })
                                            .map(|item| item.path.clone())
                                            .collect()
                                    } else {
                                        self.wallpaper_panel
                                            .items
                                            .iter()
                                            .filter(|item| {
                                                !self.wallpaper_dirs.contains(&item.path)
                                            })
                                            .map(|item| item.path.clone())
                                            .collect()
                                    };
                                    if !candidates.is_empty() {
                                        let seed = SystemTime::now()
                                            .duration_since(UNIX_EPOCH)
                                            .map_or(0.5_f32, |d| {
                                                (d.subsec_nanos() % 10_000) as f32 / 10_000.0
                                            });
                                        let cur = self.wallpaper_path.as_deref().unwrap_or("");
                                        let scope = self.wallpaper_target_monitor.clone();
                                        let category = if self.wallpaper_favorites_only {
                                            "favorites"
                                        } else {
                                            "all"
                                        };
                                        let path = self.wallpaper_shuffle_state.pick(
                                            &scope,
                                            category,
                                            &candidates,
                                            cur,
                                            seed,
                                        );
                                        if !path.is_empty() {
                                            self.apply_selected_wallpaper(&path);
                                            if let Some(pos) = filtered.iter().position(|&idx| {
                                                self.wallpaper_panel
                                                    .items
                                                    .get(idx)
                                                    .is_some_and(|item| item.path == path)
                                            }) {
                                                self.wallpaper_panel.selected = pos;
                                                self.wallpaper_panel.sync_scroll_to_selection();
                                            }
                                        }
                                    }
                                }
                                WallpaperPanelAction::CycleFillMode(_) => {}
                                WallpaperPanelAction::Close => {
                                    self.panel_manager.close();
                                }
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if before
                            != (
                                self.wallpaper_panel.query.clone(),
                                self.wallpaper_panel.preedit.clone(),
                                self.wallpaper_panel.selected,
                                self.wallpaper_panel.scroll_offset,
                            )
                        {
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    Some(PanelId::Calendar) if parity => {
                        if let InputEvent::Scroll { dy, .. } = event {
                            let step = Self::scroll_step_px(dy, scroll_meta, 36.0);
                            self.calendar_agenda_scroll =
                                (self.calendar_agenda_scroll + step).clamp(0.0, 1200.0);
                            self.mark_panel_dirty();
                            return true;
                        }
                        if parity_press {
                            if let Some(ev_idx) = hit_index(hit_id, "event-link:") {
                                let month_events = self.calendar_month_event_indices();
                                if let Some(&(orig_idx, _, _)) = month_events.get(ev_idx) {
                                    if let Some((url, title)) =
                                        self.calendar.events.get(orig_idx).map(|ev| {
                                            let u = if !ev.url.trim().is_empty() {
                                                ev.url.trim().to_owned()
                                            } else {
                                                ev.web_url.trim().to_owned()
                                            };
                                            (u, ev.title.clone())
                                        })
                                    {
                                        if !url.is_empty() {
                                            self.enqueue_copy_text(url);
                                            self.push_transient_notification(
                                                0x4B5A_0114,
                                                "Kaze Calendar".to_owned(),
                                                "Event link copied".to_owned(),
                                                title,
                                                Duration::from_secs(3),
                                            );
                                            self.dirty = true;
                                            self.mark_panel_dirty();
                                            return true;
                                        }
                                    }
                                }
                                return false;
                            }
                        }
                        let action = match &event {
                            InputEvent::KeyPress { key, modifiers } => {
                                self.calendar.navigate_with_modifiers(key, modifiers.shift)
                            }
                            _ => match hit_id {
                                "today" => Some(CalendarAction::JumpToday),
                                "previous-month" => Some(CalendarAction::PreviousMonth),
                                "next-month" => Some(CalendarAction::NextMonth),
                                _ => hit_id.strip_prefix("day:").and_then(|rest| {
                                    if let Some((offset, day)) = rest.split_once(':') {
                                        let delta = offset.parse::<i32>().ok()?;
                                        let day = day.parse::<u8>().ok()?;
                                        self.shift_calendar(delta);
                                        Some(CalendarAction::SelectDay(day))
                                    } else {
                                        rest.parse().ok().map(CalendarAction::SelectDay)
                                    }
                                }),
                            },
                        };
                        if let Some(action) = action {
                            match action {
                                CalendarAction::PreviousMonth => self.shift_calendar(-1),
                                CalendarAction::NextMonth => self.shift_calendar(1),
                                CalendarAction::PreviousYear => self.shift_calendar(-12),
                                CalendarAction::NextYear => self.shift_calendar(12),
                                CalendarAction::JumpToday => {
                                    let (y, m, d) = current_local_ymd();
                                    self.calendar.jump_to_today(y, m, d);
                                }
                                CalendarAction::SelectDay(day) => self.calendar.selected_day = day,
                            }
                            self.calendar_agenda_scroll = 0.0;
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    Some(PanelId::Calendar) => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 360.0,
                            height: 380.0,
                        };
                        if self.calendar.handle_pointer(event.clone(), bounds) {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Notifications) => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 400.0,
                            height: 460.0,
                        };
                        let before_ids: Vec<u32> = self
                            .notifications
                            .items
                            .iter()
                            .map(|item| item.id)
                            .collect();
                        if self.notifications.handle_pointer(event.clone(), bounds) {
                            if self.notifications.items.is_empty() && !before_ids.is_empty() {
                                self.pending_notification_ops
                                    .push(NotificationSyncOp::ClearAll);
                            } else {
                                for id in before_ids {
                                    if !self.notifications.items.iter().any(|item| item.id == id) {
                                        self.pending_notification_ops
                                            .push(NotificationSyncOp::Dismiss(id));
                                    }
                                }
                            }
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Overview) => {
                        let workspaces = self.build_overview_workspaces();
                        let prev_selected = self.overview.selected;
                        let action = if parity_press {
                            if hit_id == "close" {
                                Some(OverviewAction::Close)
                            } else if hit_id == "overview-search/clear"
                                || hit_id == "overview-search:clear"
                            {
                                self.overview_capture.reset();
                                self.overview.selected = 0;
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            } else if let Some(wid) = hit_id.strip_prefix("overview-win-close:") {
                                self.pending_close_window = Some(wid.to_owned());
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            } else if let Some(wid) = hit_id.strip_prefix("overview-win:") {
                                Some(OverviewAction::FocusWindow(wid.to_owned()))
                            } else {
                                hit_id
                                    .strip_prefix("overview-ws:")
                                    .and_then(|s| s.parse::<i32>().ok())
                                    .map(OverviewAction::SelectWorkspace)
                            }
                        } else if let InputEvent::Press {
                            position,
                            button: 2 | 0x112,
                        } = event
                        {
                            if let Some(wid) = self.panel_hit(position).and_then(|hit| {
                                hit.id
                                    .strip_prefix("overview-win:")
                                    .or_else(|| hit.id.strip_prefix("overview-win-close:"))
                                    .map(str::to_owned)
                            }) {
                                self.pending_close_window = Some(wid);
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            None
                        } else if let InputEvent::KeyPress {
                            ref key, modifiers, ..
                        } = event
                        {
                            let digit = if (modifiers.control || modifiers.alt) && !modifiers.shift
                            {
                                let d = key.strip_prefix("KP_").unwrap_or(key.as_str());
                                (d.len() == 1 && matches!(d.as_bytes()[0], b'1'..=b'9'))
                                    .then(|| (d.as_bytes()[0] - b'1') as usize)
                            } else {
                                None
                            };
                            if let Some(idx) = digit {
                                let filtered = self.overview.filtered_workspaces(
                                    &workspaces,
                                    self.overview_capture.query(),
                                );
                                filtered
                                    .get(idx)
                                    .map(|ws| OverviewAction::SelectWorkspace(ws.id))
                            } else if modifiers.control
                                && !modifiers.alt
                                && matches!(key.as_str(), "w" | "W")
                            {
                                let filtered = self.overview.filtered_workspaces(
                                    &workspaces,
                                    self.overview_capture.query(),
                                );
                                if let Some(wi) = self.overview_capture.focused_window {
                                    if let Some(ws) = filtered.get(self.overview.selected) {
                                        if let Some(win) = ws.windows.get(wi) {
                                            self.pending_close_window = Some(win.id.clone());
                                            if ws.windows.len() <= 1 {
                                                self.overview_capture.focused_window = None;
                                            } else {
                                                self.overview_capture.focused_window =
                                                    Some(wi.min(ws.windows.len() - 2));
                                            }
                                            self.dirty = true;
                                            self.mark_panel_dirty();
                                            return true;
                                        }
                                    }
                                }
                                None
                            } else {
                                match self.overview_capture.handle_input(
                                    &mut self.overview,
                                    &event,
                                    &workspaces,
                                ) {
                                    OverviewCaptureOutcome::Filtered => {
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    OverviewCaptureOutcome::LaunchQuery(q) => {
                                        self.panel_manager.open(PanelId::Launcher);
                                        self.launcher.search(q);
                                        self.update_launcher_extras();
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    OverviewCaptureOutcome::Action(act) => Some(act),
                                    OverviewCaptureOutcome::Ignored => None,
                                }
                            }
                        } else {
                            match self.overview_capture.handle_input(
                                &mut self.overview,
                                &event,
                                &workspaces,
                            ) {
                                OverviewCaptureOutcome::Filtered => {
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                OverviewCaptureOutcome::LaunchQuery(q) => {
                                    self.panel_manager.open(PanelId::Launcher);
                                    self.launcher.search(q);
                                    self.update_launcher_extras();
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                OverviewCaptureOutcome::Action(act) => Some(act),
                                OverviewCaptureOutcome::Ignored => None,
                            }
                        };
                        if let Some(action) = action {
                            match action {
                                OverviewAction::SelectWorkspace(id) => {
                                    self.active_workspace = id;
                                    self.motion.notify_workspace(id);
                                    self.trigger_bar_workspace_peek();
                                    self.pending_workspace_switch = Some(id.to_string());
                                    self.panel_manager.close();
                                }
                                OverviewAction::FocusWindow(id) => {
                                    self.pending_focus_window = Some(id);
                                    self.panel_manager.close();
                                }
                                OverviewAction::Close => {
                                    self.panel_manager.close();
                                }
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.overview.selected != prev_selected {
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    Some(PanelId::Switcher) => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 560.0,
                            height: 180.0,
                        };
                        let is_grid = self.settings.config.shell.window_switcher.style
                            == kaze_config::config_types::WindowSwitcherStyle::Grid;
                        let grid_cols = self.switcher.windows.len().clamp(1, 5);
                        let prev_selected = self.switcher.selected;
                        let action = match &event {
                            InputEvent::KeyRelease { key, .. }
                                if matches!(
                                    key.as_str(),
                                    "Alt_L"
                                        | "Alt_R"
                                        | "Super_L"
                                        | "Super_R"
                                        | "Meta_L"
                                        | "Meta_R"
                                        | "Control_L"
                                        | "Control_R"
                                ) =>
                            {
                                if matches!(key.as_str(), "Control_L" | "Control_R")
                                    && self.switcher_suppress_ctrl_release
                                {
                                    self.switcher_suppress_ctrl_release = false;
                                    return true;
                                }
                                self.switcher
                                    .windows
                                    .get(self.switcher.selected)
                                    .map(|(id, _)| SwitcherAction::Focus(id.clone()))
                                    .or(Some(SwitcherAction::Close))
                            }
                            _ if parity_press => {
                                if hit_id == "cancel" {
                                    Some(SwitcherAction::Close)
                                } else if hit_id == "scope" {
                                    self.toggle_switcher_scope();
                                    return true;
                                } else if let Some(index) = hit_index(hit_id, "close:") {
                                    return self.close_switcher_window_at(index);
                                } else {
                                    hit_index(hit_id, "window:")
                                        .and_then(|index| self.switcher.windows.get(index))
                                        .map(|(id, _)| SwitcherAction::Focus(id.clone()))
                                }
                            }
                            InputEvent::Press {
                                position,
                                button: 2 | 0x112,
                            } if parity => {
                                if let Some(index) = self
                                    .panel_hit(*position)
                                    .and_then(|hit| hit_index(&hit.id, "window:"))
                                {
                                    return self.close_switcher_window_at(index);
                                }
                                None
                            }
                            InputEvent::KeyPress { key, modifiers } => {
                                let digit = if !modifiers.shift {
                                    let d = key.strip_prefix("KP_").unwrap_or(key.as_str());
                                    (d.len() == 1 && matches!(d.as_bytes()[0], b'1'..=b'9'))
                                        .then(|| (d.as_bytes()[0] - b'1') as usize)
                                } else {
                                    None
                                };
                                if let Some(idx) = digit {
                                    if let Some((id, _)) = self.switcher.windows.get(idx) {
                                        Some(SwitcherAction::Focus(id.clone()))
                                    } else {
                                        if modifiers.control {
                                            self.switcher_suppress_ctrl_release = true;
                                        }
                                        None
                                    }
                                } else if matches!(
                                    key.as_str(),
                                    "Delete" | "BackSpace" | "Backspace"
                                ) || (modifiers.control
                                    && !modifiers.alt
                                    && matches!(key.as_str(), "w" | "W"))
                                {
                                    if modifiers.control {
                                        self.switcher_suppress_ctrl_release = true;
                                    }
                                    return self.close_switcher_window_at(self.switcher.selected);
                                } else if !modifiers.control
                                    && !modifiers.alt
                                    && matches!(key.as_str(), "s" | "S")
                                {
                                    self.toggle_switcher_scope();
                                    return true;
                                } else if is_grid {
                                    self.switcher.handle_grid_input(
                                        &event,
                                        bounds,
                                        &mut self.switcher_grid_row,
                                        grid_cols,
                                    )
                                } else {
                                    self.switcher.handle_input(&event, bounds)
                                }
                            }
                            _ if is_grid => self.switcher.handle_grid_input(
                                &event,
                                bounds,
                                &mut self.switcher_grid_row,
                                grid_cols,
                            ),
                            _ => self.switcher.handle_input(&event, bounds),
                        };
                        if let Some(action) = action {
                            match action {
                                SwitcherAction::Focus(address) => {
                                    self.pending_focus_window = Some(address);
                                    self.panel_manager.close();
                                }
                                SwitcherAction::Close => {
                                    self.panel_manager.close();
                                }
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.switcher.selected != prev_selected {
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "settings" => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 720.0,
                            height: 520.0,
                        };
                        let prev_tab = self.settings.active_tab();
                        if parity {
                            if let Some((hit, position)) = pressed {
                                let changed = self.parity_settings_press(hit, position);
                                self.dirty |= changed;
                                return changed;
                            }
                            if parity_press {
                                return false;
                            }
                            if self.parity_settings_input(&event, scroll_meta) {
                                self.mark_panel_dirty();
                                return true;
                            }
                            return false;
                        }
                        if self
                            .settings
                            .handle_pointer(event.clone(), bounds)
                            .is_some()
                        {
                            self.persist_settings_patches();
                            self.dirty = true;
                            return true;
                        }
                        if self.settings.active_tab() != prev_tab {
                            self.settings_page = None;
                            self.settings_scroll = 0.0;
                        }
                        if self.settings.active_tab() != prev_tab
                            || matches!(
                                event,
                                InputEvent::Scroll { .. }
                                    | InputEvent::KeyPress { .. }
                                    | InputEvent::TextInput(_)
                            )
                        {
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "session" => {
                        let session = SessionParity::from_config(&self.settings.config);
                        let count = session.entries.len();
                        let cols = session.grid_columns.clamp(1, count.max(1));
                        match &event {
                            InputEvent::KeyPress { key, .. } if key == "Escape" => {
                                if self.session_countdown.is_some()
                                    || self.session_menu.confirming()
                                {
                                    self.session_countdown = None;
                                    self.session_pending_entry = None;
                                    self.session_menu.cancel_confirmation();
                                } else {
                                    self.session_keyboard_selected = false;
                                    self.panel_manager.close();
                                }
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            InputEvent::KeyPress { key, .. } if count > 0 => {
                                let normalized_key = match key.as_str() {
                                    "KP_1" => "1",
                                    "KP_2" => "2",
                                    "KP_3" => "3",
                                    "KP_4" => "4",
                                    "KP_5" => "5",
                                    "KP_6" => "6",
                                    "KP_7" => "7",
                                    "KP_8" => "8",
                                    "KP_9" => "9",
                                    other => other,
                                };
                                match normalized_key {
                                    "Home" => {
                                        self.session_selected_idx = 0;
                                        self.session_keyboard_selected = true;
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "End" => {
                                        self.session_selected_idx = count - 1;
                                        self.session_keyboard_selected = true;
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Right" | "ArrowRight" | "Tab" => {
                                        self.session_selected_idx =
                                            (self.session_selected_idx + 1) % count;
                                        self.session_keyboard_selected = true;
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Left" | "ArrowLeft" | "ISO_Left_Tab" => {
                                        self.session_selected_idx = self
                                            .session_selected_idx
                                            .checked_sub(1)
                                            .unwrap_or(count - 1);
                                        self.session_keyboard_selected = true;
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Down" | "ArrowDown" => {
                                        self.session_selected_idx =
                                            (self.session_selected_idx + cols) % count;
                                        self.session_keyboard_selected = true;
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Up" | "ArrowUp" => {
                                        self.session_selected_idx =
                                            (self.session_selected_idx + count - (cols % count))
                                                % count;
                                        self.session_keyboard_selected = true;
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Enter" | "Return" | "KP_Enter" => {
                                        let target_idx = self
                                            .session_countdown
                                            .map(|(i, _, _)| i)
                                            .unwrap_or(self.session_selected_idx.min(count - 1));
                                        return self.activate_session_entry_at(target_idx);
                                    }
                                    other => {
                                        if let Some(idx) = session.entries.iter().position(|e| {
                                            e.shortcut
                                                .as_deref()
                                                .is_some_and(|s| s.eq_ignore_ascii_case(other))
                                        }) {
                                            return self.activate_session_entry_at(idx);
                                        }
                                        let legacy_action = match other {
                                            "l" | "L" => Some("lock"),
                                            "e" | "E" => Some("logout"),
                                            "s" | "S" => Some("suspend"),
                                            "h" | "H" => Some("hibernate"),
                                            "r" | "R" => Some("reboot"),
                                            "p" | "P" => Some("shutdown"),
                                            _ => None,
                                        };
                                        if let Some(act) = legacy_action {
                                            if let Some(idx) =
                                                session.entries.iter().position(|e| {
                                                    e.action == act
                                                        || (act == "suspend"
                                                            && e.action == "lock_and_suspend")
                                                        || (act == "reboot"
                                                            && e.action == "reboot_uefi")
                                                })
                                            {
                                                return self.activate_session_entry_at(idx);
                                            }
                                            self.execute_session_entry(act, None);
                                            return true;
                                        }
                                    }
                                }
                            }
                            _ if parity_press && self.parity_session_action(hit_id) => {
                                return true;
                            }
                            _ => {}
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "polkit" => {
                        let bounds = Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 460.0,
                            height: 260.0,
                        };
                        if self.polkit_authenticating {
                            let is_cancel = (parity_press && hit_id == "cancel")
                                || matches!(&event, InputEvent::KeyPress { key, .. } if key == "Escape");
                            if is_cancel {
                                if let Some(cookie) = self.polkit_cookie.take() {
                                    self.pending_media_net
                                        .push(LiveMediaNetCommand::CancelPolkit { cookie });
                                }
                                self.polkit_authenticating = false;
                                self.polkit.set_password("");
                                self.panel_manager.close();
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            return false;
                        }
                        if let InputEvent::KeyPress {
                            ref key, modifiers, ..
                        } = event
                        {
                            if modifiers.control
                                && !modifiers.alt
                                && matches!(key.as_str(), "u" | "U")
                            {
                                self.polkit.set_password("");
                                self.polkit.error_message.clear();
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            if matches!(key.as_str(), "Tab" | "ISO_Left_Tab")
                                && !modifiers.control
                                && !modifiers.alt
                                && self.polkit.identities.len() > 1
                            {
                                let len = self.polkit.identities.len();
                                let cur = self
                                    .polkit
                                    .selected_identity()
                                    .and_then(|s| {
                                        self.polkit.identities.iter().position(|id| id == s)
                                    })
                                    .unwrap_or(0);
                                let next = if modifiers.shift || key == "ISO_Left_Tab" {
                                    (cur + len - 1) % len
                                } else {
                                    (cur + 1) % len
                                };
                                self.polkit.select_identity(next);
                                self.polkit.error_message.clear();
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                        }
                        if (matches!(&event, InputEvent::TextInput(_))
                            || matches!(
                                &event,
                                InputEvent::KeyPress { key, .. }
                                    if matches!(key.as_str(), "Backspace" | "BackSpace")
                            ))
                            && !self.polkit.error_message.is_empty()
                        {
                            self.polkit.error_message.clear();
                        }
                        let prev_selected = self.polkit.selected_identity().map(str::to_owned);
                        let action = if parity_press {
                            match hit_id {
                                "identity" => {
                                    if self.polkit.identities.len() > 1 {
                                        let cur = self
                                            .polkit
                                            .selected_identity()
                                            .and_then(|s| {
                                                self.polkit.identities.iter().position(|id| id == s)
                                            })
                                            .unwrap_or(0);
                                        self.polkit.select_identity(
                                            (cur + 1) % self.polkit.identities.len(),
                                        );
                                        self.polkit.error_message.clear();
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                    }
                                    None
                                }
                                "authenticate" => self.polkit.authenticate(),
                                "cancel" => Some(self.polkit.cancel()),
                                _ => None,
                            }
                        } else {
                            self.polkit.handle_input(&event, bounds)
                        };
                        if let Some(action) = action {
                            match action {
                                PolkitAction::Authenticate { identity, password } => {
                                    let idx = self
                                        .polkit
                                        .identities
                                        .iter()
                                        .position(|item| item == &identity)
                                        .unwrap_or(0);
                                    let uid = self
                                        .polkit_uids
                                        .get(idx)
                                        .copied()
                                        .or_else(|| {
                                            identity
                                                .strip_prefix("uid:")
                                                .and_then(|s| s.parse::<u32>().ok())
                                                .filter(|uid| self.polkit_uids.contains(uid))
                                        })
                                        .or_else(|| self.polkit_uids.first().copied())
                                        .unwrap_or(0);
                                    if let Some(cookie) = self.polkit_cookie.clone() {
                                        self.polkit_authenticating = true;
                                        self.polkit.error_message.clear();
                                        self.pending_media_net.push(
                                            LiveMediaNetCommand::RespondPolkit {
                                                cookie,
                                                uid,
                                                password,
                                            },
                                        );
                                        if !self.live_mode {
                                            self.polkit_cookie = None;
                                            self.polkit_authenticating = false;
                                            self.panel_manager.close();
                                        }
                                    } else {
                                        self.panel_manager.close();
                                    }
                                }
                                PolkitAction::Cancel => {
                                    if let Some(cookie) = self.polkit_cookie.take() {
                                        self.pending_media_net
                                            .push(LiveMediaNetCommand::CancelPolkit { cookie });
                                    }
                                    self.polkit_authenticating = false;
                                    self.polkit.set_password("");
                                    self.panel_manager.close();
                                }
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.polkit.selected_identity() != prev_selected.as_deref()
                            || matches!(
                                event,
                                InputEvent::TextInput(_)
                                    | InputEvent::KeyPress { .. }
                                    | InputEvent::Press { .. }
                            )
                        {
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "theme-hub" => {
                        let now_ms = self.motion_elapsed_ms();
                        if parity_press {
                            match hit_id {
                                "close" => {
                                    self.panel_manager.close();
                                }
                                "filter/clear" | "search/clear" => {
                                    self.theme_hub_input.set_value("");
                                    self.theme_hub_input.set_preedit("");
                                    self.theme_hub_scroll = 0.0;
                                    self.theme_hub_selected =
                                        (self.theme_hub_filtered_count() > 0).then_some(0);
                                }
                                "hub-tab:styles" => {
                                    self.theme_hub_tab = extras::ThemeHubTab::Styles;
                                    self.theme_hub_scroll = 0.0;
                                    self.theme_hub_selected =
                                        (self.theme_hub_filtered_count() > 0).then_some(0);
                                }
                                "hub-tab:palettes" => {
                                    self.theme_hub_tab = extras::ThemeHubTab::Palettes;
                                    self.theme_hub_scroll = 0.0;
                                    if self.theme_hub_palettes.is_empty() {
                                        self.populate_theme_hub();
                                    }
                                    self.theme_hub_selected =
                                        (self.theme_hub_filtered_count() > 0).then_some(0);
                                }
                                "hub-mode" => {
                                    let _ = self.handle_action("theme-mode-toggle");
                                    self.populate_theme_hub();
                                }
                                "hub-wall" => {
                                    self.populate_wallpapers_if_needed();
                                    self.panel_manager.open(PanelId::Custom("wallpaper".into()));
                                }
                                "hub-settings" => {
                                    self.panel_manager.open(PanelId::Custom("settings".into()));
                                }
                                other => {
                                    if let Some(style_id) = other.strip_prefix("hub-style:") {
                                        let _ = self.apply_theme_hub_style(style_id);
                                    } else if let Some(pal_id) = other.strip_prefix("hub-palette:")
                                    {
                                        let _ = self.apply_theme_hub_palette(pal_id);
                                    }
                                }
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        match &event {
                            InputEvent::Scroll { dy, .. } => {
                                let delta = Self::scroll_step_px(*dy, scroll_meta, 64.0);
                                let max = self.theme_hub_max_scroll();
                                self.theme_hub_scroll =
                                    (self.theme_hub_scroll + delta).clamp(0.0, max);
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            InputEvent::KeyPress { key, modifiers } => match key.as_str() {
                                "Escape" => {
                                    if !self.theme_hub_input.value().is_empty() {
                                        self.theme_hub_input.set_value("");
                                        self.theme_hub_input.set_preedit("");
                                        self.theme_hub_scroll = 0.0;
                                        self.theme_hub_selected =
                                            (self.theme_hub_filtered_count() > 0).then_some(0);
                                    } else {
                                        self.panel_manager.close();
                                    }
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                "Tab" | "ISO_Left_Tab" => {
                                    self.theme_hub_tab = match self.theme_hub_tab {
                                        extras::ThemeHubTab::Styles => {
                                            extras::ThemeHubTab::Palettes
                                        }
                                        extras::ThemeHubTab::Palettes => {
                                            extras::ThemeHubTab::Styles
                                        }
                                    };
                                    if self.theme_hub_tab == extras::ThemeHubTab::Palettes
                                        && self.theme_hub_palettes.is_empty()
                                    {
                                        self.populate_theme_hub();
                                    }
                                    self.theme_hub_scroll = 0.0;
                                    self.theme_hub_selected =
                                        (self.theme_hub_filtered_count() > 0).then_some(0);
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                "d" | "D" if modifiers.control && !modifiers.alt => {
                                    let _ = self.handle_action("theme-mode-toggle");
                                    self.populate_theme_hub();
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                "u" | "U" if modifiers.control && !modifiers.alt => {
                                    self.theme_hub_input.set_value("");
                                    self.theme_hub_input.set_preedit("");
                                    self.theme_hub_scroll = 0.0;
                                    self.theme_hub_selected =
                                        (self.theme_hub_filtered_count() > 0).then_some(0);
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                "Left" | "ArrowLeft" | "Right" | "ArrowRight" | "Up"
                                | "ArrowUp" | "Down" | "ArrowDown"
                                    if !modifiers.control && !modifiers.alt =>
                                {
                                    let count = self.theme_hub_filtered_count();
                                    if count > 0 {
                                        let cur =
                                            self.theme_hub_selected.unwrap_or(0).min(count - 1);
                                        let next = match key.as_str() {
                                            "Left" | "ArrowLeft" => cur.saturating_sub(1),
                                            "Right" | "ArrowRight" => (cur + 1).min(count - 1),
                                            "Up" | "ArrowUp" => cur.saturating_sub(2),
                                            _ => (cur + 2).min(count - 1),
                                        };
                                        self.theme_hub_selected = Some(next);
                                        self.theme_hub_sync_scroll_to_selection();
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                    }
                                    return true;
                                }
                                "Page_Up" | "PageUp" | "Page_Down" | "PageDown" => {
                                    let step = if matches!(key.as_str(), "Page_Up" | "PageUp") {
                                        -240.0
                                    } else {
                                        240.0
                                    };
                                    let max = self.theme_hub_max_scroll();
                                    self.theme_hub_scroll =
                                        (self.theme_hub_scroll + step).clamp(0.0, max);
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                "Enter" | "Return" | "KP_Enter" => {
                                    let pos = self.theme_hub_selected.unwrap_or(0);
                                    let query = self.theme_hub_input.value().to_owned();
                                    match self.theme_hub_tab {
                                        extras::ThemeHubTab::Styles => {
                                            let presets = self.theme_hub_presets();
                                            let filtered =
                                                extras::theme_hub_filtered_preset_indices(
                                                    &presets, &query,
                                                );
                                            if let Some(&orig) = filtered.get(pos) {
                                                let id = THEME_HUB_PRESETS[orig].0.to_owned();
                                                let _ = self.apply_theme_hub_style(&id);
                                                self.dirty = true;
                                                self.mark_panel_dirty();
                                            }
                                        }
                                        extras::ThemeHubTab::Palettes => {
                                            let palettes = self.theme_hub_palettes_view("");
                                            let filtered =
                                                extras::theme_hub_filtered_palette_indices(
                                                    &palettes, &query,
                                                );
                                            if let Some(&orig) = filtered.get(pos) {
                                                if let Some((pal_id, _, _, _)) =
                                                    self.theme_hub_palettes.get(orig)
                                                {
                                                    let pal_id = pal_id.clone();
                                                    let _ = self.apply_theme_hub_palette(&pal_id);
                                                    self.dirty = true;
                                                    self.mark_panel_dirty();
                                                }
                                            }
                                        }
                                    }
                                    return true;
                                }
                                _ => {
                                    self.theme_hub_input.focus(true, now_ms);
                                    if let Some(changed) =
                                        drive_text_input(&mut self.theme_hub_input, &event, now_ms)
                                    {
                                        if changed {
                                            self.theme_hub_scroll = 0.0;
                                            self.theme_hub_selected =
                                                (self.theme_hub_filtered_count() > 0).then_some(0);
                                        }
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                }
                            },
                            InputEvent::TextInput(_) => {
                                self.theme_hub_input.focus(true, now_ms);
                                if let Some(changed) =
                                    drive_text_input(&mut self.theme_hub_input, &event, now_ms)
                                {
                                    if changed {
                                        self.theme_hub_scroll = 0.0;
                                        self.theme_hub_selected =
                                            (self.theme_hub_filtered_count() > 0).then_some(0);
                                    }
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                            }
                            _ => {}
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "keybinds" => {
                        let now_ms = self.motion_elapsed_ms();
                        if parity_press {
                            if hit_id == "close" {
                                self.panel_manager.close();
                                self.dirty = true;
                                return true;
                            }
                            if hit_id == "filter/clear" {
                                self.keybinds_input.set_value("");
                                self.keybinds_input.set_preedit("");
                                self.keybinds_scroll = 0.0;
                                self.keybinds_status.clear();
                                self.sync_keybinds_selection();
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            if hit_id == "kb-group:all" {
                                self.keybinds_group = None;
                                self.keybinds_scroll = 0.0;
                                self.keybinds_status.clear();
                                self.keybinds_selected =
                                    self.keybinds_filtered_indices().first().copied();
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            if let Some(group_name) = hit_id.strip_prefix("kb-group:") {
                                if self.keybinds_group.as_deref() == Some(group_name) {
                                    self.keybinds_group = None;
                                } else {
                                    self.keybinds_group = Some(group_name.to_owned());
                                }
                                self.keybinds_scroll = 0.0;
                                self.keybinds_status.clear();
                                self.keybinds_selected =
                                    self.keybinds_filtered_indices().first().copied();
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            if let Some(idx_str) = hit_id.strip_prefix("kb-item:") {
                                if let Ok(orig_idx) = idx_str.parse::<usize>() {
                                    self.copy_keybind_chord(orig_idx);
                                    return true;
                                }
                            }
                        }
                        match &event {
                            InputEvent::Scroll { dy, .. } => {
                                let delta = Self::scroll_step_px(*dy, scroll_meta, 56.0);
                                let max = self.keybinds_max_scroll();
                                self.keybinds_scroll =
                                    (self.keybinds_scroll + delta).clamp(0.0, max);
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            InputEvent::TextInput(TextEvent::Preedit(text)) => {
                                self.keybinds_input.set_preedit(text);
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            InputEvent::TextInput(
                                TextEvent::Commit(text) | TextEvent::Paste(text),
                            ) => {
                                self.keybinds_input.set_preedit("");
                                let res = self.keybinds_input.handle_key(
                                    TextKey::Text(text),
                                    TextModifiers::default(),
                                    now_ms,
                                );
                                if res.changed || res.handled {
                                    self.keybinds_scroll = 0.0;
                                    self.keybinds_status.clear();
                                    self.sync_keybinds_selection();
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                            }
                            InputEvent::KeyPress { key, modifiers } => {
                                let mods = TextModifiers {
                                    shift: modifiers.shift,
                                    ctrl: modifiers.control,
                                    alt: modifiers.alt,
                                    logo: modifiers.super_key,
                                };
                                match key.as_str() {
                                    "Escape" => {
                                        if !self.keybinds_input.value().is_empty() {
                                            self.keybinds_input.set_value("");
                                            self.keybinds_input.set_preedit("");
                                            self.keybinds_scroll = 0.0;
                                            self.keybinds_status.clear();
                                            self.sync_keybinds_selection();
                                        } else if self.keybinds_group.is_some() {
                                            self.keybinds_group = None;
                                            self.keybinds_scroll = 0.0;
                                            self.keybinds_status.clear();
                                            self.sync_keybinds_selection();
                                        } else {
                                            self.panel_manager.close();
                                        }
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Tab" | "ISO_Left_Tab" => {
                                        let groups: Vec<String> = {
                                            let items = self.keybinds_as_items();
                                            extras::keybinds_groups(&items)
                                                .into_iter()
                                                .map(str::to_owned)
                                                .collect()
                                        };
                                        if !groups.is_empty() {
                                            let total = groups.len() + 1;
                                            let cur = match self.keybinds_group.as_deref() {
                                                None => 0,
                                                Some(g) => groups
                                                    .iter()
                                                    .position(|cand| cand == g)
                                                    .map_or(0, |idx| idx + 1),
                                            };
                                            let backward = key == "ISO_Left_Tab" || modifiers.shift;
                                            let next = if backward {
                                                (cur + total - 1) % total
                                            } else {
                                                (cur + 1) % total
                                            };
                                            self.keybinds_group = if next == 0 {
                                                None
                                            } else {
                                                groups.get(next - 1).cloned()
                                            };
                                            self.keybinds_scroll = 0.0;
                                            self.keybinds_status.clear();
                                            self.keybinds_selected =
                                                self.keybinds_filtered_indices().first().copied();
                                            self.dirty = true;
                                            self.mark_panel_dirty();
                                        }
                                        return true;
                                    }
                                    "Return" | "Enter" | "KP_Enter" => {
                                        let target = self
                                            .keybinds_selected
                                            .filter(|idx| {
                                                self.keybinds_filtered_indices().contains(idx)
                                            })
                                            .or_else(|| {
                                                self.keybinds_filtered_indices().first().copied()
                                            });
                                        if let Some(orig_idx) = target {
                                            self.copy_keybind_chord(orig_idx);
                                        }
                                        return true;
                                    }
                                    "c" | "C" if modifiers.control && !modifiers.shift => {
                                        if self.keybinds_input.selection().is_some() {
                                            let res = self.keybinds_input.handle_key(
                                                TextKey::Copy,
                                                mods,
                                                now_ms,
                                            );
                                            if let Some(clip) = res.clipboard {
                                                self.enqueue_copy_text(clip);
                                            }
                                            self.dirty = true;
                                            self.mark_panel_dirty();
                                        } else {
                                            let target = self
                                                .keybinds_selected
                                                .filter(|idx| {
                                                    self.keybinds_filtered_indices().contains(idx)
                                                })
                                                .or_else(|| {
                                                    self.keybinds_filtered_indices()
                                                        .first()
                                                        .copied()
                                                });
                                            if let Some(orig_idx) = target {
                                                self.copy_keybind_chord(orig_idx);
                                            }
                                        }
                                        return true;
                                    }
                                    "BackSpace" | "Backspace" => {
                                        let _ = self.keybinds_input.handle_key(
                                            TextKey::Backspace,
                                            mods,
                                            now_ms,
                                        );
                                        self.keybinds_scroll = 0.0;
                                        self.keybinds_status.clear();
                                        self.sync_keybinds_selection();
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Delete" => {
                                        let _ = self.keybinds_input.handle_key(
                                            TextKey::Delete,
                                            mods,
                                            now_ms,
                                        );
                                        self.keybinds_scroll = 0.0;
                                        self.keybinds_status.clear();
                                        self.sync_keybinds_selection();
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Left" | "ArrowLeft" | "Right" | "ArrowRight" | "Home"
                                    | "End" => {
                                        let tkey = match key.as_str() {
                                            "Left" | "ArrowLeft" => TextKey::Left,
                                            "Right" | "ArrowRight" => TextKey::Right,
                                            "Home" => TextKey::Home,
                                            _ => TextKey::End,
                                        };
                                        let _ = self.keybinds_input.handle_key(tkey, mods, now_ms);
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Up" | "ArrowUp" | "Down" | "ArrowDown" => {
                                        let filtered = self.keybinds_filtered_indices();
                                        if !filtered.is_empty() {
                                            let down = matches!(key.as_str(), "Down" | "ArrowDown");
                                            let next_pos =
                                                match self.keybinds_selected.and_then(|sel| {
                                                    filtered.iter().position(|&idx| idx == sel)
                                                }) {
                                                    Some(pos) if down => {
                                                        (pos + 1).min(filtered.len() - 1)
                                                    }
                                                    Some(pos) => pos.saturating_sub(1),
                                                    None => 0,
                                                };
                                            self.keybinds_selected = Some(filtered[next_pos]);
                                            self.keybinds_status.clear();
                                            self.dirty = true;
                                            self.mark_panel_dirty();
                                        }
                                        return true;
                                    }
                                    "Page_Up" | "Page_Down" => {
                                        let step = if key == "Page_Up" { -240.0 } else { 240.0 };
                                        let max = self.keybinds_max_scroll();
                                        self.keybinds_scroll =
                                            (self.keybinds_scroll + step).clamp(0.0, max);
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "a" | "A" if modifiers.control => {
                                        let _ = self.keybinds_input.handle_key(
                                            TextKey::SelectAll,
                                            mods,
                                            now_ms,
                                        );
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "u" | "U" if modifiers.control => {
                                        self.keybinds_input.set_value("");
                                        self.keybinds_scroll = 0.0;
                                        self.keybinds_status.clear();
                                        self.sync_keybinds_selection();
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    _ => {}
                                }
                            }
                            _ => {}
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "vm" => {
                        let now_ms = self.motion_elapsed_ms();
                        if parity_press {
                            match hit_id {
                                "close" => {
                                    self.panel_manager.close();
                                    self.dirty = true;
                                    return true;
                                }
                                "vm-tab:instances" => {
                                    self.vm_hub_tab = extras::VmHubTab::Instances;
                                    self.vm_hub_scroll = 0.0;
                                    self.vm_hub_armed_delete = None;
                                    self.reset_vm_hub_snapshots();
                                    self.populate_vm_hub();
                                }
                                "vm-tab:create" => {
                                    self.vm_hub_tab = extras::VmHubTab::Create;
                                    self.vm_hub_scroll = 0.0;
                                    self.vm_hub_armed_delete = None;
                                    self.reset_vm_hub_snapshots();
                                    self.vm_hub_status.clear();
                                }
                                "vm-snaps-close" => {
                                    self.reset_vm_hub_snapshots();
                                    self.vm_hub_status.clear();
                                    let max = self.vm_hub_max_scroll();
                                    self.vm_hub_scroll = self.vm_hub_scroll.clamp(0.0, max);
                                }
                                "vm-refresh" => {
                                    self.vm_hub_armed_delete = None;
                                    self.vm_hub_status = "Refreshed".to_owned();
                                    self.populate_vm_hub();
                                }
                                "vm-doctor" => {
                                    if crate::live_features::spawn_detached_kaze_vm(&[
                                        "doctor-window",
                                    ])
                                    .is_ok()
                                    {
                                        self.panel_manager.close();
                                    } else {
                                        self.vm_hub_status = "kaze-vm CLI not found".to_owned();
                                    }
                                }
                                "filter/clear" => {
                                    self.vm_hub_name_input.set_value("");
                                    self.vm_hub_name_input.set_preedit("");
                                    self.vm_hub_status.clear();
                                }
                                other => {
                                    if let Some(pid) = other.strip_prefix("vm-preset:") {
                                        if let Some(preset) = extras::VmSizePreset::parse(pid) {
                                            self.vm_hub_preset = preset;
                                            self.vm_hub_status.clear();
                                        }
                                    } else if let Some(vm_name) = other.strip_prefix("vm-ssh:") {
                                        if is_valid_vm_name(vm_name) {
                                            let _ =
                                                crate::live_features::spawn_detached_kaze_vm(&[
                                                    "ssh-window",
                                                    vm_name,
                                                ]);
                                            self.panel_manager.close();
                                        }
                                    } else if let Some(vm_name) = other.strip_prefix("vm-snaps:") {
                                        let is_stopped = self
                                            .vm_hub_items
                                            .iter()
                                            .find(|v| v.name == vm_name)
                                            .is_some_and(|v| v.state != "running");
                                        if is_valid_vm_name(vm_name) && is_stopped {
                                            self.vm_hub_armed_delete = None;
                                            if self.vm_hub_snaps_vm.as_deref() == Some(vm_name) {
                                                self.reset_vm_hub_snapshots();
                                                self.vm_hub_status.clear();
                                            } else {
                                                self.spawn_vm_snapshots_load(vm_name.to_owned());
                                            }
                                            let max = self.vm_hub_max_scroll();
                                            self.vm_hub_scroll = self.vm_hub_scroll.clamp(0.0, max);
                                        }
                                    } else if let Some(vm_name) =
                                        other.strip_prefix("vm-snap-save:")
                                    {
                                        let is_stopped = self
                                            .vm_hub_items
                                            .iter()
                                            .find(|v| v.name == vm_name)
                                            .is_some_and(|v| v.state != "running");
                                        if is_valid_vm_name(vm_name)
                                            && is_stopped
                                            && !self.vm_hub_snaps_loading
                                        {
                                            let epoch_secs = std::time::SystemTime::now()
                                                .duration_since(std::time::UNIX_EPOCH)
                                                .map(|d| d.as_secs())
                                                .unwrap_or(0);
                                            let base = format!("snap-{epoch_secs}");
                                            let mut tag = base.clone();
                                            let mut suffix = 2u32;
                                            while self.vm_hub_snaps.iter().any(|s| s.tag == tag) {
                                                tag = format!("{base}-{suffix}");
                                                suffix = suffix.saturating_add(1);
                                            }
                                            self.spawn_vm_snapshot_op(
                                                "save",
                                                vm_name.to_owned(),
                                                tag,
                                            );
                                        }
                                    } else if let Some(rest) =
                                        other.strip_prefix("vm-snap-restore:")
                                    {
                                        if let Some((vm_name, tag)) = rest.split_once(':') {
                                            let is_stopped = self
                                                .vm_hub_items
                                                .iter()
                                                .find(|v| v.name == vm_name)
                                                .is_some_and(|v| v.state != "running");
                                            if is_valid_vm_name(vm_name)
                                                && is_stopped
                                                && is_valid_snapshot_name(tag)
                                                && !self.vm_hub_snaps_loading
                                            {
                                                self.spawn_vm_snapshot_op(
                                                    "restore",
                                                    vm_name.to_owned(),
                                                    tag.to_owned(),
                                                );
                                            }
                                        }
                                    } else if let Some(rest) = other.strip_prefix("vm-snap-rm:") {
                                        if let Some((vm_name, tag)) = rest.split_once(':') {
                                            let is_stopped = self
                                                .vm_hub_items
                                                .iter()
                                                .find(|v| v.name == vm_name)
                                                .is_some_and(|v| v.state != "running");
                                            if is_valid_vm_name(vm_name)
                                                && is_stopped
                                                && is_valid_snapshot_name(tag)
                                                && !self.vm_hub_snaps_loading
                                            {
                                                if self.vm_hub_armed_snap_delete.as_deref()
                                                    == Some(tag)
                                                {
                                                    self.spawn_vm_snapshot_op(
                                                        "rm",
                                                        vm_name.to_owned(),
                                                        tag.to_owned(),
                                                    );
                                                } else {
                                                    self.vm_hub_armed_snap_delete =
                                                        Some(tag.to_owned());
                                                    self.vm_hub_status = format!(
                                                        "Click Confirm? to delete snapshot {tag}"
                                                    );
                                                }
                                            }
                                        }
                                    } else if let Some(vm_name) = other.strip_prefix("vm-start:") {
                                        if is_valid_vm_name(vm_name) {
                                            self.vm_hub_armed_delete = None;
                                            if self.vm_hub_snaps_vm.as_deref() == Some(vm_name) {
                                                self.reset_vm_hub_snapshots();
                                            }
                                            let _ =
                                                crate::live_features::spawn_detached_kaze_vm(&[
                                                    "start", vm_name, "--notify",
                                                ]);
                                            self.vm_hub_status = format!("Starting {vm_name}...");
                                        }
                                    } else if let Some(vm_name) = other.strip_prefix("vm-stop:") {
                                        if is_valid_vm_name(vm_name) {
                                            self.vm_hub_armed_delete = None;
                                            if self.vm_hub_snaps_vm.as_deref() == Some(vm_name) {
                                                self.reset_vm_hub_snapshots();
                                            }
                                            let _ =
                                                crate::live_features::spawn_detached_kaze_vm(&[
                                                    "stop", vm_name, "--notify",
                                                ]);
                                            self.vm_hub_status = format!("Stopping {vm_name}...");
                                        }
                                    } else if let Some(vm_name) = other.strip_prefix("vm-rm:") {
                                        if is_valid_vm_name(vm_name) {
                                            if self.vm_hub_armed_delete.as_deref() == Some(vm_name)
                                            {
                                                self.vm_hub_armed_delete = None;
                                                if self.vm_hub_snaps_vm.as_deref() == Some(vm_name)
                                                {
                                                    self.reset_vm_hub_snapshots();
                                                }
                                                let _ =
                                                    crate::live_features::spawn_detached_kaze_vm(
                                                        &["rm", "--force", vm_name, "--notify"],
                                                    );
                                                self.vm_hub_status =
                                                    format!("Removing {vm_name}...");
                                            } else {
                                                self.vm_hub_armed_delete = Some(vm_name.to_owned());
                                                self.vm_hub_status =
                                                    format!("Click Confirm? to delete {vm_name}");
                                            }
                                        }
                                    } else if let Some(distro) = other.strip_prefix("vm-sandbox:") {
                                        if is_supported_vm_distro(distro) {
                                            let cpus_s = self.vm_hub_preset.cpus().to_string();
                                            let mem_s = self.vm_hub_preset.mem_mb().to_string();
                                            let disk_s = self.vm_hub_preset.disk();
                                            if crate::live_features::spawn_detached_kaze_vm(&[
                                                "sandbox-window",
                                                distro,
                                                "--cpus",
                                                &cpus_s,
                                                "--mem",
                                                &mem_s,
                                                "--disk",
                                                disk_s,
                                            ])
                                            .is_ok()
                                            {
                                                self.panel_manager.close();
                                            } else {
                                                self.vm_hub_status =
                                                    "kaze-vm CLI not found".to_owned();
                                            }
                                        }
                                    } else if let Some(distro) = other.strip_prefix("vm-launch:") {
                                        if is_supported_vm_distro(distro) {
                                            let raw_name = self.vm_hub_name_input.value().trim();
                                            let target = if raw_name.is_empty() {
                                                "auto"
                                            } else if is_valid_vm_name(raw_name) {
                                                raw_name
                                            } else {
                                                self.vm_hub_status = "Name must use lowercase letters, digits, hyphens (start with a-z0-9)".to_owned();
                                                self.dirty = true;
                                                self.mark_panel_dirty();
                                                return true;
                                            };
                                            let cpus_s = self.vm_hub_preset.cpus().to_string();
                                            let mem_s = self.vm_hub_preset.mem_mb().to_string();
                                            let disk_s = self.vm_hub_preset.disk();
                                            if crate::live_features::spawn_detached_kaze_vm(&[
                                                "up-window",
                                                target,
                                                "--distro",
                                                distro,
                                                "--cpus",
                                                &cpus_s,
                                                "--mem",
                                                &mem_s,
                                                "--disk",
                                                disk_s,
                                            ])
                                            .is_ok()
                                            {
                                                self.panel_manager.close();
                                            } else {
                                                self.vm_hub_status =
                                                    "kaze-vm CLI not found".to_owned();
                                            }
                                        }
                                    } else if let Some(distro) = other.strip_prefix("vm-bg:") {
                                        if is_supported_vm_distro(distro) {
                                            let raw_name = self.vm_hub_name_input.value().trim();
                                            let target_owned = if raw_name.is_empty() {
                                                let mut cand = distro.to_owned();
                                                let mut idx = 1usize;
                                                while self
                                                    .vm_hub_items
                                                    .iter()
                                                    .any(|v| v.name == cand)
                                                {
                                                    idx += 1;
                                                    cand = format!("{distro}-{idx}");
                                                }
                                                cand
                                            } else if is_valid_vm_name(raw_name) {
                                                raw_name.to_owned()
                                            } else {
                                                self.vm_hub_status = "Name must use lowercase letters, digits, hyphens (start with a-z0-9)".to_owned();
                                                self.dirty = true;
                                                self.mark_panel_dirty();
                                                return true;
                                            };
                                            let cpus_s = self.vm_hub_preset.cpus().to_string();
                                            let mem_s = self.vm_hub_preset.mem_mb().to_string();
                                            let disk_s = self.vm_hub_preset.disk();
                                            if crate::live_features::spawn_detached_kaze_vm(&[
                                                "up",
                                                &target_owned,
                                                "--distro",
                                                distro,
                                                "--cpus",
                                                &cpus_s,
                                                "--mem",
                                                &mem_s,
                                                "--disk",
                                                disk_s,
                                                "--notify",
                                            ])
                                            .is_ok()
                                            {
                                                self.vm_hub_tab = extras::VmHubTab::Instances;
                                                self.vm_hub_scroll = 0.0;
                                                self.vm_hub_name_input.set_value("");
                                                self.vm_hub_name_input.set_preedit("");
                                                self.vm_hub_status =
                                                    format!("Provisioning {target_owned}...");
                                            } else {
                                                self.vm_hub_status =
                                                    "kaze-vm CLI not found".to_owned();
                                            }
                                        }
                                    }
                                }
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        match &event {
                            InputEvent::Scroll { dy, .. } => {
                                let delta = Self::scroll_step_px(*dy, scroll_meta, 56.0);
                                let max = self.vm_hub_max_scroll();
                                self.vm_hub_scroll = (self.vm_hub_scroll + delta).clamp(0.0, max);
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            InputEvent::TextInput(TextEvent::Preedit(text))
                                if self.vm_hub_tab == extras::VmHubTab::Create =>
                            {
                                self.vm_hub_name_input.set_preedit(text);
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            InputEvent::TextInput(
                                TextEvent::Commit(text) | TextEvent::Paste(text),
                            ) if self.vm_hub_tab == extras::VmHubTab::Create => {
                                self.vm_hub_name_input.set_preedit("");
                                let res = self.vm_hub_name_input.handle_key(
                                    TextKey::Text(text),
                                    TextModifiers::default(),
                                    now_ms,
                                );
                                if res.changed || res.handled {
                                    self.vm_hub_status.clear();
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                            }
                            InputEvent::KeyPress { key, modifiers } => {
                                let mods = TextModifiers {
                                    shift: modifiers.shift,
                                    ctrl: modifiers.control,
                                    alt: modifiers.alt,
                                    logo: modifiers.super_key,
                                };
                                match key.as_str() {
                                    "Escape" => {
                                        if self.vm_hub_armed_snap_delete.is_some() {
                                            self.vm_hub_armed_snap_delete = None;
                                            self.vm_hub_status.clear();
                                        } else if self.vm_hub_snaps_vm.is_some() {
                                            self.reset_vm_hub_snapshots();
                                            self.vm_hub_status.clear();
                                            let max = self.vm_hub_max_scroll();
                                            self.vm_hub_scroll = self.vm_hub_scroll.clamp(0.0, max);
                                        } else if self.vm_hub_tab == extras::VmHubTab::Create
                                            && !self.vm_hub_name_input.value().is_empty()
                                        {
                                            self.vm_hub_name_input.set_value("");
                                            self.vm_hub_name_input.set_preedit("");
                                            self.vm_hub_status.clear();
                                        } else {
                                            self.panel_manager.close();
                                        }
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Tab" | "ISO_Left_Tab" => {
                                        self.vm_hub_tab = match self.vm_hub_tab {
                                            extras::VmHubTab::Instances => extras::VmHubTab::Create,
                                            extras::VmHubTab::Create => {
                                                self.populate_vm_hub();
                                                extras::VmHubTab::Instances
                                            }
                                        };
                                        self.vm_hub_scroll = 0.0;
                                        self.vm_hub_armed_delete = None;
                                        self.reset_vm_hub_snapshots();
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "BackSpace" | "Backspace"
                                        if self.vm_hub_tab == extras::VmHubTab::Create =>
                                    {
                                        let _ = self.vm_hub_name_input.handle_key(
                                            TextKey::Backspace,
                                            mods,
                                            now_ms,
                                        );
                                        self.vm_hub_status.clear();
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Delete" if self.vm_hub_tab == extras::VmHubTab::Create => {
                                        let _ = self.vm_hub_name_input.handle_key(
                                            TextKey::Delete,
                                            mods,
                                            now_ms,
                                        );
                                        self.vm_hub_status.clear();
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Left" | "ArrowLeft" | "Right" | "ArrowRight" | "Home"
                                    | "End"
                                        if self.vm_hub_tab == extras::VmHubTab::Create =>
                                    {
                                        let tkey = match key.as_str() {
                                            "Left" | "ArrowLeft" => TextKey::Left,
                                            "Right" | "ArrowRight" => TextKey::Right,
                                            "Home" => TextKey::Home,
                                            _ => TextKey::End,
                                        };
                                        let _ =
                                            self.vm_hub_name_input.handle_key(tkey, mods, now_ms);
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "Up" | "ArrowUp" | "Down" | "ArrowDown" | "Page_Up"
                                    | "Page_Down" => {
                                        let step = match key.as_str() {
                                            "Up" | "ArrowUp" => -56.0,
                                            "Down" | "ArrowDown" => 56.0,
                                            "Page_Up" => -240.0,
                                            _ => 240.0,
                                        };
                                        let max = self.vm_hub_max_scroll();
                                        self.vm_hub_scroll =
                                            (self.vm_hub_scroll + step).clamp(0.0, max);
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "a" | "A"
                                        if modifiers.control
                                            && self.vm_hub_tab == extras::VmHubTab::Create =>
                                    {
                                        let _ = self.vm_hub_name_input.handle_key(
                                            TextKey::SelectAll,
                                            mods,
                                            now_ms,
                                        );
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    "u" | "U"
                                        if modifiers.control
                                            && self.vm_hub_tab == extras::VmHubTab::Create =>
                                    {
                                        self.vm_hub_name_input.set_value("");
                                        self.vm_hub_status.clear();
                                        self.dirty = true;
                                        self.mark_panel_dirty();
                                        return true;
                                    }
                                    _ => {}
                                }
                            }
                            _ => {}
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "avatar-picker" => {
                        if let Some((hit, _)) = pressed.as_ref() {
                            match hit.id.as_str() {
                                "cancel" => {
                                    self.avatar_file_dialog = None;
                                    self.panel_manager.open(PanelId::ControlCenter);
                                    self.dirty = true;
                                    return true;
                                }
                                "parent" => {
                                    if let Some(ref mut dlg) = self.avatar_file_dialog {
                                        let next_dir = Path::new(&dlg.directory)
                                            .parent()
                                            .map(|p| p.to_string_lossy().into_owned())
                                            .unwrap_or_else(|| "/".to_owned());
                                        dlg.directory = next_dir.clone();
                                        dlg.entries.clear();
                                        if let Ok(read) = fs::read_dir(&next_dir) {
                                            for ent in read.flatten() {
                                                let p = ent.path();
                                                if p.is_dir() {
                                                    if let Some(n) =
                                                        p.file_name().and_then(|s| s.to_str())
                                                    {
                                                        dlg.entries.push(format!("{n}/"));
                                                    }
                                                } else if p
                                                    .extension()
                                                    .and_then(|e| e.to_str())
                                                    .is_some_and(|e| {
                                                        matches!(
                                                            e.to_ascii_lowercase().as_str(),
                                                            "png"
                                                                | "jpg"
                                                                | "jpeg"
                                                                | "webp"
                                                                | "avif"
                                                        )
                                                    })
                                                {
                                                    if let Some(n) =
                                                        p.file_name().and_then(|s| s.to_str())
                                                    {
                                                        dlg.entries.push(n.to_owned());
                                                    }
                                                }
                                            }
                                        }
                                        dlg.entries.sort();
                                        self.avatar_dialog_selected = None;
                                        self.avatar_dialog_scroll = 0.0;
                                        self.dirty = true;
                                    }
                                    return true;
                                }
                                "apply" => {
                                    if let Some(sel_idx) = self.avatar_dialog_selected {
                                        if let Some(dlg) = self.avatar_file_dialog.as_ref() {
                                            if let Some(entry) = dlg.entries.get(sel_idx) {
                                                if !entry.ends_with('/') {
                                                    let chosen = Path::new(&dlg.directory)
                                                        .join(entry)
                                                        .to_string_lossy()
                                                        .into_owned();
                                                    self.settings.config.shell.avatar_path =
                                                        chosen.clone();
                                                    self.pending_settings_patches.push(
                                                        SettingsPatch {
                                                            path: "shell.avatar_path".to_owned(),
                                                            value: serde_json::Value::String(
                                                                chosen,
                                                            ),
                                                        },
                                                    );
                                                    self.persist_settings_patches();
                                                    self.avatar_file_dialog = None;
                                                    self.panel_manager.open(PanelId::ControlCenter);
                                                    self.dirty = true;
                                                }
                                            }
                                        }
                                    }
                                    return true;
                                }
                                id if id.starts_with("file:") => {
                                    if let Some(idx) = id
                                        .strip_prefix("file:")
                                        .and_then(|s| s.parse::<usize>().ok())
                                    {
                                        let enter_dir = self
                                            .avatar_file_dialog
                                            .as_ref()
                                            .and_then(|d| d.entries.get(idx))
                                            .filter(|e| e.ends_with('/'))
                                            .map(|e| e.trim_end_matches('/').to_owned());
                                        if let Some(sub) = enter_dir {
                                            if let Some(ref mut dlg) = self.avatar_file_dialog {
                                                let next_dir = Path::new(&dlg.directory)
                                                    .join(sub)
                                                    .to_string_lossy()
                                                    .into_owned();
                                                dlg.directory = next_dir.clone();
                                                dlg.entries.clear();
                                                if let Ok(read) = fs::read_dir(&next_dir) {
                                                    for ent in read.flatten() {
                                                        let p = ent.path();
                                                        if p.is_dir() {
                                                            if let Some(n) = p
                                                                .file_name()
                                                                .and_then(|s| s.to_str())
                                                            {
                                                                dlg.entries.push(format!("{n}/"));
                                                            }
                                                        } else if p
                                                            .extension()
                                                            .and_then(|e| e.to_str())
                                                            .is_some_and(|e| {
                                                                matches!(
                                                                    e.to_ascii_lowercase().as_str(),
                                                                    "png"
                                                                        | "jpg"
                                                                        | "jpeg"
                                                                        | "webp"
                                                                        | "avif"
                                                                )
                                                            })
                                                        {
                                                            if let Some(n) = p
                                                                .file_name()
                                                                .and_then(|s| s.to_str())
                                                            {
                                                                dlg.entries.push(n.to_owned());
                                                            }
                                                        }
                                                    }
                                                }
                                                dlg.entries.sort();
                                                self.avatar_dialog_selected = None;
                                                self.avatar_dialog_scroll = 0.0;
                                            }
                                        } else {
                                            self.avatar_dialog_selected = Some(idx);
                                        }
                                        self.dirty = true;
                                    }
                                    return true;
                                }
                                _ => {}
                            }
                        }
                        if let InputEvent::Scroll { dy, .. } = event {
                            self.avatar_dialog_scroll =
                                (self.avatar_dialog_scroll + dy * 40.0).max(0.0);
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "setup-wizard" => {
                        if let InputEvent::Scroll { dy, .. } = event {
                            if self.setup_file_dialog_open {
                                let max = (self.setup_file_dialog_entries.len() as f32 * 34.0
                                    - 300.0)
                                    .max(0.0);
                                self.setup_file_dialog_scroll =
                                    (self.setup_file_dialog_scroll + dy * 40.0).clamp(0.0, max);
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                        }
                        if let Some((hit, _)) = pressed {
                            match hit.id.as_str() {
                                "close" | "cancel" => {
                                    self.setup_file_dialog_open = false;
                                    self.panel_manager.close();
                                }
                                "browse" => {
                                    let dir = if !self
                                        .settings
                                        .config
                                        .wallpaper
                                        .directory
                                        .trim()
                                        .is_empty()
                                    {
                                        PathBuf::from(&self.settings.config.wallpaper.directory)
                                    } else {
                                        std::env::var_os("HOME")
                                            .map(PathBuf::from)
                                            .map(|h| {
                                                let wp = h.join("Pictures/Wallpapers");
                                                if wp.is_dir() {
                                                    wp
                                                } else {
                                                    h
                                                }
                                            })
                                            .unwrap_or_else(|| PathBuf::from("/"))
                                    };
                                    self.populate_setup_file_dialog(&dir);
                                    self.setup_file_dialog_open = true;
                                }
                                "file-dialog:cancel" => {
                                    self.setup_file_dialog_open = false;
                                }
                                "file-dialog:scrim" => {}
                                "file-dialog:apply" => {
                                    if let Some(sel) = self.setup_file_dialog_selected {
                                        if let Some(entry) =
                                            self.setup_file_dialog_entries.get(sel).cloned()
                                        {
                                            if !entry.ends_with('/') {
                                                let chosen = Path::new(&self.setup_file_dialog_dir)
                                                    .join(entry)
                                                    .to_string_lossy()
                                                    .into_owned();
                                                self.apply_selected_wallpaper(&chosen);
                                                self.setup_file_dialog_open = false;
                                            }
                                        }
                                    }
                                }
                                id if id.starts_with("file:") => {
                                    if let Some(idx) = id
                                        .strip_prefix("file:")
                                        .and_then(|s| s.parse::<usize>().ok())
                                    {
                                        if let Some(entry) =
                                            self.setup_file_dialog_entries.get(idx).cloned()
                                        {
                                            if entry == "../" {
                                                let parent = Path::new(&self.setup_file_dialog_dir)
                                                    .parent()
                                                    .map(Path::to_path_buf)
                                                    .unwrap_or_else(|| PathBuf::from("/"));
                                                self.populate_setup_file_dialog(&parent);
                                            } else if entry.ends_with('/') {
                                                let sub = Path::new(&self.setup_file_dialog_dir)
                                                    .join(entry.trim_end_matches('/'));
                                                self.populate_setup_file_dialog(&sub);
                                            } else {
                                                self.setup_file_dialog_selected = Some(idx);
                                            }
                                        }
                                    }
                                }
                                id if id.starts_with("palette:") => {
                                    let pal = id.trim_start_matches("palette:").to_owned();
                                    self.setup_palette = pal.clone();
                                    self.wizard_wallpaper_colors = false;
                                    self.settings.config.theme.builtin_palette = pal.clone();
                                    self.settings.config.theme.source =
                                        kaze_config::config_types::PaletteSource::Builtin;
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "theme.builtin".to_owned(),
                                        value: serde_json::Value::String(pal),
                                    });
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "theme.source".to_owned(),
                                        value: serde_json::Value::String("builtin".to_owned()),
                                    });
                                    self.style = theme_style_from_config(&self.settings.config);
                                }
                                "mode:dark" | "mode:light" | "mode:auto" => {
                                    let mode = hit.id.trim_start_matches("mode:");
                                    self.settings.config.theme.mode = match mode {
                                        "light" => kaze_config::config_types::ThemeMode::Light,
                                        "auto" => kaze_config::config_types::ThemeMode::Auto,
                                        _ => kaze_config::config_types::ThemeMode::Dark,
                                    };
                                    self.style = theme_style_from_config(&self.settings.config);
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "theme.mode".to_owned(),
                                        value: serde_json::Value::String(mode.to_owned()),
                                    });
                                }
                                "wallpaper-colors" => {
                                    self.wizard_wallpaper_colors = !self.wizard_wallpaper_colors;
                                    let src = if self.wizard_wallpaper_colors {
                                        self.settings.config.theme.source =
                                            kaze_config::config_types::PaletteSource::Wallpaper;
                                        "wallpaper"
                                    } else {
                                        self.settings.config.theme.source =
                                            kaze_config::config_types::PaletteSource::Builtin;
                                        "builtin"
                                    };
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "theme.source".to_owned(),
                                        value: serde_json::Value::String(src.to_owned()),
                                    });
                                }
                                "apply" => {
                                    while !self.setup_wizard.completed() {
                                        self.setup_wizard.next();
                                    }
                                    self.setup_file_dialog_open = false;
                                    self.pending_mark_setup_complete = true;
                                    mark_setup_complete();
                                    self.panel_manager.close();
                                }
                                _ => return false,
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "color-picker" => {
                        if let InputEvent::KeyPress {
                            ref key, modifiers, ..
                        } = event
                        {
                            if modifiers.control && !modifiers.alt {
                                if matches!(key.as_str(), "c" | "C")
                                    && self.color_picker_state.focused_field.is_none()
                                {
                                    let hex = self.color_picker_state.formatted_color();
                                    self.enqueue_copy_text(hex.clone());
                                    if !self.clipboard_paused {
                                        self.push_clipboard_text_entry(hex.clone());
                                    }
                                    self.push_transient_notification(
                                        0x4B5A_0115,
                                        "Color Picker".to_owned(),
                                        "Color copied".to_owned(),
                                        hex,
                                        Duration::from_secs(3),
                                    );
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                if matches!(key.as_str(), "e" | "E") {
                                    self.pending_eyedropper_capture = true;
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                            }
                        }
                        let palette = kaze_ui::Palette::from_theme_style(&self.style);
                        self.color_picker_state.now_ms = self.motion_elapsed_ms();
                        if let Some(outcome) =
                            self.color_picker_state.handle_input(&event, &palette)
                        {
                            match outcome {
                                parity_session::ColorPickerOutcome::Cancel => {
                                    self.panel_manager.close();
                                }
                                parity_session::ColorPickerOutcome::Apply(_color) => {
                                    let hex = self.color_picker_state.formatted_color();
                                    self.enqueue_copy_text(hex.clone());
                                    if !self.clipboard_paused {
                                        self.push_clipboard_text_entry(hex.clone());
                                    }
                                    self.push_transient_notification(
                                        0x4B5A_0115,
                                        "Color Picker".to_owned(),
                                        "Color copied".to_owned(),
                                        hex,
                                        Duration::from_secs(3),
                                    );
                                    self.panel_manager.close();
                                }
                                parity_session::ColorPickerOutcome::Eyedropper => {
                                    self.pending_eyedropper_capture = true;
                                }
                                parity_session::ColorPickerOutcome::Changed(_) => {}
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if matches!(event, InputEvent::Press { .. } | InputEvent::Release { .. })
                            || (matches!(
                                event,
                                InputEvent::Move(_)
                                    | InputEvent::KeyPress { .. }
                                    | InputEvent::TextInput(_)
                            ) && self.color_picker_state.focused_field.is_some())
                        {
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "eyedropper" => {
                        let focused = self.focused_output.clone();
                        if self.handle_eyedropper_input(focused.as_deref(), &event) {
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "region-capture" => {
                        let focused = self.focused_output.clone();
                        if self.handle_region_capture_input(focused.as_deref(), &event) {
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "annotate" => {
                        if self.handle_annotation_input(&event) {
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "plugin-layer" => {
                        if matches!(event, InputEvent::KeyPress { ref key, .. } if key == "Escape")
                            || matches!(event, InputEvent::Press { .. })
                        {
                            self.plugin_layer_tree = None;
                            self.panel_manager.close();
                            self.dirty = true;
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "confirm" => {
                        if let Some((dialog, action_cmd)) = self.confirm_dialog.as_mut() {
                            if let Some(decision) = dialog.handle_input(&event, 460, 240) {
                                let cmd = action_cmd.clone();
                                self.confirm_dialog = None;
                                self.panel_manager.close();
                                if decision == ConfirmAction::Confirm && !cmd.is_empty() {
                                    let _ = self.handle_action(&cmd);
                                }
                                self.dirty = true;
                                return true;
                            }
                            if matches!(
                                event,
                                InputEvent::Press { .. } | InputEvent::Release { .. }
                            ) {
                                self.dirty = true;
                                return true;
                            }
                        }
                    }
                    _ => {}
                }
                if matches!(self.panel_manager.active(), Some(PanelId::Launcher)) {
                    if self.launcher_drag_source.is_some() {
                        match &event {
                            InputEvent::Move(pos) => {
                                if let Some(idx) = self
                                    .panel_hit(*pos)
                                    .and_then(|hit| hit_index(&hit.id, "pinned-drop:"))
                                {
                                    if self.launcher_reorder_target != Some(idx) {
                                        self.launcher_reorder_target = Some(idx);
                                        self.mark_panel_dirty();
                                    }
                                }
                                return true;
                            }
                            InputEvent::Release {
                                position,
                                button: 1 | 0x110,
                            } => {
                                let src = self.launcher_drag_source.take();
                                let drop_idx = self
                                    .panel_hit(*position)
                                    .and_then(|hit| hit_index(&hit.id, "pinned-drop:"))
                                    .or_else(|| self.launcher_reorder_target.take());
                                self.launcher_reorder_target = None;
                                if let (Some(src_idx), Some(dst_idx)) = (src, drop_idx) {
                                    self.reorder_launcher_pinned(src_idx, dst_idx);
                                } else {
                                    self.mark_panel_dirty();
                                }
                                return true;
                            }
                            InputEvent::Leave => {
                                self.launcher_drag_source = None;
                                self.launcher_reorder_target = None;
                                self.mark_panel_dirty();
                                return true;
                            }
                            InputEvent::KeyPress { key, .. } if key == "Escape" => {
                                self.launcher_drag_source = None;
                                self.launcher_reorder_target = None;
                                self.mark_panel_dirty();
                                return true;
                            }
                            _ => {}
                        }
                    }
                    let bounds = Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 560.0,
                        height: 480.0,
                    };
                    if matches!(&event, InputEvent::KeyPress { key, .. } if key == "Escape")
                        && self.launcher_context_menu_index.take().is_some()
                    {
                        self.mark_panel_dirty();
                        return true;
                    }
                    if let InputEvent::KeyPress { key, modifiers } = &event {
                        if key == "Tab" && modifiers.control {
                            let step = if modifiers.shift { 2 } else { 1 };
                            self.launcher_section = (self.launcher_section + step) % 3;
                            self.launcher_context_menu_index = None;
                            if self.launcher_section != 1 {
                                self.launcher.set_category(None);
                            }
                            self.update_launcher_extras();
                            self.mark_panel_dirty();
                            return true;
                        }
                        if matches!(key.as_str(), "Return" | "Enter" | "KP_Enter")
                            && modifiers.shift
                            && !self.launcher.results().is_empty()
                        {
                            self.launcher_context_menu_index = Some(self.launcher.selected());
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    let prev_query = self.launcher.query().to_owned();
                    let prev_selected = self.launcher.selected();
                    let action = if let Some((hit, _)) = released_right.as_ref() {
                        if let Some(idx) = hit_index(&hit.id, "result:") {
                            if idx < self.launcher.results().len() {
                                self.launcher_context_menu_index =
                                    if self.launcher_context_menu_index == Some(idx) {
                                        None
                                    } else {
                                        Some(idx)
                                    };
                                self.mark_panel_dirty();
                                return true;
                            }
                        }
                        None
                    } else if let InputEvent::Press {
                        position,
                        button: 3 | 0x111,
                    } = event
                    {
                        if let Some(hit) = self.panel_hit(position) {
                            if let Some(idx) = hit_index(&hit.id, "result:") {
                                if idx < self.launcher.results().len() {
                                    self.launcher_context_menu_index =
                                        if self.launcher_context_menu_index == Some(idx) {
                                            None
                                        } else {
                                            Some(idx)
                                        };
                                    self.mark_panel_dirty();
                                    return true;
                                }
                            }
                        }
                        None
                    } else if parity_press {
                        self.parity_launcher_action(hit_id)
                    } else if parity {
                        if matches!(event, InputEvent::Move(_))
                            && self.settings.config.shell.launcher.ignore_mouse
                        {
                            return false;
                        }
                        if let InputEvent::Scroll { dy, .. } = event {
                            let step = Self::scroll_step_px(dy, scroll_meta, 48.0);
                            let cats = self.launcher_categories();
                            let max_body = self.panel_max_body_size(
                                self.last_panel_monitor.0,
                                self.last_panel_monitor.1,
                            );
                            let metrics = parity_bridge::launcher_metrics_for_sized(
                                &self.settings.config,
                                &cats,
                                self.launcher_section,
                                self.launcher.results().len(),
                                Some(max_body),
                            );
                            if self.launcher.scroll_pixels(
                                step,
                                metrics.list_viewport.height,
                                metrics.content_extent,
                            ) {
                                self.mark_panel_dirty();
                                return true;
                            }
                            return false;
                        }
                        self.launcher.handle_input(&event)
                    } else {
                        self.launcher
                            .handle_pointer(event.clone(), bounds)
                            .or_else(|| self.launcher.handle_input(&event))
                    };
                    if !matches!(self.panel_manager.active(), Some(PanelId::Launcher)) {
                        self.dirty = true;
                        return true;
                    }
                    let query_changed = self.launcher.query() != prev_query;
                    if query_changed {
                        self.update_launcher_extras();
                    }
                    if let Some(action) = action {
                        match action {
                            LauncherAction::Close => {
                                if self.dmenu_active {
                                    self.dmenu_finished = Some(None);
                                }
                                self.panel_manager.close();
                            }
                            LauncherAction::CopySelected(id) => {
                                let payload = if let Some(exact) = id.strip_prefix("copy:") {
                                    Some(exact.to_owned())
                                } else if let Some(clip_raw) = id.strip_prefix("clip:") {
                                    clip_raw
                                        .parse::<usize>()
                                        .ok()
                                        .and_then(|idx| self.clipboard.entries.get(idx))
                                        .map(|e| e.text.clone())
                                } else if let Some(proj_path) = id.strip_prefix("proj:") {
                                    Some(proj_path.to_owned())
                                } else if let Some(alias) = id.strip_prefix("ssh:") {
                                    crate::live_features::is_valid_ssh_alias(alias)
                                        .then(|| format!("ssh {alias}"))
                                } else if let Some(entry) = self
                                    .desktop_entries
                                    .iter()
                                    .find(|e| e.path == Path::new(&id))
                                {
                                    Some(if !entry.exec.is_empty() {
                                        entry.exec.clone()
                                    } else {
                                        entry.name.clone()
                                    })
                                } else {
                                    self.launcher
                                        .results()
                                        .iter()
                                        .find(|item| item.id == id)
                                        .map(|result| {
                                            if let Some(glyph) = result.id.strip_prefix("emoji-") {
                                                glyph.to_owned()
                                            } else if !result.badge.is_empty()
                                                && result.provider_id == "emoji"
                                            {
                                                result.badge.clone()
                                            } else {
                                                result
                                                    .title
                                                    .strip_prefix("= ")
                                                    .unwrap_or(&result.title)
                                                    .to_owned()
                                            }
                                        })
                                };
                                if let Some(text) = payload {
                                    self.enqueue_copy_text(text.clone());
                                    if !self.clipboard_paused
                                        && self
                                            .clipboard
                                            .entries
                                            .first()
                                            .is_none_or(|top| top.text != text)
                                    {
                                        self.push_clipboard_text_entry(text.clone());
                                    }
                                }
                                if self.dmenu_active && self.dmenu_finished.is_none() {
                                    self.dmenu_finished = Some(None);
                                }
                                self.panel_manager.close();
                            }
                            LauncherAction::ActivateSecondary(id) => {
                                if let Some(entry) = self
                                    .desktop_entries
                                    .iter()
                                    .find(|e| e.path == Path::new(&id))
                                {
                                    if let Some(act) = entry.actions.first() {
                                        if self.live_mode && !cfg!(test) {
                                            let _ = spawn_desktop_entry(entry, &act.exec);
                                        }
                                        if self.dmenu_active && self.dmenu_finished.is_none() {
                                            self.dmenu_finished = Some(None);
                                        }
                                        self.panel_manager.close();
                                    } else {
                                        self.launcher_context_menu_index =
                                            Some(self.launcher.selected());
                                        self.mark_panel_dirty();
                                    }
                                } else if let Some(proj_path) = id.strip_prefix("proj:") {
                                    if self.live_mode && !cfg!(test) {
                                        if let Some(term) = crate::live_features::resolve_kaze_bin(
                                            "kaze-footclient",
                                        ) {
                                            let _ = crate::live_features::spawn_detached_program(
                                                &term,
                                                &["-D", proj_path],
                                            );
                                        } else {
                                            let _ = crate::live_features::spawn_detached_program(
                                                Path::new("foot"),
                                                &["-D", proj_path],
                                            );
                                        }
                                    }
                                    if self.dmenu_active && self.dmenu_finished.is_none() {
                                        self.dmenu_finished = Some(None);
                                    }
                                    self.panel_manager.close();
                                } else if id.starts_with("vm:") {
                                    if self.dmenu_active && self.dmenu_finished.is_none() {
                                        self.dmenu_finished = Some(None);
                                    }
                                    self.open_or_toggle_panel(false, "vm", Some("instances"), None);
                                } else {
                                    self.launcher_context_menu_index =
                                        Some(self.launcher.selected());
                                    self.mark_panel_dirty();
                                }
                            }
                            LauncherAction::Activate(id) => {
                                if self.dmenu_active {
                                    self.dmenu_finished = Some(Some(id));
                                    self.panel_manager.close();
                                } else if id == "settings" {
                                    self.panel_manager.open(PanelId::Custom("settings".into()));
                                } else if id == "lock" {
                                    self.locked = true;
                                    self.lockscreen.reset_for_lock();
                                    self.panel_manager.close();
                                } else if let Some(win_id) = id.strip_prefix("window:") {
                                    self.pending_focus_window = Some(win_id.to_owned());
                                    self.panel_manager.close();
                                } else if let Some(wp_path) = id.strip_prefix("wallpaper:") {
                                    self.wallpaper_path = Some(wp_path.to_owned());
                                    self.wallpaper_panel.set_active(wp_path);
                                    self.panel_manager.close();
                                } else if let Some(cmd) = id.strip_prefix("cmd:") {
                                    let _ = crate::live_features::spawn_detached_shell_command(cmd);
                                    self.panel_manager.close();
                                } else if let Some(panel_name) = id.strip_prefix("panel:") {
                                    self.open_or_toggle_panel(false, panel_name, None, None);
                                } else if let Some(session_act) = id.strip_prefix("session:") {
                                    let _ = self.handle_action(&format!("session {session_act}"));
                                    self.panel_manager.close();
                                } else if let Some(exact) = id.strip_prefix("copy:") {
                                    self.enqueue_copy_text(exact.to_owned());
                                    self.push_transient_notification(
                                        0x4B5A_0111,
                                        "kaze-shell".to_owned(),
                                        "Copied".to_owned(),
                                        exact.to_owned(),
                                        Duration::from_secs(3),
                                    );
                                    self.panel_manager.close();
                                } else if let Some(proj_path) = id.strip_prefix("proj:") {
                                    if let Some(bin) =
                                        crate::live_features::resolve_kaze_bin("kaze-project")
                                    {
                                        let _ = crate::live_features::spawn_detached_program(
                                            &bin,
                                            &[proj_path],
                                        );
                                    }
                                    self.panel_manager.close();
                                } else if let Some(clip_raw) = id.strip_prefix("clip:") {
                                    if let Ok(idx) = clip_raw.parse::<usize>() {
                                        if let Some(entry) = self.clipboard.entries.get(idx) {
                                            if self.live_mode {
                                                spawn_detached_wl_copy_text(entry.text.clone());
                                            }
                                        }
                                        self.pending_clipboard_ops
                                            .push(PendingClipboardOp::CopyIndex(idx));
                                    }
                                    self.panel_manager.close();
                                } else if let Some(theme_act) = id.strip_prefix("theme:") {
                                    if let Some(mode) = theme_act.strip_prefix("mode:") {
                                        let _ = self.handle_action(&format!("theme-mode {mode}"));
                                    } else if let Some(pal_name) =
                                        theme_act.strip_prefix("builtin:")
                                    {
                                        self.settings.config.theme.builtin_palette =
                                            pal_name.to_owned();
                                        self.settings.config.theme.source =
                                            kaze_config::config_types::PaletteSource::Builtin;
                                        self.settings.set(
                                            "theme.builtin",
                                            serde_json::Value::String(pal_name.to_owned()),
                                        );
                                        self.settings.set(
                                            "theme.source",
                                            serde_json::Value::String("builtin".to_owned()),
                                        );
                                        self.persist_settings_patches();
                                        let (style, generated, dark) =
                                            LiveFeatures::resolve_theme_style_with_wallpaper(
                                                &self.settings.config,
                                                self.wallpaper_path.as_deref(),
                                            );
                                        self.style = style;
                                        self.dark_mode = dark;
                                        self.trigger_theme_templates(generated, dark);
                                    }
                                    self.panel_manager.close();
                                } else if let Some(alias) = id.strip_prefix("ssh:") {
                                    if crate::live_features::is_valid_ssh_alias(alias) {
                                        if let Some(term) = crate::live_features::resolve_kaze_bin(
                                            "kaze-footclient",
                                        ) {
                                            let _ = crate::live_features::spawn_detached_program(
                                                &term,
                                                &["-N", "-e", "ssh", "--", alias],
                                            );
                                        } else {
                                            let _ = crate::live_features::spawn_detached_program(
                                                Path::new("foot"),
                                                &["-e", "ssh", "--", alias],
                                            );
                                        }
                                    }
                                    self.panel_manager.close();
                                } else if let Some(kill_spec) = id.strip_prefix("kill:") {
                                    if let Some((pid_s, start_s)) = kill_spec.split_once(':') {
                                        if let (Ok(pid), Ok(start)) =
                                            (pid_s.parse::<u32>(), start_s.parse::<u64>())
                                        {
                                            match crate::live_features::verify_and_kill_pid(
                                                pid, start,
                                            ) {
                                                Ok(()) => self.push_transient_notification(
                                                    0x4B5A_0112,
                                                    "kaze-shell".to_owned(),
                                                    "Process terminated".to_owned(),
                                                    format!("Sent SIGTERM to PID {pid}"),
                                                    Duration::from_secs(3),
                                                ),
                                                Err(err) => self.push_transient_notification(
                                                    0x4B5A_0112,
                                                    "kaze-shell".to_owned(),
                                                    "Terminate refused".to_owned(),
                                                    err,
                                                    Duration::from_secs(4),
                                                ),
                                            }
                                        }
                                    }
                                    self.panel_manager.close();
                                } else if let Some(unit) = id.strip_prefix("svc:restart:") {
                                    if crate::live_features::is_valid_systemd_unit(unit) {
                                        let _ = crate::live_features::spawn_detached_program(
                                            Path::new("systemctl"),
                                            &["--user", "restart", "--", unit],
                                        );
                                        self.push_transient_notification(
                                            0x4B5A_0113,
                                            "kaze-shell".to_owned(),
                                            "User service".to_owned(),
                                            format!("Restarting {unit}"),
                                            Duration::from_secs(3),
                                        );
                                    }
                                    self.panel_manager.close();
                                } else if let Some(vm_act) = id.strip_prefix("vm:") {
                                    if vm_act == "hub" {
                                        self.open_or_toggle_panel(
                                            false,
                                            "vm",
                                            Some("instances"),
                                            None,
                                        );
                                    } else if let Some(vm_name) = vm_act.strip_prefix("ssh:") {
                                        if is_valid_vm_name(vm_name) {
                                            let _ =
                                                crate::live_features::spawn_detached_kaze_vm(&[
                                                    "ssh-window",
                                                    vm_name,
                                                ]);
                                        }
                                        self.panel_manager.close();
                                    } else if let Some(vm_name) = vm_act.strip_prefix("start:") {
                                        if is_valid_vm_name(vm_name) {
                                            let _ =
                                                crate::live_features::spawn_detached_kaze_vm(&[
                                                    "start", vm_name, "--notify",
                                                ]);
                                        }
                                        self.panel_manager.close();
                                    } else if let Some(vm_name) = vm_act.strip_prefix("stop:") {
                                        if is_valid_vm_name(vm_name) {
                                            let _ =
                                                crate::live_features::spawn_detached_kaze_vm(&[
                                                    "stop", vm_name, "--notify",
                                                ]);
                                        }
                                        self.panel_manager.close();
                                    } else if let Some(distro) = vm_act.strip_prefix("new:") {
                                        if is_supported_vm_distro(distro) {
                                            let _ =
                                                crate::live_features::spawn_detached_kaze_vm(&[
                                                    "up-window",
                                                    "auto",
                                                    "--distro",
                                                    distro,
                                                ]);
                                        }
                                        self.panel_manager.close();
                                    } else {
                                        self.panel_manager.close();
                                    }
                                } else if let Some(entry) = self
                                    .desktop_entries
                                    .iter()
                                    .find(|entry| entry.path == Path::new(&id))
                                {
                                    let _ = spawn_desktop_entry(entry, "");
                                    self.pending_usage_record =
                                        Some(("Applications".to_owned(), id));
                                    self.panel_manager.close();
                                } else if let Some(result) = self
                                    .launcher
                                    .results()
                                    .iter()
                                    .find(|item| item.id == id)
                                    .cloned()
                                {
                                    if result.provider_id.starts_with("dmenu.") {
                                        self.pending_usage_record =
                                            Some((result.provider_id.clone(), result.id.clone()));
                                        self.pending_dmenu_activate =
                                            Some((result.provider_id, result.id));
                                        self.panel_manager.close();
                                    } else {
                                        self.pending_usage_record =
                                            Some((result.provider_id.clone(), result.id.clone()));
                                        let text = if let Some(glyph) =
                                            result.id.strip_prefix("emoji-")
                                        {
                                            glyph
                                        } else if !result.badge.is_empty()
                                            && result.provider_id == "emoji"
                                        {
                                            &result.badge
                                        } else {
                                            result.title.strip_prefix("= ").unwrap_or(&result.title)
                                        };
                                        self.enqueue_copy_text(text.to_owned());
                                        self.panel_manager.close();
                                    }
                                } else {
                                    self.panel_manager.close();
                                }
                            }
                        }
                        self.dirty = true;
                        return true;
                    }
                    if query_changed {
                        if !self.dmenu_active {
                            let lcfg = &self.settings.config.shell.launcher;
                            let app_provider = kaze_launcher::app_provider::AppProvider {
                                entries: self.desktop_entries.clone(),
                                pinned: lcfg.pinned.iter().cloned().collect(),
                                hidden: std::collections::HashSet::new(),
                                show_app_actions: lcfg.show_app_actions,
                            };
                            if !app_provider.entries.is_empty() {
                                let tracker = lcfg.track_usage.then_some(&self.launcher_usage);
                                self.launcher.query_with_app_provider(
                                    &app_provider,
                                    tracker,
                                    self.launcher_sort_by_usage,
                                );
                                self.launcher.apply_icon_paths(&self.icon_paths);
                            }
                        }
                        self.dirty = true;
                        return true;
                    }
                    if self.launcher.selected() != prev_selected
                        || matches!(
                            event,
                            InputEvent::Move(_)
                                | InputEvent::Scroll { .. }
                                | InputEvent::TextInput(TextEvent::Preedit(_))
                        )
                    {
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return true;
                    }
                }
                if let InputEvent::KeyPress { key, .. } = &event {
                    if key == "Escape" {
                        if self.dmenu_active && self.dmenu_finished.is_none() {
                            self.dmenu_finished = Some(None);
                        }
                        self.panel_manager.close();
                        self.dirty = true;
                        return true;
                    }
                }
                false
            }
            id if id == "kaze-lockscreen" || id.starts_with("kaze-lockscreen:") => {
                let (lock_w, lock_h) = id
                    .strip_prefix("kaze-lockscreen:")
                    .and_then(|out| self.lock_output_sizes.get(out).copied())
                    .unwrap_or((self.monitor_w, self.monitor_h));
                let grace = self.settings.config.lockscreen.grace_period_seconds;
                if self.locked && !self.lock_grace_revoked && grace > 0 {
                    if let Some(started) = self.lock_started_boottime_secs {
                        let elapsed = live_session::clock_boottime_secs().saturating_sub(started);
                        if elapsed < grace as u64 {
                            let grace_unlock = match &event {
                                InputEvent::KeyPress { .. } | InputEvent::Press { .. } => true,
                                InputEvent::Move(pos) => {
                                    if let Some(prev) = self.lock_last_pointer_pos {
                                        let dx = pos.x - prev.x;
                                        let dy = pos.y - prev.y;
                                        dx * dx + dy * dy > 25.0
                                    } else {
                                        self.lock_last_pointer_pos = Some(*pos);
                                        false
                                    }
                                }
                                _ => false,
                            };
                            if grace_unlock {
                                self.locked = false;
                                self.lock_confirmed = false;
                                self.lockscreen.reset_for_lock();
                                self.dirty = true;
                                return true;
                            }
                        }
                    }
                }
                let bounds = Rect {
                    x: 0.0,
                    y: 0.0,
                    width: lock_w as f32,
                    height: lock_h as f32,
                };
                if let InputEvent::KeyPress {
                    ref key, modifiers, ..
                } = event
                {
                    if modifiers.control && !modifiers.alt && matches!(key.as_str(), "r" | "R") {
                        self.lockscreen.password_revealed = !self.lockscreen.password_revealed;
                        self.mark_lock_dirty();
                        return true;
                    }
                    if key == "Escape"
                        || (modifiers.control
                            && !modifiers.alt
                            && matches!(key.as_str(), "u" | "U"))
                    {
                        let had_state = !self.lockscreen.password_text().is_empty()
                            || self.lockscreen.auth_state
                                == kaze_shell_session::lockscreen::AuthState::Failed;
                        let _ = self.lockscreen.handle_input(&event, bounds);
                        if had_state {
                            self.mark_lock_dirty();
                            return true;
                        }
                        return false;
                    }
                }
                let prev_mask = self.lockscreen.password_mask();
                let prev_state = self.lockscreen.auth_state;
                let action = if let InputEvent::Press {
                    position,
                    button: 1 | 0x110,
                } = event
                {
                    let (_, hits) = parity_session::render_lockscreen_parity(
                        &self.lock_parity_state(lock_w.max(640), lock_h.max(480)),
                        &kaze_ui::Palette::from_theme_style(&self.style),
                    );
                    match hits
                        .iter()
                        .rev()
                        .find(|hit| hit.rect.contains(position))
                        .map(|hit| hit.id.as_str())
                    {
                        Some("unlock") => self.lockscreen.handle_input(
                            &InputEvent::KeyPress {
                                key: "Enter".to_owned(),
                                modifiers: Default::default(),
                            },
                            bounds,
                        ),
                        Some("reveal") => {
                            self.lockscreen.password_revealed = !self.lockscreen.password_revealed;
                            self.mark_lock_dirty();
                            return true;
                        }
                        Some("media:prev") => {
                            self.pending_media_net.push(LiveMediaNetCommand::MediaPrev);
                            self.mark_lock_dirty();
                            return true;
                        }
                        Some("media:toggle") => {
                            self.pending_media_net
                                .push(LiveMediaNetCommand::MediaPlayPause);
                            self.mark_lock_dirty();
                            return true;
                        }
                        Some("media:next") => {
                            self.pending_media_net.push(LiveMediaNetCommand::MediaNext);
                            self.mark_lock_dirty();
                            return true;
                        }
                        Some("session:0") => Some(LockScreenAction::Suspend),
                        Some("session:1") => Some(LockScreenAction::Reboot),
                        Some("session:2") => Some(LockScreenAction::Shutdown),
                        Some("keyboard-layout") => {
                            self.pending_layout_cycle = true;
                            self.mark_lock_dirty();
                            return true;
                        }
                        _ => None,
                    }
                } else {
                    self.lockscreen.handle_input(&event, bounds)
                };
                if let Some(action) = action {
                    match action {
                        LockScreenAction::SubmitPassword(password) => {
                            if self.live_mode {
                                self.lockscreen.authenticating = true;
                                self.pending_lock_password = Some(password);
                            } else {
                                match (self.password_verifier)(&password) {
                                    Ok(true) => {
                                        self.locked = false;
                                        self.lockscreen.reset_for_lock();
                                    }
                                    Ok(false) => {
                                        self.lockscreen.set_auth_failed("Invalid password");
                                    }
                                    Err(error) => {
                                        self.lockscreen.set_auth_failed(error);
                                    }
                                }
                            }
                        }
                        LockScreenAction::Suspend => {
                            let _ = (self.session_runner)(SessionAction::Suspend);
                        }
                        LockScreenAction::Reboot => {
                            let _ = (self.session_runner)(SessionAction::Reboot);
                        }
                        LockScreenAction::Shutdown => {
                            let _ = (self.session_runner)(SessionAction::Shutdown);
                        }
                    }
                    self.mark_lock_dirty();
                    return true;
                }
                if self.lockscreen.password_mask() != prev_mask
                    || self.lockscreen.auth_state != prev_state
                {
                    self.mark_lock_dirty();
                    return true;
                }
                false
            }
            id if self.toast_hits.contains_key(id) || self.toast_dismiss.contains_key(id) => {
                let notif_id = self
                    .toast_hits
                    .get(id)
                    .map(|(nid, _)| *nid)
                    .or_else(|| self.toast_dismiss.get(id).map(|(nid, _)| *nid));
                if let Some(notif_id) = notif_id {
                    match event {
                        InputEvent::Move(_) => {
                            if self.hovered_toast_id != Some(notif_id) {
                                self.hovered_toast_id = Some(notif_id);
                                if let Some(item) = self
                                    .notifications
                                    .items
                                    .iter()
                                    .find(|item| item.id == notif_id)
                                {
                                    if let Some(deadline) = item.expiry_time {
                                        let rem =
                                            deadline.saturating_duration_since(Instant::now());
                                        self.toast_paused_remaining.insert(notif_id, rem);
                                    }
                                }
                                self.mark_toast_dirty();
                                return true;
                            }
                        }
                        InputEvent::Leave => {
                            if self.hovered_toast_id == Some(notif_id) {
                                self.hovered_toast_id = None;
                                let rem = self
                                    .toast_paused_remaining
                                    .remove(&notif_id)
                                    .unwrap_or_else(|| Duration::from_millis(1500));
                                if let Some(item) = self
                                    .notifications
                                    .items
                                    .iter_mut()
                                    .find(|item| item.id == notif_id)
                                {
                                    if let Some(old_deadline) = item.expiry_time {
                                        let now = Instant::now();
                                        let new_deadline = now + rem;
                                        if let Some(old_received) = item.received_time {
                                            let total = old_deadline
                                                .saturating_duration_since(old_received);
                                            item.received_time =
                                                new_deadline.checked_sub(total).or(Some(now));
                                        }
                                        item.expiry_time = Some(new_deadline);
                                    }
                                }
                                self.mark_toast_dirty();
                                return true;
                            }
                        }
                        InputEvent::Press {
                            position,
                            button: 1 | 0x110,
                        } => {
                            let hit_id = self.toast_hits.get(id).and_then(|(_, hits)| {
                                hits.iter()
                                    .rev()
                                    .find(|h| h.rect.contains(position))
                                    .map(|h| h.id.clone())
                            });
                            if let Some(hit_id) = hit_id {
                                if hit_id == "close" {
                                    self.dismiss_notification(notif_id);
                                    return true;
                                }
                                if hit_id == "reply-cancel" {
                                    self.toast_reply_state = None;
                                    self.mark_toast_dirty();
                                    return true;
                                }
                                if hit_id == "reply-send" {
                                    if self.toast_reply_state.as_ref().is_some_and(
                                        |(_, input, _)| !input.value().trim().is_empty(),
                                    ) {
                                        if let Some((nid, input, action_key)) =
                                            self.toast_reply_state.take()
                                        {
                                            self.pending_notif_actions.push((
                                                nid,
                                                action_key,
                                                input.value().to_owned(),
                                                String::new(),
                                            ));
                                            self.dismiss_notification(nid);
                                        }
                                    }
                                    return true;
                                }
                                if hit_id == "reply-input" {
                                    self.mark_toast_dirty();
                                    return true;
                                }
                                if let Some(action_key) = hit_id.strip_prefix("action:") {
                                    if let Some(code) = action_key.strip_prefix("kaze-copy-otp:") {
                                        if Self::is_valid_otp_code(code) {
                                            self.enqueue_copy_text(code.to_owned());
                                        }
                                        self.dismiss_notification(notif_id);
                                        return true;
                                    }
                                    if action_key == "inline-reply" {
                                        let mut ti = TextInput::new("");
                                        ti.focus(true, self.motion_elapsed_ms());
                                        self.toast_reply_state =
                                            Some((notif_id, ti, action_key.to_owned()));
                                        self.mark_toast_dirty();
                                        return true;
                                    }
                                    self.pending_notif_actions.push((
                                        notif_id,
                                        action_key.to_owned(),
                                        String::new(),
                                        String::new(),
                                    ));
                                    self.dismiss_notification(notif_id);
                                    return true;
                                }
                                if hit_id == "toast" {
                                    let default_action = self
                                        .notifications
                                        .items
                                        .iter()
                                        .find(|item| item.id == notif_id)
                                        .and_then(|item| {
                                            item.data
                                                .actions
                                                .as_chunks::<2>()
                                                .0
                                                .iter()
                                                .find(|[k, _]| k == "default")
                                                .map(|[k, _]| k.clone())
                                        });
                                    if let Some(key) = default_action {
                                        self.pending_notif_actions.push((
                                            notif_id,
                                            key,
                                            String::new(),
                                            String::new(),
                                        ));
                                    }
                                    self.dismiss_notification(notif_id);
                                    return true;
                                }
                            } else if let Some(&(_, rect)) = self.toast_dismiss.get(id) {
                                if rect.contains(position) {
                                    self.dismiss_notification(notif_id);
                                    return true;
                                }
                            }
                        }
                        InputEvent::Press {
                            button: 3 | 0x111, ..
                        } => {
                            self.dismiss_notification(notif_id);
                            return true;
                        }
                        InputEvent::KeyPress { .. } | InputEvent::TextInput(_) => {
                            let now_ms = self.motion_elapsed_ms();
                            let matches_reply = self
                                .toast_reply_state
                                .as_ref()
                                .is_some_and(|(rid, _, _)| *rid == notif_id);
                            if matches_reply {
                                if matches!(
                                    &event,
                                    InputEvent::KeyPress { key, .. } if key == "Escape"
                                ) {
                                    self.toast_reply_state = None;
                                    self.mark_toast_dirty();
                                    return true;
                                }
                                if matches!(
                                    &event,
                                    InputEvent::KeyPress { key, .. }
                                        if matches!(key.as_str(), "Return" | "Enter" | "KP_Enter")
                                ) {
                                    if self.toast_reply_state.as_ref().is_some_and(
                                        |(_, input, _)| !input.value().trim().is_empty(),
                                    ) {
                                        if let Some((nid, input, action_key)) =
                                            self.toast_reply_state.take()
                                        {
                                            self.pending_notif_actions.push((
                                                nid,
                                                action_key,
                                                input.value().to_owned(),
                                                String::new(),
                                            ));
                                            self.dismiss_notification(nid);
                                        }
                                    }
                                    return true;
                                }
                                if let Some((_, ref mut input, _)) = self.toast_reply_state {
                                    if let Some(changed) = drive_text_input(input, &event, now_ms) {
                                        if changed {
                                            self.mark_toast_dirty();
                                        }
                                        return true;
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                false
            }
            id if id.starts_with("kaze-eyedropper:") => {
                let out = id.strip_prefix("kaze-eyedropper:");
                self.handle_eyedropper_input(out, &event)
            }
            id if id.starts_with("kaze-region-capture:") => {
                let out = id.strip_prefix("kaze-region-capture:");
                self.handle_region_capture_input(out, &event)
            }
            "kaze-pin" => self.handle_pin_input(&event),
            _ => false,
        }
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
                        if let Some(w) = self.running_windows.iter().find(|w| {
                            w.app_id.eq_ignore_ascii_case(&de.id)
                                || w.app_id.eq_ignore_ascii_case(&de.name)
                        }) {
                            self.pending_close_window = Some(w.id.clone());
                        }
                    } else if let Some(bare) = app_id.strip_prefix("app:") {
                        if let Some(w) = self
                            .running_windows
                            .iter()
                            .find(|w| w.app_id.eq_ignore_ascii_case(bare))
                        {
                            self.pending_close_window = Some(w.id.clone());
                        }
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
            let pinned = self
                .settings
                .config
                .widgets
                .get("tray")
                .and_then(|w| w.find_setting("pinned"))
                .and_then(|v| v.as_strings())
                .unwrap_or(&[]);
            let hidden = self
                .settings
                .config
                .widgets
                .get("tray")
                .and_then(|w| w.find_setting("hidden"))
                .and_then(|v| v.as_strings())
                .unwrap_or(&[]);
            let drawer_items: Vec<LiveTrayItem> = self
                .tray_meta
                .iter()
                .filter(|item| {
                    !hidden.iter().any(|h| {
                        item.id.eq_ignore_ascii_case(h) || item.title.eq_ignore_ascii_case(h)
                    }) && !pinned.iter().any(|p| {
                        item.id.eq_ignore_ascii_case(p) || item.title.eq_ignore_ascii_case(p)
                    }) && !item.attention
                })
                .cloned()
                .collect();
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
                        self.panel_manager.close();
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
                    let tray_cfg_raw = self.settings.config.widgets.get("tray");
                    let tray_cfg = kaze_shell_bar::widgets_rich::resolve_tray_config(tray_cfg_raw);
                    let explicit_passive = tray_cfg_raw
                        .and_then(|w| w.find_setting("passive"))
                        .and_then(|v| v.as_strings())
                        .unwrap_or(&[]);
                    let items: Vec<TrayMenuItem> = self
                        .tray_meta
                        .iter()
                        .filter(|item| {
                            !tray_cfg.hidden.iter().any(|h| {
                                item.id.eq_ignore_ascii_case(h)
                                    || item.title.eq_ignore_ascii_case(h)
                            }) && !tray_cfg.pinned.iter().any(|p| {
                                item.id.eq_ignore_ascii_case(p)
                                    || item.title.eq_ignore_ascii_case(p)
                            }) && !(tray_cfg.hide_passive
                                && !item.attention
                                && explicit_passive.iter().any(|p| {
                                    item.id.eq_ignore_ascii_case(p)
                                        || item.title.eq_ignore_ascii_case(p)
                                }))
                                && !item.attention
                        })
                        .enumerate()
                        .map(|(i, item)| {
                            let blacklisted =
                                tray_cfg.is_icon_override_blacklisted(&item.id, &item.title);
                            let icon = if blacklisted {
                                (!item.icon_name.is_empty()).then(|| item.icon_name.clone())
                            } else {
                                (!item.icon_name.is_empty()).then(|| item.icon_name.clone())
                            };
                            TrayMenuItem::toggle_entry(
                                (i + 1) as i32,
                                item.title.clone(),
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
                    self.panel_manager.close();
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
                self.panel_manager.close();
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

    fn adjust_cc_slider_by_delta(&mut self, hit_id: &str, delta: i32) -> bool {
        let max_vol = if self.settings.config.audio.enable_overdrive {
            150
        } else {
            100
        };
        let min_b = min_brightness_percent(&self.settings.config.brightness);
        match hit_id {
            "slider:volume" => {
                let next = (i32::from(self.audio_volume) + delta).clamp(0, max_vol) as u8;
                self.set_volume_live(next);
                self.dirty = true;
                self.mark_panel_dirty();
                true
            }
            "slider:mic" => {
                let cur = (self.control_center.mic_volume * 100.0).round() as i32;
                let next = (cur + delta).clamp(0, 100) as u8;
                self.set_mic_volume_live(next);
                self.dirty = true;
                self.mark_panel_dirty();
                true
            }
            "slider:brightness" => {
                let cur = i32::from(self.brightness_percent.unwrap_or(70));
                let next = (cur + delta).clamp(i32::from(min_b), 100) as u8;
                self.set_brightness_live(next);
                self.dirty = true;
                self.mark_panel_dirty();
                true
            }
            id if id.starts_with("slider:monitor:") => {
                if let Some(mon_idx) = id
                    .strip_prefix("slider:monitor:")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    if let Some(display) = self.monitor_displays.get_mut(mon_idx) {
                        if display.controllable {
                            let min_f = f32::from(min_b) / 100.0;
                            let next =
                                (display.brightness + delta as f32 / 100.0).clamp(min_f, 1.0);
                            display.brightness = next;
                            let disp_id = display.id.clone();
                            self.pending_monitor_brightness.push((disp_id, next));
                            self.control_center.brightness = next;
                            self.brightness_percent = Some((next * 100.0).round() as u8);
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                }
                false
            }
            _ => false,
        }
    }
}
