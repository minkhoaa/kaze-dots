use super::*;

impl ShellGuiState {
    pub(super) fn setup_file_scroll_geometry(&self) -> (Rect, f32) {
        parity_session::SetupWizardParity::file_scroll_geometry(
            parity_session::control_theme_from_config(&self.settings.config),
            self.setup_file_dialog_grid,
            self.setup_file_dialog_entries.len(),
        )
    }

    fn scroll_setup_files(&mut self, dy: f32) {
        let (viewport, extent) = self.setup_file_scroll_geometry();
        let max = (extent - viewport.height).max(0.0);
        let current = self.setup_file_dialog_scroll.clamp(0.0, max);
        self.setup_file_dialog_scroll = (current + dy * 40.0).clamp(0.0, max);
    }

    pub(super) fn reset_setup_wizard_body(&mut self) {
        self.setup_wizard_body = parity_session::SetupWizardBodyScroll::default();
        self.setup_wizard_touch = None;
        self.clear_panel_press();
    }

    pub(super) fn update_setup_wizard_body_scroll(&mut self, offset: f32) -> bool {
        if self.setup_file_dialog_open || !offset.is_finite() {
            return false;
        }
        let body = &mut self.setup_wizard_body;
        let offset = offset.clamp(0.0, body.max_offset());
        if offset == body.offset {
            return false;
        }
        body.offset = offset;
        let viewport = body.viewport;
        let in_body =
            |rect: Rect| rect.y < viewport.y + viewport.height && rect.y + rect.height > viewport.y;
        self.last_panel_hits
            .retain(|hit| !in_body(hit.rect) || Self::is_scrollbar_hit_id(&hit.id));
        if self
            .pressed_target
            .take_if(|t| t.surface_id == "kaze-panel" && in_body(t.rect))
            .is_some()
        {
            self.motion.notify_panel_press(false);
        }
        self.mark_panel_dirty();
        true
    }

    fn continue_setup_wizard_touch(&mut self, event: &InputEvent) -> bool {
        let Some(panel @ PanelId::Custom(name)) = self.panel_manager.active() else {
            return false;
        };
        if name != "setup-wizard" || self.setup_file_dialog_open {
            return false;
        }
        match *event {
            InputEvent::Move(position) => {
                let Some(drag) = self.setup_wizard_touch.as_mut() else {
                    return false;
                };
                let p = self.motion.panel_drag_point(panel, position);
                let dy = p.y - drag.start.y;
                if !drag.scrolling && (dy.abs() < 8.0 || dy.abs() < (p.x - drag.start.x).abs()) {
                    return false;
                }
                let delta = drag.last_y - p.y;
                drag.last_y = p.y;
                drag.scrolling = true;
                if self
                    .pressed_target
                    .take_if(|t| t.surface_id == "kaze-panel")
                    .is_some()
                {
                    self.motion.notify_panel_press(false);
                    self.mark_panel_dirty();
                }
                self.update_setup_wizard_body_scroll(self.setup_wizard_body.offset + delta);
                true
            }
            InputEvent::Release {
                button: 1 | 0x110, ..
            } => self
                .setup_wizard_touch
                .take_if(|drag| drag.scrolling)
                .is_some(),
            InputEvent::Leave => {
                self.setup_wizard_touch = None;
                false
            }
            _ => false,
        }
    }

    fn setup_wizard_touch_tap(&mut self, event: &InputEvent) -> bool {
        if !matches!(self.rendered_panel.as_ref(),Some(PanelId::Custom(name)) if name=="setup-wizard")
            || self.rendered_panel.as_ref() != self.panel_manager.active()
            || self.setup_file_dialog_open
        {
            return false;
        }
        match *event {
            InputEvent::Press {
                position,
                button: 1 | 0x110,
            } if self.setup_wizard_body.max_offset() > 0.0
                && self.setup_wizard_body.viewport.contains(position)
                && self
                    .panel_hit(position)
                    .is_none_or(|h| !Self::is_scrollbar_hit_id(&h.id)) =>
            {
                self.setup_wizard_touch = Some(SetupWizardTouch {
                    start: position,
                    last_y: position.y,
                    scrolling: false,
                });
                true
            }
            _ => false,
        }
    }

    pub(super) fn avatar_file_scroll_geometry(&self) -> (Rect, f32) {
        let names = self
            .avatar_file_dialog
            .iter()
            .flat_map(|dialog| dialog.entries.iter().map(|name| name.trim_end_matches('/')));
        DialogParity::file_scroll_geometry(
            parity_session::control_theme_from_config(&self.settings.config),
            self.avatar_dialog_grid,
            self.avatar_dialog_filter.value(),
            false,
            names,
        )
    }

    pub(super) fn update_avatar_file_scroll(&mut self, update: impl FnOnce(f32) -> f32) -> bool {
        let (viewport, extent) = self.avatar_file_scroll_geometry();
        let max_offset = (extent - viewport.height).max(0.0);
        let current = self.avatar_dialog_scroll.clamp(0.0, max_offset);
        let next = update(current);
        if !next.is_finite() {
            return false;
        }
        let next = next.clamp(0.0, max_offset);
        let changed = self.avatar_dialog_scroll != next;
        if changed {
            self.avatar_dialog_scroll = next;
            self.mark_panel_dirty();
        }
        changed
    }

    fn avatar_filter_changed(&mut self) {
        self.avatar_dialog_selected = None;
        self.avatar_dialog_scroll = 0.0;
        self.active_scrollbar = None;
        self.last_panel_hits.retain(|hit| {
            !hit.id.starts_with("file:") && !matches!(hit.id.as_str(), "scroll" | "scrollbar")
        });
        if self
            .pressed_target
            .take_if(|hit| hit.surface_id == "kaze-panel")
            .is_some()
        {
            self.motion.notify_panel_press(false);
        }
        self.mark_panel_dirty();
    }

    fn vm_name_has_focus(&self) -> bool {
        self.vm_hub_tab == extras::VmHubTab::Create
            && (matches!(self.panel_manager.active(), Some(PanelId::Custom(name)) if name == "vm")
                || (self.vm_settings_visible() && !self.settings_owns_vm_keyboard()))
    }

    fn vm_settings_input(&self, event: &InputEvent, hit: &str) -> bool {
        if !self.vm_settings_visible() || self.settings_menu_open {
            return false;
        }
        if hit.starts_with("vm-") || matches!(hit, "filter" | "filter/clear") {
            return true;
        }
        match event {
            InputEvent::Scroll { position, .. } => {
                let (w, h) = self.settings_window_dims();
                parity_session::settings_body_rect(w, h).contains(*position)
            }
            InputEvent::KeyPress { key, modifiers } if !self.settings_owns_vm_keyboard() => {
                let settings_shortcut = modifiers.control
                    && (matches!(key.as_str(), "Tab" | "ISO_Left_Tab" | "f" | "F" | "o" | "O")
                        || matches!(key.as_bytes(), [b'1'..=b'9']));
                !modifiers.alt && !modifiers.super_key && !settings_shortcut
            }
            InputEvent::TextInput(_) => !self.settings_owns_vm_keyboard(),
            _ => false,
        }
    }

    pub(super) fn ime_surrounding(&self) -> Option<(&str, usize, usize)> {
        let (enabled, password, _) = self.ime_state();
        if !enabled || password {
            return None;
        }
        let input = match self.panel_manager.active() {
            Some(PanelId::Launcher) => &self.launcher.text_input,
            Some(PanelId::Clipboard) => &self.clipboard_editor.search_input,
            Some(PanelId::Custom(name))
                if name == "settings" && self.settings_focus.as_deref() == Some("search") =>
            {
                &self.settings_search_input
            }
            Some(PanelId::Custom(name)) if name == "settings" && self.vm_settings_visible() => {
                &self.vm_hub_name_input
            }
            Some(PanelId::Custom(name)) if name == "settings" => {
                &self.settings_text_input.as_ref()?.1
            }
            Some(PanelId::Custom(name)) if name == "avatar-picker" => &self.avatar_dialog_filter,
            Some(PanelId::Custom(name)) if name == "theme-hub" => &self.theme_hub_input,
            Some(PanelId::Custom(name)) if name == "vm" => &self.vm_hub_name_input,
            Some(PanelId::Custom(name)) if name == "keybinds" => &self.keybinds_input,
            Some(PanelId::Custom(name)) if name == "wallpaper" => {
                let query = self.wallpaper_panel.query.as_str();
                return Some((query, query.len(), query.len()));
            }
            Some(PanelId::ControlCenter | PanelId::Notifications) => {
                if let Some(prompt) = &self.cc_network_prompt {
                    &prompt.username
                } else if let Some(pair) = &self.cc_bluetooth_pairing {
                    &pair.input
                } else {
                    &self.cc_reply_state.as_ref()?.1
                }
            }
            _ => &self.toast_reply_state.as_ref()?.1,
        };
        input.surrounding_text()
    }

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
            Some(PanelId::Custom(_)) if self.vm_name_has_focus() => {
                let input = self
                    .last_panel_hits
                    .iter()
                    .find(|h| h.id == "filter")
                    .map(|h| {
                        (
                            h.rect.x as i32,
                            h.rect.y as i32,
                            h.rect.width as i32,
                            h.rect.height as i32,
                        )
                    });
                (true, false, input.or(Some((24, 96, 420, 36))))
            }
            Some(PanelId::Custom(name)) if name == "avatar-picker" => {
                let search = self.last_panel_hits.iter().find(|hit| hit.id == "search");
                let position = search
                    .filter(|_| self.avatar_dialog_filter.focused())
                    .map(|hit| {
                        let r = hit.rect;
                        (r.x as i32, r.y as i32, r.width as i32, r.height as i32)
                    });
                (position.is_some(), false, position)
            }
            Some(PanelId::Custom(name)) if name == "polkit" => {
                (true, true, Some((40, 140, 280, 36)))
            }
            Some(PanelId::Custom(name)) if name == "settings" => {
                let text_focused = self.settings_focus.as_deref().is_some_and(|f| {
                    f == "search"
                        || (f == "bar:rename" && self.settings_text_input.is_some())
                        || (f.starts_with("widget-setting:") && self.settings_text_input.is_some())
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
            Some(PanelId::ControlCenter) | Some(PanelId::Notifications) => {
                if let Some(prompt) = &self.cc_network_prompt {
                    (true, !prompt.focus_identity, Some((40, 140, 280, 36)))
                } else if self.cc_bluetooth_pairing.is_some() {
                    (true, false, Some((40, 140, 280, 36)))
                } else if self.visible_notification_reply_id().is_some() {
                    (true, false, Some((40, 180, 280, 36)))
                } else {
                    (false, false, None)
                }
            }
            Some(PanelId::Custom(name)) if name == "theme-hub" => {
                (true, false, Some((24, 64, 340, 36)))
            }
            Some(PanelId::Custom(name)) if name == "color-picker" => (
                self.color_picker_state.focused_field.is_some(),
                false,
                self.color_picker_state
                    .focused_field
                    .is_some()
                    .then_some((24, 300, 200, 32)),
            ),
            _ if self.toast_reply_state.is_some() => (true, false, Some((24, 60, 280, 36))),
            _ => (false, false, None),
        }
    }

    fn panel_pointer_event(&mut self, mut event: InputEvent) -> Option<InputEvent> {
        let Some(panel) = self.rendered_panel.as_ref() else {
            return Some(event);
        };
        if self.panel_manager.active() != Some(panel)
            || self.panel_slider.is_some()
            || self.active_scrollbar.is_some()
            || self.launcher_drag_source.is_some()
        {
            return Some(event);
        }
        let released_button = match event {
            InputEvent::Release { button: 1, .. } => Some(0x110),
            InputEvent::Release { button: 3, .. } => Some(0x111),
            InputEvent::Release { button, .. } => Some(button),
            _ => None,
        };
        if *panel == PanelId::Switcher
            && self.pressed_target.as_ref().is_some_and(|target| {
                target.surface_id == "kaze-panel"
                    && Some(target.button) == released_button
                    && target.hit_id == "cancel"
            })
        {
            return Some(event);
        }
        let buttons_only = crate::motion::panel_buttons_only(panel);
        let picker = matches!(panel, PanelId::Custom(name) if name == "color-picker");
        let position = match &mut event {
            InputEvent::Move(position) if picker && self.color_picker_state.dragging.is_some() => {
                *position = self.motion.panel_drag_point(panel, *position);
                return Some(event);
            }
            InputEvent::Move(position) if !buttons_only => position,
            InputEvent::Press { .. } if *panel == PanelId::Switcher => return Some(event),
            InputEvent::Press { position, .. } | InputEvent::Release { position, .. } => position,
            _ => return Some(event),
        };
        if let Some(point) = self.motion.panel_button_point(panel, *position) {
            *position = point;
            return Some(event);
        }
        if let Some(button) = released_button {
            if picker && button == 0x110 {
                self.color_picker_state.pressed_hit = None;
                self.color_picker_state.dragging = None;
            }
            if self
                .pressed_target
                .take_if(|target| target.surface_id == "kaze-panel" && target.button == button)
                .is_some()
            {
                if buttons_only {
                    self.motion.notify_panel_press(false);
                }
                self.mark_panel_dirty();
            }
        }
        (!buttons_only).then_some(InputEvent::Leave)
    }

    fn panel_press_hit(&self, position: Point) -> Option<&HitRegion> {
        if self.rendered_panel.as_ref() != Some(&PanelId::Switcher) {
            return self.panel_hit(position);
        }
        self.motion
            .panel_button_point(&PanelId::Switcher, position)
            .and_then(|point| self.panel_hit(point))
            .or_else(|| {
                self.last_panel_hits
                    .iter()
                    .find(|hit| hit.id == "cancel" && hit.rect.contains(position))
            })
            .filter(|hit| !self.switcher_hits_stale || !Self::switcher_card_hit(&hit.id))
    }

    fn calendar_link_target(&self, id: &str) -> Option<&Arc<CalendarLinkTarget>> {
        let index = hit_index(id, "event-link:")?;
        let target = self.rendered_calendar_links.get(&index)?;
        let &(original, _, _) = self.calendar_month_event_indices().get(index)?;
        let date = (
            self.calendar.year,
            self.calendar.month,
            self.calendar.selected_day,
        );
        target
            .matches(date, self.calendar.events.get(original)?)
            .then_some(target)
    }

    fn panel_item_key(&self, id: &str) -> Option<PanelItemKey> {
        match self.panel_manager.active()? {
            PanelId::Calendar if id.starts_with("event-link:") => Some(
                self.calendar_link_target(id)
                    .cloned()
                    .map_or(PanelItemKey::Unavailable, PanelItemKey::CalendarLink),
            ),
            PanelId::Calendar if id.starts_with("day:") => Some(
                self.motion
                    .rendered_calendar_month()
                    .map_or(PanelItemKey::Unavailable, PanelItemKey::CalendarDay),
            ),
            PanelId::Custom(name)
                if name == "theme-hub"
                    && (id.starts_with("hub-style:") || id.starts_with("hub-palette:")) =>
            {
                Some(PanelItemKey::ThemeHub)
            }
            PanelId::Clipboard => {
                let row = hit_index(id, "entry:")?;
                Some(match self.clipboard_indices().get(row) {
                    Some(&index) => PanelItemKey::Clipboard(self.clipboard_generation, index),
                    None => PanelItemKey::Unavailable,
                })
            }
            PanelId::Custom(name) if name == "wallpaper" => {
                let favorite = id.starts_with("favorite:");
                let index = hit_index(id, "wallpaper:").or_else(|| hit_index(id, "favorite:"))?;
                Some(match self.wallpaper_panel.items.get(index) {
                    Some(tile) if !tile.path.is_empty() => PanelItemKey::Wallpaper {
                        path: tile.path.clone(),
                        favorite,
                    },
                    _ => PanelItemKey::Unavailable,
                })
            }
            _ => None,
        }
    }

    fn panel_release_hit(&self, target: PressedTarget, position: Point) -> Option<HitRegion> {
        if !target.rect.contains(position) {
            return None;
        }
        if let Some(item) = target.panel_item {
            let hit = self.panel_hit(position)?;
            let same = match item {
                PanelItemKey::CalendarLink(link) => {
                    self.calendar_link_target(&hit.id) == Some(&link)
                }
                PanelItemKey::CalendarDay(month) => {
                    hit.id == target.hit_id
                        && (self.calendar.year, self.calendar.month) == month
                        && self.motion.rendered_calendar_month() == Some(month)
                }
                PanelItemKey::Clipboard(generation, index) => {
                    let row = hit_index(&hit.id, "entry:")?;
                    self.clipboard_generation == generation
                        && self.clipboard_indices().get(row) == Some(&index)
                }
                PanelItemKey::Wallpaper { path, favorite } => {
                    let prefix = if favorite { "favorite:" } else { "wallpaper:" };
                    let index = hit_index(&hit.id, prefix)?;
                    self.wallpaper_panel.items.get(index)?.path == path
                }
                PanelItemKey::ThemeHub => {
                    if hit.id != target.hit_id {
                        return None;
                    }
                    let query = self.theme_hub_input.value();
                    match self.theme_hub_tab {
                        extras::ThemeHubTab::Styles => {
                            let id = hit.id.strip_prefix("hub-style:")?;
                            let cards = self.theme_hub_presets();
                            extras::theme_hub_filtered_preset_indices(&cards, query)
                                .into_iter()
                                .any(|i| cards[i].id == id)
                        }
                        extras::ThemeHubTab::Palettes => {
                            let id = hit.id.strip_prefix("hub-palette:")?;
                            let cards = self.theme_hub_palettes_view("");
                            extras::theme_hub_filtered_palette_indices(&cards, query)
                                .into_iter()
                                .any(|i| cards[i].id == id)
                        }
                    }
                }
                PanelItemKey::Unavailable => false,
            };
            return same.then(|| hit.clone());
        }
        let overview_card = self.rendered_panel.as_ref() == Some(&PanelId::Overview)
            && ["overview-win:", "overview-win-close:", "overview-ws:"]
                .into_iter()
                .any(|prefix| target.hit_id.starts_with(prefix));
        if (self.rendered_panel.as_ref() == Some(&PanelId::Switcher) && target.hit_id != "cancel")
            || overview_card
            || target.hit_id.starts_with("notification:")
            || target.hit_id.starts_with("notification-group:")
        {
            self.panel_hit(position)
                .filter(|hit| hit.id == target.hit_id)?;
        }
        Some(HitRegion {
            id: target.hit_id,
            rect: target.rect,
        })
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
        self.handle_input_with_origin(surface_id, event, scroll_meta.map(InputMeta::Scroll))
    }

    pub(super) fn handle_input_with_origin(
        &mut self,
        surface_id: &str,
        event: InputEvent,
        meta: Option<InputMeta>,
    ) -> bool {
        if surface_id == "kaze-overview-capture" {
            if !self.overview_capture_enabled() {
                return false;
            }
            let query = match &event {
                InputEvent::KeyPress { key, modifiers }
                    if !modifiers.control
                        && !modifiers.super_key
                        && !modifiers.alt
                        && key.chars().count() == 1 =>
                {
                    key
                }
                InputEvent::TextInput(TextEvent::Commit(text)) => text,
                _ => return false,
            };
            if query.trim().is_empty() || query.chars().any(char::is_control) {
                return false;
            }
            self.open_or_toggle_panel(false, "launcher", None, None);
            self.sync_panel_lifecycle(None);
            self.launcher.search(query.clone());
            self.update_launcher_extras();
            self.mark_panel_dirty();
            return true;
        }
        let prev_panel = self.panel_manager.active().cloned();
        let handled = self.handle_input_inner(surface_id, event, meta);
        self.sync_panel_lifecycle(prev_panel.as_ref());
        if self.vm_hub_name_input.preedit_cursor_range().is_some() && !self.vm_name_has_focus() {
            self.vm_hub_name_input.set_preedit("");
        }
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

    pub(super) fn clear_panel_press(&mut self) {
        if self
            .pressed_target
            .take_if(|target| target.surface_id == "kaze-panel")
            .is_some()
        {
            self.motion.notify_panel_press(false);
        }
    }

    fn begin_panel_slider(&mut self, hit: HitRegion) {
        self.clear_panel_press();
        self.panel_slider = Some(hit);
        self.mark_panel_dirty();
    }

    fn finish_panel_slider(&mut self) -> bool {
        if self.panel_slider.take().is_none() {
            return false;
        }
        self.media_seek_preview_us = None;
        if self.slider_dirty_pending {
            self.slider_dirty_pending = false;
            self.last_slider_commit_at = Some(Instant::now());
            self.persist_settings_patches();
        }
        self.mark_panel_dirty();
        true
    }

    fn handle_input_inner(
        &mut self,
        surface_id: &str,
        event: InputEvent,
        meta: Option<InputMeta>,
    ) -> bool {
        let is_lockscreen_surface = surface_id == "kaze-lockscreen"
            || surface_id
                .strip_prefix("kaze-lockscreen:")
                .is_some_and(|out| !out.is_empty());
        if self.locked {
            if !is_lockscreen_surface {
                return false;
            }
        } else if is_lockscreen_surface {
            return false;
        }
        let scroll_meta = meta.and_then(InputMeta::scroll);
        let from_touch = meta == Some(InputMeta::Touch);
        let touch_cancelled = matches!(event, InputEvent::TouchCancel);
        if touch_cancelled
            && surface_id == "kaze-panel"
            && matches!(self.panel_manager.active(), Some(PanelId::Custom(name)) if name == "annotate")
            && self.cancel_annotation_touch_gesture()
        {
            return true;
        }
        if touch_cancelled
            && (surface_id == "kaze-panel" || surface_id.starts_with("kaze-region-capture:"))
        {
            if let Some(region) = self.region_overlay.as_mut() {
                if region.drag_owner != Some(RegionDragOwner::Touch)
                    || !region.overlay.cancel_drag()
                {
                    return false;
                }
                region.drag_owner = None;
                region.hovered_action = None;
                self.mark_panel_dirty();
                return true;
            }
        }
        let event = if touch_cancelled {
            if surface_id == "kaze-panel" {
                self.setup_wizard_touch = None;
            }
            self.pressed_target.take_if(|target| {
                target.surface_id == surface_id
                    && (target.button == 0x110 || target.panel_item.is_some())
            });
            if surface_id == "kaze-panel" {
                self.finish_panel_slider();
                if self.active_scrollbar.take().is_some() {
                    self.mark_panel_dirty();
                }
            }
            InputEvent::Leave
        } else {
            event
        };
        match surface_id {
            id if id == "kaze-bar" || id.starts_with("kaze-bar:") => {
                let (output, bar_idx) = self.bar_input_target(id);
                let out_name = output.as_deref().unwrap_or_default();
                if let Some(name) = &output {
                    self.focused_output = Some(name.clone());
                }
                let out_key = output.as_deref().unwrap_or("__primary__");
                let cache_key = bar_cache_key(out_key, bar_idx);
                let (width, height) = self
                    .output_sizes
                    .get(out_key)
                    .copied()
                    .unwrap_or((self.monitor_w, self.monitor_h));
                if !self.bar_caches.contains_key(&cache_key)
                    && matches!(
                        event,
                        InputEvent::Move(_) | InputEvent::Press { .. } | InputEvent::Scroll { .. }
                    )
                {
                    let primary = id == "kaze-bar" || id.starts_with("kaze-bar::");
                    if primary {
                        self.primary_bar_output.clone_from(&output);
                    }
                    self.append_bars_for_output(
                        output.as_deref(),
                        width,
                        height,
                        primary,
                        Some(bar_idx),
                        &mut Vec::new(),
                    );
                }
                let bar_cfg = self
                    .bar_caches
                    .get(&cache_key)
                    .map(|entry| entry.config.clone())
                    .unwrap_or_else(|| {
                        self.matching_bars_for_output(output.as_deref(), width, height)
                            .into_iter()
                            .find(|(idx, _)| *idx == bar_idx)
                            .map(|(_, cfg)| cfg)
                            .unwrap_or_default()
                    });
                match event {
                    InputEvent::Move(position) => {
                        let now_ms = self.motion_elapsed_ms();
                        let smart_keep = self.output_smart_auto_hide_keep(
                            (!out_name.is_empty()).then_some(out_name),
                        );
                        let panel_or_menu_open = self.bar_held(&cache_key);
                        let auto_hide = bar_cfg.auto_hide || bar_cfg.smart_auto_hide;
                        let bar_smart_keep = bar_cfg.smart_auto_hide && smart_keep;
                        let was_visible =
                            self.bar_auto_hide_by_output
                                .get(&cache_key)
                                .is_some_and(|c| {
                                    c.is_visible_at(
                                        now_ms,
                                        auto_hide,
                                        bar_smart_keep,
                                        panel_or_menu_open,
                                    )
                                });
                        let entered = self
                            .bar_auto_hide_by_output
                            .entry(cache_key.clone())
                            .or_default()
                            .on_enter();
                        self.bar_hover_by_output.insert(cache_key.clone(), position);
                        self.tooltip_output = output;
                        let mut hovered_tip = None;
                        let hover_changed =
                            self.bar_caches.get_mut(&cache_key).is_some_and(|entry| {
                                let hit = entry.hit_at(position);
                                hovered_tip = hit
                                    .and_then(bar_hit_tooltip)
                                    .map(|(text, rect)| (text.to_owned(), rect));
                                let next = hit.map(|hit| (hit.widget, hit.sub_item.clone()));
                                if self
                                    .bar_scroll_accum
                                    .get(&cache_key)
                                    .is_some_and(|pending| pending.target != next)
                                {
                                    self.bar_scroll_accum.remove(&cache_key);
                                }
                                entry.set_hovered(next, now_ms)
                            });
                        let changed = hover_changed || entered || !was_visible;
                        if self.panel_manager.active().is_none() && self.active_tray_menu.is_none()
                        {
                            if hovered_tip.is_some() {
                                self.tooltip_hover_bar = Some((cache_key, bar_idx));
                            }
                            self.update_tooltip_candidate(hovered_tip, false);
                        } else {
                            self.clear_tooltip();
                        }
                        if changed {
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
                            .entry(cache_key.clone())
                            .or_default()
                            .on_leave(now_ms, delay_ms);
                        self.bar_scroll_accum.remove(&cache_key);
                        let hover_taken = self.bar_hover_by_output.remove(&cache_key).is_some();
                        if let Some(entry) = self.bar_caches.get_mut(&cache_key) {
                            entry.set_hovered(None, now_ms);
                        }
                        let changed = hover_taken || left;
                        if changed {
                            self.mark_dirty(id);
                        }
                        changed
                    }
                    InputEvent::Press { position, button }
                    | InputEvent::Release { position, button } => {
                        let release = matches!(event, InputEvent::Release { .. });
                        if release && !self.click_on_release {
                            return false;
                        }
                        self.clear_tooltip();
                        let gesture = match button {
                            0x110 | 1 => Gesture::Left,
                            0x111 | 3 => Gesture::Right,
                            0x112 | 2 => Gesture::Middle,
                            0x113 | 0x116 | 8 => Gesture::Back,
                            0x114 | 0x115 | 9 => Gesture::Forward,
                            _ => return false,
                        };
                        let target = if release {
                            let Some(target) = self.pressed_target.take_if(|target| {
                                target.surface_id == id && target.button == button
                            }) else {
                                return false;
                            };
                            self.motion.notify_bar_press(false);
                            self.mark_dirty(id);
                            Some(target)
                        } else {
                            if self.click_on_release
                                && self.pressed_target.as_ref().is_some_and(|target| {
                                    target.surface_id == id && target.button != button
                                })
                            {
                                return true;
                            }
                            None
                        };
                        let Some(entry) = self.bar_caches.get(&cache_key) else {
                            return false;
                        };
                        let hit = entry.hit_at(position);
                        let clicked_rect = hit.map(|hit| hit.rect);
                        let bar_event =
                            entry.bar.dispatch_hit(hit, position.x, position.y, gesture);
                        if self.click_on_release {
                            let hit_id = match hit {
                                Some(hit) => {
                                    format!("{cache_key}:{}:{:?}", hit.widget, hit.sub_item)
                                }
                                None => format!("{cache_key}:dead-zone"),
                            };
                            if release {
                                if !target.is_some_and(|target| {
                                    target.hit_id == hit_id && target.rect.contains(position)
                                }) {
                                    return false;
                                }
                            } else if bar_event.is_some() {
                                self.pressed_target = Some(PressedTarget {
                                    panel_item: None,
                                    surface_id: id.to_owned(),
                                    button,
                                    hit_id,
                                    rect: clicked_rect.unwrap_or(Rect {
                                        x: position.x - 12.0,
                                        y: position.y - 12.0,
                                        width: 24.0,
                                        height: 24.0,
                                    }),
                                });
                                self.motion.notify_bar_press(true);
                                self.mark_dirty(id);
                                return true;
                            }
                        }
                        if let Some(bar_event) = bar_event {
                            self.tooltip_output = output.clone();
                            let previous = self.panel_manager.active().cloned();
                            let tray_request = matches!(
                                bar_event,
                                BarEvent::TrayContextMenu { .. } | BarEvent::TrayActivate(_)
                            );
                            self.apply_bar_event_for(
                                &bar_cfg,
                                output.as_deref(),
                                bar_event,
                                clicked_rect,
                            );
                            if self.panel_manager.active() != previous.as_ref()
                                && self.panel_manager.active().is_some()
                            {
                                self.panel_bar = Some((out_key.to_owned(), bar_idx));
                            }
                            if tray_request
                                || self.active_tray_menu.as_ref().is_some_and(|m| !m.from_dock)
                            {
                                self.tray_bar = Some((out_key.to_owned(), bar_idx));
                            }
                            true
                        } else if !release
                            && (self.panel_manager.active().is_some()
                                || self.active_tray_menu.is_some())
                        {
                            self.close_active_panel_with_cleanup();
                            self.close_tray_menu();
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
                        let Some(entry) = self.bar_caches.get(&cache_key) else {
                            return false;
                        };
                        let hit = entry.hit_at(position);
                        let target = hit.map(|h| (h.widget, h.sub_item.clone()));
                        let source = scroll_meta.unwrap_or_default().source;
                        let accum = self.bar_scroll_accum.entry(cache_key.clone()).or_default();
                        if accum.target != target || accum.source != source {
                            *accum = BarScrollAccum {
                                target,
                                source,
                                delta: 0.0,
                            };
                        }
                        if accum.delta * dy < 0.0 {
                            accum.delta = 0.0;
                        }
                        accum.delta += dy;
                        if accum.delta.abs() < 1.0 {
                            return false;
                        }
                        let dir = accum.delta.signum();
                        accum.delta -= dir;
                        let gesture = if dir < 0.0 {
                            Gesture::ScrollUp
                        } else {
                            Gesture::ScrollDown
                        };
                        if let Some(bar_event) =
                            entry.bar.dispatch_hit(hit, position.x, position.y, gesture)
                        {
                            let clicked_rect = hit.map(|hit| hit.rect);
                            let previous = self.panel_manager.active().cloned();
                            let tray_request = matches!(
                                bar_event,
                                BarEvent::TrayContextMenu { .. } | BarEvent::TrayActivate(_)
                            );
                            self.apply_bar_event_for(
                                &bar_cfg,
                                (!out_name.is_empty()).then_some(out_name),
                                bar_event,
                                clicked_rect,
                            );
                            if self.panel_manager.active() != previous.as_ref()
                                && self.panel_manager.active().is_some()
                            {
                                self.panel_bar = Some((out_key.to_owned(), bar_idx));
                            }
                            if tray_request
                                || self.active_tray_menu.as_ref().is_some_and(|m| !m.from_dock)
                            {
                                self.tray_bar = Some((out_key.to_owned(), bar_idx));
                            }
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
                    if matches!(
                        self.panel_manager.active(),
                        Some(PanelId::Custom(name)) if name == "polkit"
                    ) {
                        self.dismiss_polkit_and_restore();
                    } else {
                        self.close_active_panel_with_cleanup();
                    }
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
                let primary_button = |button| matches!(button, 1 | 0x110);
                if self
                    .dock_drag_press
                    .as_ref()
                    .is_some_and(|drag| drag.surface_id == id)
                    && matches!(&event, InputEvent::Press { button, .. } | InputEvent::Release { button, .. }
                        if !primary_button(*button))
                {
                    return true;
                }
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
                    let popup_open = self.dock_has_open_popup(out_key);
                    let was_revealed =
                        self.dock_auto_hide_by_output.get(out_key).is_some_and(|c| {
                            c.is_visible_at(now_ms, dock_auto, dock_smart_keep, popup_open)
                        });
                    let reveal_delay_ms = if dock_auto {
                        dock_cfg.auto_hide_reveal_delay_ms.max(0) as u64
                    } else {
                        0
                    };
                    let entered = self
                        .dock_auto_hide_by_output
                        .entry(out_key.to_owned())
                        .or_default()
                        .on_enter_with_delay(now_ms, reveal_delay_ms);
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
                        let output = Self::dock_motion_output(
                            (!out_name.is_empty()).then_some(out_name),
                            &self.output_sizes,
                        );
                        self.motion
                            .notify_dock_hover_for_output(output, Some(ptr_main));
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
                    let left = self
                        .dock_auto_hide_by_output
                        .entry(out_key.to_owned())
                        .or_default()
                        .on_leave(now_ms, 0);
                    let hover_taken = self.dock_hover_by_output.remove(out_key).is_some();
                    let output = Self::dock_motion_output(
                        (!out_name.is_empty()).then_some(out_name),
                        &self.output_sizes,
                    );
                    self.motion.notify_dock_hover_for_output(output, None);
                    let changed = hover_taken || left || self.motion.has_dock_animations();
                    if changed {
                        self.mark_dirty(id);
                    }
                    return changed;
                }
                if let InputEvent::Scroll { position, dy, .. } = event {
                    if dy != 0.0 {
                        let mut dock = self.build_dock_for_output(Some(out_key));
                        if let Some(win_id) = dock.resolve_scroll_cycle(position, dy > 0.0) {
                            self.pending_focus_window = Some(win_id);
                            self.mark_dirty(id);
                            return true;
                        }
                    }
                    return false;
                }
                if let InputEvent::Release { position, button } = event {
                    let mut dock = self.build_dock_for_output(Some(out_key));
                    let _ = dock.set_hover(position);
                    let drag_press = self
                        .dock_drag_press
                        .take_if(|drag| drag.surface_id == id && primary_button(button))
                        .filter(|drag| drag.active.is_some());
                    if let Some(drag_press) = drag_press {
                        self.pressed_target.take_if(|target| {
                            target.surface_id == id && primary_button(target.button)
                        });
                        if dock.begin_drag(drag_press.app_index, drag_press.start_pos) {
                            let _ = dock.update_drag(position);
                            let _ = self.commit_dock_drag(&mut dock);
                        }
                        self.mark_dirty(id);
                        return true;
                    }
                    if self.click_on_release {
                        let Some(target) = self
                            .pressed_target
                            .take_if(|t| t.surface_id == id && t.button == button)
                        else {
                            return false;
                        };
                        if !target.rect.contains(position)
                            || dock
                                .hovered_hit_rect()
                                .is_none_or(|(hit, _)| hit != target.hit_id)
                        {
                            return false;
                        }
                        if let Some(action) = dock.click_button(position, button) {
                            match action {
                                kaze_shell_bar::dock::DockAction::LaunchOrFocus(app_id) => {
                                    self.execute_dock_primary_click(dock, &app_id);
                                }
                                kaze_shell_bar::dock::DockAction::CloseApp(app_id) => {
                                    if let Some(window_id) = self.find_dock_window_for_app(&app_id)
                                    {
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
                        if primary_button(button) {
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
                                panel_item: None,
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
                                if let Some(window_id) = self.find_dock_window_for_app(&app_id) {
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
                if from_touch && self.continue_setup_wizard_touch(&event) {
                    return true;
                }
                let wizard_touch_release = from_touch
                    && matches!(
                        event,
                        InputEvent::Release {
                            button: 1 | 0x110,
                            ..
                        }
                    )
                    && self.setup_wizard_touch.take().is_some();
                let Some(event) = self.panel_pointer_event(event) else {
                    return true;
                };
                let wizard_touch_tap =
                    wizard_touch_release || (from_touch && self.setup_wizard_touch_tap(&event));
                let is_literal_escape = matches!(
                    &event,
                    InputEvent::KeyPress { key, .. } if key == "Escape"
                );
                let is_configured_cancel = matches!(
                    &event,
                    InputEvent::KeyPress { key, modifiers }
                        if self.matches_configured_keybind(
                            kaze_config::config_types::KeybindAction::Cancel,
                            key,
                            modifiers,
                        )
                );
                if is_literal_escape || is_configured_cancel {
                    if self.try_handle_panel_escape() {
                        return true;
                    }
                    if is_configured_cancel
                        && !is_literal_escape
                        && self.panel_manager.active().is_some()
                    {
                        self.close_active_panel_with_cleanup();
                        return true;
                    }
                }
                let was_active = self.panel_manager.active().is_some();
                if self.panel_manager.dispatch(&event) {
                    if was_active && self.panel_manager.active().is_none() {
                        self.cleanup_closed_panel_state();
                    } else {
                        if self.dmenu_active {
                            self.dmenu_finished = Some(None);
                        }
                        self.session_menu.cancel_confirmation();
                        self.cancel_polkit_if_inactive();
                    }
                    self.dirty = true;
                    self.mark_panel_dirty();
                    return true;
                }
                if let Some(handled) = self.handle_panel_input(&event) {
                    let pin_drag = self.launcher_drag_source.is_some()
                        && self.panel_manager.active() == Some(&PanelId::Launcher)
                        && matches!(&event, InputEvent::Move(_) | InputEvent::Leave);
                    if !pin_drag {
                        return handled;
                    }
                }
                let parity = self.rendered_panel.is_some()
                    && self.rendered_panel.as_ref() == self.panel_manager.active();
                if parity && self.panel_slider.is_some() {
                    match event {
                        InputEvent::Release {
                            button: 1 | 0x110, ..
                        } => {
                            return self.finish_panel_slider();
                        }
                        InputEvent::Press { .. } | InputEvent::Release { .. } => return true,
                        _ => {}
                    }
                }
                let mut released_right: Option<(HitRegion, Point)> = None;
                let (pressed, parity_press) = if parity {
                    match event {
                        InputEvent::Press {
                            position,
                            button: 1 | 0x110,
                        } => {
                            if let Some(hit) = self.panel_press_hit(position).cloned() {
                                if self.try_press_scrollbar(&hit, position) {
                                    return true;
                                }
                                let native_press_release = matches!(
                                    self.panel_manager.active(),
                                    Some(PanelId::Custom(name))
                                        if matches!(
                                            name.as_str(),
                                            "color-picker"
                                                | "confirm"
                                                | "annotate"
                                                | "region-capture"
                                                | "eyedropper"
                                        )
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
                                    self.begin_panel_slider(hit);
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
                                if (self.click_on_release || wizard_touch_tap)
                                    && !native_press_release
                                    && !is_text_hit
                                    && !hit.id.starts_with("pinned-drag:")
                                {
                                    self.pressed_target = Some(PressedTarget {
                                        panel_item: self.panel_item_key(&hit.id),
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
                                    if matches!(
                                        name.as_str(),
                                        "color-picker"
                                            | "confirm"
                                            | "annotate"
                                            | "region-capture"
                                            | "eyedropper"
                                    )
                            );
                            if self.click_on_release && !native_press_release {
                                if let Some(hit) = self.panel_press_hit(position).cloned() {
                                    self.pressed_target = Some(PressedTarget {
                                        panel_item: self.panel_item_key(&hit.id),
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
                        } if (self.click_on_release || wizard_touch_tap)
                            && !matches!(
                                self.panel_manager.active(),
                                Some(PanelId::Custom(name))
                                    if matches!(
                                        name.as_str(),
                                        "color-picker"
                                            | "confirm"
                                            | "annotate"
                                            | "region-capture"
                                            | "eyedropper"
                                    )
                            ) =>
                        {
                            self.motion.notify_panel_press(false);
                            self.mark_panel_dirty();
                            let target = self
                                .pressed_target
                                .take()
                                .filter(|t| t.surface_id == "kaze-panel" && t.button == 0x110);
                            if let Some(hit) =
                                target.and_then(|t| self.panel_release_hit(t, position))
                            {
                                (Some((hit, position)), true)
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
                                    if matches!(
                                        name.as_str(),
                                        "color-picker"
                                            | "confirm"
                                            | "annotate"
                                            | "region-capture"
                                            | "eyedropper"
                                    )
                            ) =>
                        {
                            self.motion.notify_panel_press(false);
                            self.mark_panel_dirty();
                            let target = self
                                .pressed_target
                                .take()
                                .filter(|t| t.surface_id == "kaze-panel" && t.button == 0x111);
                            if let Some(hit) =
                                target.and_then(|t| self.panel_release_hit(t, position))
                            {
                                released_right = Some((hit, position));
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
                        self.begin_panel_slider(hit.clone());
                        return true;
                    }
                }
                match self.panel_manager.active().cloned() {
                    Some(PanelId::ControlCenter) | Some(PanelId::Notifications) if parity_press => {
                        if let Some((hit, _)) = released_right.as_ref() {
                            if self.handle_notification_center_secondary_hit(&hit.id) {
                                return true;
                            }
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
                            if hit.id.as_str() == "toggle:5" {
                                self.pending_power_commands
                                    .push(LivePowerCommand::CyclePowerProfile(-1));
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            let tab = match hit.id.as_str() {
                                "toggle:0" | "wifi" => Some(ControlCenterTab::Network),
                                "toggle:1" | "bluetooth" => Some(ControlCenterTab::Bluetooth),
                                "toggle:2" | "dnd" => Some(ControlCenterTab::Notifications),
                                "toggle:3" => Some(ControlCenterTab::Power),
                                "toggle:4" => Some(ControlCenterTab::Monitor),
                                "shortcut:audio" | "shortcut:mic_mute" => {
                                    Some(ControlCenterTab::Audio)
                                }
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
                            if let Some(hit_id) = self.panel_hit(position).map(|h| h.id.clone()) {
                                if self.handle_notification_center_secondary_hit(&hit_id) {
                                    return true;
                                }
                                if hit_id == "toggle:5" {
                                    self.pending_power_commands
                                        .push(LivePowerCommand::CyclePowerProfile(-1));
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                let tab = match hit_id.as_str() {
                                    "toggle:0" | "wifi" => Some(ControlCenterTab::Network),
                                    "toggle:1" | "bluetooth" => Some(ControlCenterTab::Bluetooth),
                                    "toggle:2" | "dnd" => Some(ControlCenterTab::Notifications),
                                    "toggle:3" => Some(ControlCenterTab::Power),
                                    "toggle:4" => Some(ControlCenterTab::Monitor),
                                    "shortcut:audio" | "shortcut:mic_mute" => {
                                        Some(ControlCenterTab::Audio)
                                    }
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
                        if let Some((hit, position)) = pressed.as_ref().filter(|(hit, _)| {
                            hit.id == "notification-reply-input"
                                && self.visible_notification_reply_id().is_some()
                        }) {
                            let now_ms = self.motion_elapsed_ms();
                            if let Some((_, input, _)) = &mut self.cc_reply_state {
                                let style =
                                    parity_bridge::detached_panel_style(&self.settings.config);
                                let palette = kaze_ui::Palette::from_theme_style(&self.style);
                                if panels::place_notification_reply_caret(
                                    input, hit.rect, *position, &style, &palette, now_ms,
                                ) {
                                    self.mark_panel_dirty();
                                    return true;
                                }
                            }
                        }
                        if let Some(action) = self.parity_control_action(hit_id) {
                            self.apply_control_center_action(action);
                            return true;
                        }
                        if hit_id == "sys-tool:vm" && self.vm_settings_visible() {
                            return true;
                        }
                        if let Some(id) = hit_id
                            .strip_prefix("notification:")
                            .and_then(|id| id.parse::<u32>().ok())
                        {
                            self.activate_notification_history_card(id);
                            return true;
                        }
                        return false;
                    }
                    Some(PanelId::ControlCenter) | Some(PanelId::Notifications)
                        if parity
                            && matches!(
                                &event,
                                InputEvent::Press {
                                    button: 2 | 0x112,
                                    ..
                                }
                            ) =>
                    {
                        if let InputEvent::Press { position, .. } = event {
                            if let Some(hit_id) = self.panel_hit(position).map(|h| h.id.clone()) {
                                if self.handle_notification_center_secondary_hit(&hit_id) {
                                    return true;
                                }
                            }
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
                            if let Some(result) = drive_text_input(
                                target,
                                &event,
                                now_ms,
                                self.settings.config.shell.readline_shortcuts,
                            ) {
                                if matches!(
                                    &event,
                                    InputEvent::KeyPress { key, .. }
                                        if matches!(key.as_str(), "Return" | "Enter" | "KP_Enter")
                                ) {
                                    let _ = self.parity_control_action("network-password-submit");
                                    return true;
                                }
                                if result.changed {
                                    prompt.error.clear();
                                }
                                self.dispatch_text_edit(result);
                                self.mark_panel_dirty();
                                return true;
                            }
                            if matches!(
                                &event,
                                InputEvent::KeyPress { .. } | InputEvent::TextInput(_)
                            ) {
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
                            if let Some(result) = drive_text_input(
                                &mut pair.input,
                                &event,
                                now_ms,
                                self.settings.config.shell.readline_shortcuts,
                            ) {
                                self.dispatch_text_edit(result);
                                self.mark_panel_dirty();
                                return true;
                            }
                            if matches!(
                                &event,
                                InputEvent::KeyPress { .. } | InputEvent::TextInput(_)
                            ) {
                                return true;
                            }
                        }
                        let visible_reply = self.visible_notification_reply_id();
                        if let Some(nid) = visible_reply {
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
                                self.submit_visible_notification_reply(nid);
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            if let Some((_, ref mut active_input, _)) = self.cc_reply_state {
                                if let Some(result) = drive_text_input(
                                    active_input,
                                    &event,
                                    now_ms,
                                    self.settings.config.shell.readline_shortcuts,
                                ) {
                                    self.dispatch_text_edit(result);
                                    self.dirty = true;
                                    self.mark_panel_dirty();
                                    return true;
                                }
                            }
                            if matches!(
                                &event,
                                InputEvent::KeyPress { .. } | InputEvent::TextInput(_)
                            ) {
                                return true;
                            }
                        }
                        match &event {
                            InputEvent::Scroll { position, dy, .. } if *dy != 0.0 => {
                                let Some(position) =
                                    self.rendered_panel.as_ref().and_then(|panel| {
                                        self.motion.panel_source_point(panel, *position)
                                    })
                                else {
                                    return false;
                                };
                                if let Some(hit) = self.panel_hit(position).cloned() {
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
                                let step = Self::scroll_step_px(*dy, scroll_meta, 48.0);
                                if self
                                    .cc_sidebar_rect
                                    .is_some_and(|rail| rail.contains(position))
                                {
                                    self.cc_sidebar_scroll =
                                        (self.cc_sidebar_scroll + step).clamp(0.0, 600.0);
                                } else {
                                    self.cc_scroll =
                                        (self.cc_scroll + step).clamp(0.0, self.cc_scroll_limit());
                                }
                                self.mark_panel_dirty();
                                return true;
                            }
                            InputEvent::KeyPress { key, modifiers } => {
                                let is_cc =
                                    self.panel_manager.active() == Some(&PanelId::ControlCenter);
                                let no_prompt = self.cc_network_prompt.is_none()
                                    && self.cc_bluetooth_pairing.is_none()
                                    && visible_reply.is_none();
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
                                            self.apply_control_center_action(
                                                ControlCenterAction::SwitchTab(tab),
                                            );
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
                                            self.apply_control_center_action(
                                                ControlCenterAction::SwitchTab(tabs[next]),
                                            );
                                            return true;
                                        }
                                    }
                                    "ISO_Left_Tab" | "BackTab" if is_cc => {
                                        if !tabs.is_empty() {
                                            let next = (cur + tabs.len() - 1) % tabs.len();
                                            self.apply_control_center_action(
                                                ControlCenterAction::SwitchTab(tabs[next]),
                                            );
                                            return true;
                                        }
                                    }
                                    "Page_Down" | "PageDown" | "Next" => {
                                        if is_cc && !modifiers.shift {
                                            if !tabs.is_empty() {
                                                let next = (cur + 1) % tabs.len();
                                                self.apply_control_center_action(
                                                    ControlCenterAction::SwitchTab(tabs[next]),
                                                );
                                                return true;
                                            }
                                        } else {
                                            self.cc_scroll = (self.cc_scroll + 180.0)
                                                .clamp(0.0, self.cc_scroll_limit());
                                            self.mark_panel_dirty();
                                            return true;
                                        }
                                    }
                                    "Page_Up" | "PageUp" | "Prior" => {
                                        if is_cc && !modifiers.shift {
                                            if !tabs.is_empty() {
                                                let next = (cur + tabs.len() - 1) % tabs.len();
                                                self.apply_control_center_action(
                                                    ControlCenterAction::SwitchTab(tabs[next]),
                                                );
                                                return true;
                                            }
                                        } else {
                                            self.cc_scroll = (self.cc_scroll - 180.0)
                                                .clamp(0.0, self.cc_scroll_limit());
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
                                    "Down" | "ArrowDown" | "Up" | "ArrowUp"
                                        if is_cc && self.cc_tab_hits_stale =>
                                    {
                                        return true;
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
                                                self.cc_scroll = (self.cc_scroll + 48.0)
                                                    .clamp(0.0, self.cc_scroll_limit());
                                            }
                                        } else {
                                            self.cc_scroll = (self.cc_scroll + 48.0)
                                                .clamp(0.0, self.cc_scroll_limit());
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
                                                self.cc_scroll = (self.cc_scroll - 48.0)
                                                    .clamp(0.0, self.cc_scroll_limit());
                                            }
                                        } else {
                                            self.cc_scroll = (self.cc_scroll - 48.0)
                                                .clamp(0.0, self.cc_scroll_limit());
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
                                        self.cc_scroll = self.cc_scroll_limit();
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
                            && (self.clipboard_confirm_clear.is_some()
                                || self.clipboard_confirm_delete.is_some())
                        {
                            self.clipboard_confirm_clear = None;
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
                            match self.clipboard.handle_input(event.clone()) {
                                Some(ClipboardAction::Delete(index)) => {
                                    self.request_clipboard_delete(index, false)
                                }
                                Some(ClipboardAction::Pin(index)) => {
                                    self.toggle_pin_clipboard_entry(index)
                                }
                                Some(ClipboardAction::Clear) => {
                                    self.parity_clipboard_action("clear")
                                }
                                other => other,
                            }
                        };
                        if let Some(action) = action {
                            match action {
                                ClipboardAction::CopyOnly(index)
                                | ClipboardAction::Activate(index) => {
                                    let auto_paste = matches!(action, ClipboardAction::Activate(_)) && self
                                        .settings
                                        .config
                                        .shell
                                        .clipboard_auto_paste
                                        != kaze_config::config_types::ClipboardAutoPasteMode::Off;
                                    self.pending_clipboard_ops.push(PendingClipboardOp::Copy(
                                        self.clipboard_id(index),
                                        auto_paste,
                                    ));
                                    self.panel_manager.close();
                                }
                                ClipboardAction::Close => {
                                    self.panel_manager.close();
                                }
                                ClipboardAction::Select(_)
                                | ClipboardAction::Pin(_)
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
                                let count = self.wallpaper_filtered_indices().len();
                                let config = &self.settings.config;
                                let max = self.wallpaper_grid_viewport().map_or_else(
                                    || count.div_ceil(5).saturating_sub(1),
                                    |viewport| {
                                        extras::WallpaperState::last_wheel_row(
                                            count,
                                            config.accessibility.ui_scale,
                                            config.shell.panel.wallpaper_show_names,
                                            viewport.height,
                                        )
                                    },
                                );
                                let offset = self.wallpaper_panel.scroll_offset.min(max);
                                self.wallpaper_panel.scroll_offset = scroll_index(offset, dy, max);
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
                                    self.wallpaper_reveal_selected_row();
                                    None
                                }
                                "ArrowDown" | "Down" => {
                                    let count = self.wallpaper_filtered_indices().len();
                                    if count > 0 {
                                        self.wallpaper_panel.selected =
                                            (self.wallpaper_panel.selected + 5).min(count - 1);
                                        self.wallpaper_reveal_selected_row();
                                    }
                                    None
                                }
                                "ArrowLeft" | "Left" => {
                                    self.wallpaper_panel.selected =
                                        self.wallpaper_panel.selected.saturating_sub(1);
                                    self.wallpaper_reveal_selected_row();
                                    None
                                }
                                "ArrowRight" | "Right" => {
                                    let count = self.wallpaper_filtered_indices().len();
                                    if count > 0 {
                                        self.wallpaper_panel.selected =
                                            (self.wallpaper_panel.selected + 1).min(count - 1);
                                        self.wallpaper_reveal_selected_row();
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
                                        let cur = self
                                            .wallpaper_target_path()
                                            .unwrap_or_default()
                                            .to_owned();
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
                                            &cur,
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
                                                self.wallpaper_reveal_selected_row();
                                            }
                                        }
                                    }
                                }
                                WallpaperPanelAction::CycleFillMode(mode) => {
                                    let normalized = match mode.as_str() {
                                        "fill" | "Fill" => "crop",
                                        "tile" => "repeat",
                                        other => other,
                                    };
                                    self.wallpaper_panel.fill_mode = normalized.to_owned();
                                    if self
                                        .pending_settings_patches
                                        .last()
                                        .is_none_or(|p| p.path != "wallpaper.fill_mode")
                                    {
                                        self.pending_settings_patches.push(SettingsPatch {
                                            path: "wallpaper.fill_mode".to_owned(),
                                            value: serde_json::Value::String(normalized.to_owned()),
                                        });
                                    }
                                    self.mark_wallpaper_dirty();
                                }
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
                            self.apply_scrollbar_offset(
                                "agenda-scrollbar",
                                0.0,
                                self.calendar_agenda_scroll + step,
                            );
                            return true;
                        }
                        if parity_press && hit_id.starts_with("event-link:") {
                            let Some(link) = self.calendar_link_target(hit_id) else {
                                return false;
                            };
                            let title = link.title.clone();
                            self.enqueue_copy_text(link.url.clone());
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
                        let previous_date = (
                            self.calendar.year,
                            self.calendar.month,
                            self.calendar.selected_day,
                        );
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
                            if previous_date
                                != (
                                    self.calendar.year,
                                    self.calendar.month,
                                    self.calendar.selected_day,
                                )
                            {
                                self.motion.reset_calendar_agenda_scroll();
                            }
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
                        let workspaces =
                            self.overview_workspaces_for(self.overview_capture.query());
                        let prev_selected = self.overview.selected;
                        let has_window = |id: &str| {
                            workspaces
                                .iter()
                                .flat_map(|workspace| &workspace.windows)
                                .any(|window| window.id == id)
                        };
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
                            } else if let Some(wid) = hit_id
                                .strip_prefix("overview-win-close:")
                                .filter(|id| has_window(id))
                            {
                                self.pending_close_window = Some(wid.to_owned());
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            } else if let Some(wid) = hit_id
                                .strip_prefix("overview-win:")
                                .filter(|id| has_window(id))
                            {
                                Some(OverviewAction::FocusWindow(wid.to_owned()))
                            } else {
                                hit_id
                                    .strip_prefix("overview-ws:")
                                    .and_then(|s| s.parse::<i32>().ok())
                                    .filter(|id| {
                                        workspaces.iter().any(|workspace| workspace.id == *id)
                                    })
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
                                    .filter(|id| has_window(id))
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
                            if self.overview_selection_lost
                                && matches!(key.as_str(), "Enter" | "Return" | "KP_Enter")
                            {
                                return true;
                            }
                            let digit = if (modifiers.control || modifiers.alt) && !modifiers.shift
                            {
                                let d = key.strip_prefix("KP_").unwrap_or(key.as_str());
                                (d.len() == 1 && matches!(d.as_bytes()[0], b'1'..=b'9'))
                                    .then(|| (d.as_bytes()[0] - b'1') as usize)
                            } else {
                                None
                            };
                            if let Some(idx) = digit {
                                workspaces
                                    .get(idx)
                                    .map(|ws| OverviewAction::SelectWorkspace(ws.id))
                            } else if modifiers.control
                                && !modifiers.alt
                                && matches!(key.as_str(), "w" | "W")
                            {
                                if let Some(wi) = self.overview_capture.focused_window {
                                    if let Some(ws) = workspaces.get(self.overview.selected) {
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
                                match self.overview_capture.handle_visible_input(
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
                            match self.overview_capture.handle_visible_input(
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
                                    self.pending_workspace_switch = Some(
                                        self.workspaces
                                            .iter()
                                            .find(|ws| ws.id == id)
                                            .map_or_else(|| id.to_string(), Workspace::target),
                                    );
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
                                let released_bit = match key.as_str() {
                                    "Control_L" | "Control_R" => 2,
                                    "Alt_L" | "Alt_R" | "Meta_L" | "Meta_R" => 4,
                                    "Super_L" | "Super_R" => 8,
                                    _ => 0,
                                };
                                if !self.switcher_handle_modifier_release(released_bit) {
                                    return true;
                                }
                                self.switcher_shortcut.reset();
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
                                    .panel_press_hit(*position)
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
                    Some(PanelId::Custom(name))
                        if name == "settings" && !self.vm_settings_input(&event, hit_id) =>
                    {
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
                            self.pending_settings_reset = None;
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
                                    self.cancel_session_countdown();
                                } else {
                                    self.session_keyboard_selected = false;
                                    self.panel_manager.close();
                                }
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            InputEvent::KeyPress { key, modifiers } if count > 0 => {
                                let repeat = meta == Some(InputMeta::KeyRepeat);
                                if let Some(index) = session.shortcut_index(key, modifiers) {
                                    return repeat || self.activate_session_entry_at(index);
                                }
                                if modifiers.control || modifiers.alt || modifiers.super_key {
                                    return false;
                                }
                                let current = self.session_selected_idx.min(count - 1);
                                let next = match key.as_str() {
                                    "Home" => 0,
                                    "End" => count - 1,
                                    "Tab" if modifiers.shift => {
                                        current.checked_sub(1).unwrap_or(count - 1)
                                    }
                                    "Right" | "ArrowRight" | "Tab" => (current + 1) % count,
                                    "Left" | "ArrowLeft" | "ISO_Left_Tab" => {
                                        current.checked_sub(1).unwrap_or(count - 1)
                                    }
                                    "Down" | "ArrowDown" => (current + cols) % count,
                                    "Up" | "ArrowUp" => (current + count - (cols % count)) % count,
                                    "Enter" | "Return" | "KP_Enter" if !modifiers.shift => {
                                        return repeat
                                            || self.activate_session_entry_at(
                                                self.session_selected_idx,
                                            );
                                    }
                                    _ => return false,
                                };
                                self.select_session_entry(&session, next, true);
                                return true;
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
                                self.dismiss_polkit_and_restore();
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
                                self.refresh_polkit_prompt();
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
                                self.begin_polkit_attempt();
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
                                    let secret = kaze_security::SecureBuffer::from_string(password);
                                    self.polkit.set_password("");
                                    self.refresh_polkit_prompt();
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
                                                password: secret,
                                            },
                                        );
                                        if !self.live_mode {
                                            self.polkit_cookie = None;
                                            self.polkit_authenticating = false;
                                            if let Some(prev_panel) = self
                                                .polkit_return_panel
                                                .take()
                                                .filter(|_| !self.locked)
                                            {
                                                self.open_panel_and_sync(prev_panel);
                                            } else {
                                                self.close_panel_and_sync();
                                            }
                                        }
                                    } else {
                                        self.dismiss_polkit_and_restore();
                                    }
                                }
                                PolkitAction::Cancel => {
                                    self.dismiss_polkit_and_restore();
                                }
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return true;
                        }
                        if self.polkit.selected_identity() != prev_selected.as_deref() {
                            self.begin_polkit_attempt();
                        } else if self.polkit.echo {
                            self.refresh_polkit_prompt();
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
                                    if let Some(result) = drive_text_input(
                                        &mut self.theme_hub_input,
                                        &event,
                                        now_ms,
                                        self.settings.config.shell.readline_shortcuts,
                                    ) {
                                        if self.dispatch_text_edit(result) {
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
                                if let Some(result) = drive_text_input(
                                    &mut self.theme_hub_input,
                                    &event,
                                    now_ms,
                                    self.settings.config.shell.readline_shortcuts,
                                ) {
                                    if self.dispatch_text_edit(result) {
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
                            InputEvent::TextInput(
                                TextEvent::PreeditRange { .. }
                                | TextEvent::DeleteSurrounding { .. },
                            )
                            | InputEvent::KeyPress { .. }
                                if line_edit_event(&event)
                                    || matches!(&event, InputEvent::TextInput(_)) =>
                            {
                                if let Some(edit) = drive_text_input(
                                    &mut self.keybinds_input,
                                    &event,
                                    now_ms,
                                    self.settings.config.shell.readline_shortcuts,
                                ) {
                                    if edit.changed {
                                        self.keybinds_scroll = 0.0;
                                        self.sync_keybinds_selection();
                                    }
                                    self.mark_panel_dirty();
                                    return true;
                                }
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
                                            self.keybinds_scroll = self
                                                .keybinds_scroll_for(self.keybinds_selected)
                                                .offset();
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
                    Some(PanelId::Custom(name)) if name == "vm" || self.vm_settings_visible() => {
                        let now_ms = self.motion_elapsed_ms();
                        if name == "settings" && !matches!(&event, InputEvent::Scroll { .. }) {
                            self.settings_focus = None;
                            self.settings_preedit.clear();
                        }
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
                                "filter" if self.vm_hub_tab == extras::VmHubTab::Create => {
                                    if let Some((hit, position)) = pressed.as_ref() {
                                        let embedded = (name == "settings").then(|| {
                                            parity_session::control_theme_from_config(
                                                &self.settings.config,
                                            )
                                        });
                                        let mut style = parity_bridge::extra_style(
                                            parity_bridge::detached_panel_style(
                                                &self.settings.config,
                                            ),
                                        );
                                        if let Some(theme) = embedded {
                                            style.ui_scale = theme.content_scale;
                                        }
                                        let palette = Palette::from_theme_style(&self.style);
                                        extras::place_vm_name_caret(
                                            &mut self.vm_hub_name_input,
                                            hit.rect,
                                            *position,
                                            &style,
                                            embedded,
                                            &palette,
                                            now_ms,
                                        );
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
                            InputEvent::TextInput(
                                TextEvent::PreeditRange { .. }
                                | TextEvent::DeleteSurrounding { .. },
                            )
                            | InputEvent::KeyPress { .. }
                                if self.vm_hub_tab == extras::VmHubTab::Create
                                    && (line_edit_event(&event)
                                        || matches!(&event, InputEvent::TextInput(_))) =>
                            {
                                if drive_text_input(
                                    &mut self.vm_hub_name_input,
                                    &event,
                                    now_ms,
                                    self.settings.config.shell.readline_shortcuts,
                                )
                                .is_some()
                                {
                                    self.mark_panel_dirty();
                                    return true;
                                }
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
                        let now_ms = self.motion_elapsed_ms();
                        if matches!(&event, InputEvent::KeyPress { key, modifiers }
                            if key.eq_ignore_ascii_case("f") && modifiers.control
                                && !modifiers.shift && !modifiers.alt && !modifiers.super_key)
                        {
                            self.avatar_dialog_filter.focus(true, now_ms);
                            self.mark_panel_dirty();
                            return true;
                        }
                        let edit = self
                            .avatar_dialog_filter
                            .focused()
                            .then(|| {
                                drive_text_input(
                                    &mut self.avatar_dialog_filter,
                                    &event,
                                    now_ms,
                                    false,
                                )
                            })
                            .flatten();
                        if let Some(edit) = edit {
                            if let Some(copy) = edit.clipboard {
                                self.pending_clipboard_ops
                                    .push(PendingClipboardOp::CopyText(copy));
                            }
                            if edit.changed {
                                self.avatar_filter_changed();
                            }
                            if edit.handled {
                                self.mark_panel_dirty();
                                return true;
                            }
                        }
                        if let Some((hit, position)) = pressed.as_ref() {
                            match hit.id.as_str() {
                                "search" | "search/clear" => {
                                    let bounds = if hit.id == "search" {
                                        hit.rect
                                    } else if let Some(field) =
                                        self.last_panel_hits.iter().find(|hit| hit.id == "search")
                                    {
                                        field.rect
                                    } else {
                                        return false;
                                    };
                                    if parity_session::click_file_picker_search(
                                        &mut self.avatar_dialog_filter,
                                        bounds,
                                        *position,
                                        &kaze_ui::Palette::from_theme_style(&self.style),
                                        parity_session::control_theme_from_config(
                                            &self.settings.config,
                                        ),
                                        now_ms,
                                    ) {
                                        self.avatar_filter_changed();
                                    }
                                    self.mark_panel_dirty();
                                    return true;
                                }
                                _ => {
                                    if self.avatar_dialog_filter.focused() {
                                        self.avatar_dialog_filter.focus(false, now_ms);
                                        self.mark_panel_dirty();
                                    }
                                }
                            }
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
                                        self.avatar_dialog_filter.set_value("");
                                        self.avatar_filter_changed();
                                        self.dirty = true;
                                    }
                                    return true;
                                }
                                "grid" | "list" => {
                                    self.avatar_dialog_grid = hit.id == "grid";
                                    self.update_avatar_file_scroll(|offset| offset);
                                    self.mark_panel_dirty();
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
                                                    match self.apply_avatar_selection(&chosen) {
                                                        Ok(_) => {
                                                            self.avatar_file_dialog = None;
                                                            self.panel_manager
                                                                .open(PanelId::ControlCenter);
                                                        }
                                                        Err(err) => {
                                                            self.push_transient_notification(
                                                                9954,
                                                                "Avatar".to_owned(),
                                                                "Could not apply avatar".to_owned(),
                                                                err,
                                                                Duration::from_secs(5),
                                                            );
                                                        }
                                                    }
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
                                                self.avatar_dialog_filter.set_value("");
                                                self.avatar_filter_changed();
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
                            self.update_avatar_file_scroll(|offset| offset + dy * 40.0);
                            return true;
                        }
                    }
                    Some(ref panel @ PanelId::Custom(ref name)) if name == "setup-wizard" => {
                        if let InputEvent::Scroll { position, dy, .. } = event {
                            if self.setup_file_dialog_open {
                                self.scroll_setup_files(dy);
                                self.dirty = true;
                                self.mark_panel_dirty();
                                return true;
                            }
                            let body = self.setup_wizard_body;
                            if dy != 0.0
                                && body.max_offset() > 0.0
                                && self
                                    .motion
                                    .panel_button_point(panel, position)
                                    .is_some_and(|point| body.viewport.contains(point))
                            {
                                self.update_setup_wizard_body_scroll(body.offset + dy * 40.0);
                                return true;
                            }
                        }
                        if let InputEvent::KeyPress { ref key, .. } = event {
                            let body = self.setup_wizard_body;
                            if !self.setup_file_dialog_open && body.max_offset() > 0.0 {
                                let offset = match key.as_str() {
                                    "Home" => Some(0.0),
                                    "End" => Some(body.max_offset()),
                                    "Page_Up" | "PageUp" | "Prior" => {
                                        Some(body.offset - body.viewport.height * 0.85)
                                    }
                                    "Page_Down" | "PageDown" | "Next" => {
                                        Some(body.offset + body.viewport.height * 0.85)
                                    }
                                    _ => None,
                                };
                                if let Some(offset) = offset {
                                    self.update_setup_wizard_body_scroll(offset);
                                    return true;
                                }
                            }
                        }
                        if let Some((hit, _)) = pressed {
                            match hit.id.as_str() {
                                "close" | "cancel" => {
                                    self.setup_file_dialog_open = false;
                                    self.reset_setup_wizard_body();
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
                                "file-dialog:grid" | "file-dialog:list" => {
                                    self.setup_file_dialog_grid = hit.id == "file-dialog:grid";
                                    self.scroll_setup_files(0.0);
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
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "theme.builtin".to_owned(),
                                        value: serde_json::Value::String(pal.clone()),
                                    });
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "theme.source".to_owned(),
                                        value: serde_json::Value::String("builtin".to_owned()),
                                    });
                                    let mut preview = self.settings.config.clone();
                                    preview.theme.builtin_palette = pal;
                                    preview.theme.source =
                                        kaze_config::config_types::PaletteSource::Builtin;
                                    let (style, _, dark) =
                                        LiveFeatures::resolve_theme_style_with_wallpaper(
                                            &preview,
                                            self.wallpaper_path.as_deref(),
                                        );
                                    self.style = style;
                                    self.dark_mode = dark;
                                }
                                "mode:dark" | "mode:light" | "mode:auto" => {
                                    let mode = hit.id.trim_start_matches("mode:");
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "theme.mode".to_owned(),
                                        value: serde_json::Value::String(mode.to_owned()),
                                    });
                                    let mut preview = self.settings.config.clone();
                                    preview.theme.mode = match mode {
                                        "light" => kaze_config::config_types::ThemeMode::Light,
                                        "auto" => kaze_config::config_types::ThemeMode::Auto,
                                        _ => kaze_config::config_types::ThemeMode::Dark,
                                    };
                                    let (style, _, dark) =
                                        LiveFeatures::resolve_theme_style_with_wallpaper(
                                            &preview,
                                            self.wallpaper_path.as_deref(),
                                        );
                                    self.style = style;
                                    self.dark_mode = dark;
                                }
                                "wallpaper-colors" => {
                                    self.wizard_wallpaper_colors = !self.wizard_wallpaper_colors;
                                    let src = if self.wizard_wallpaper_colors {
                                        "wallpaper"
                                    } else {
                                        "builtin"
                                    };
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "theme.source".to_owned(),
                                        value: serde_json::Value::String(src.to_owned()),
                                    });
                                }
                                id if id.starts_with("scheme:") => {
                                    let scheme = id.trim_start_matches("scheme:").to_owned();
                                    self.wizard_wallpaper_colors = true;
                                    self.settings.config.theme.wallpaper_scheme = scheme.clone();
                                    self.settings.config.theme.source =
                                        kaze_config::config_types::PaletteSource::Wallpaper;
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "theme.wallpaper_scheme".to_owned(),
                                        value: serde_json::Value::String(scheme.clone()),
                                    });
                                    self.pending_settings_patches.push(SettingsPatch {
                                        path: "theme.source".to_owned(),
                                        value: serde_json::Value::String("wallpaper".to_owned()),
                                    });
                                    let (style, _, dark) =
                                        LiveFeatures::resolve_theme_style_with_wallpaper(
                                            &self.settings.config,
                                            self.wallpaper_path.as_deref(),
                                        );
                                    self.style = style;
                                    self.dark_mode = dark;
                                }
                                "apply" => {
                                    while !self.setup_wizard.completed() {
                                        self.setup_wizard.next();
                                    }
                                    self.setup_file_dialog_open = false;
                                    self.reset_setup_wizard_body();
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
                        self.color_picker_state.theme =
                            parity_session::control_theme_from_config(&self.settings.config);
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
                        if self.handle_region_capture_input(focused.as_deref(), &event, from_touch)
                        {
                            return true;
                        }
                    }
                    Some(PanelId::Custom(name)) if name == "annotate" => {
                        if self.handle_annotation_input(&event, from_touch) {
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
                            let previous = dialog.selected.clone();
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
                            if dialog.selected != previous
                                || matches!(
                                    event,
                                    InputEvent::Press { .. } | InputEvent::Release { .. }
                                )
                            {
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
                                let target = self
                                    .panel_hit(*pos)
                                    .and_then(|hit| hit_index(&hit.id, "pinned-drop:"));
                                if self.launcher_reorder_target != target {
                                    self.launcher_reorder_target = target;
                                    self.mark_panel_dirty();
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
                                    .and_then(|hit| hit_index(&hit.id, "pinned-drop:"));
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
                        && self.launcher_context_menu_index.is_some()
                    {
                        self.set_launcher_context_menu(None);
                        self.mark_panel_dirty();
                        return true;
                    }
                    if self.launcher_context_menu_index.is_some() {
                        let scroll = &self.launcher_context_scroll;
                        let step = match &event {
                            InputEvent::Scroll { dy, .. } => {
                                Some(Self::scroll_step_px(*dy, scroll_meta, 48.0))
                            }
                            InputEvent::KeyPress { key, .. } => match key.as_str() {
                                "Page_Up" | "PageUp" | "Prior" => Some(-scroll.viewport_extent()),
                                "Page_Down" | "PageDown" | "Next" => Some(scroll.viewport_extent()),
                                _ => None,
                            },
                            _ => None,
                        };
                        if let Some(step) = step {
                            self.apply_scrollbar_offset(
                                LauncherContextMenu::SCROLLBAR,
                                0.0,
                                scroll.offset() + step,
                            );
                            return true;
                        }
                    }
                    if let InputEvent::KeyPress { key, modifiers } = &event {
                        if modifiers.control && matches!(key.as_str(), "Tab" | "ISO_Left_Tab") {
                            let backward = modifiers.shift || key == "ISO_Left_Tab";
                            let step = if backward { 2 } else { 1 };
                            self.launcher_section = (self.launcher_section + step) % 3;
                            self.set_launcher_context_menu(None);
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
                            self.set_launcher_context_menu(Some(self.launcher.selected()));
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                    if line_edit_event(&event) {
                        let now = self.motion_elapsed_ms();
                        let enabled = self.settings.config.shell.readline_shortcuts;
                        if let Some(result) =
                            drive_text_input(&mut self.launcher.text_input, &event, now, enabled)
                        {
                            self.launcher.finish_edit(result.changed);
                            if result.changed {
                                self.set_launcher_context_menu(None);
                                self.update_launcher_extras();
                            }
                            self.mark_panel_dirty();
                            return true;
                        }
                        return false;
                    }
                    let prev_query = self.launcher.query().to_owned();
                    let prev_selected = self.launcher.selected();
                    let action = if let Some((hit, _)) = released_right.as_ref() {
                        if let Some(idx) = hit_index(&hit.id, "result:") {
                            if idx < self.launcher.results().len() {
                                self.set_launcher_context_menu(
                                    (self.launcher_context_menu_index != Some(idx)).then_some(idx),
                                );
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
                                    self.set_launcher_context_menu(
                                        (self.launcher_context_menu_index != Some(idx))
                                            .then_some(idx),
                                    );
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
                            let metrics = self.launcher_list_metrics();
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
                    let selection_changed = self.launcher.selected() != prev_selected;
                    let revealed = parity
                        && self.launcher.take_selection_reveal()
                        && self.reveal_launcher_selection();
                    if query_changed || selection_changed {
                        self.set_launcher_context_menu(None);
                    }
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
                                let is_app = self
                                    .launcher_result(&id)
                                    .is_some_and(|item| item.provider_id == "Applications");
                                if let Some(entry) = self
                                    .desktop_entries
                                    .iter()
                                    .find(|e| e.path == Path::new(&id))
                                {
                                    if let Some(act) = entry.actions.first() {
                                        if self.live_mode
                                            && !cfg!(test)
                                            && spawn_desktop_entry(entry, &act.id).is_ok()
                                            && is_app
                                        {
                                            self.app_launched();
                                            self.queue_launcher_usage("Applications", &id);
                                        }
                                        if self.dmenu_active && self.dmenu_finished.is_none() {
                                            self.dmenu_finished = Some(None);
                                        }
                                        self.panel_manager.close();
                                    } else {
                                        self.set_launcher_context_menu(Some(
                                            self.launcher.selected(),
                                        ));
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
                                    self.set_launcher_context_menu(Some(self.launcher.selected()));
                                    self.mark_panel_dirty();
                                }
                            }
                            LauncherAction::Activate(id) => {
                                let result = self.launcher_result(&id).cloned();
                                let provider =
                                    result.as_ref().map_or("", |item| item.provider_id.as_str());
                                if self.dmenu_active {
                                    self.dmenu_finished = Some(Some(id));
                                    self.panel_manager.close();
                                } else if let Some(name) = provider.strip_prefix("dmenu.") {
                                    if let Some(entry) = self
                                        .settings
                                        .config
                                        .shell
                                        .launcher
                                        .dmenu
                                        .entries
                                        .iter()
                                        .find(|entry| entry.id == name)
                                    {
                                        if entry
                                            .exec
                                            .as_deref()
                                            .is_some_and(|cmd| !cmd.trim().is_empty())
                                        {
                                            self.pending_dmenu_activate = Some((
                                                provider.to_owned(),
                                                id,
                                                self.launcher_tracks_usage(provider),
                                            ));
                                        } else {
                                            self.copy_launcher_result(provider, &id, &id);
                                        }
                                    }
                                    self.panel_manager.close();
                                } else if id == "settings" {
                                    self.panel_manager.open(PanelId::Custom("settings".into()));
                                } else if id == "lock" {
                                    if !self.begin_lock(false) {
                                        self.close_active_panel_with_cleanup();
                                    }
                                } else if let Some(win_id) = id.strip_prefix("window:") {
                                    self.pending_focus_window = Some(win_id.to_owned());
                                    self.panel_manager.close();
                                } else if let Some(wp_path) = id.strip_prefix("wallpaper:") {
                                    let path = Path::new(wp_path);
                                    if path.is_file() && kaze_system::directory_scanner::DirectoryScanner::is_image_path(path) {
                                        self.queue_wallpaper_selection(None, wp_path, self.launcher_tracks_usage(provider) && provider == "Wallpaper");
                                    }
                                    self.panel_manager.close();
                                } else if let Some(cmd) = id.strip_prefix("cmd:") {
                                    let _ = crate::live_features::spawn_detached_shell_command(cmd);
                                    self.panel_manager.close();
                                } else if let Some(panel_name) = id.strip_prefix("panel:") {
                                    self.open_or_toggle_panel(false, panel_name, None, None);
                                    if provider == "Panels"
                                        && self.panel_manager.active()
                                            == Some(&parse_panel_id(panel_name))
                                    {
                                        self.queue_launcher_usage(provider, &id);
                                    }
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
                                        self.pending_clipboard_ops.push(PendingClipboardOp::Copy(
                                            self.clipboard_id(idx),
                                            false,
                                        ));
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
                                        let app_dark = LiveFeatures::resolve_app_theme_dark(
                                            &self.settings.config,
                                        );
                                        self.style = style;
                                        self.dark_mode = dark;
                                        self.trigger_theme_templates(generated, app_dark);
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
                                } else if let Some(entry) =
                                    self.desktop_entries.iter().find(|entry| {
                                        (matches!(provider, "" | "Applications")
                                            && entry.path == Path::new(&id))
                                            || result.as_ref().is_some_and(|result| {
                                                provider == "Applications"
                                                    && !result.desktop_action_id.is_empty()
                                                    && entry.path == result.desktop_entry_path
                                                    && entry.actions.iter().any(|action| {
                                                        action.id == result.desktop_action_id
                                                    })
                                            })
                                    })
                                {
                                    let action_id = result
                                        .as_ref()
                                        .map_or("", |item| item.desktop_action_id.as_str());
                                    if spawn_desktop_entry(entry, action_id).is_ok() {
                                        self.app_launched();
                                        if provider == "Applications" {
                                            self.queue_launcher_usage(provider, &id);
                                        }
                                    }
                                    self.panel_manager.close();
                                } else if let Some(result) = result.as_ref() {
                                    if let Some(glyph) = result.id.strip_prefix("emoji-") {
                                        self.copy_launcher_result("Emoji", &id, glyph);
                                    } else {
                                        let text = if !result.badge.is_empty()
                                            && matches!(provider, "emoji" | "Emoji")
                                        {
                                            &result.badge
                                        } else {
                                            result.title.strip_prefix("= ").unwrap_or(&result.title)
                                        };
                                        let effective_provider = if provider.is_empty()
                                            && result.title.starts_with("= ")
                                        {
                                            "Calculator"
                                        } else {
                                            provider
                                        };
                                        if crate::live_features::launcher_provider_supports_auto_paste(
                                            effective_provider,
                                        ) {
                                            self.copy_launcher_result(
                                                effective_provider,
                                                &id,
                                                text,
                                            );
                                        } else {
                                            self.enqueue_copy_text(text.to_owned());
                                        }
                                    }
                                    self.panel_manager.close();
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
                    if selection_changed
                        || revealed
                        || matches!(
                            event,
                            InputEvent::Move(_)
                                | InputEvent::Scroll { .. }
                                | InputEvent::TextInput(
                                    TextEvent::Preedit(_) | TextEvent::PreeditRange { .. }
                                )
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
            id if id == "kaze-lockscreen"
                || id
                    .strip_prefix("kaze-lockscreen:")
                    .is_some_and(|out| !out.is_empty()) =>
            {
                let (lock_w, lock_h) = id
                    .strip_prefix("kaze-lockscreen:")
                    .and_then(|out| self.lock_output_sizes.get(out).copied())
                    .unwrap_or((self.monitor_w, self.monitor_h));
                let grace = self.settings.config.lockscreen.grace_period_seconds;
                if self.locked && !self.lock_grace_revoked && grace > 0 {
                    if let Some(started) = self.lock_started_boottime_secs {
                        if live_session::clock_boottime_secs()
                            .checked_sub(started)
                            .is_some_and(|elapsed| elapsed < grace as u64)
                        {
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
                                self.finish_unlock_cleanup();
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
                        if self.lockscreen.authenticating
                            || self.lockscreen.auth_state
                                == kaze_shell_session::lockscreen::AuthState::Authenticating
                        {
                            return false;
                        }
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
                            || self.lockscreen.password_revealed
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
                let prev_revealed = self.lockscreen.password_revealed;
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
                            if self.lockscreen.authenticating
                                || self.lockscreen.auth_state
                                    == kaze_shell_session::lockscreen::AuthState::Authenticating
                            {
                                return false;
                            }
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
                            let password = ScrubbedSecret::new(password);
                            if self.live_mode {
                                self.lockscreen.authenticating = true;
                                self.pending_lock_password = Some(password);
                            } else {
                                match (self.password_verifier)(password.as_str()) {
                                    Ok(true) => {
                                        self.finish_unlock_cleanup();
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
                            self.lockscreen.clear_password();
                            drop(self.pending_lock_password.take());
                            self.revoke_lock_grace();
                            let _ = (self.session_runner)(SessionAction::Suspend);
                        }
                        LockScreenAction::Reboot => {
                            self.lockscreen.clear_password();
                            drop(self.pending_lock_password.take());
                            let _ = (self.session_runner)(SessionAction::Reboot);
                        }
                        LockScreenAction::Shutdown => {
                            self.lockscreen.clear_password();
                            drop(self.pending_lock_password.take());
                            let _ = (self.session_runner)(SessionAction::Shutdown);
                        }
                    }
                    if self.locked {
                        self.mark_lock_dirty();
                    }
                    return true;
                }
                if self.lockscreen.password_mask() != prev_mask
                    || self.lockscreen.auth_state != prev_state
                    || self.lockscreen.password_revealed != prev_revealed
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
                    .or_else(|| self.toast_dismiss.get(id).map(|(nid, _)| *nid))
                    .filter(|nid| self.notifications.items.iter().any(|item| item.id == *nid));
                if let Some(notif_id) = notif_id {
                    match event {
                        InputEvent::Move(position) => {
                            let now = Instant::now();
                            let hover_entered = self.hovered_toast_id != Some(notif_id);
                            if hover_entered {
                                self.hovered_toast_id = Some(notif_id);
                                self.pause_toast_expiry(notif_id, now);
                            }
                            if let Some(drag) = self.toast_drag.as_mut() {
                                if drag.notif_id == notif_id && drag.surface_id == id {
                                    let delta_x = position.x - drag.start_pos.x;
                                    let delta_y = position.y - drag.start_pos.y;
                                    if !drag.dragging
                                        && drag.initial_hit.as_deref() != Some("reply-input")
                                        && delta_x.abs() >= 8.0
                                        && delta_x.abs() >= delta_y.abs() * 0.8
                                    {
                                        drag.dragging = true;
                                    }
                                    if drag.dragging {
                                        let dt = now
                                            .saturating_duration_since(drag.last_time)
                                            .as_secs_f32()
                                            .max(0.001);
                                        let inst_vx = (position.x - drag.last_pos.x) / dt;
                                        drag.velocity_x = drag.velocity_x * 0.4 + inst_vx * 0.6;
                                        drag.dx = delta_x;
                                        drag.last_pos = position;
                                        drag.last_time = now;
                                        self.motion.set_toast_drag_for_surface(
                                            notif_id,
                                            Some(id),
                                            delta_x,
                                        );
                                        self.mark_toast_dirty();
                                        return true;
                                    }
                                }
                            }
                            let next_hit = self
                                .toast_hit_at(id, position)
                                .unwrap_or_else(|| "toast".to_owned());
                            let hit_changed = self
                                .toast_hover_hit
                                .as_ref()
                                .is_none_or(|(hid, h)| *hid != notif_id || h != &next_hit);
                            if hover_entered || hit_changed {
                                self.toast_hover_hit = Some((notif_id, next_hit));
                                self.mark_toast_dirty();
                                return true;
                            }
                        }
                        InputEvent::Leave => {
                            let mut changed = false;
                            if self
                                .toast_hover_hit
                                .as_ref()
                                .is_some_and(|(hid, _)| *hid == notif_id)
                            {
                                self.toast_hover_hit = None;
                                changed = true;
                            }
                            if self
                                .toast_drag
                                .as_ref()
                                .is_some_and(|d| d.notif_id == notif_id && d.surface_id == id)
                            {
                                if let Some(drag) = self.toast_drag.take() {
                                    changed = true;
                                    if drag.dragging {
                                        let w = self.toast_effective_width();
                                        if !touch_cancelled && drag.dx.abs() >= w * 0.28 {
                                            self.motion.begin_toast_swipe_exit(
                                                notif_id,
                                                drag.dx.signum(),
                                                drag.dx,
                                            );
                                            self.dismiss_notification(notif_id);
                                            return true;
                                        }
                                        self.motion.release_toast_drag_snap_back(
                                            notif_id,
                                            if touch_cancelled {
                                                0.0
                                            } else {
                                                drag.velocity_x
                                            },
                                        );
                                    }
                                }
                            }
                            if self.hovered_toast_id == Some(notif_id) {
                                self.hovered_toast_id = None;
                                self.resume_toast_expiry(
                                    notif_id,
                                    Instant::now(),
                                    Duration::from_millis(800),
                                );
                                changed = true;
                            }
                            if changed {
                                self.mark_toast_dirty();
                                return true;
                            }
                        }
                        InputEvent::Press {
                            position,
                            button: 1 | 0x110,
                        } => {
                            let hit_id = self.toast_hit_at(id, position);
                            let padded_close =
                                hit_id.is_none() && self.toast_dismiss_hit_at(id, position);
                            if hit_id.is_none() && !padded_close {
                                return false;
                            }
                            let now = Instant::now();
                            self.pause_toast_expiry(notif_id, now);
                            if hit_id.as_deref() == Some("close") || padded_close {
                                self.dismiss_notification(notif_id);
                                return true;
                            }
                            if hit_id.as_deref() == Some("reply-input") {
                                self.mark_toast_dirty();
                                return true;
                            }
                            self.toast_drag = Some(ToastDragState {
                                notif_id,
                                surface_id: id.to_owned(),
                                initial_hit: hit_id,
                                start_pos: position,
                                last_pos: position,
                                last_time: now,
                                dx: 0.0,
                                velocity_x: 0.0,
                                dragging: false,
                            });
                            self.mark_toast_dirty();
                            return true;
                        }
                        InputEvent::Release {
                            position,
                            button: 1 | 0x110,
                        } => {
                            if self
                                .toast_drag
                                .as_ref()
                                .is_some_and(|d| d.notif_id == notif_id && d.surface_id == id)
                            {
                                if let Some(drag) = self.toast_drag.take() {
                                    if drag.dragging {
                                        let w = self.toast_effective_width();
                                        let past_distance = drag.dx.abs() >= w * 0.30;
                                        let fast_flick = drag.dx.abs() >= 28.0
                                            && drag.velocity_x.abs() >= 450.0
                                            && drag.dx.signum() == drag.velocity_x.signum();
                                        if past_distance || fast_flick {
                                            let dir = if drag.dx.abs() > 0.1 {
                                                drag.dx.signum()
                                            } else {
                                                drag.velocity_x.signum()
                                            };
                                            self.motion
                                                .begin_toast_swipe_exit(notif_id, dir, drag.dx);
                                            self.dismiss_notification(notif_id);
                                        } else {
                                            self.motion.release_toast_drag_snap_back(
                                                notif_id,
                                                drag.velocity_x,
                                            );
                                            self.resume_toast_expiry(
                                                notif_id,
                                                Instant::now(),
                                                Duration::from_millis(800),
                                            );
                                            self.mark_toast_dirty();
                                        }
                                        return true;
                                    }
                                    let release_hit = self.toast_hit_at(id, position);
                                    let target_hit =
                                        match (drag.initial_hit.as_deref(), release_hit.as_deref())
                                        {
                                            (Some(init), Some(rel)) if init == rel => {
                                                Some(init.to_owned())
                                            }
                                            (Some("toast"), Some(_)) => Some("toast".to_owned()),
                                            _ => None,
                                        };
                                    if let Some(hit) = target_hit {
                                        return self.activate_toast_hit(notif_id, &hit);
                                    }
                                    if release_hit.is_none() {
                                        if self.hovered_toast_id == Some(notif_id) {
                                            self.hovered_toast_id = None;
                                            self.toast_hover_hit = None;
                                        }
                                        self.resume_toast_expiry(
                                            notif_id,
                                            Instant::now(),
                                            Duration::from_millis(800),
                                        );
                                    }
                                    self.mark_toast_dirty();
                                    return true;
                                }
                            }
                        }
                        InputEvent::Scroll { dx, dy, .. } => {
                            let now = Instant::now();
                            if dx.abs() > dy.abs() && dx.abs() > 0.1 {
                                let entry = self
                                    .toast_scroll_accum
                                    .entry(notif_id)
                                    .or_insert((0.0, now));
                                if now.saturating_duration_since(entry.1)
                                    > Duration::from_millis(350)
                                    || self.motion.toast_swipe_surface(notif_id) != Some(id)
                                {
                                    entry.0 = 0.0;
                                }
                                entry.0 += dx * 2.5;
                                entry.1 = now;
                                let accum = entry.0;
                                self.motion
                                    .set_toast_drag_for_surface(notif_id, Some(id), accum);
                                if accum.abs() >= 72.0 {
                                    self.motion.begin_toast_swipe_exit(
                                        notif_id,
                                        accum.signum(),
                                        accum,
                                    );
                                    self.dismiss_notification(notif_id);
                                } else {
                                    self.motion.release_toast_drag_snap_back(notif_id, 0.0);
                                    self.mark_toast_dirty();
                                }
                                return true;
                            }
                            if dy.abs() >= 0.5 {
                                let changed = if dy > 0.0 {
                                    self.toast_expanded_ids.insert(notif_id)
                                } else {
                                    self.toast_expanded_ids.remove(&notif_id)
                                };
                                if changed {
                                    self.mark_toast_dirty();
                                    return true;
                                }
                            }
                        }
                        InputEvent::Press {
                            position,
                            button: 2 | 3 | 0x111 | 0x112,
                        } => {
                            if self.toast_hit_at(id, position).is_some()
                                || self.toast_dismiss_hit_at(id, position)
                            {
                                self.dismiss_notification(notif_id);
                                return true;
                            }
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
                                    self.resume_toast_expiry(
                                        notif_id,
                                        Instant::now(),
                                        Duration::from_millis(800),
                                    );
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
                                            let resident = self
                                                .notifications
                                                .items
                                                .iter()
                                                .find(|item| item.id == nid)
                                                .is_some_and(|item| item.data.resident);
                                            self.pending_notif_actions.push((
                                                nid,
                                                action_key,
                                                input.value().to_owned(),
                                                String::new(),
                                            ));
                                            if resident {
                                                self.resume_toast_expiry(
                                                    nid,
                                                    Instant::now(),
                                                    Duration::from_millis(800),
                                                );
                                                self.mark_toast_dirty();
                                            } else {
                                                self.dismiss_notification(nid);
                                            }
                                        }
                                    }
                                    return true;
                                }
                                if let Some((_, ref mut input, _)) = self.toast_reply_state {
                                    if let Some(result) = drive_text_input(
                                        input,
                                        &event,
                                        now_ms,
                                        self.settings.config.shell.readline_shortcuts,
                                    ) {
                                        self.dispatch_text_edit(result);
                                        self.mark_toast_dirty();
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
                self.handle_region_capture_input(out, &event, from_touch)
            }
            "kaze-pin" => self.handle_pin_input(&event),
            _ => false,
        }
    }

    pub(super) fn find_dock_window_for_app(&self, app_id: &str) -> Option<String> {
        let pick_best = |matches: Vec<&LiveWindow>| -> Option<String> {
            matches
                .iter()
                .find(|w| w.focused)
                .or_else(|| matches.first())
                .map(|w| w.id.clone())
        };
        if let Some(entry) = self
            .desktop_entries
            .iter()
            .find(|entry| entry.path == Path::new(app_id) || entry.id == app_id)
        {
            let matches: Vec<&LiveWindow> = self
                .running_windows
                .iter()
                .filter(|w| {
                    w.app_id.eq_ignore_ascii_case(&entry.id)
                        || w.app_id.eq_ignore_ascii_case(&entry.name)
                        || (!entry.startup_wm_class.is_empty()
                            && w.app_id.eq_ignore_ascii_case(&entry.startup_wm_class))
                        || w.title.eq_ignore_ascii_case(&entry.name)
                })
                .collect();
            if let Some(id) = pick_best(matches) {
                return Some(id);
            }
        }
        let bare = app_id.strip_prefix("app:");
        let matches: Vec<&LiveWindow> = self
            .running_windows
            .iter()
            .filter(|w| {
                w.id == app_id
                    || w.app_id == app_id
                    || bare.is_some_and(|b| w.app_id.eq_ignore_ascii_case(b))
            })
            .collect();
        pick_best(matches)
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
            id if id.starts_with("slider:app:") => {
                if let Some(stream_id) = id
                    .strip_prefix("slider:app:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    let max_f = if self.settings.config.audio.enable_overdrive {
                        1.5
                    } else {
                        1.0
                    };
                    if let Some(stream) = self.audio_streams.iter_mut().find(|s| s.id == stream_id)
                    {
                        let next = (stream.volume + delta as f32 / 100.0).clamp(0.0, max_f);
                        stream.volume = next;
                        self.pending_audio_ops
                            .push(PendingAudioOp::StreamVolume(stream_id, next));
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return true;
                    }
                }
                false
            }
            "slider:media-seek" => {
                if self.media_length_us > 0 {
                    let step_us = i64::from(delta).saturating_mul(1_000_000);
                    self.media_position_us = self
                        .media_position_us
                        .saturating_add(step_us)
                        .clamp(0, self.media_length_us);
                    self.media_position_synced_at = Some(Instant::now());
                    self.pending_media_net
                        .push(LiveMediaNetCommand::MediaSetPositionUs(
                            self.media_position_us,
                        ));
                    self.dirty = true;
                    self.mark_panel_dirty();
                    return true;
                }
                false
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

    fn toast_effective_width(&self) -> f32 {
        (self.settings.config.notification.width.max(200) as f32
            * self.settings.config.notification.scale.max(0.5)
            * self.settings.config.accessibility.ui_scale.max(0.5))
        .max(160.0)
    }

    fn toast_hit_at(&self, surface_id: &str, position: Point) -> Option<String> {
        self.toast_hits
            .get(surface_id)
            .and_then(|(notif_id, hits)| {
                let position = self
                    .motion
                    .toast_source_point(*notif_id, surface_id, position)?;
                hits.iter()
                    .rev()
                    .find(|h| h.rect.contains(position))
                    .map(|h| h.id.clone())
            })
    }

    fn toast_dismiss_hit_at(&self, surface_id: &str, position: Point) -> bool {
        self.toast_dismiss
            .get(surface_id)
            .is_some_and(|(notif_id, rect)| {
                self.motion
                    .toast_source_point(*notif_id, surface_id, position)
                    .is_some_and(|source| rect.contains(source))
            })
    }

    fn activate_toast_hit(&mut self, notif_id: u32, hit_id: &str) -> bool {
        if hit_id == "close" {
            self.dismiss_notification(notif_id);
            return true;
        }
        if hit_id == "mute-app" {
            if let Some(app_name) = self
                .notifications
                .items
                .iter()
                .find(|item| item.id == notif_id)
                .map(|item| item.data.app_name.clone())
                .filter(|app| !app.trim().is_empty())
            {
                self.toggle_mute_notification_app(&app_name);
            }
            return true;
        }
        if hit_id == "expand" {
            if !self.toast_expanded_ids.insert(notif_id) {
                self.toast_expanded_ids.remove(&notif_id);
            }
            self.mark_toast_dirty();
            return true;
        }
        if hit_id == "group" {
            if let Some(app_lower) = self
                .notifications
                .items
                .iter()
                .find(|item| item.id == notif_id)
                .map(|item| item.data.app_name.trim().to_ascii_lowercase())
                .filter(|app| !app.is_empty())
            {
                if !self.toast_expanded_groups.insert(app_lower.clone()) {
                    self.toast_expanded_groups.remove(&app_lower);
                }
                self.mark_toast_dirty();
            }
            return true;
        }
        if hit_id == "reply-cancel" {
            self.toast_reply_state = None;
            self.resume_toast_expiry(notif_id, Instant::now(), Duration::from_millis(800));
            self.mark_toast_dirty();
            return true;
        }
        if hit_id == "reply-send" {
            if self
                .toast_reply_state
                .as_ref()
                .is_some_and(|(_, input, _)| !input.value().trim().is_empty())
            {
                if let Some((nid, input, action_key)) = self.toast_reply_state.take() {
                    let resident = self
                        .notifications
                        .items
                        .iter()
                        .find(|item| item.id == nid)
                        .is_some_and(|item| item.data.resident);
                    self.pending_notif_actions.push((
                        nid,
                        action_key,
                        input.value().to_owned(),
                        String::new(),
                    ));
                    if resident {
                        self.resume_toast_expiry(nid, Instant::now(), Duration::from_millis(800));
                        self.mark_toast_dirty();
                    } else {
                        self.dismiss_notification(nid);
                    }
                }
            }
            return true;
        }
        if hit_id == "reply-input" {
            self.mark_toast_dirty();
            return true;
        }
        let resident = self
            .notifications
            .items
            .iter()
            .find(|item| item.id == notif_id)
            .is_some_and(|item| item.data.resident);
        if let Some(action_key) = hit_id.strip_prefix("action:") {
            if let Some(code) = action_key.strip_prefix("kaze-copy-otp:") {
                if Self::is_valid_otp_code(code) {
                    self.enqueue_copy_text(code.to_owned());
                }
                if resident {
                    self.mark_toast_dirty();
                } else {
                    self.dismiss_notification(notif_id);
                }
                return true;
            }
            if action_key == "inline-reply" {
                let mut ti = TextInput::new("");
                ti.focus(true, self.motion_elapsed_ms());
                self.toast_reply_state = Some((notif_id, ti, action_key.to_owned()));
                self.pause_toast_expiry(notif_id, Instant::now());
                self.mark_toast_dirty();
                return true;
            }
            self.pending_notif_actions.push((
                notif_id,
                action_key.to_owned(),
                String::new(),
                String::new(),
            ));
            if resident {
                self.mark_toast_dirty();
            } else {
                self.dismiss_notification(notif_id);
            }
            return true;
        }
        if hit_id == "toast" {
            let item = self
                .notifications
                .items
                .iter()
                .find(|item| item.id == notif_id)
                .cloned();
            if let Some(item) = item {
                let default_action = item
                    .data
                    .actions
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .find(|[k, _]| k == "default")
                    .map(|[k, _]| k.clone());
                if let Some(key) = default_action {
                    self.pending_notif_actions
                        .push((notif_id, key, String::new(), String::new()));
                    if resident {
                        self.mark_toast_dirty();
                    } else {
                        self.dismiss_notification(notif_id);
                    }
                    return true;
                }
                if let Some(win_id) = self.find_window_for_notification(&item) {
                    self.pending_focus_window = Some(win_id);
                    if resident {
                        self.mark_toast_dirty();
                    } else {
                        self.dismiss_notification(notif_id);
                    }
                    return true;
                }
            }
            self.dismiss_notification(notif_id);
            return true;
        }
        false
    }

    fn handle_notification_center_secondary_hit(&mut self, hit_id: &str) -> bool {
        if let Some(id) = hit_id
            .strip_prefix("notification:")
            .or_else(|| hit_id.strip_prefix("notification-expand:"))
            .and_then(|s| s.parse::<u32>().ok())
        {
            self.remove_notification_from_history(id);
            return true;
        }
        if let Some(app) = hit_id.strip_prefix("notification-group:") {
            let remove_ids: Vec<u32> = self
                .notification_history
                .iter()
                .filter(|item| item.data.app_name == app)
                .map(|item| item.id)
                .collect();
            if !remove_ids.is_empty() {
                for rid in remove_ids {
                    self.remove_notification_from_history(rid);
                }
                return true;
            }
        }
        false
    }

    fn activate_notification_history_card(&mut self, id: u32) {
        let item = self
            .notification_history
            .iter()
            .find(|item| item.id == id)
            .cloned();
        if let Some(item) = item {
            let default_action = item
                .data
                .actions
                .as_chunks::<2>()
                .0
                .iter()
                .find(|[k, _]| k == "default")
                .map(|[k, _]| k.clone());
            if let Some(key) = default_action {
                self.pending_notif_actions
                    .push((id, key, String::new(), String::new()));
                if !item.data.resident {
                    self.remove_notification_from_history(id);
                }
                self.close_active_panel_with_cleanup();
                return;
            }
            if let Some(win_id) = self.find_window_for_notification(&item) {
                self.pending_focus_window = Some(win_id);
                if !item.data.resident {
                    self.remove_notification_from_history(id);
                }
                self.close_active_panel_with_cleanup();
                return;
            }
        }
        self.remove_notification_from_history(id);
    }
}

#[cfg(test)]
mod p0_lockscreen_hardening_tests {
    use super::*;
    use kaze_ui::input::Modifiers;

    #[test]
    fn handle_input_rejects_non_lockscreen_surfaces_and_allows_lockscreen_while_locked() {
        let mut state = ShellGuiState::new();
        state.settings.config.hot_corners.enabled = true;
        state.settings.config.hot_corners.delay_ms = 50;
        state.settings.config.hot_corners.top_left.action = "launcher".to_owned();
        state.toast_dismiss.insert(
            "kaze-toast".to_owned(),
            (
                42,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 240.0,
                    height: 80.0,
                },
            ),
        );
        state.toast_hits.insert(
            "kaze-toast".to_owned(),
            (
                42,
                vec![HitRegion {
                    id: "close".to_owned(),
                    rect: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 240.0,
                        height: 80.0,
                    },
                }],
            ),
        );

        assert!(state.begin_lock(false));
        state.dirty = false;
        state.dirty_all = false;
        state.dirty_surfaces.clear();

        let press = InputEvent::Press {
            position: Point { x: 12.0, y: 12.0 },
            button: 1,
        };
        let move_ev = InputEvent::Move(Point { x: 12.0, y: 12.0 });
        let esc = InputEvent::KeyPress {
            key: "Escape".to_owned(),
            modifiers: Modifiers::default(),
        };

        for surface in [
            "kaze-bar",
            "kaze-bar:DP-1",
            "kaze-dock",
            "kaze-dock:DP-1",
            "kaze-toast",
            "kaze-toast-1",
            "kaze-hot-corner-tl",
            "kaze-hot-corner-br:DP-1",
            "kaze-desktop-widgets",
            "kaze-plugin-layer",
            "kaze-panel",
            "kaze-panel-shield",
            "kaze-tray-menu",
            "kaze-tray-submenu-1",
            "kaze-tray-shield",
            "kaze-pin",
            "kaze-eyedropper:DP-1",
            "kaze-region-capture:DP-1",
            "kaze-lockscreen:",
            "kaze-lockscreen-fake",
        ] {
            assert!(
                !state.handle_input(surface, press.clone()),
                "press on {surface} must be rejected while locked"
            );
            assert!(
                !state.handle_input(surface, move_ev.clone()),
                "move on {surface} must be rejected while locked"
            );
            assert!(
                !state.handle_input(surface, esc.clone()),
                "escape on {surface} must be rejected while locked"
            );
        }
        assert!(state.hot_corner_armed.is_none());
        assert!(state.hot_corner_triggered.is_none());
        assert!(state.panel_manager.active().is_none());

        assert!(state.handle_input(
            "kaze-lockscreen",
            InputEvent::TextInput(TextEvent::Commit("a".to_owned())),
        ));
        assert_eq!(state.lockscreen.password_text(), "a");

        assert!(state.handle_input(
            "kaze-lockscreen:DP-1",
            InputEvent::TextInput(TextEvent::Commit("b".to_owned())),
        ));
        assert_eq!(state.lockscreen.password_text(), "ab");

        state.finish_unlock_cleanup();
        assert!(!state.locked);
        assert!(!state.handle_input(
            "kaze-lockscreen",
            InputEvent::TextInput(TextEvent::Commit("c".to_owned())),
        ));
        assert!(!state.handle_input(
            "kaze-lockscreen:DP-1",
            InputEvent::TextInput(TextEvent::Commit("d".to_owned())),
        ));
        assert!(state.lockscreen.password_text().is_empty());
    }

    #[test]
    fn launcher_activate_lock_runs_full_begin_lock_lifecycle() {
        let mut state = ShellGuiState::new();
        let now = Instant::now();
        let gen_before = state.lock_auth_generation;

        state.settings.config.lockscreen.enabled = true;
        state.panel_manager.open(PanelId::Launcher);
        state.launcher.set_results(vec![LauncherResult {
            id: "lock".to_owned(),
            provider_id: "session".to_owned(),
            title: "Lock".to_owned(),
            ..LauncherResult::default()
        }]);
        state.hot_corner_armed = Some((HotCornerEdge::BottomLeft, now + Duration::from_secs(5)));
        state.desktop_widgets.set_edit_mode(true);
        state.toast_reply_state = Some((3, TextInput::new("hi"), "inline-reply".to_owned()));
        state.session_countdown = Some((0, now + Duration::from_secs(5), 5.0));

        assert!(state.handle_input(
            "kaze-panel",
            InputEvent::KeyPress {
                key: "Return".to_owned(),
                modifiers: Modifiers::default(),
            },
        ));
        assert!(state.locked);
        assert!(state.lock_started_boottime_secs.is_some());
        assert_eq!(state.lock_auth_generation, gen_before.wrapping_add(1));
        assert!(state.panel_manager.active().is_none());
        assert!(state.hot_corner_armed.is_none());
        assert!(!state.desktop_widgets.is_editing());
        assert!(state.toast_reply_state.is_none());
        assert!(state.session_countdown.is_none());

        state.finish_unlock_cleanup();
        state.settings.config.lockscreen.enabled = false;
        state.panel_manager.open(PanelId::Launcher);
        state.launcher.set_results(vec![LauncherResult {
            id: "lock".to_owned(),
            provider_id: "session".to_owned(),
            title: "Lock".to_owned(),
            ..LauncherResult::default()
        }]);
        let gen_disabled = state.lock_auth_generation;

        assert!(state.handle_input(
            "kaze-panel",
            InputEvent::KeyPress {
                key: "Return".to_owned(),
                modifiers: Modifiers::default(),
            },
        ));
        assert!(!state.locked);
        assert_eq!(state.lock_auth_generation, gen_disabled);
        assert!(state.panel_manager.active().is_none());
    }

    #[test]
    fn grace_period_unlock_bumps_generation_and_clears_pending_secret() {
        let mut state = ShellGuiState::new();
        state.settings.config.lockscreen.enabled = true;
        state.settings.config.lockscreen.grace_period_seconds = 30;
        assert!(state.begin_lock(false));
        state.lock_confirmed = true;
        state.pending_suspend_after_lock = true;
        state.lockscreen_widgets_editing = true;
        state.lockscreen.authenticating = true;
        state.lockscreen.auth_state = AuthState::Authenticating;
        state.lockscreen.password_revealed = true;
        state.pending_lock_password = Some(ScrubbedSecret::new("hunter2".to_owned()));
        state.dirty = false;
        state.dirty_all = false;
        let gen_locked = state.lock_auth_generation;

        assert!(state.handle_input(
            "kaze-lockscreen",
            InputEvent::KeyPress {
                key: "space".to_owned(),
                modifiers: Modifiers::default(),
            },
        ));
        assert!(!state.locked);
        assert!(!state.lock_confirmed);
        assert!(!state.pending_suspend_after_lock);
        assert!(!state.lockscreen_widgets_editing);
        assert!(state.lock_started_boottime_secs.is_none());
        assert!(state.pending_lock_password.is_none());
        assert_eq!(state.lock_auth_generation, gen_locked.wrapping_add(1));
        assert_eq!(state.lockscreen.auth_state, AuthState::Idle);
        assert!(!state.lockscreen.authenticating);
        assert!(!state.lockscreen.password_revealed);
        assert!(state.dirty);
        assert!(state.dirty_all);

        assert!(state.begin_lock(true));
        let gen_revoked = state.lock_auth_generation;
        assert!(!state.handle_input(
            "kaze-lockscreen",
            InputEvent::KeyPress {
                key: "Shift_L".to_owned(),
                modifiers: Modifiers::default(),
            },
        ));
        assert!(state.locked);
        assert_eq!(state.lock_auth_generation, gen_revoked);
    }

    #[test]
    fn lockscreen_escape_and_ctrl_u_dirty_when_only_password_revealed_is_set() {
        let mut state = ShellGuiState::new();
        state.settings.config.lockscreen.enabled = true;
        state.settings.config.lockscreen.grace_period_seconds = 0;
        assert!(state.begin_lock(false));

        state.lockscreen.password_revealed = true;
        state.dirty = false;
        state.dirty_all = false;
        state.dirty_surfaces.clear();
        assert!(state.handle_input(
            "kaze-lockscreen",
            InputEvent::KeyPress {
                key: "Escape".to_owned(),
                modifiers: Modifiers::default(),
            },
        ));
        assert!(!state.lockscreen.password_revealed);
        assert!(state.dirty);
        assert!(state.dirty_surfaces.contains("kaze-lockscreen"));

        state.dirty = false;
        state.dirty_surfaces.clear();
        assert!(!state.handle_input(
            "kaze-lockscreen",
            InputEvent::KeyPress {
                key: "Escape".to_owned(),
                modifiers: Modifiers::default(),
            },
        ));
        assert!(!state.dirty);

        state.lockscreen.password_revealed = true;
        state.dirty = false;
        state.dirty_surfaces.clear();
        assert!(state.handle_input(
            "kaze-lockscreen",
            InputEvent::KeyPress {
                key: "u".to_owned(),
                modifiers: Modifiers {
                    control: true,
                    ..Modifiers::default()
                },
            },
        ));
        assert!(!state.lockscreen.password_revealed);
        assert!(state.dirty);
        assert!(state.dirty_surfaces.contains("kaze-lockscreen"));

        state.lockscreen.password_revealed = true;
        state.dirty = false;
        state.dirty_surfaces.clear();
        assert!(state.handle_input(
            "kaze-lockscreen",
            InputEvent::KeyPress {
                key: "u".to_owned(),
                modifiers: Modifiers {
                    control: true,
                    alt: true,
                    ..Modifiers::default()
                },
            },
        ));
        assert!(!state.lockscreen.password_revealed);
        assert!(state.dirty);
        assert!(state.dirty_surfaces.contains("kaze-lockscreen"));
    }

    #[test]
    fn grace_period_pointer_threshold_and_anti_bypass_invariants() {
        let mut state = ShellGuiState::new();
        state.settings.config.lockscreen.enabled = true;
        state.settings.config.lockscreen.grace_period_seconds = 30;

        assert!(state.begin_lock(false));
        state.pending_lock_password = Some(ScrubbedSecret::new("pending".to_owned()));
        let gen_locked = state.lock_auth_generation;

        assert!(!state.handle_input(
            "kaze-lockscreen:DP-1",
            InputEvent::Move(Point { x: 100.0, y: 100.0 }),
        ));
        assert!(state.locked);
        assert!(!state.handle_input(
            "kaze-lockscreen:DP-1",
            InputEvent::Move(Point { x: 103.0, y: 104.0 }),
        ));
        assert!(state.locked);
        assert!(state.handle_input(
            "kaze-lockscreen:DP-1",
            InputEvent::Move(Point { x: 106.0, y: 100.0 }),
        ));
        assert!(!state.locked);
        assert!(state.pending_lock_password.is_none());
        assert_eq!(state.lock_auth_generation, gen_locked.wrapping_add(1));

        assert!(state.begin_lock(false));
        state.lock_started_boottime_secs =
            Some(live_session::clock_boottime_secs().saturating_sub(60));
        assert!(state.begin_lock(false));
        assert!(!state.handle_input(
            "kaze-lockscreen",
            InputEvent::KeyPress {
                key: "Shift_L".to_owned(),
                modifiers: Modifiers::default(),
            },
        ));
        assert!(state.locked);

        state.finish_unlock_cleanup();
        assert!(state.begin_lock(true));
        state.lock_grace_revoked = false;
        assert!(!state.handle_input(
            "kaze-lockscreen",
            InputEvent::KeyPress {
                key: "Shift_L".to_owned(),
                modifiers: Modifiers::default(),
            },
        ));
        assert!(state.locked);

        state.finish_unlock_cleanup();
        assert!(state.begin_lock(false));
        state.lock_started_boottime_secs = Some(u64::MAX);
        assert!(!state.handle_input(
            "kaze-lockscreen",
            InputEvent::KeyPress {
                key: "Shift_L".to_owned(),
                modifiers: Modifiers::default(),
            },
        ));
        assert!(state.locked);
    }

    #[test]
    fn resume_without_suspend_lock_cannot_revive_grace() {
        let mut state = ShellGuiState::new();
        state.settings.config.lockscreen.enabled = true;
        state.settings.config.lockscreen.lock_before_suspend = false;
        state.settings.config.lockscreen.grace_period_seconds = 30;
        let key = || InputEvent::KeyPress {
            key: "Shift_L".to_owned(),
            modifiers: Modifiers::default(),
        };
        assert!(state.begin_lock(false));
        state.revoke_lock_grace();
        state.revoke_lock_grace();
        assert!(state.lock_grace_revoked);
        assert!(state.lock_started_boottime_secs.is_none());
        state.handle_input("kaze-lockscreen", key());
        assert!(state.locked);
        state.finish_unlock_cleanup();
        assert!(state.begin_lock(false));
        state.handle_input("kaze-lockscreen", key());
        assert!(!state.locked);
    }

    #[test]
    fn lockscreen_suspend_action_scrubs_password_and_revokes_grace() {
        fn noop_session(_action: SessionAction) -> Result<(), String> {
            Ok(())
        }

        let mut state = ShellGuiState::new();
        state.set_session_runner(noop_session);
        state.monitor_w = 1280;
        state.monitor_h = 720;
        state.settings.config.lockscreen.enabled = true;
        state.settings.config.lockscreen.grace_period_seconds = 0;

        assert!(state.begin_lock(false));
        state.lock_started_boottime_secs = Some(live_session::clock_boottime_secs());
        state.lockscreen.set_password("partial-secret");
        state.pending_lock_password = Some(ScrubbedSecret::new("queued-secret".to_owned()));

        let (_, hits) = parity_session::render_lockscreen_parity(
            &state.lock_parity_state(1280, 720),
            &kaze_ui::Palette::from_theme_style(&state.style),
        );
        let suspend_hit = hits
            .iter()
            .find(|h| h.id == "session:0")
            .expect("lockscreen suspend hit");
        assert!(state.handle_input(
            "kaze-lockscreen",
            InputEvent::Press {
                position: Point {
                    x: suspend_hit.rect.x + suspend_hit.rect.width * 0.5,
                    y: suspend_hit.rect.y + suspend_hit.rect.height * 0.5,
                },
                button: 1,
            },
        ));
        assert!(state.lockscreen.password_text().is_empty());
        assert!(state.pending_lock_password.is_none());
        assert!(state.lock_grace_revoked);
        assert!(state.lock_started_boottime_secs.is_none());
    }
}
