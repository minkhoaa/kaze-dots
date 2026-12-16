use super::*;

impl ShellGuiState {
    pub(super) fn is_scrollbar_hit_id(id: &str) -> bool {
        if matches!(id, "content-scroll" | "sidebar-scroll") {
            return true;
        }
        let base = id.strip_suffix(":track").unwrap_or(id);
        base == "scrollbar" || base == "sidebar-scrollbar" || base.ends_with("-scrollbar")
    }

    pub(super) fn cc_scroll_limit(&self) -> f32 {
        if self.panel_manager.active() == Some(&PanelId::ControlCenter)
            && self.control_center.active_tab == ControlCenterTab::Weather
        {
            return self
                .cc_weather_scroll
                .map_or(0.0, |scroll| scroll.max_offset());
        }
        self.cc_network_scroll
            .map(|scroll| scroll.max_offset())
            .or(self.cc_notification_scroll_max)
            .unwrap_or(2000.0)
    }

    fn wallpaper_scrollbar_geometry(&self) -> Option<(Rect, f32, f32, usize)> {
        let viewport = self.wallpaper_grid_viewport()?;
        let count = self.wallpaper_filtered_indices().len();
        let scale = self.settings.config.accessibility.ui_scale;
        let show_names = self.settings.config.shell.panel.wallpaper_show_names;
        let extent = extras::WallpaperState::content_extent(count, scale, show_names);
        let stride = extras::WallpaperState::row_stride(scale, show_names);
        let last_row =
            extras::WallpaperState::last_wheel_row(count, scale, show_names, viewport.height);
        Some((viewport, extent, stride, last_row))
    }

    pub(super) fn scrollbar_params_for(
        &self,
        hit_id: &str,
        hit_rect: Rect,
    ) -> Option<(Rect, f32, f32)> {
        let base_id = match hit_id {
            "content-scroll" => "settings-scrollbar",
            "sidebar-scroll" => "sidebar-scrollbar",
            _ => hit_id.strip_suffix(":track").unwrap_or(hit_id),
        };
        let track_id = format!("{base_id}:track");
        let track_rect = self
            .last_panel_hits
            .iter()
            .rev()
            .find(|h| h.id == track_id)
            .map(|h| h.rect)
            .unwrap_or_else(|| {
                if base_id == "settings-scrollbar" || base_id == "sidebar-scrollbar" {
                    Rect {
                        x: hit_rect.x,
                        y: hit_rect.y.min(72.0),
                        width: hit_rect.width,
                        height: (520.0 - hit_rect.y.min(72.0) - 16.0).max(hit_rect.height),
                    }
                } else {
                    hit_rect
                }
            });
        match self.panel_manager.active()? {
            PanelId::Launcher if base_id == LauncherContextMenu::SCROLLBAR => {
                let scroll = &self.launcher_context_scroll;
                Some((track_rect, scroll.content_extent(), scroll.offset()))
            }
            PanelId::Launcher => {
                let metrics = self.launcher_list_metrics();
                let vp = if track_rect.height >= metrics.list_viewport.height * 0.5 {
                    track_rect
                } else {
                    metrics.list_viewport
                };
                Some((vp, metrics.content_extent, self.launcher.pixel_scroll))
            }
            PanelId::ControlCenter if base_id == "network-scrollbar" => self
                .cc_network_scroll
                .map(|scroll| (scroll.viewport, scroll.extent, scroll.offset)),
            PanelId::ControlCenter if base_id == "weather-scrollbar" => self
                .cc_weather_scroll
                .map(|scroll| (scroll.viewport, scroll.extent, scroll.offset)),
            PanelId::ControlCenter | PanelId::Notifications => {
                if base_id == "sidebar-scrollbar" {
                    Some((
                        track_rect,
                        track_rect.height + 600.0,
                        self.cc_sidebar_scroll,
                    ))
                } else {
                    Some((
                        track_rect,
                        track_rect.height + self.cc_scroll_limit(),
                        self.cc_scroll,
                    ))
                }
            }
            PanelId::Custom(name) if name == "settings" && base_id != "vm-hub-scrollbar" => {
                if base_id == "sidebar-scrollbar" {
                    let (_, h) = self.settings_window_dims();
                    let vp = parity_session::settings_sidebar_viewport(h);
                    Some((
                        vp,
                        parity_session::settings_sidebar_extent(),
                        self.settings_sidebar_scroll,
                    ))
                } else {
                    let mut vp =
                        self.with_settings_layout(parity_session::settings_content_viewport);
                    vp.height = (vp.height - 8.0).max(1.0);
                    Some((vp, self.settings_content_extent(), self.settings_scroll))
                }
            }
            PanelId::Clipboard => {
                let pane = match base_id {
                    "preview-scrollbar" => self.clipboard_metrics.preview,
                    "history-scrollbar" => self.clipboard_metrics.history,
                    _ => return None,
                };
                Some((pane.viewport, pane.extent, pane.offset))
            }
            PanelId::Calendar => Some((
                track_rect,
                track_rect.height + self.calendar_agenda_max,
                self.calendar_agenda_scroll,
            )),
            PanelId::Custom(name)
                if name == "setup-wizard"
                    && !self.setup_file_dialog_open
                    && base_id == "wizard-body-scrollbar" =>
            {
                let body = self.setup_wizard_body;
                Some((body.viewport, body.extent, body.offset))
            }
            PanelId::Custom(name)
                if name == "setup-wizard"
                    && self.setup_file_dialog_open
                    && base_id == "scrollbar" =>
            {
                let (viewport, extent) = self.setup_file_scroll_geometry();
                let offset = self
                    .setup_file_dialog_scroll
                    .clamp(0.0, (extent - viewport.height).max(0.0));
                Some((viewport, extent, offset))
            }
            PanelId::Custom(name) if name == "avatar-picker" && base_id == "scrollbar" => {
                let (viewport, extent) = self.avatar_file_scroll_geometry();
                let offset = self
                    .avatar_dialog_scroll
                    .clamp(0.0, (extent - viewport.height).max(0.0));
                Some((viewport, extent, offset))
            }
            PanelId::Custom(name) if name == "wallpaper" => {
                let (viewport, extent, stride, _) = self.wallpaper_scrollbar_geometry()?;
                let max_offset = (extent - viewport.height).max(0.0);
                let offset = (self.wallpaper_panel.scroll_offset as f32 * stride).min(max_offset);
                Some((viewport, extent, offset))
            }
            PanelId::Custom(name) if name == "theme-hub" => Some((
                track_rect,
                track_rect.height + self.theme_hub_max_scroll(),
                self.theme_hub_scroll,
            )),
            PanelId::Custom(name) if name == "keybinds" => Some((
                track_rect,
                track_rect.height + self.keybinds_max_scroll(),
                self.keybinds_scroll,
            )),
            PanelId::Custom(name) if name == "vm" || self.vm_settings_visible() => Some((
                track_rect,
                track_rect.height + self.vm_hub_max_scroll(),
                self.vm_hub_scroll,
            )),
            _ => None,
        }
    }

    pub(super) fn apply_scrollbar_offset(
        &mut self,
        base_id: &str,
        _viewport_x: f32,
        next_offset: f32,
    ) -> bool {
        let next = next_offset.max(0.0);
        match self.panel_manager.active().cloned() {
            Some(PanelId::Launcher) if base_id == LauncherContextMenu::SCROLLBAR => {
                let changed = self.launcher_context_scroll.set_offset(next);
                if changed {
                    self.mark_panel_dirty();
                }
                changed
            }
            Some(PanelId::Launcher) => {
                let metrics = self.launcher_list_metrics();
                let max_scroll = (metrics.content_extent - metrics.list_viewport.height).max(0.0);
                let clamped = next.clamp(0.0, max_scroll);
                let changed = (clamped - self.launcher.pixel_scroll).abs() > 0.05;
                self.launcher.pixel_scroll = clamped;
                if changed {
                    self.mark_panel_dirty();
                }
                changed
            }
            Some(PanelId::ControlCenter) | Some(PanelId::Notifications) => {
                if base_id == "sidebar-scrollbar" {
                    let clamped = next.clamp(0.0, 600.0);
                    let changed = (clamped - self.cc_sidebar_scroll).abs() > 0.05;
                    self.cc_sidebar_scroll = clamped;
                    if changed {
                        self.mark_panel_dirty();
                    }
                    changed
                } else {
                    let clamped = next.clamp(0.0, self.cc_scroll_limit());
                    let changed = (clamped - self.cc_scroll).abs() > 0.05;
                    self.cc_scroll = clamped;
                    if changed {
                        self.mark_panel_dirty();
                    }
                    changed
                }
            }
            Some(PanelId::Custom(name)) if name == "settings" && base_id != "vm-hub-scrollbar" => {
                if base_id == "sidebar-scrollbar" {
                    let clamped = next.clamp(0.0, self.settings_sidebar_max_scroll());
                    let changed = (clamped - self.settings_sidebar_scroll).abs() > 0.05;
                    self.settings_sidebar_scroll = clamped;
                    if changed {
                        self.mark_panel_dirty();
                    }
                    changed
                } else {
                    let clamped = next.clamp(0.0, self.settings_content_max_scroll());
                    let changed = (clamped - self.settings_scroll).abs() > 0.05;
                    self.settings_scroll = clamped;
                    if changed {
                        self.mark_panel_dirty();
                    }
                    changed
                }
            }
            Some(PanelId::Clipboard) => {
                let (pane, offset) = match base_id {
                    "preview-scrollbar" => (
                        self.clipboard_metrics.preview,
                        &mut self.clipboard_preview_scroll,
                    ),
                    "history-scrollbar" => {
                        (self.clipboard_metrics.history, &mut self.clipboard_scroll)
                    }
                    _ => return false,
                };
                let clamped = next.min(pane.max_offset());
                let changed = (*offset - clamped).abs() > 0.05;
                *offset = clamped;
                if changed {
                    self.mark_panel_dirty();
                }
                changed
            }
            Some(PanelId::Calendar) => {
                let clamped = next.min(self.calendar_agenda_max);
                let changed = (clamped - self.calendar_agenda_scroll).abs() > 0.05;
                self.calendar_agenda_scroll = clamped;
                if changed {
                    self.mark_panel_dirty();
                }
                changed
            }
            Some(PanelId::Custom(name))
                if name == "setup-wizard"
                    && !self.setup_file_dialog_open
                    && base_id == "wizard-body-scrollbar" =>
            {
                self.update_setup_wizard_body_scroll(next)
            }
            Some(PanelId::Custom(name))
                if name == "setup-wizard"
                    && self.setup_file_dialog_open
                    && base_id == "scrollbar" =>
            {
                let (viewport, extent) = self.setup_file_scroll_geometry();
                let clamped = next.min((extent - viewport.height).max(0.0));
                let changed = self.setup_file_dialog_scroll != clamped;
                if changed {
                    self.setup_file_dialog_scroll = clamped;
                    self.mark_panel_dirty();
                }
                changed
            }
            Some(PanelId::Custom(name)) if name == "avatar-picker" && base_id == "scrollbar" => {
                self.update_avatar_file_scroll(|_| next)
            }
            Some(PanelId::Custom(name)) if name == "wallpaper" => {
                let Some((viewport, extent, stride, last_row)) =
                    self.wallpaper_scrollbar_geometry()
                else {
                    return false;
                };
                let max_offset = (extent - viewport.height).max(0.0);
                let next_row = if next >= max_offset {
                    last_row
                } else {
                    ((next / stride).round() as usize).min(last_row)
                };
                let changed = next_row != self.wallpaper_panel.scroll_offset;
                self.wallpaper_panel.scroll_offset = next_row;
                if changed {
                    self.mark_panel_dirty();
                }
                changed
            }
            Some(PanelId::Custom(name)) if name == "theme-hub" => {
                let clamped = next.clamp(0.0, self.theme_hub_max_scroll());
                let changed = (clamped - self.theme_hub_scroll).abs() > 0.05;
                self.theme_hub_scroll = clamped;
                if changed {
                    self.mark_panel_dirty();
                }
                changed
            }
            Some(PanelId::Custom(name)) if name == "keybinds" => {
                let clamped = next.clamp(0.0, self.keybinds_max_scroll());
                let changed = (clamped - self.keybinds_scroll).abs() > 0.05;
                self.keybinds_scroll = clamped;
                if changed {
                    self.mark_panel_dirty();
                }
                changed
            }
            Some(PanelId::Custom(name)) if name == "vm" || self.vm_settings_visible() => {
                let clamped = next.clamp(0.0, self.vm_hub_max_scroll());
                let changed = (clamped - self.vm_hub_scroll).abs() > 0.05;
                self.vm_hub_scroll = clamped;
                if changed {
                    self.mark_panel_dirty();
                }
                changed
            }
            _ => false,
        }
    }

    pub(super) fn try_press_scrollbar(&mut self, hit: &HitRegion, position: Point) -> bool {
        let id = match (hit.id.as_str(), self.panel_manager.active()) {
            ("scroll", Some(PanelId::Custom(name)))
                if name == "avatar-picker"
                    || (name == "setup-wizard" && self.setup_file_dialog_open) =>
            {
                "scrollbar:track"
            }
            (id, _) => id,
        };
        if !Self::is_scrollbar_hit_id(id) {
            return false;
        }
        let Some((viewport, extent, current_offset)) = self.scrollbar_params_for(id, hit.rect)
        else {
            return false;
        };
        let scale = if matches!(id, "network-scrollbar" | "network-scrollbar:track") {
            self.cc_network_scroll.map_or(1.0, |scroll| scroll.scale)
        } else if matches!(id, "weather-scrollbar" | "weather-scrollbar:track") {
            self.cc_weather_scroll.map_or(1.0, |scroll| scroll.scale)
        } else if self.panel_manager.active() == Some(&PanelId::Clipboard) {
            self.clipboard_metrics.scale
        } else if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if matches!(name.as_str(), "settings" | "setup-wizard" | "avatar-picker")
        ) {
            1.0
        } else {
            self.settings.config.accessibility.ui_scale.max(1.0)
        };
        let reduced_motion = !self.settings.config.shell.animation.enabled;
        let mut sb = OverlayScrollbar::default();
        sb.set_hovered(true, true);
        let Some(geom) = sb.track_and_thumb_rects(
            viewport,
            extent,
            current_offset,
            Axis::Vertical,
            false,
            scale,
        ) else {
            return false;
        };
        let max_offset = (extent - viewport.height).max(0.0);
        let track_base = match id {
            "content-scroll" => Some("settings-scrollbar"),
            "sidebar-scroll" => Some("sidebar-scrollbar"),
            other => other.strip_suffix(":track"),
        };
        if let Some(base_id) = track_base {
            if let Some(next_offset) = OverlayScrollbar::offset_for_track_press(
                position.y,
                geom,
                max_offset,
                Axis::Vertical,
            ) {
                let _ = self.apply_scrollbar_offset(base_id, viewport.x, next_offset);
                return true;
            }
            return false;
        }
        sb.press_thumb_at(position.y, current_offset, geom, reduced_motion);
        self.clear_panel_press();
        self.active_scrollbar = Some(ActiveScrollbarDrag {
            thumb_id: hit.id.clone(),
            scrollbar: sb,
            geometry: geom,
            max_offset,
        });
        self.mark_panel_dirty();
        true
    }

    pub(super) fn scroll_step_px(dy: f32, scroll_meta: Option<ScrollMeta>, step_px: f32) -> f32 {
        let continuous = scroll_meta
            .is_some_and(|m| matches!(m.source, ScrollSource::Finger | ScrollSource::Continuous));
        continuous_scroll_delta(dy, dy * 15.0, continuous, step_px)
    }

    fn scroll_item_pointer(&self, event: &InputEvent) -> Option<PanelScrollHover> {
        let panel = self.rendered_panel.as_ref()?;
        if self.locked
            || self.panel_manager.active() != Some(panel)
            || self.active_scrollbar.is_some()
            || self.pressed_target.is_some()
        {
            return None;
        }
        let position = match *event {
            InputEvent::Scroll { position, .. } if self.panel_hover.is_some() => {
                self.motion.panel_source_point(panel, position)?
            }
            InputEvent::Move(position) if self.panel_scroll_hover.is_some() => position,
            _ => return None,
        };
        let viewport = match panel {
            PanelId::Clipboard => "history",
            PanelId::Custom(name) if name == "wallpaper" => "wallpaper-grid",
            PanelId::Switcher => {
                use kaze_config::config_types::WindowSwitcherStyle;
                if matches!(
                    self.settings.config.shell.window_switcher.style,
                    WindowSwitcherStyle::Compact | WindowSwitcherStyle::Carousel
                ) && Self::switcher_card_hit(&self.panel_hit(position)?.id)
                {
                    return Some(PanelScrollHover {
                        position,
                        in_view: position,
                    });
                }
                return None;
            }
            _ => return None,
        };
        let hit = self.panel_hit(position)?;
        if hit.id != viewport
            && !hit.id.starts_with("entry:")
            && !hit.id.starts_with("wallpaper:")
            && !hit.id.starts_with("favorite:")
        {
            return None;
        }
        let view = self
            .last_panel_hits
            .iter()
            .find(|hit| hit.id == viewport)?
            .rect;
        view.contains(position).then_some(PanelScrollHover {
            position,
            in_view: Point {
                x: position.x - view.x,
                y: position.y - view.y,
            },
        })
    }

    pub(super) fn handle_panel_input(&mut self, event: &InputEvent) -> Option<bool> {
        self.panel_scroll_hover = self.scroll_item_pointer(event);
        if self.locked {
            return Some(false);
        }
        if self.rendered_panel.is_none()
            || self.rendered_panel.as_ref() != self.panel_manager.active()
        {
            return None;
        }
        match self.panel_manager.active() {
            Some(PanelId::Custom(name)) if name == "region-capture" || name == "eyedropper" => {
                return None;
            }
            Some(PanelId::Custom(name))
                if name == "annotate"
                    && self
                        .annotation_overlay
                        .as_ref()
                        .is_some_and(|o| o.has_active_gesture()) =>
            {
                return None;
            }
            Some(PanelId::Custom(name))
                if name == "color-picker" && self.color_picker_state.dragging.is_some() =>
            {
                return None;
            }
            _ => {}
        }
        if self.active_scrollbar.is_some() {
            match event {
                InputEvent::Release {
                    button: 1 | 0x110, ..
                } => {
                    if let Some(mut drag) = self.active_scrollbar.take() {
                        drag.scrollbar
                            .release_thumb(!self.settings.config.shell.animation.enabled);
                    }
                    self.mark_panel_dirty();
                    return Some(true);
                }
                InputEvent::Press { .. } | InputEvent::Release { .. } => return Some(true),
                _ => {}
            }
        }
        let position = match *event {
            InputEvent::Move(position) => Some(position),
            InputEvent::Leave => {
                self.motion.notify_panel_press(false);
                None
            }
            _ => return None,
        };
        if let (Some(drag), Some(position)) = (self.active_scrollbar.as_ref(), position) {
            let position = match self.panel_manager.active() {
                Some(panel @ PanelId::Custom(name))
                    if matches!(name.as_str(), "setup-wizard" | "avatar-picker") =>
                {
                    self.motion.panel_drag_point(panel, position)
                }
                _ => position,
            };
            if let Some(next_offset) =
                drag.scrollbar
                    .drag_thumb_to(position.y, drag.max_offset, drag.geometry)
            {
                let base_id = drag.thumb_id.clone();
                let vp_x = drag.geometry.track.x;
                let _ = self.apply_scrollbar_offset(&base_id, vp_x, next_offset);
            }
            return Some(true);
        }
        if let Some((slider, position)) = self.panel_slider.clone().zip(position) {
            self.set_panel_slider(&slider, position);
            self.mark_panel_dirty();
            return Some(true);
        }
        let hovered = position
            .and_then(|position| self.panel_hit(position))
            .map(|hit| hit.id.clone());
        let changed = self.panel_hover != hovered;
        self.panel_hover = hovered;
        if changed
            && matches!(self.panel_manager.active(), Some(PanelId::Custom(name)) if name == "session")
        {
            if let Some(index) = self
                .panel_hover
                .as_deref()
                .and_then(|id| hit_index(id, "action:"))
            {
                let session = SessionParity::from_config(&self.settings.config);
                self.select_session_entry(&session, index, false);
            }
        }
        if changed {
            self.mark_panel_dirty();
        }
        Some(changed)
    }

    pub(super) fn panel_hit(&self, position: Point) -> Option<&HitRegion> {
        let stale_cc =
            self.panel_manager.active() == Some(&PanelId::ControlCenter) && self.cc_tab_hits_stale;
        self.last_panel_hits
            .iter()
            .rev()
            .find(|hit| hit.rect.contains(position))
            .filter(|hit| {
                !stale_cc
                    || hit.id.starts_with("tab:")
                    || matches!(hit.id.as_str(), "close" | "settings" | "session" | "avatar")
            })
    }

    pub(super) fn estimate_panel_target_center(
        &self,
        active: Option<&PanelId>,
        monitor_w: u32,
        monitor_h: u32,
    ) -> Option<(f32, f32)> {
        let active = active?;
        let ctx = self.panel_manager.context();
        let (fallback_x, fallback_y) = match active {
            PanelId::Switcher | PanelId::Overview => {
                (monitor_w as f32 * 0.5, monitor_h as f32 * 0.5)
            }
            PanelId::Custom(name)
                if matches!(
                    name.as_str(),
                    "settings" | "polkit" | "confirm" | "setup-wizard" | "color-picker"
                ) =>
            {
                (monitor_w as f32 * 0.5, monitor_h as f32 * 0.5)
            }
            _ => (monitor_w as f32 * 0.5, monitor_h as f32 * 0.25),
        };
        Some((
            ctx.anchor_x.unwrap_or(fallback_x),
            ctx.anchor_y.unwrap_or(fallback_y),
        ))
    }

    pub(super) fn set_panel_slider(&mut self, hit: &HitRegion, position: Point) -> bool {
        let Some(value) = SliderMetrics::track_fraction_for_x(position.x, hit.rect, false) else {
            return false;
        };
        if let Some(stream_id) = hit
            .id
            .strip_prefix("slider:app:")
            .and_then(|s| s.parse::<u32>().ok())
        {
            self.pending_audio_ops
                .push(PendingAudioOp::StreamVolume(stream_id, value));
            if let Some(stream) = self.audio_streams.iter_mut().find(|s| s.id == stream_id) {
                stream.volume = value;
            }
            return true;
        }
        if let Some(mon_idx) = hit
            .id
            .strip_prefix("slider:monitor:")
            .and_then(|s| s.parse::<usize>().ok())
        {
            if let Some(display) = self.monitor_displays.get_mut(mon_idx) {
                if display.controllable {
                    let min_b =
                        f32::from(min_brightness_percent(&self.settings.config.brightness)) / 100.0;
                    let clamped = value.clamp(min_b, 1.0);
                    display.brightness = clamped;
                    let id = display.id.clone();
                    self.pending_monitor_brightness.push((id, clamped));
                    self.control_center.brightness = clamped;
                    self.brightness_percent = Some((clamped * 100.0).round() as u8);
                }
            }
            return true;
        }
        let max_vol = if self.settings.config.audio.enable_overdrive {
            150.0
        } else {
            100.0
        };
        match hit.id.as_str() {
            "slider:media-seek" => {
                if self.media_length_us > 0 {
                    let pos = ((value.clamp(0.0, 1.0) as f64) * (self.media_length_us as f64))
                        .round() as i64;
                    self.media_position_us = pos.clamp(0, self.media_length_us);
                    self.media_seek_preview_us = Some(self.media_position_us);
                    self.media_position_synced_at = Some(Instant::now());
                    self.pending_media_net
                        .push(LiveMediaNetCommand::MediaSetPositionUs(
                            self.media_position_us,
                        ));
                }
            }
            "slider:volume" => self.set_volume_live((value * max_vol).round() as u8),
            "slider:mic" => self.set_mic_volume_live((value * 100.0).round() as u8),
            "slider:brightness" => {
                let min_b = min_brightness_percent(&self.settings.config.brightness);
                let pct = ((value * 100.0).round() as u8).clamp(min_b, 100);
                self.set_brightness_live(pct);
            }
            "saturation-value" => {
                let sat = ((position.x - hit.rect.x) / hit.rect.width.max(1.0)).clamp(0.0, 1.0);
                let val =
                    (1.0 - (position.y - hit.rect.y) / hit.rect.height.max(1.0)).clamp(0.0, 1.0);
                self.color_picker_state.saturation = sat;
                self.color_picker_state.value = val;
                let color = self.color_picker_state.current_color();
                self.color_picker_state.apply_eyedropper_sample(color, true);
            }
            "hue" => {
                let hue = ((position.x - hit.rect.x) / hit.rect.width.max(1.0)).clamp(0.0, 1.0);
                self.color_picker_state.hue = hue;
                let color = self.color_picker_state.current_color();
                self.color_picker_state.apply_eyedropper_sample(color, true);
            }
            "opacity" => {
                let alpha = ((position.x - hit.rect.x) / hit.rect.width.max(1.0)).clamp(0.0, 1.0);
                self.color_picker_state.alpha = alpha;
                let color = self.color_picker_state.current_color();
                self.color_picker_state.apply_eyedropper_sample(color, true);
            }
            id if id.starts_with("setting:") => {
                let Some(index) = id
                    .strip_prefix("setting:")
                    .and_then(|s| s.parse::<usize>().ok())
                else {
                    return false;
                };
                let Some(path) = parity_session::setting_resolved_path_for_bar(
                    index,
                    &self.settings.config,
                    self.settings_target_bar.as_deref(),
                ) else {
                    return false;
                };
                if parity_session::setting_slider_bounds(&path).is_none() {
                    return false;
                }
                self.patch_parity_setting(&path, hit, position);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn notification_history_period(
        item: &Notification,
        now_ms: i64,
    ) -> panels::NotificationPeriod {
        let age_ms = now_ms.saturating_sub(item.received_wall_ms);
        if item.received_wall_ms <= 0 || age_ms < 86_400_000 {
            panels::NotificationPeriod::Today
        } else if age_ms < 172_800_000 {
            panels::NotificationPeriod::Yesterday
        } else {
            panels::NotificationPeriod::Older
        }
    }

    fn notification_reply_row_in_view(&self, id: u32) -> bool {
        let active = self.panel_manager.active();
        if !(active == Some(&PanelId::Notifications)
            || active == Some(&PanelId::ControlCenter)
                && self.control_center.active_tab == ControlCenterTab::Notifications)
            || self.rendered_panel.as_ref() != active
        {
            return false;
        }
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let period = self.cc_notification_period;
        let history = self.notification_history.iter().filter(|item| {
            period == panels::NotificationPeriod::All
                || Self::notification_history_period(item, now_ms) == period
        });
        let Some(item) = history.clone().find(|item| item.id == id) else {
            return false;
        };
        if !item
            .data
            .actions
            .as_chunks::<2>()
            .0
            .iter()
            .any(|[key, _]| key == "inline-reply")
        {
            return false;
        }
        fn group(item: &Notification) -> &str {
            if item.data.app_name.is_empty() {
                "General"
            } else {
                &item.data.app_name
            }
        }
        let group_name = group(item);
        !self.settings.config.notification.group_by_app
            || !self.cc_collapsed_notification_apps.contains(group_name)
            || history
                .filter(|item| group(item) == group_name)
                .nth(1)
                .is_none()
    }

    pub(super) fn visible_notification_reply_id(&self) -> Option<u32> {
        let id = self.cc_reply_state.as_ref()?.0;
        let painted_input = self
            .last_panel_hits
            .iter()
            .any(|hit| hit.id == "notification-reply-input");
        let painted_send = self.last_panel_hits.iter().any(|hit| {
            hit.id
                .strip_prefix("notification-reply-send:")
                .and_then(|id| id.parse().ok())
                == Some(id)
        });
        (painted_input && painted_send && self.notification_reply_row_in_view(id)).then_some(id)
    }

    pub(super) fn submit_visible_notification_reply(&mut self, id: u32) -> bool {
        if self.visible_notification_reply_id() != Some(id) {
            return false;
        }
        let Some((_, input, key)) = self
            .cc_reply_state
            .take_if(|(_, input, _)| !input.value().trim().is_empty())
        else {
            return false;
        };
        self.pending_notif_actions
            .push((id, key, input.value().to_owned(), String::new()));
        self.remove_notification_from_history(id);
        true
    }

    pub(super) fn parity_control_action(&mut self, id: &str) -> Option<ControlCenterAction> {
        if self.locked {
            return None;
        }
        if id == "timer-dnd-toggle" {
            self.cc_timer_dnd = !self.cc_timer_dnd;
            self.mark_panel_dirty();
            return None;
        }
        if id == "timer-toggle" {
            self.toggle_focus_timer();
            return None;
        }
        if id == "timer-stop" {
            self.stop_focus_timer();
            return None;
        }
        if let Some(mins_str) = id.strip_prefix("timer-preset:") {
            if let Ok(mins) = mins_str.parse::<u64>() {
                if (1..=1440).contains(&mins) {
                    let label = if mins <= 5 {
                        "Break"
                    } else if mins <= 15 {
                        "Sprint"
                    } else {
                        "Focus"
                    };
                    self.start_focus_timer(mins * 60, self.cc_timer_dnd, label.to_owned());
                }
            }
            return None;
        }
        if let Some(mins_str) = id.strip_prefix("timer-add:") {
            if let Ok(mins) = mins_str.parse::<u64>() {
                if (1..=120).contains(&mins) {
                    self.extend_focus_timer(mins * 60);
                }
            }
            return None;
        }
        let action = match id {
            "settings" => ControlCenterAction::OpenSettings,
            "avatar" => {
                let mut entries = Vec::new();
                let start_dir = self
                    .settings
                    .config
                    .shell
                    .avatar_path
                    .trim()
                    .strip_prefix("")
                    .filter(|p| !p.is_empty())
                    .and_then(|p| Path::new(p).parent().map(Path::to_path_buf))
                    .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
                    .unwrap_or_else(|| PathBuf::from("/"));
                if let Ok(read) = fs::read_dir(&start_dir) {
                    for ent in read.flatten() {
                        let p = ent.path();
                        if p.is_dir() {
                            if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                                entries.push(format!("{name}/"));
                            }
                        } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                            matches!(
                                e.to_ascii_lowercase().as_str(),
                                "png" | "jpg" | "jpeg" | "webp" | "avif"
                            )
                        }) {
                            if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                                entries.push(name.to_owned());
                            }
                        }
                    }
                }
                entries.sort();
                self.avatar_file_dialog = Some(kaze_shell_session::dialogs::FileDialog {
                    directory: start_dir.to_string_lossy().into_owned(),
                    entries,
                    selected: None,
                    open: true,
                });
                self.avatar_dialog_filter = TextInput::new("");
                self.avatar_dialog_selected = None;
                self.avatar_dialog_scroll = 0.0;
                self.panel_manager
                    .open(PanelId::Custom("avatar-picker".to_owned()));
                self.dirty = true;
                return None;
            }
            "power" => ControlCenterAction::OpenSession,
            "wallpaper" => {
                self.populate_wallpapers_if_needed();
                self.panel_manager.open(PanelId::Custom("wallpaper".into()));
                self.dirty = true;
                return None;
            }
            "dnd" => self.control_center.toggle(QuickToggle::Dnd),
            "wifi" => self.control_center.toggle(QuickToggle::Wifi),
            "bluetooth" => self.control_center.toggle(QuickToggle::Bluetooth),
            "audio-device:volume" => {
                self.cc_audio_menu = if self.cc_audio_menu == Some(CcAudioMenu::Output) {
                    None
                } else {
                    Some(CcAudioMenu::Output)
                };
                self.dirty = true;
                return None;
            }
            "audio-device:mic" => {
                self.cc_audio_menu = if self.cc_audio_menu == Some(CcAudioMenu::Input) {
                    None
                } else {
                    Some(CcAudioMenu::Input)
                };
                self.dirty = true;
                return None;
            }
            "audio-menu-close" => {
                self.cc_audio_menu = None;
                self.dirty = true;
                return None;
            }
            "wifi-disconnect" => {
                self.pending_media_net
                    .push(LiveMediaNetCommand::WifiDisconnect);
                self.dirty = true;
                return None;
            }
            "network-identity-input" => {
                let now_ms = self.motion_elapsed_ms();
                if let Some(ref mut p) = self.cc_network_prompt {
                    p.focus_identity = true;
                    p.username.focus(true, now_ms);
                    p.password.focus(false, now_ms);
                    self.dirty = true;
                }
                return None;
            }
            "network-password-input" => {
                let now_ms = self.motion_elapsed_ms();
                if let Some(ref mut p) = self.cc_network_prompt {
                    p.focus_identity = false;
                    p.username.focus(false, now_ms);
                    p.password.focus(true, now_ms);
                    self.dirty = true;
                }
                return None;
            }
            "network-password-reveal" => {
                if let Some(ref mut p) = self.cc_network_prompt {
                    p.revealed = !p.revealed;
                    self.dirty = true;
                }
                return None;
            }
            "network-password-cancel" => {
                if let Some(prompt) = self.cc_network_prompt.take() {
                    if !prompt.id.is_empty() {
                        self.pending_media_net
                            .push(LiveMediaNetCommand::RespondNetworkSecret {
                                id: prompt.id,
                                username: String::new(),
                                password: None,
                            });
                    }
                    self.dirty = true;
                }
                return None;
            }
            "network-password-submit" => {
                if let Some(prompt) = self.cc_network_prompt.take() {
                    let password =
                        kaze_security::SecureBuffer::from_bytes(prompt.password.value().as_bytes());
                    let username = prompt.username.value().to_owned();
                    if let Some(ap_path) = prompt.ap_path {
                        self.pending_media_net
                            .push(LiveMediaNetCommand::WifiConnect {
                                ap_path,
                                username: prompt.is_enterprise.then_some(username),
                                password: Some(password),
                            });
                    } else if !prompt.id.is_empty() {
                        self.pending_media_net
                            .push(LiveMediaNetCommand::RespondNetworkSecret {
                                id: prompt.id,
                                username,
                                password: Some(password),
                            });
                    }
                    self.dirty = true;
                }
                return None;
            }
            "bluetooth-pair-input" => {
                let now_ms = self.motion_elapsed_ms();
                if let Some(ref mut p) = self.cc_bluetooth_pairing {
                    p.input.focus(true, now_ms);
                    self.dirty = true;
                }
                return None;
            }
            "bluetooth-pair-accept" => {
                if let Some(pair) = self.cc_bluetooth_pairing.take() {
                    self.pending_media_net
                        .push(LiveMediaNetCommand::RespondBluetoothPairing {
                            id: pair.id,
                            accepted: true,
                            response: pair.input.value().to_owned(),
                        });
                    self.dirty = true;
                }
                return None;
            }
            "bluetooth-pair-reject" => {
                if let Some(pair) = self.cc_bluetooth_pairing.take() {
                    self.pending_media_net
                        .push(LiveMediaNetCommand::RespondBluetoothPairing {
                            id: pair.id,
                            accepted: false,
                            response: String::new(),
                        });
                    self.dirty = true;
                }
                return None;
            }
            "charge-threshold" => {
                if let Some(path) = self.battery_sysfs_path.clone() {
                    self.pending_power_commands
                        .push(LivePowerCommand::SetChargeThreshold {
                            path,
                            enabled: !self.charge_threshold_enabled,
                        });
                    self.dirty = true;
                }
                return None;
            }
            "cc-cal-prev" => {
                if self.cc_cal_month <= 1 {
                    self.cc_cal_month = 12;
                    self.cc_cal_year -= 1;
                } else {
                    self.cc_cal_month -= 1;
                }
                self.cc_cal_selected_day = None;
                self.cc_cal_show_hidden_past = false;
                self.dirty = true;
                return None;
            }
            "cc-cal-next" => {
                if self.cc_cal_month >= 12 {
                    self.cc_cal_month = 1;
                    self.cc_cal_year += 1;
                } else {
                    self.cc_cal_month += 1;
                }
                self.cc_cal_selected_day = None;
                self.cc_cal_show_hidden_past = false;
                self.dirty = true;
                return None;
            }
            "cc-cal-today" => {
                let (y, m, d) = current_local_ymd();
                self.cc_cal_year = y;
                self.cc_cal_month = m;
                self.cc_cal_today = Some(d);
                self.cc_cal_selected_day = Some(d);
                self.cc_cal_show_hidden_past = false;
                self.dirty = true;
                return None;
            }
            "cc-cal-toggle-past" => {
                self.cc_cal_show_hidden_past = !self.cc_cal_show_hidden_past;
                self.dirty = true;
                return None;
            }
            "weather-refresh" => {
                self.cc_weather_refresh_requested = true;
                self.dirty = true;
                return None;
            }
            "weather-forecast-mode:0" => {
                self.set_weather_forecast_mode(0);
                return None;
            }
            "weather-forecast-mode:1" => {
                self.set_weather_forecast_mode(1);
                return None;
            }
            "weather-forecast-mode" => {
                self.set_weather_forecast_mode(1 - self.cc_weather_forecast_mode.min(1));
                return None;
            }
            "bluetooth-discoverable" => {
                self.bluetooth_discoverable = !self.bluetooth_discoverable;
                self.pending_media_net
                    .push(LiveMediaNetCommand::SetBluetoothDiscoverable(
                        self.bluetooth_discoverable,
                    ));
                self.dirty = true;
                return None;
            }
            "bluetooth-scan" => {
                self.bluetooth_scanning = !self.bluetooth_scanning;
                if self.bluetooth_scanning {
                    self.bluetooth_scan_started_at = Some(Instant::now());
                } else {
                    self.bluetooth_scan_started_at = None;
                }
                self.pending_media_net
                    .push(LiveMediaNetCommand::SetBluetoothDiscovery(
                        self.bluetooth_scanning,
                    ));
                self.dirty = true;
                return None;
            }
            "wifi-scan" | "network-scan" => {
                self.network_scanning = true;
                self.network_scan_started_at = Some(Instant::now());
                self.pending_media_net.push(LiveMediaNetCommand::WifiScan);
                self.dirty = true;
                return None;
            }
            "audio-mute" => ControlCenterAction::ToggleMute,
            "mic-mute" => ControlCenterAction::ToggleMicMute,
            "clear-notifications" => ControlCenterAction::ClearNotifications,
            "media-prev" => ControlCenterAction::MediaPrev,
            "media-next" => ControlCenterAction::MediaNext,
            "media-transport" => ControlCenterAction::MediaPlayPause,
            "media-shuffle" => {
                self.pending_media_net
                    .push(LiveMediaNetCommand::MediaToggleShuffle);
                self.dirty = true;
                return None;
            }
            "media-loop" => {
                self.pending_media_net
                    .push(LiveMediaNetCommand::MediaCycleLoop);
                self.dirty = true;
                return None;
            }
            _ => {
                if let Some(stream_id) = id
                    .strip_prefix("audio-device:app:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    self.cc_audio_menu =
                        if self.cc_audio_menu == Some(CcAudioMenu::Stream(stream_id)) {
                            None
                        } else {
                            Some(CcAudioMenu::Stream(stream_id))
                        };
                    self.dirty = true;
                    return None;
                }
                if let Some(dev_id) = id
                    .strip_prefix("audio-select:output:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    self.cc_audio_menu = None;
                    self.pending_audio_ops
                        .push(PendingAudioOp::SelectOutput(dev_id));
                    self.dirty = true;
                    return None;
                }
                if let Some(dev_id) = id
                    .strip_prefix("audio-select:input:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    self.cc_audio_menu = None;
                    self.pending_audio_ops
                        .push(PendingAudioOp::SelectInput(dev_id));
                    self.dirty = true;
                    return None;
                }
                if let Some(rest) = id.strip_prefix("audio-route:") {
                    if let Some((sid_str, dev_str)) = rest.split_once(':') {
                        if let (Ok(sid), Ok(dev)) = (sid_str.parse::<u32>(), dev_str.parse::<u32>())
                        {
                            self.cc_audio_menu = None;
                            self.pending_audio_ops
                                .push(PendingAudioOp::MoveStreamOutput(sid, dev));
                            self.dirty = true;
                        }
                    }
                    return None;
                }
                if let Some(stream_id) = id
                    .strip_prefix("app-mute:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    self.pending_audio_ops
                        .push(PendingAudioOp::StreamMuteToggle(stream_id));
                    self.dirty = true;
                    return None;
                }
                if let Some(ap_id) = id.strip_prefix("ap-forget:") {
                    if let Some(ap) = self.access_points.iter().find(|a| a.id == ap_id) {
                        self.pending_media_net
                            .push(LiveMediaNetCommand::WifiForget {
                                ssid: ap.ssid.clone(),
                            });
                        self.dirty = true;
                    }
                    return None;
                }
                if let Some(ap_id) = id.strip_prefix("ap:") {
                    if let Some(ap) = self.access_points.iter().find(|ap| ap.id == ap_id) {
                        if ap.connected {
                            self.pending_media_net
                                .push(LiveMediaNetCommand::WifiDisconnect);
                        } else if ap.saved || !ap.secure {
                            self.pending_media_net
                                .push(LiveMediaNetCommand::WifiConnect {
                                    ap_path: ap_id.to_owned(),
                                    username: None,
                                    password: None,
                                });
                        } else {
                            if let Some(prev) = self.cc_network_prompt.take() {
                                if !prev.id.is_empty() {
                                    self.pending_media_net.push(
                                        LiveMediaNetCommand::RespondNetworkSecret {
                                            id: prev.id,
                                            username: String::new(),
                                            password: None,
                                        },
                                    );
                                }
                            }
                            let mut pw_input = TextInput::new("");
                            pw_input.set_password(true);
                            let mut un_input = TextInput::new("");
                            if ap.enterprise {
                                un_input.focus(true, self.motion_elapsed_ms());
                            } else {
                                pw_input.focus(true, self.motion_elapsed_ms());
                            }
                            self.cc_network_prompt = Some(CcNetworkPrompt {
                                id: String::new(),
                                title: ap.ssid.clone(),
                                subtitle: if ap.enterprise {
                                    "Enter enterprise Wi-Fi credentials".to_owned()
                                } else {
                                    "Enter Wi-Fi password".to_owned()
                                },
                                ap_path: Some(ap.id.clone()),
                                is_enterprise: ap.enterprise,
                                username: un_input,
                                password: pw_input,
                                revealed: false,
                                error: String::new(),
                                focus_identity: ap.enterprise,
                            });
                        }
                    }
                    self.dirty = true;
                    return None;
                }
                if let Some(vpn_id) = id.strip_prefix("vpn:") {
                    if let Some(vpn) = self.vpns.iter().find(|v| v.path == vpn_id) {
                        self.pending_media_net.push(LiveMediaNetCommand::VpnToggle {
                            path: vpn.path.clone(),
                            active: !vpn.active,
                        });
                        self.dirty = true;
                    }
                    return None;
                }
                if let Some(modem_id) = id.strip_prefix("modem:") {
                    if let Some(modem) = self.modems.iter().find(|m| m.id == modem_id) {
                        self.pending_media_net
                            .push(LiveMediaNetCommand::ToggleModem {
                                path: modem.id.clone(),
                                enabled: !modem.enabled,
                            });
                        self.dirty = true;
                    }
                    return None;
                }
                if let Some(dev_path) = id.strip_prefix("bluetooth-trust:") {
                    if let Some(dev) = self.bluetooth_devices.iter().find(|d| d.path == dev_path) {
                        self.pending_media_net
                            .push(LiveMediaNetCommand::BluetoothTrust {
                                path: dev.path.clone(),
                                trusted: !dev.trusted,
                            });
                        self.dirty = true;
                    }
                    return None;
                }
                if let Some(dev_path) = id.strip_prefix("bluetooth-forget:") {
                    self.pending_media_net
                        .push(LiveMediaNetCommand::BluetoothRemove(dev_path.to_owned()));
                    self.dirty = true;
                    return None;
                }
                if let Some(dev_path) = id.strip_prefix("device:") {
                    if let Some(dev) = self.bluetooth_devices.iter().find(|d| d.path == dev_path) {
                        let cmd = if dev.connected {
                            LiveMediaNetCommand::BluetoothDisconnect(dev.path.clone())
                        } else if dev.paired {
                            LiveMediaNetCommand::BluetoothConnect(dev.path.clone())
                        } else {
                            LiveMediaNetCommand::BluetoothPair(dev.path.clone())
                        };
                        self.pending_media_net.push(cmd);
                        self.dirty = true;
                    }
                    return None;
                }
                if let Some(idx) = hit_index(id, "media-player:") {
                    if let Some(player) = self.media_players.get(idx).cloned() {
                        self.media_player = player.clone();
                        self.pending_media_net
                            .push(LiveMediaNetCommand::MediaSelectPlayer(player));
                        self.dirty = true;
                    }
                    return None;
                }
                if let Some(profile) = id.strip_prefix("effects:output:") {
                    let _ = self
                        .easyeffects
                        .load_effects_profile(AudioEffectsProfileKind::Output, profile);
                    self.dirty = true;
                    return None;
                }
                if let Some(profile) = id.strip_prefix("effects:input:") {
                    let _ = self
                        .easyeffects
                        .load_effects_profile(AudioEffectsProfileKind::Input, profile);
                    self.dirty = true;
                    return None;
                }
                if let Some(nid) = id
                    .strip_prefix("notification-expand:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    if !self.cc_expanded_notifications.insert(nid) {
                        self.cc_expanded_notifications.remove(&nid);
                    }
                    self.dirty = true;
                    return None;
                }
                if let Some(nid) = id
                    .strip_prefix("notification-delete:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    self.remove_notification_from_history(nid);
                    return None;
                }
                if id == "notification-reply-input" {
                    if self.visible_notification_reply_id().is_some() {
                        let now_ms = self.motion_elapsed_ms();
                        if let Some((_, ref mut input, _)) = self.cc_reply_state {
                            input.focus(true, now_ms);
                            self.mark_panel_dirty();
                        }
                    }
                    return None;
                }
                if let Some(nid) = id
                    .strip_prefix("notification-reply-send:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    if !self.submit_visible_notification_reply(nid)
                        && self.visible_notification_reply_id() == Some(nid)
                    {
                        let now_ms = self.motion_elapsed_ms();
                        if let Some((_, ref mut input, _)) = self.cc_reply_state {
                            input.focus(true, now_ms);
                        }
                        self.mark_panel_dirty();
                    }
                    return None;
                }
                if let Some(nid) = id
                    .strip_prefix("notification-reply-cancel:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    if self.visible_notification_reply_id() == Some(nid) {
                        self.cc_reply_state = None;
                        self.mark_panel_dirty();
                    }
                    return None;
                }
                if let Some(rest) = id.strip_prefix("notification-action:") {
                    if let Some((nid_str, key)) = rest.split_once(':') {
                        if let Ok(nid) = nid_str.parse::<u32>() {
                            if let Some(code) = key.strip_prefix("kaze-copy-otp:") {
                                if Self::is_valid_otp_code(code) {
                                    self.enqueue_copy_text(code.to_owned());
                                    self.mark_panel_dirty();
                                }
                            } else if key == "inline-reply" {
                                if !self.notification_reply_row_in_view(nid) {
                                    return None;
                                }
                                let now_ms = self.motion_elapsed_ms();
                                let mut input = TextInput::new("");
                                input.focus(true, now_ms);
                                self.cc_reply_state = Some((nid, input, key.to_owned()));
                                self.mark_panel_dirty();
                            } else {
                                self.pending_notif_actions.push((
                                    nid,
                                    key.to_owned(),
                                    String::new(),
                                    String::new(),
                                ));
                                self.dirty = true;
                            }
                        }
                    }
                    return None;
                }
                if let Some(app) = id.strip_prefix("notification-group-mute:") {
                    self.toggle_mute_notification_app(app);
                    self.dirty = true;
                    self.mark_panel_dirty();
                    return None;
                }
                if let Some(app) = id.strip_prefix("notification-group-clear:") {
                    let remove_ids: Vec<u32> = self
                        .notification_history
                        .iter()
                        .filter(|item| item.data.app_name == app)
                        .map(|item| item.id)
                        .collect();
                    for rid in remove_ids {
                        self.remove_notification_from_history(rid);
                    }
                    return None;
                }
                if let Some(app) = id.strip_prefix("notification-group:") {
                    if self.cc_collapsed_notification_apps.contains(app) {
                        self.cc_collapsed_notification_apps.remove(app);
                    } else {
                        self.cc_collapsed_notification_apps.insert(app.to_owned());
                    }
                    self.dirty = true;
                    return None;
                }
                if let Some(day) = id
                    .strip_prefix("cc-cal-day:")
                    .and_then(|s| s.parse::<u8>().ok())
                {
                    self.cc_cal_selected_day = if self.cc_cal_selected_day == Some(day) {
                        None
                    } else {
                        Some(day)
                    };
                    self.cc_cal_show_hidden_past = false;
                    self.dirty = true;
                    return None;
                }
                if let Some(plugin_id) = id.strip_prefix("plugin:") {
                    let _ = self.handle_action(&format!("plugin toggle {plugin_id}"));
                    self.dirty = true;
                    return None;
                }
                if let Some(shortcut_type) = id.strip_prefix("shortcut:") {
                    match shortcut_type {
                        "dark_mode" => {
                            let next_mode = match self.settings.config.theme.mode {
                                kaze_config::config_types::ThemeMode::Dark => {
                                    kaze_config::config_types::ThemeMode::Light
                                }
                                kaze_config::config_types::ThemeMode::Light => {
                                    kaze_config::config_types::ThemeMode::Auto
                                }
                                kaze_config::config_types::ThemeMode::Auto => {
                                    kaze_config::config_types::ThemeMode::Dark
                                }
                            };
                            let mode_str = match next_mode {
                                kaze_config::config_types::ThemeMode::Dark => "dark",
                                kaze_config::config_types::ThemeMode::Light => "light",
                                kaze_config::config_types::ThemeMode::Auto => "auto",
                            };
                            self.settings.config.theme.mode = next_mode;
                            self.settings
                                .set("theme.mode", serde_json::Value::String(mode_str.to_owned()));
                            self.persist_settings_patches();
                            let (style, generated, dark) =
                                LiveFeatures::resolve_theme_style_with_wallpaper(
                                    &self.settings.config,
                                    self.wallpaper_path.as_deref(),
                                );
                            let app_dark =
                                LiveFeatures::resolve_app_theme_dark(&self.settings.config);
                            self.style = style;
                            self.dark_mode = dark;
                            self.trigger_theme_templates(generated, app_dark);
                        }
                        "audio" => {
                            self.apply_control_center_action(ControlCenterAction::ToggleMute);
                        }
                        "mic_mute" => {
                            self.apply_control_center_action(ControlCenterAction::ToggleMicMute);
                        }
                        "weather" => {
                            self.apply_control_center_action(ControlCenterAction::SwitchTab(
                                ControlCenterTab::Weather,
                            ));
                        }
                        "calendar" => {
                            self.apply_control_center_action(ControlCenterAction::SwitchTab(
                                ControlCenterTab::Calendar,
                            ));
                        }
                        "clipboard" => {
                            self.panel_manager.open(PanelId::Clipboard);
                        }
                        "session" | "power" => {
                            self.apply_control_center_action(ControlCenterAction::OpenSession);
                        }
                        "lock" => {
                            self.panel_manager.close();
                            let _ = self.handle_action("lock");
                        }
                        "wallpaper" => {
                            self.populate_wallpapers_if_needed();
                            self.panel_manager.open(PanelId::Custom("wallpaper".into()));
                        }
                        "color_picker" => {
                            self.panel_manager
                                .open(PanelId::Custom("color-picker".into()));
                        }
                        "settings" => {
                            self.panel_manager.open(PanelId::Custom("settings".into()));
                        }
                        "screenshot" => {
                            self.panel_manager.close();
                            if self.live_mode {
                                self.pending_region_capture = true;
                            } else {
                                self.pending_screenshot = Some("region".to_owned());
                            }
                        }
                        _ => {}
                    }
                    self.dirty = true;
                    return None;
                }
                if let Some(sort_key) = id.strip_prefix("sys-sort:") {
                    self.process_sort_ram = sort_key == "ram";
                    if !self.top_processes_all.is_empty() {
                        let mut rows = std::mem::take(&mut self.top_processes_all);
                        self.sort_top_processes(&mut rows);
                        self.top_processes = rows.iter().take(5).cloned().collect();
                        self.top_processes_all = rows;
                    } else {
                        let mut rows = std::mem::take(&mut self.top_processes);
                        self.sort_top_processes(&mut rows);
                        self.top_processes = rows;
                    }
                    self.dirty = true;
                    return None;
                }
                if let Some(pid) = id
                    .strip_prefix("sys-kill:")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    if !self.top_processes.iter().any(|(p, _, _, _)| *p == pid) {
                        return None;
                    }
                    let expected_starttime = self.top_process_starttimes.get(&pid).copied()?;
                    if crate::live_features::verify_and_kill_pid(pid, expected_starttime).is_ok()
                        || matches!(Path::new(&format!("/proc/{pid}")).try_exists(), Ok(false))
                    {
                        self.top_processes.retain(|(p, _, _, _)| *p != pid);
                        self.top_processes_all.retain(|(p, _, _, _)| *p != pid);
                        self.top_process_starttimes.remove(&pid);
                        self.dirty = true;
                    }
                    return None;
                }
                if let Some(tool) = id.strip_prefix("sys-tool:") {
                    match tool {
                        "btop" => {
                            self.panel_manager.close();
                            let _ = crate::live_features::spawn_detached_shell_command(
                                "kaze-tui sysmon",
                            );
                        }
                        "mirror" => {
                            let _ = self.handle_action("settings-open optimizer");
                        }
                        "vm" => {
                            self.open_or_toggle_panel(false, "vm", Some("instances"), None);
                        }
                        "theme-hub" => {
                            self.open_or_toggle_panel(false, "theme-hub", Some("styles"), None);
                        }
                        "keybinds" => {
                            self.open_or_toggle_panel(false, "keybinds", None, None);
                        }
                        _ => {}
                    }
                    self.dirty = true;
                    return None;
                }
                if let Some(rec) = id.strip_prefix("cap-record:") {
                    match rec {
                        "full" => {
                            self.panel_manager.close();
                            let _ =
                                crate::live_features::spawn_detached_shell_command("kaze-record");
                        }
                        "region" => {
                            self.panel_manager.close();
                            let _ = crate::live_features::spawn_detached_shell_command(
                                "kaze-record --region",
                            );
                        }
                        "gif" => {
                            self.panel_manager.close();
                            let _ = crate::live_features::spawn_detached_shell_command(
                                "kaze-record --gif",
                            );
                        }
                        "audio" => {
                            self.panel_manager.close();
                            let _ = crate::live_features::spawn_detached_shell_command(
                                "kaze-record --audio",
                            );
                        }
                        "stop" => {
                            let _ = crate::live_features::spawn_detached_shell_command(
                                "kaze-record stop",
                            );
                            self.capture_recording_active = false;
                            self.capture_recording_label = "Idle".to_owned();
                        }
                        _ => {}
                    }
                    self.dirty = true;
                    return None;
                }
                if let Some(disp) = id.strip_prefix("cap-display:") {
                    match disp {
                        "menu" => {
                            self.panel_manager.close();
                            let _ = crate::live_features::spawn_detached_shell_command(
                                "kaze-display --menu",
                            );
                        }
                        "present" => {
                            self.panel_manager.close();
                            let _ = crate::live_features::spawn_detached_shell_command(
                                "kaze-display present",
                            );
                        }
                        "virtual" => {
                            self.panel_manager.close();
                            let _ = crate::live_features::spawn_detached_shell_command(
                                "kaze-display virtual-share",
                            );
                        }
                        "push" => {
                            self.panel_manager.close();
                            let _ = crate::live_features::spawn_detached_shell_command(
                                "kaze-display toggle-window-share",
                            );
                        }
                        "preview" => {
                            self.panel_manager.close();
                            let _ = crate::live_features::spawn_detached_shell_command(
                                "kaze-display toggle-preview",
                            );
                        }
                        "stop" => {
                            let _ = crate::live_features::spawn_detached_shell_command(
                                "kaze-display stop-virtual; kaze-display stop-present",
                            );
                            self.capture_sharing_active = false;
                            self.capture_sharing_label = "Idle".to_owned();
                        }
                        _ => {}
                    }
                    self.dirty = true;
                    return None;
                }
                if let Some(shot) = id.strip_prefix("cap-shot:") {
                    match shot {
                        "full" => {
                            self.panel_manager.close();
                            self.pending_screenshot_delay_ms = 180;
                            self.pending_screenshot = Some("fullscreen".to_owned());
                        }
                        "region" => {
                            self.panel_manager.close();
                            if self.live_mode {
                                self.pending_region_capture = true;
                            } else {
                                self.pending_screenshot = Some("region".to_owned());
                            }
                        }
                        "window" => {
                            self.panel_manager.close();
                            self.pending_screenshot_delay_ms = 180;
                            self.pending_screenshot = Some("window".to_owned());
                        }
                        "color" => {
                            self.panel_manager
                                .open(PanelId::Custom("color-picker".into()));
                        }
                        _ => {}
                    }
                    self.dirty = true;
                    return None;
                }
                if let Some(index) = hit_index(id, "profile:") {
                    let fallback = ["power-saver", "balanced", "performance"];
                    let name = self
                        .power_profiles
                        .get(index)
                        .map(String::as_str)
                        .or_else(|| fallback.get(index).copied())?;
                    return Some(ControlCenterAction::SetPowerProfile(name.to_owned()));
                }
                if let Some(index) = hit_index(id, "notification-filter:") {
                    self.cc_notification_period = match index {
                        1 => panels::NotificationPeriod::Today,
                        2 => panels::NotificationPeriod::Yesterday,
                        3 => panels::NotificationPeriod::Older,
                        _ => panels::NotificationPeriod::All,
                    };
                    self.cc_scroll = 0.0;
                    self.dirty = true;
                    return None;
                }
                if let Some(index) = hit_index(id, "screen-time-range:") {
                    self.cc_screen_time_range = index.min(2);
                    self.dirty = true;
                    return None;
                }
                if let Some(tab) = id.strip_prefix("tab:").and_then(ControlCenterTab::parse) {
                    ControlCenterAction::SwitchTab(tab)
                } else {
                    let toggle = [
                        QuickToggle::Wifi,
                        QuickToggle::Bluetooth,
                        QuickToggle::Dnd,
                        QuickToggle::Caffeine,
                        QuickToggle::NightLight,
                        QuickToggle::PowerProfile,
                    ]
                    .get(hit_index(id, "toggle:")?)
                    .copied()?;
                    self.control_center.toggle(toggle)
                }
            }
        };
        Some(action)
    }

    fn set_weather_forecast_mode(&mut self, mode: usize) {
        if self.cc_weather_forecast_mode != mode {
            self.cc_weather_forecast_mode = mode;
            self.cc_weather_scroll = None;
            self.cc_scroll = 0.0;
            self.motion.snap_cc_scroll(0.0);
            self.active_scrollbar = None;
            self.mark_panel_dirty();
        }
    }

    pub(super) fn set_control_center_active_tab(&mut self, tab: ControlCenterTab) {
        if self.control_center.active_tab != tab {
            self.control_center.active_tab = tab;
            self.cc_keyboard_focused_hit = None;
            self.cc_tab_hits_stale = true;
            self.cc_notification_scroll_max = None;
            self.cc_network_scroll = None;
            self.cc_weather_scroll = None;
            self.cc_scroll = 0.0;
            self.motion.snap_cc_scroll(0.0);
            self.panel_slider = None;
            self.media_seek_preview_us = None;
            self.active_scrollbar = None;
            self.clear_panel_press();
            self.mark_panel_dirty();
        }
    }

    pub(super) fn apply_control_center_action(&mut self, action: ControlCenterAction) {
        match action {
            ControlCenterAction::SwitchTab(tab) => {
                self.set_control_center_active_tab(tab);
                self.panel_manager.set_page(Some(tab.id().to_owned()));
                self.on_cc_tab_entered(tab);
            }
            ControlCenterAction::ToggleMute => self.toggle_mute_live(),
            ControlCenterAction::ToggleMicMute => self.toggle_mic_mute_live(),
            ControlCenterAction::SetPowerProfile(profile) => {
                self.power_profile = profile.clone();
                self.pending_power_commands
                    .push(LivePowerCommand::SetPowerProfile(profile));
            }
            ControlCenterAction::ClearNotifications => {
                self.notifications.items.clear();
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
            ControlCenterAction::ToggleNightLightForced => {
                self.nightlight_forced = !self.nightlight_forced;
                self.nightlight_active |= self.nightlight_forced;
                self.control_center.night_light = self.nightlight_active;
                self.control_center.nightlight_forced = self.nightlight_forced;
                self.pending_gamma_sync = true;
            }
            ControlCenterAction::Toggle(QuickToggle::PowerProfile, _enabled) => {
                let next = match self.power_profile.as_str() {
                    "power-saver" => "balanced",
                    "balanced" => "performance",
                    _ => "power-saver",
                };
                self.power_profile = next.to_owned();
                self.control_center.power_profile = next != "balanced";
                self.pending_power_commands
                    .push(LivePowerCommand::SetPowerProfile(next.to_owned()));
            }
            ControlCenterAction::Toggle(QuickToggle::Wifi, enabled) => {
                self.pending_media_net
                    .push(LiveMediaNetCommand::SetWifiEnabled(enabled));
            }
            ControlCenterAction::Toggle(QuickToggle::Bluetooth, enabled) => {
                self.bluetooth_powered = enabled;
                self.pending_media_net
                    .push(LiveMediaNetCommand::SetBluetoothPowered(enabled));
            }
            ControlCenterAction::Toggle(QuickToggle::Dnd, enabled) => {
                self.set_dnd_state(enabled, true);
            }
            ControlCenterAction::Toggle(QuickToggle::NightLight, enabled) => {
                self.nightlight_active = enabled;
                self.nightlight_forced &= enabled;
                self.control_center.nightlight_forced = self.nightlight_forced;
                self.pending_gamma_sync = true;
            }
            ControlCenterAction::Toggle(QuickToggle::Caffeine, enabled) => {
                self.caffeine_active = enabled;
                self.pending_power_commands
                    .push(LivePowerCommand::SetCaffeine(enabled));
            }
            ControlCenterAction::Volume(value) => {
                self.set_volume_live((value * 100.0).round() as u8)
            }
            ControlCenterAction::MicVolume(value) => {
                self.set_mic_volume_live((value * 100.0).round() as u8)
            }
            ControlCenterAction::Brightness(value) => {
                self.set_brightness_live((value * 100.0).round() as u8)
            }
            ControlCenterAction::MediaPlayPause => self
                .pending_media_net
                .push(LiveMediaNetCommand::MediaPlayPause),
            ControlCenterAction::MediaNext => {
                self.pending_media_net.push(LiveMediaNetCommand::MediaNext)
            }
            ControlCenterAction::MediaPrev => {
                self.pending_media_net.push(LiveMediaNetCommand::MediaPrev)
            }
            ControlCenterAction::OpenSettings => {
                self.panel_manager.open(PanelId::Custom("settings".into()));
            }
            ControlCenterAction::OpenSession => {
                self.panel_manager.open(PanelId::Custom("session".into()));
            }
        }
        self.dirty = true;
    }

    pub(super) fn dismiss_notification(&mut self, id: u32) {
        self.notifications.dismiss(id);
        self.clear_toast_interaction_for(id);
        if !self.settings.config.notification.keep_dismissed_in_history {
            self.notification_history.retain(|item| item.id != id);
            if self
                .cc_reply_state
                .as_ref()
                .is_some_and(|(nid, _, _)| *nid == id)
            {
                self.cc_reply_state = None;
            }
            self.cc_expanded_notifications.remove(&id);
        }
        self.pending_notification_ops
            .push(NotificationSyncOp::Dismiss(id));
        self.dirty = true;
        self.mark_toast_dirty();
        self.mark_bar_dirty();
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Notifications | PanelId::ControlCenter)
        ) {
            self.mark_panel_dirty();
        }
    }

    pub(super) fn remove_notification_from_history(&mut self, id: u32) {
        self.notifications.dismiss(id);
        self.clear_toast_interaction_for(id);
        if self
            .cc_reply_state
            .as_ref()
            .is_some_and(|(nid, _, _)| *nid == id)
        {
            self.cc_reply_state = None;
        }
        self.cc_expanded_notifications.remove(&id);
        self.notification_history.retain(|item| item.id != id);
        self.pending_notification_ops
            .push(NotificationSyncOp::RemoveHistory(id));
        self.dirty = true;
        self.mark_toast_dirty();
        self.mark_bar_dirty();
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Notifications | PanelId::ControlCenter)
        ) {
            self.mark_panel_dirty();
        }
    }

    pub(super) fn launcher_list_metrics(&self) -> panels::LauncherLayoutMetrics {
        let (width, height) = self.last_panel_monitor;
        parity_bridge::launcher_metrics_for_sized(
            &self.settings.config,
            &self.launcher_categories(),
            self.launcher_section,
            self.launcher.results().len(),
            Some(self.panel_max_body_size(width, height)),
        )
    }

    pub(super) fn reveal_launcher_selection(&mut self) -> bool {
        let metrics = self.launcher_list_metrics();
        let row = self.launcher.selected() / metrics.cols.max(1);
        let mut scroll = ScrollState::default();
        scroll.set_extents(metrics.list_viewport.height, metrics.content_extent);
        scroll.set_offset(self.launcher.pixel_scroll);
        scroll.scroll_into_view(row as f32 * metrics.stride, metrics.row_height, 0.0);
        let changed = self.launcher.pixel_scroll != scroll.offset();
        self.launcher.pixel_scroll = scroll.offset();
        changed
    }

    pub(super) fn set_launcher_context_menu(&mut self, index: Option<usize>) {
        if let Some(idx) = index {
            self.launcher.select_visible_result(idx);
        }
        self.launcher_context_menu_index = index;
        self.launcher_context_scroll = ScrollState::default();
        self.active_scrollbar
            .take_if(|drag| drag.thumb_id == LauncherContextMenu::SCROLLBAR);
    }

    pub(super) fn parity_launcher_action(&mut self, id: &str) -> Option<LauncherAction> {
        if self.locked {
            return None;
        }
        if id == "ctx:close" {
            self.set_launcher_context_menu(None);
            self.dirty = true;
            return None;
        }
        if let Some(ctx_idx) = self.launcher_context_menu_index {
            if id == "ctx:launch" {
                self.set_launcher_context_menu(None);
                let res_id = self.launcher.results().get(ctx_idx)?.id.clone();
                return Some(LauncherAction::Activate(res_id));
            }
            if let Some(action_id) = id.strip_prefix("ctx:action:") {
                if !action_id.is_empty() {
                    if let Some(result) = self.launcher.results().get(ctx_idx) {
                        let res_id = result.id.clone();
                        if let Some(entry) = self
                            .desktop_entries
                            .iter()
                            .find(|e| e.path == Path::new(&res_id))
                            .cloned()
                        {
                            if entry.actions.iter().any(|a| a.id == action_id) {
                                if spawn_desktop_entry(&entry, action_id).is_ok()
                                    && result.provider_id == "Applications"
                                {
                                    self.queue_launcher_usage("Applications", &res_id);
                                }
                                self.set_launcher_context_menu(None);
                                self.close_active_panel_with_cleanup();
                                return None;
                            }
                        }
                    }
                }
            }
            if id == "ctx:pin" || id == "ctx:move-up" || id == "ctx:move-down" {
                if let Some(res_id) = self.launcher.results().get(ctx_idx).map(|r| r.id.clone()) {
                    let pin_key = self
                        .desktop_entries
                        .iter()
                        .find(|e| e.path == Path::new(&res_id))
                        .map_or_else(|| res_id.clone(), |e| e.id.clone());
                    let pinned = &mut self.settings.config.shell.launcher.pinned;
                    match id {
                        "ctx:pin" => {
                            if let Some(pos) =
                                pinned.iter().position(|p| p == &pin_key || p == &res_id)
                            {
                                pinned.remove(pos);
                            } else {
                                pinned.push(pin_key);
                            }
                        }
                        "ctx:move-up" => {
                            if let Some(pos) =
                                pinned.iter().position(|p| p == &pin_key || p == &res_id)
                            {
                                if pos > 0 {
                                    pinned.swap(pos, pos - 1);
                                }
                            }
                        }
                        "ctx:move-down" => {
                            if let Some(pos) =
                                pinned.iter().position(|p| p == &pin_key || p == &res_id)
                            {
                                if pos + 1 < pinned.len() {
                                    pinned.swap(pos, pos + 1);
                                }
                            }
                        }
                        _ => {}
                    }
                    let next_pinned = self.settings.config.shell.launcher.pinned.clone();
                    self.pending_settings_patches.push(SettingsPatch {
                        path: "shell.launcher.pinned".to_owned(),
                        value: serde_json::Value::Array(
                            next_pinned
                                .into_iter()
                                .map(serde_json::Value::String)
                                .collect(),
                        ),
                    });
                    self.persist_settings_patches();
                    self.set_launcher_context_menu(None);
                    self.sync_launcher_from_config();
                    self.dirty = true;
                }
                return None;
            }
        }
        if let Some(prov_id) = id.strip_prefix("provider:") {
            let prefix = if let Some((_, _, pfx, _, _)) = self
                .launcher_dmenu_overview
                .iter()
                .find(|(pid, _, _, _, _)| pid == prov_id)
            {
                format!("{pfx} ")
            } else {
                let resolved = crate::live_features::launcher_provider_prefix_for(
                    &self.settings.config.shell.launcher,
                    prov_id,
                );
                if resolved.is_empty() {
                    crate::live_features::launcher_common_prefix(
                        &self.settings.config.shell.launcher,
                    )
                    .to_owned()
                } else {
                    format!("{resolved} ")
                }
            };
            self.launcher.search(prefix);
            self.launcher_section = 0;
            self.update_launcher_extras();
            self.dirty = true;
            return None;
        }
        match id {
            "settings" => self.apply_control_center_action(ControlCenterAction::OpenSettings),
            "power" => self.apply_control_center_action(ControlCenterAction::OpenSession),
            "search:clear" | "search/clear" => {
                self.launcher.search("");
                self.set_launcher_context_menu(None);
                self.update_launcher_extras();
                self.dirty = true;
            }
            "mode" => {
                self.settings.config.shell.launcher.app_grid =
                    !self.settings.config.shell.launcher.app_grid;
                self.launcher.columns = launcher_grid_columns(&self.settings.config);
                self.pending_settings_patches.push(SettingsPatch {
                    path: "shell.launcher.app_grid".to_owned(),
                    value: serde_json::Value::Bool(self.settings.config.shell.launcher.app_grid),
                });
                self.persist_settings_patches();
                self.dirty = true;
            }
            "sort" => {
                self.launcher_sort_by_usage = !self.launcher_sort_by_usage;
                self.settings.config.shell.launcher.sort_by_usage = self.launcher_sort_by_usage;
                self.pending_settings_patches.push(SettingsPatch {
                    path: "shell.launcher.sort_by_usage".to_owned(),
                    value: serde_json::Value::Bool(self.launcher_sort_by_usage),
                });
                self.persist_settings_patches();
                self.sync_launcher_from_config();
                self.dirty = true;
            }
            _ => {
                if let Some(idx) = hit_index(id, "pinned-drag:") {
                    self.launcher_drag_source = Some(idx);
                    self.launcher_reorder_target = Some(idx);
                    self.set_launcher_context_menu(None);
                    self.mark_panel_dirty();
                    return None;
                }
                if let Some(target_idx) = hit_index(id, "pinned-drop:") {
                    if let Some(src_idx) = self.launcher_drag_source.take() {
                        self.launcher_reorder_target = None;
                        self.reorder_launcher_pinned(src_idx, target_idx);
                    }
                    return None;
                }
                if let Some(seg) = hit_index(id, "seg:") {
                    self.launcher_section = seg.min(2);
                    self.set_launcher_context_menu(None);
                    if self.launcher_section != 1 {
                        self.launcher.set_category(None);
                    }
                    self.update_launcher_extras();
                    self.dirty = true;
                    return None;
                }
                if let Some(cat_idx) = hit_index(id, "category:") {
                    let categories = self.launcher_categories();
                    let next = categories.get(cat_idx).cloned();
                    if self.launcher.category() == next.as_deref() {
                        self.launcher.set_category(None);
                    } else {
                        self.launcher.set_category(next);
                    }
                    self.dirty = true;
                    return None;
                }
                let result = self.launcher.results().get(hit_index(id, "result:")?)?;
                return Some(LauncherAction::Activate(result.id.clone()));
            }
        }
        None
    }

    pub(super) fn reorder_launcher_pinned(&mut self, src_idx: usize, target_idx: usize) {
        let pin_key_at = |idx: usize| -> Option<(String, String)> {
            let res = self.launcher.results().get(idx)?;
            if !res.pinned {
                return None;
            }
            let pin_key = self
                .desktop_entries
                .iter()
                .find(|e| e.path == res.desktop_entry_path || e.path == Path::new(&res.id))
                .map_or_else(|| res.id.clone(), |e| e.id.clone());
            Some((pin_key, res.id.clone()))
        };
        let Some((src_key, src_id)) = pin_key_at(src_idx) else {
            self.mark_panel_dirty();
            return;
        };
        let Some((dst_key, dst_id)) = pin_key_at(target_idx) else {
            self.mark_panel_dirty();
            return;
        };
        let pinned = &mut self.settings.config.shell.launcher.pinned;
        let Some(src_pos) = pinned.iter().position(|p| p == &src_key || p == &src_id) else {
            self.mark_panel_dirty();
            return;
        };
        let Some(dst_pos) = pinned.iter().position(|p| p == &dst_key || p == &dst_id) else {
            self.mark_panel_dirty();
            return;
        };
        if src_pos != dst_pos {
            let moved = pinned.remove(src_pos);
            let insert_at = dst_pos.min(pinned.len());
            pinned.insert(insert_at, moved);
            let next_pinned = pinned.clone();
            self.pending_settings_patches.push(SettingsPatch {
                path: "shell.launcher.pinned".to_owned(),
                value: serde_json::Value::Array(
                    next_pinned
                        .into_iter()
                        .map(serde_json::Value::String)
                        .collect(),
                ),
            });
            self.persist_settings_patches();
            self.sync_launcher_from_config();
        }
        self.mark_panel_dirty();
    }

    pub(super) fn parity_clipboard_input(
        &mut self,
        event: &InputEvent,
        scroll_meta: Option<ScrollMeta>,
    ) -> Option<ClipboardAction> {
        if self.locked {
            return None;
        }
        self.clipboard_cursor = self.clipboard_cursor.min(self.clipboard_query.len());
        while self.clipboard_cursor > 0
            && !self.clipboard_query.is_char_boundary(self.clipboard_cursor)
        {
            self.clipboard_cursor -= 1;
        }
        let now_ms = self.motion_elapsed_ms();
        match event {
            InputEvent::TextInput(TextEvent::PreeditRange {
                text,
                cursor_begin,
                cursor_end,
            }) => {
                self.clipboard_preedit.clone_from(text);
                self.clipboard_editor.preedit.clone_from(text);
                self.clipboard_editor.search_input.set_preedit_with_range(
                    text,
                    *cursor_begin,
                    *cursor_end,
                );
                self.mark_panel_dirty();
            }
            InputEvent::KeyPress { .. }
                if self.settings.config.shell.readline_shortcuts && line_edit_event(event) =>
            {
                let input = &mut self.clipboard_editor.search_input;
                if let Some(result) = drive_text_input(
                    input,
                    event,
                    now_ms,
                    self.settings.config.shell.readline_shortcuts,
                ) {
                    self.clipboard_query = input.value().to_owned();
                    self.clipboard_cursor = input.cursor();
                    if result.changed {
                        self.reset_clipboard_scroll();
                        self.clipboard_preview_scroll = 0.0;
                    }
                    self.mark_panel_dirty();
                }
            }
            InputEvent::TextInput(TextEvent::Preedit(text)) => {
                self.clipboard_preedit = text.clone();
                self.clipboard_editor.preedit = text.clone();
                self.clipboard_editor.search_input.set_preedit(text);
                self.dirty = true;
                self.mark_panel_dirty();
            }
            InputEvent::TextInput(TextEvent::DeleteSurrounding {
                before_bytes,
                after_bytes,
            }) => {
                let mut start = self.clipboard_cursor.saturating_sub(*before_bytes);
                while start > 0 && !self.clipboard_query.is_char_boundary(start) {
                    start -= 1;
                }
                let mut end = self
                    .clipboard_cursor
                    .saturating_add(*after_bytes)
                    .min(self.clipboard_query.len());
                while end < self.clipboard_query.len()
                    && !self.clipboard_query.is_char_boundary(end)
                {
                    end += 1;
                }
                if start < end {
                    self.clipboard_query.replace_range(start..end, "");
                    self.clipboard_cursor = start;
                    self.clipboard_editor
                        .search_input
                        .set_value(&self.clipboard_query);
                    self.clipboard_editor
                        .search_input
                        .set_selection(start, start);
                    self.reset_clipboard_scroll();
                    self.dirty = true;
                    self.mark_panel_dirty();
                }
            }
            InputEvent::TextInput(TextEvent::Commit(text) | TextEvent::Paste(text)) => {
                self.clipboard_preedit.clear();
                self.clipboard_editor.preedit.clear();
                let res = self.clipboard_editor.handle_text_key(
                    TextKey::Text(text),
                    TextModifiers::default(),
                    now_ms,
                );
                if res.changed || res.handled {
                    self.clipboard_query = self.clipboard_editor.search_input.value().to_owned();
                    self.clipboard_cursor = self.clipboard_editor.search_input.cursor();
                    if res.changed {
                        self.reset_clipboard_scroll();
                    }
                    self.dirty = true;
                    self.mark_panel_dirty();
                }
            }
            InputEvent::KeyPress { key, modifiers }
                if self.clipboard_editor.search_input.selection().is_none()
                    && self.matches_configured_keybind(
                        kaze_config::config_types::KeybindAction::Copy,
                        key,
                        modifiers,
                    ) =>
            {
                let indices = self.clipboard_indices();
                return indices
                    .iter()
                    .find(|&&i| i == self.clipboard.selected)
                    .or(indices.first())
                    .copied()
                    .map(ClipboardAction::CopyOnly);
            }
            InputEvent::KeyPress { key, modifiers }
                if self.matches_configured_keybind(
                    kaze_config::config_types::KeybindAction::Delete,
                    key,
                    modifiers,
                ) && ((key != "Delete"
                    || modifiers.control
                    || modifiers.alt
                    || modifiers.shift)
                    || (self.clipboard_editor.search_input.cursor()
                        >= self.clipboard_editor.search_input.value().len()
                        && self.clipboard_editor.search_input.selection().is_none())) =>
            {
                let indices = self.clipboard_indices();
                let position = indices
                    .iter()
                    .position(|&index| index == self.clipboard.selected)
                    .unwrap_or(0);
                if let Some(&target) = indices.get(position) {
                    return self.request_clipboard_delete(target, false);
                }
            }
            InputEvent::KeyPress { key, modifiers }
                if (modifiers.control || modifiers.alt) && !modifiers.shift =>
            {
                let digit_idx = match key.as_str() {
                    "1" | "KP_1" => Some(0usize),
                    "2" | "KP_2" => Some(1),
                    "3" | "KP_3" => Some(2),
                    "4" | "KP_4" => Some(3),
                    "5" | "KP_5" => Some(4),
                    "6" | "KP_6" => Some(5),
                    "7" | "KP_7" => Some(6),
                    "8" | "KP_8" => Some(7),
                    "9" | "KP_9" => Some(8),
                    _ => None,
                };
                if let Some(pos) = digit_idx {
                    if let Some(&target) = self.clipboard_indices().get(pos) {
                        self.clipboard.selected = target;
                        self.dirty = true;
                        return Some(ClipboardAction::Activate(target));
                    }
                    return None;
                }
                if modifiers.control && matches!(key.as_str(), "p" | "P") {
                    let indices = self.clipboard_indices();
                    let pos = indices
                        .iter()
                        .position(|&index| index == self.clipboard.selected)
                        .unwrap_or(0);
                    if let Some(&target) = indices.get(pos) {
                        return self.toggle_pin_clipboard_entry(target);
                    }
                    return None;
                }
                if !modifiers.control {
                    return None;
                }
                if matches!(key.as_str(), "c" | "C")
                    && self.clipboard_editor.search_input.selection().is_none()
                {
                    let indices = self.clipboard_indices();
                    return indices
                        .iter()
                        .find(|&&i| i == self.clipboard.selected)
                        .or(indices.first())
                        .copied()
                        .map(ClipboardAction::CopyOnly);
                }
                let mods = TextModifiers {
                    shift: modifiers.shift,
                    ctrl: modifiers.control,
                    alt: modifiers.alt,
                    logo: modifiers.super_key,
                };
                match key.as_str() {
                    "a" | "A" | "c" | "C" | "x" | "X" | "z" | "Z" | "y" | "Y" | "Left"
                    | "ArrowLeft" | "Right" | "ArrowRight" | "Home" | "End" | "BackSpace"
                    | "Backspace" | "Delete" => {
                        let tkey = match key.as_str() {
                            "a" | "A" => TextKey::SelectAll,
                            "c" | "C" => TextKey::Copy,
                            "x" | "X" => TextKey::Cut,
                            "z" | "Z" => {
                                if mods.shift {
                                    TextKey::Redo
                                } else {
                                    TextKey::Undo
                                }
                            }
                            "y" | "Y" => TextKey::Redo,
                            "Left" | "ArrowLeft" => TextKey::Left,
                            "Right" | "ArrowRight" => TextKey::Right,
                            "Home" => TextKey::Home,
                            "End" => TextKey::End,
                            "BackSpace" | "Backspace" => TextKey::Backspace,
                            _ => TextKey::Delete,
                        };
                        let res = self.clipboard_editor.handle_text_key(tkey, mods, now_ms);
                        if let Some(clip) = res
                            .clipboard
                            .or_else(|| self.clipboard_editor.clipboard_output.take())
                        {
                            self.enqueue_copy_text(clip);
                        }
                        if res.changed || res.handled {
                            self.clipboard_query =
                                self.clipboard_editor.search_input.value().to_owned();
                            self.clipboard_cursor = self.clipboard_editor.search_input.cursor();
                            if res.changed {
                                self.reset_clipboard_scroll();
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                        }
                    }
                    "u" | "U" => {
                        let mut safe_cursor = self.clipboard_cursor.min(self.clipboard_query.len());
                        while safe_cursor > 0 && !self.clipboard_query.is_char_boundary(safe_cursor)
                        {
                            safe_cursor -= 1;
                        }
                        self.clipboard_query.drain(..safe_cursor);
                        self.clipboard_cursor = 0;
                        self.clipboard_editor
                            .search_input
                            .set_value(&self.clipboard_query);
                        self.clipboard_editor.search_input.set_selection(0, 0);
                        self.reset_clipboard_scroll();
                        self.dirty = true;
                        self.mark_panel_dirty();
                    }
                    "w" | "W" => {
                        let mut safe_cursor = self.clipboard_cursor.min(self.clipboard_query.len());
                        while safe_cursor > 0 && !self.clipboard_query.is_char_boundary(safe_cursor)
                        {
                            safe_cursor -= 1;
                        }
                        let before = &self.clipboard_query[..safe_cursor];
                        let trimmed = before.trim_end();
                        let cut = trimmed
                            .char_indices()
                            .rev()
                            .find(|(_, ch)| ch.is_whitespace())
                            .map_or(0, |(idx, ch)| idx + ch.len_utf8());
                        self.clipboard_query.drain(cut..safe_cursor);
                        self.clipboard_cursor = cut;
                        self.clipboard_editor
                            .search_input
                            .set_value(&self.clipboard_query);
                        self.clipboard_editor.search_input.set_selection(cut, cut);
                        self.reset_clipboard_scroll();
                        self.dirty = true;
                        self.mark_panel_dirty();
                    }
                    _ => {}
                }
            }
            InputEvent::KeyPress { key, modifiers }
                if modifiers.control && modifiers.shift && matches!(key.as_str(), "c" | "C") =>
            {
                let indices = self.clipboard_indices();
                let pos = indices
                    .iter()
                    .position(|&index| index == self.clipboard.selected)
                    .unwrap_or(0);
                if let Some(&target) = indices.get(pos) {
                    self.copy_clipboard_singleline(target);
                }
                return None;
            }
            InputEvent::KeyPress { key, modifiers } if modifiers.control => {
                let mods = TextModifiers {
                    shift: modifiers.shift,
                    ctrl: modifiers.control,
                    alt: modifiers.alt,
                    logo: modifiers.super_key,
                };
                match key.as_str() {
                    "z" | "Z" => {
                        let res = self.clipboard_editor.handle_text_key(
                            if mods.shift {
                                TextKey::Redo
                            } else {
                                TextKey::Undo
                            },
                            mods,
                            now_ms,
                        );
                        if res.changed || res.handled {
                            self.clipboard_query =
                                self.clipboard_editor.search_input.value().to_owned();
                            self.clipboard_cursor = self.clipboard_editor.search_input.cursor();
                            self.dirty = true;
                            self.mark_panel_dirty();
                        }
                    }
                    "Left" | "ArrowLeft" | "Right" | "ArrowRight" | "Home" | "End" => {
                        let tkey = match key.as_str() {
                            "Left" | "ArrowLeft" => TextKey::Left,
                            "Right" | "ArrowRight" => TextKey::Right,
                            "Home" => TextKey::Home,
                            _ => TextKey::End,
                        };
                        let res = self.clipboard_editor.handle_text_key(tkey, mods, now_ms);
                        if res.changed || res.handled {
                            self.clipboard_query =
                                self.clipboard_editor.search_input.value().to_owned();
                            self.clipboard_cursor = self.clipboard_editor.search_input.cursor();
                            self.dirty = true;
                            self.mark_panel_dirty();
                        }
                    }
                    _ => {}
                }
            }
            InputEvent::KeyPress { key, modifiers }
                if matches!(key.as_str(), "BackSpace" | "Backspace") =>
            {
                let mods = TextModifiers {
                    shift: modifiers.shift,
                    ctrl: modifiers.control,
                    alt: modifiers.alt,
                    logo: modifiers.super_key,
                };
                let res = self
                    .clipboard_editor
                    .handle_text_key(TextKey::Backspace, mods, now_ms);
                if res.changed || res.handled {
                    self.clipboard_query = self.clipboard_editor.search_input.value().to_owned();
                    self.clipboard_cursor = self.clipboard_editor.search_input.cursor();
                    if res.changed {
                        self.reset_clipboard_scroll();
                    }
                    self.dirty = true;
                    self.mark_panel_dirty();
                }
            }
            InputEvent::Scroll { position, dy, .. } => {
                let metrics = self.clipboard_metrics;
                if metrics.preview.viewport.contains(*position) {
                    let delta = Self::scroll_step_px(*dy, scroll_meta, 48.0 * metrics.scale);
                    self.clipboard_preview_scroll = (self.clipboard_preview_scroll + delta)
                        .clamp(0.0, metrics.preview.max_offset());
                } else if metrics.history.viewport.contains(*position) {
                    let delta = Self::scroll_step_px(*dy, scroll_meta, metrics.stride);
                    self.clipboard_scroll =
                        (self.clipboard_scroll + delta).clamp(0.0, metrics.history.max_offset());
                }
                self.mark_panel_dirty();
            }
            InputEvent::KeyPress { key, modifiers } => {
                let indices = self.clipboard_indices();
                let position = indices
                    .iter()
                    .position(|&index| index == self.clipboard.selected)
                    .unwrap_or(0);
                let mods = TextModifiers {
                    shift: modifiers.shift,
                    ctrl: modifiers.control,
                    alt: modifiers.alt,
                    logo: modifiers.super_key,
                };
                let key = match key.as_str() {
                    "Prior" => "PageUp",
                    "Next" => "PageDown",
                    other => other,
                };
                match key {
                    "Left" | "ArrowLeft" | "Right" | "ArrowRight" | "Home" | "End" => {
                        let tkey = match key {
                            "Left" | "ArrowLeft" => TextKey::Left,
                            "Right" | "ArrowRight" => TextKey::Right,
                            "Home" => TextKey::Home,
                            _ => TextKey::End,
                        };
                        let res = self.clipboard_editor.handle_text_key(tkey, mods, now_ms);
                        if res.changed || res.handled {
                            self.clipboard_query =
                                self.clipboard_editor.search_input.value().to_owned();
                            self.clipboard_cursor = self.clipboard_editor.search_input.cursor();
                            self.dirty = true;
                            self.mark_panel_dirty();
                        }
                    }
                    "PageUp" | "Page_Up" | "PageDown" | "Page_Down" if modifiers.shift => {
                        let pane = self.clipboard_metrics.preview;
                        let sign = if key.ends_with("Up") { -1.0 } else { 1.0 };
                        self.apply_scrollbar_offset(
                            "preview-scrollbar",
                            pane.viewport.x,
                            self.clipboard_preview_scroll + sign * pane.viewport.height,
                        );
                    }
                    "ArrowDown" | "Down" | "ArrowUp" | "Up" | "PageUp" | "Page_Up" | "PageDown"
                    | "Page_Down" => {
                        let step = if key.starts_with("Page") {
                            (self.clipboard_metrics.history.viewport.height
                                / self.clipboard_metrics.stride.max(1.0))
                            .floor()
                            .max(1.0) as usize
                        } else {
                            1
                        };
                        let position = if key.ends_with("Down") {
                            position
                                .saturating_add(step)
                                .min(indices.len().saturating_sub(1))
                        } else {
                            position.saturating_sub(step)
                        };
                        self.clipboard.selected = *indices.get(position)?;
                        self.clipboard_confirm_delete = None;
                        self.clipboard_scroll = self
                            .clipboard_metrics
                            .reveal_row(position, self.clipboard_scroll);
                        self.clipboard_preview_scroll = 0.0;
                    }
                    "Tab" | "ISO_Left_Tab" => {
                        let backward = key == "ISO_Left_Tab" || modifiers.shift;
                        self.clipboard_filter = self.clipboard_filter.cycle(!backward);
                        self.reset_clipboard_scroll();
                        self.clipboard_preview_scroll = 0.0;
                        self.clipboard_confirm_delete = None;
                        if let Some(&first) = self.clipboard_indices().first() {
                            self.clipboard.selected = first;
                        }
                        self.dirty = true;
                        self.mark_panel_dirty();
                    }
                    "Enter" | "Return" | "KP_Enter" => {
                        return indices
                            .get(position)
                            .copied()
                            .map(ClipboardAction::Activate)
                    }
                    "Escape" => {
                        if self.clipboard_confirm_clear.is_some()
                            || self.clipboard_confirm_delete.is_some()
                        {
                            self.clipboard_confirm_clear = None;
                            self.clipboard_confirm_delete = None;
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return None;
                        }
                        if !self.clipboard_query.is_empty() {
                            self.clipboard_query.clear();
                            self.clipboard_preedit.clear();
                            self.clipboard_editor.reset();
                            self.clipboard_cursor = 0;
                            self.reset_clipboard_scroll();
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return None;
                        }
                        if self.clipboard_filter != extras::ClipboardFilter::All {
                            self.clipboard_filter = extras::ClipboardFilter::All;
                            self.reset_clipboard_scroll();
                            self.clipboard_preview_scroll = 0.0;
                            if let Some(&first) = self.clipboard_indices().first() {
                                self.clipboard.selected = first;
                            }
                            self.dirty = true;
                            self.mark_panel_dirty();
                            return None;
                        }
                        return Some(ClipboardAction::Close);
                    }
                    "Delete" => {
                        if self.clipboard_editor.search_input.cursor()
                            < self.clipboard_editor.search_input.value().len()
                            || self.clipboard_editor.search_input.selection().is_some()
                        {
                            let res = self.clipboard_editor.handle_text_key(
                                TextKey::Delete,
                                mods,
                                now_ms,
                            );
                            if res.changed || res.handled {
                                self.clipboard_query =
                                    self.clipboard_editor.search_input.value().to_owned();
                                self.clipboard_cursor = self.clipboard_editor.search_input.cursor();
                                self.dirty = true;
                                self.mark_panel_dirty();
                            }
                        } else if let Some(&target) = indices.get(position) {
                            return self.request_clipboard_delete(target, false);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }

    fn copy_clipboard_singleline(&mut self, target: usize) {
        if let Some(entry) = self.clipboard.entries.get(target) {
            let flattened = entry.text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !flattened.is_empty() {
                self.enqueue_copy_text(flattened);
                self.push_transient_notification(
                    0x4B5A_0110,
                    "kaze-shell".to_owned(),
                    "Clipboard".to_owned(),
                    "Copied as single line".to_owned(),
                    Duration::from_secs(3),
                );
            }
        }
    }

    pub(super) fn request_clipboard_delete(
        &mut self,
        index: usize,
        confirm_only: bool,
    ) -> Option<ClipboardAction> {
        let confirmed = self.pending_delete_matches(index);
        let previous = self.clipboard_confirm_delete.take();
        self.clipboard_confirm_clear = None;
        self.mark_panel_dirty();
        if !confirmed && (confirm_only || previous.is_some_and(|pending| pending.index == index)) {
            return None;
        }
        let entry = self.clipboard.entries.get(index)?;
        if !confirmed
            && (entry.pinned || self.settings.config.shell.clipboard_confirm_clear_history)
        {
            self.clipboard.selected = index;
            self.clipboard_confirm_delete = Some(PendingClipboardDelete {
                generation: self.clipboard_generation,
                index,
                entry: entry.clone(),
                meta: self.clipboard_meta.get(index).cloned(),
            });
            return None;
        }
        let id = self.clipboard_id(index);
        self.clipboard.entries.remove(index);
        if index < self.clipboard_meta.len() {
            self.clipboard_meta.remove(index);
        }
        self.clipboard.selected = index.min(self.clipboard.entries.len().saturating_sub(1));
        self.clipboard_history_changed();
        self.pending_clipboard_ops
            .push(PendingClipboardOp::Delete(id));
        Some(ClipboardAction::Delete(index))
    }

    pub(super) fn toggle_pin_clipboard_entry(&mut self, target: usize) -> Option<ClipboardAction> {
        let id = self.clipboard_id(target);
        if let Some(entry) = self.clipboard.entries.get_mut(target) {
            entry.pinned = !entry.pinned;
            let new_pinned = entry.pinned;
            let dest = if new_pinned {
                0
            } else {
                self.clipboard.entries.iter().filter(|e| e.pinned).count()
            };
            if target != dest && dest <= self.clipboard.entries.len() {
                let moved_entry = self.clipboard.entries.remove(target);
                let insert_at = dest;
                self.clipboard.entries.insert(insert_at, moved_entry);
                if target < self.clipboard_meta.len() {
                    let moved_meta = self.clipboard_meta.remove(target);
                    let meta_at = insert_at.min(self.clipboard_meta.len());
                    self.clipboard_meta.insert(meta_at, moved_meta);
                }
                self.clipboard.selected = insert_at;
            }
            self.clipboard_history_changed();
            self.pending_clipboard_ops
                .push(PendingClipboardOp::TogglePin(id));
            self.dirty = true;
            self.mark_panel_dirty();
            return Some(ClipboardAction::Pin(target));
        }
        None
    }

    pub(super) fn parity_clipboard_action(&mut self, id: &str) -> Option<ClipboardAction> {
        if self.locked {
            return None;
        }
        let resolve_index = |raw: Option<usize>, this: &Self| -> Option<usize> {
            match raw {
                Some(filtered_pos) => this.clipboard_indices().get(filtered_pos).copied(),
                None => Some(this.clipboard.selected),
            }
        };
        if let Some(filt_name) = id.strip_prefix("clip-filter:") {
            if let Some(filt) = extras::ClipboardFilter::parse(filt_name) {
                self.clipboard_filter = filt;
                self.reset_clipboard_scroll();
                self.clipboard_preview_scroll = 0.0;
                self.clipboard_confirm_delete = None;
                if let Some(&first) = self.clipboard_indices().first() {
                    self.clipboard.selected = first;
                }
                self.dirty = true;
                self.mark_panel_dirty();
            }
            return None;
        }
        if id == "pause-toggle" {
            self.clipboard_paused = !self.clipboard_paused;
            self.pending_clipboard_ops
                .push(PendingClipboardOp::SetPaused(self.clipboard_paused));
            self.dirty = true;
            self.mark_panel_dirty();
            return None;
        }
        if let Some(target) =
            resolve_index(hit_index(id, "open-url:"), self).filter(|_| id.starts_with("open-url:"))
        {
            if let Some(entry) = self.clipboard.entries.get(target) {
                let trimmed = entry.text.trim();
                if (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
                    && !trimmed.chars().any(char::is_whitespace)
                    && self.live_mode
                    && !cfg!(test)
                {
                    let _ = crate::live_features::spawn_detached_program(
                        Path::new("xdg-open"),
                        &[trimmed],
                    );
                }
            }
            return None;
        }
        if let Some(target) = resolve_index(hit_index(id, "open-path:"), self)
            .filter(|_| id.starts_with("open-path:"))
        {
            if let Some(entry) = self.clipboard.entries.get(target) {
                if let Some(expanded) = expand_safe_local_clipboard_path(&entry.text) {
                    if self.live_mode && !cfg!(test) {
                        let s = expanded.to_string_lossy().into_owned();
                        let _ = crate::live_features::spawn_detached_program(
                            Path::new("xdg-open"),
                            &[s.as_str()],
                        );
                    }
                }
            }
            return None;
        }
        if let Some(target) = resolve_index(hit_index(id, "copy-singleline:"), self)
            .filter(|_| id.starts_with("copy-singleline:"))
        {
            self.copy_clipboard_singleline(target);
            return None;
        }
        if id == "clear-cancel" {
            self.clipboard_confirm_clear = None;
            self.dirty = true;
            return None;
        }
        if id == "clear" && self.settings.config.shell.clipboard_confirm_clear_history {
            self.clipboard_confirm_clear = Some(self.clipboard_generation);
            self.clipboard_confirm_delete = None;
            self.mark_panel_dirty();
            return None;
        }
        if matches!(id, "clear" | "clear-keep-pinned" | "clear-confirm") {
            if id != "clear"
                && self.clipboard_confirm_clear.take() != Some(self.clipboard_generation)
            {
                self.mark_panel_dirty();
                return None;
            }
            let keep_pinned = id != "clear-confirm";
            let op = if keep_pinned {
                self.clipboard_meta = self
                    .clipboard
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| entry.pinned)
                    .map(|(idx, _)| self.clipboard_meta.get(idx).cloned().unwrap_or_default())
                    .collect();
                PendingClipboardOp::ClearUnpinned
            } else {
                self.clipboard_meta.clear();
                PendingClipboardOp::ClearAll
            };
            self.pending_clipboard_ops.push(op);
            let action = self.clipboard.clear_with_policy(keep_pinned);
            self.clipboard_history_changed();
            return Some(action);
        }
        if id == "delete-cancel" {
            self.clipboard_confirm_delete = None;
            self.dirty = true;
            return None;
        }
        if id.starts_with("delete-confirm:") {
            let Some(target) = hit_index(id, "delete-confirm:")
                .and_then(|pos| self.clipboard_indices().get(pos).copied())
            else {
                self.clipboard_confirm_delete = None;
                self.mark_panel_dirty();
                return None;
            };
            return self.request_clipboard_delete(target, true);
        }
        if id == "image-action" || id.starts_with("image-action:") {
            let target = resolve_index(hit_index(id, "image-action:"), self)?;
            let cmd = self
                .settings
                .config
                .shell
                .clipboard_image_action_command
                .trim()
                .to_owned();
            let is_image = self
                .clipboard_meta
                .get(target)
                .is_some_and(|meta| meta.mime.starts_with("image/"));
            if !cmd.is_empty() && is_image {
                let clip_id = self.clipboard_id(target);
                self.pending_clipboard_ops
                    .push(PendingClipboardOp::RunImageAction(clip_id, cmd));
                self.panel_manager.close();
                self.dirty = true;
            }
            return None;
        }
        if id == "copy" || id.starts_with("copy:") {
            let target = resolve_index(hit_index(id, "copy:"), self)?;
            return Some(ClipboardAction::CopyOnly(target));
        }
        if id == "delete" || id.starts_with("delete:") {
            let target = if id == "delete" {
                self.clipboard.selected
            } else {
                *self.clipboard_indices().get(hit_index(id, "delete:")?)?
            };
            return self.request_clipboard_delete(target, false);
        }
        if id == "pin" || id.starts_with("pin:") {
            let target = resolve_index(hit_index(id, "pin:"), self)?;
            return self.toggle_pin_clipboard_entry(target);
        }
        match id {
            "search:clear" | "search/clear" | "filter:clear" | "filter/clear" => {
                self.clipboard_query.clear();
                self.clipboard_preedit.clear();
                self.clipboard_editor.reset();
                self.clipboard_cursor = 0;
                self.reset_clipboard_scroll();
                self.clipboard_confirm_delete = None;
                self.clipboard_confirm_clear = None;
                self.dirty = true;
                None
            }
            _ => {
                let target = *self
                    .clipboard_indices()
                    .get(hit_index(id, "entry:").or_else(|| hit_index(id, "clip:"))?)?;
                if target == self.clipboard.selected {
                    return Some(ClipboardAction::Activate(target));
                }
                self.clipboard.selected = target;
                self.clipboard_preview_scroll = 0.0;
                self.clipboard_confirm_delete = None;
                self.clipboard_confirm_clear = None;
                self.dirty = true;
                None
            }
        }
    }

    pub(super) fn parity_wallpaper_action(&mut self, id: &str) -> Option<WallpaperPanelAction> {
        if self.locked {
            return None;
        }
        match id {
            "menu-close" => {
                self.wallpaper_monitor_menu_open = false;
                self.wallpaper_palette_menu_open = false;
                self.wallpaper_color_picker_open = false;
                self.dirty = true;
                None
            }
            "monitor" => {
                self.wallpaper_monitor_menu_open = !self.wallpaper_monitor_menu_open;
                self.wallpaper_palette_menu_open = false;
                self.wallpaper_color_picker_open = false;
                self.dirty = true;
                None
            }
            "palette" => {
                self.wallpaper_palette_menu_open = !self.wallpaper_palette_menu_open;
                self.wallpaper_monitor_menu_open = false;
                self.wallpaper_color_picker_open = false;
                self.dirty = true;
                None
            }
            "color" => {
                self.wallpaper_color_picker_open = !self.wallpaper_color_picker_open;
                self.wallpaper_monitor_menu_open = false;
                self.wallpaper_palette_menu_open = false;
                self.dirty = true;
                None
            }
            "navigate-up" => {
                if let Some(sub) = self.wallpaper_subdir.take() {
                    if let Some(parent) = sub.parent() {
                        let wp_dir = self.settings.config.wallpaper.directory.trim();
                        if !wp_dir.is_empty()
                            && parent != Path::new(wp_dir)
                            && parent.starts_with(wp_dir)
                        {
                            self.wallpaper_subdir = Some(parent.to_path_buf());
                        }
                    }
                }
                self.wallpaper_panel.selected = 0;
                self.wallpaper_panel.scroll_offset = 0;
                self.wallpaper_panel.items.clear();
                self.populate_wallpapers_if_needed();
                self.dirty = true;
                self.mark_panel_dirty();
                None
            }
            "favorites-filter" => {
                self.wallpaper_favorites_only = !self.wallpaper_favorites_only;
                self.wallpaper_panel.selected = 0;
                self.wallpaper_panel.scroll_offset = 0;
                self.dirty = true;
                self.mark_panel_dirty();
                None
            }
            "random" | "shuffle" => Some(WallpaperPanelAction::Shuffle),
            "crop" => {
                let modes = ["crop", "fit", "stretch", "center", "repeat", "span"];
                let current = match self.wallpaper_panel.fill_mode.as_str() {
                    "fill" | "Fill" => "crop",
                    "tile" => "repeat",
                    other => other,
                };
                let index = modes
                    .iter()
                    .position(|mode| *mode == current)
                    .map_or(0, |index| (index + 1) % modes.len());
                self.wallpaper_panel.fill_mode = modes[index].to_owned();
                self.pending_settings_patches.push(SettingsPatch {
                    path: "wallpaper.fill_mode".to_owned(),
                    value: serde_json::Value::String(self.wallpaper_panel.fill_mode.clone()),
                });
                self.persist_settings_patches();
                self.mark_wallpaper_dirty();
                Some(WallpaperPanelAction::CycleFillMode(
                    self.wallpaper_panel.fill_mode.clone(),
                ))
            }
            "search:clear" | "search/clear" | "filter:clear" | "filter/clear" => {
                self.wallpaper_panel.query.clear();
                self.wallpaper_panel.scroll_offset = 0;
                self.dirty = true;
                None
            }
            "flatten" => {
                self.wallpaper_flatten = !self.wallpaper_flatten;
                if self.wallpaper_flatten {
                    self.wallpaper_subdir = None;
                }
                self.persist_wallpaper_browser_state();
                self.wallpaper_panel.selected = 0;
                self.wallpaper_panel.scroll_offset = 0;
                self.wallpaper_panel.items.clear();
                self.populate_wallpapers_if_needed();
                self.dirty = true;
                self.mark_panel_dirty();
                None
            }
            "sort" => {
                self.wallpaper_sort_mode = (self.wallpaper_sort_mode + 1) % 5;
                self.sort_wallpaper_items();
                self.persist_wallpaper_browser_state();
                self.dirty = true;
                None
            }
            "refresh" => {
                self.wallpaper_panel.selected = 0;
                self.wallpaper_panel.scroll_offset = 0;
                self.wallpaper_panel.items.clear();
                self.populate_wallpapers_if_needed();
                self.dirty = true;
                self.mark_panel_dirty();
                None
            }
            "favorite-current" => {
                if let Some(path) = self.wallpaper_target_path().map(str::to_owned) {
                    let added = if self.wallpaper_favorites.remove(&path) {
                        self.wallpaper_shuffle_state.favorites.remove(&path);
                        false
                    } else {
                        self.wallpaper_favorites.insert(path.clone());
                        self.wallpaper_shuffle_state.favorites.insert(path.clone());
                        true
                    };
                    self.pending_wallpaper_favorite_ops.push((path, added));
                    if self.wallpaper_favorites_only {
                        self.clamp_wallpaper_selection();
                    }
                    self.dirty = true;
                    self.mark_panel_dirty();
                }
                None
            }
            "theme-mode/0" | "theme-mode/1" | "theme-mode/2" => {
                let (mode, mode_enum) = match id {
                    "theme-mode/0" => ("dark", kaze_config::config_types::ThemeMode::Dark),
                    "theme-mode/1" => ("light", kaze_config::config_types::ThemeMode::Light),
                    _ => ("auto", kaze_config::config_types::ThemeMode::Auto),
                };
                if let Some(fav_path) = self
                    .wallpaper_target_path()
                    .filter(|p| self.wallpaper_favorites.contains(*p))
                    .map(str::to_owned)
                {
                    self.pending_wallpaper_favorite_theme_ops.push(
                        PendingWallpaperFavoriteThemeOp::ThemeMode(fav_path, mode_enum),
                    );
                }
                self.settings
                    .set("theme.mode", serde_json::Value::String(mode.to_owned()));
                self.persist_settings_patches();
                self.dirty = true;
                None
            }
            "palette-source/0" | "palette-source/1" | "palette-source/2" => {
                let (src, src_enum) = match id {
                    "palette-source/0" => {
                        ("builtin", kaze_config::config_types::PaletteSource::Builtin)
                    }
                    "palette-source/1" => (
                        "wallpaper",
                        kaze_config::config_types::PaletteSource::Wallpaper,
                    ),
                    _ => ("custom", kaze_config::config_types::PaletteSource::Custom),
                };
                if let Some(fav_path) = self
                    .wallpaper_target_path()
                    .filter(|p| self.wallpaper_favorites.contains(*p))
                    .map(str::to_owned)
                {
                    self.pending_wallpaper_favorite_theme_ops.push(
                        PendingWallpaperFavoriteThemeOp::PaletteSource(fav_path, src_enum),
                    );
                }
                self.settings
                    .set("theme.source", serde_json::Value::String(src.to_owned()));
                self.persist_settings_patches();
                self.dirty = true;
                None
            }
            _ => {
                if let Some(mon) = id.strip_prefix("monitor-select:") {
                    self.wallpaper_target_monitor = mon.to_owned();
                    let current = self.wallpaper_target_path().unwrap_or_default().to_owned();
                    self.wallpaper_panel.set_active(&current);
                    self.wallpaper_monitor_menu_open = false;
                    self.mark_panel_dirty();
                    self.dirty = true;
                    return None;
                }
                if let Some(palette_name) = id.strip_prefix("palette-select:") {
                    if let Some(fav_path) = self
                        .wallpaper_target_path()
                        .filter(|p| self.wallpaper_favorites.contains(*p))
                        .map(str::to_owned)
                    {
                        self.pending_wallpaper_favorite_theme_ops.push(
                            PendingWallpaperFavoriteThemeOp::PaletteSelection(
                                fav_path,
                                palette_name.to_owned(),
                            ),
                        );
                    }
                    self.settings.config.theme.builtin_palette = palette_name.to_owned();
                    self.settings.config.theme.source =
                        kaze_config::config_types::PaletteSource::Builtin;
                    self.settings.set(
                        "theme.builtin",
                        serde_json::Value::String(palette_name.to_owned()),
                    );
                    self.settings.set(
                        "theme.source",
                        serde_json::Value::String("builtin".to_owned()),
                    );
                    self.persist_settings_patches();
                    let (style, generated, dark) = LiveFeatures::resolve_theme_style_with_wallpaper(
                        &self.settings.config,
                        self.wallpaper_path.as_deref(),
                    );
                    let app_dark = LiveFeatures::resolve_app_theme_dark(&self.settings.config);
                    self.style = style;
                    self.dark_mode = dark;
                    self.trigger_theme_templates(generated, app_dark);
                    self.wallpaper_palette_menu_open = false;
                    self.dirty = true;
                    return None;
                }
                if let Some(hex) = id.strip_prefix("color-preset:") {
                    self.wallpaper_color_picker_open = false;
                    return Some(WallpaperPanelAction::Select(format!("color:{hex}")));
                }
                if let Some(index) = hit_index(id, "favorite:") {
                    if let Some(item) = self.wallpaper_panel.items.get(index) {
                        let path = item.path.clone();
                        let added = if self.wallpaper_favorites.remove(&path) {
                            self.wallpaper_shuffle_state.favorites.remove(&path);
                            false
                        } else {
                            self.wallpaper_favorites.insert(path.clone());
                            self.wallpaper_shuffle_state.favorites.insert(path.clone());
                            true
                        };
                        self.pending_wallpaper_favorite_ops.push((path, added));
                        if self.wallpaper_favorites_only {
                            self.clamp_wallpaper_selection();
                        }
                        self.dirty = true;
                        self.mark_panel_dirty();
                    }
                    return None;
                }
                let index = hit_index(id, "wallpaper:")?;
                if let Some(item) = self.wallpaper_panel.items.get(index) {
                    if self.wallpaper_dirs.contains(&item.path) {
                        self.wallpaper_subdir = Some(PathBuf::from(&item.path));
                        self.wallpaper_panel.query.clear();
                        self.wallpaper_panel.preedit.clear();
                        self.wallpaper_panel.selected = 0;
                        self.wallpaper_panel.scroll_offset = 0;
                        self.wallpaper_panel.items.clear();
                        self.populate_wallpapers_if_needed();
                        self.dirty = true;
                        self.mark_panel_dirty();
                        return None;
                    }
                }
                self.wallpaper_panel.selected = self
                    .wallpaper_filtered_indices()
                    .iter()
                    .position(|&item| item == index)
                    .unwrap_or(0);
                self.wallpaper_panel
                    .items
                    .get(index)
                    .map(|item| WallpaperPanelAction::Select(item.path.clone()))
            }
        }
    }

    pub(super) fn select_session_entry(
        &mut self,
        session: &SessionParity,
        index: usize,
        keyboard: bool,
    ) {
        if self.session_selected_idx != index || !self.session_countdown_matches(session) {
            self.cancel_session_countdown();
        }
        if index < session.entries.len() {
            self.session_selected_idx = index;
            self.session_keyboard_selected = keyboard;
        }
        self.mark_panel_dirty();
    }

    pub(super) fn activate_session_entry_at(&mut self, index: usize) -> bool {
        if self.locked {
            return false;
        }
        let session = SessionParity::from_config(&self.settings.config);
        self.select_session_entry(&session, index, true);
        let Some(entry) = session.entries.get(index) else {
            return false;
        };
        let action_name = entry.action.clone();
        let command = entry.command.clone();
        let countdown_secs = entry.countdown_seconds;
        if self.session_countdown_matches(&session) {
            self.execute_session_entry(&action_name, command.as_deref());
            return true;
        }
        let valid_countdown = countdown_secs.is_finite() && countdown_secs > 0.0;
        let needs_confirm = valid_countdown
            || (self.session_menu.require_confirmation
                && !matches!(action_name.as_str(), "lock" | "suspend"));
        if needs_confirm {
            let duration = if valid_countdown {
                countdown_secs.clamp(0.1, 300.0)
            } else {
                5.0
            };
            self.session_pending_entry = Some(entry.clone());
            self.session_pending_power = Some(self.settings.config.shell.session.power.clone());
            self.session_countdown = Some((
                index,
                Instant::now() + Duration::from_secs_f64(duration),
                duration,
            ));
            if let Some(sa) = session_action(&action_name) {
                self.session_menu.arm_confirmation(sa);
            }
            self.dirty = true;
            return true;
        }
        self.execute_session_entry(&action_name, command.as_deref());
        true
    }

    pub(super) fn parity_session_action(&mut self, id: &str) -> bool {
        if self.locked {
            return false;
        }
        if id == "confirm-cancel" {
            self.cancel_session_countdown();
            self.dirty = true;
            return true;
        }
        let Some(index) = hit_index(id, "action:") else {
            return false;
        };
        self.activate_session_entry_at(index)
    }

    pub(super) fn shift_calendar(&mut self, delta: i32) {
        self.calendar.shift_month(delta);
    }

    pub(super) fn populate_setup_file_dialog(&mut self, dir: &Path) {
        self.setup_file_dialog_dir = dir.to_string_lossy().into_owned();
        self.setup_file_dialog_entries.clear();
        self.setup_file_dialog_selected = None;
        self.setup_file_dialog_scroll = 0.0;
        if dir.parent().is_some() {
            self.setup_file_dialog_entries.push("../".to_owned());
        }
        if let Ok(read) = fs::read_dir(dir) {
            let mut dirs = Vec::new();
            let mut files = Vec::new();
            for entry in read.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if name.starts_with('.') {
                    continue;
                }
                if path.is_dir() {
                    dirs.push(format!("{name}/"));
                } else if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "png" | "jpg" | "jpeg" | "webp" | "jxl" | "bmp" | "gif" | "avif"
                        )
                    })
                {
                    files.push(name.to_owned());
                }
            }
            dirs.sort();
            files.sort();
            self.setup_file_dialog_entries.extend(dirs);
            self.setup_file_dialog_entries.extend(files);
        }
    }

    pub(super) fn active_settings_page_index(&self) -> usize {
        let active_tab = self.settings.active_tab();
        self.settings_page
            .filter(|(tab, _)| *tab == active_tab)
            .map_or_else(|| settings_page(active_tab), |(_, index)| index)
    }

    pub(super) fn matches_configured_keybind(
        &self,
        action: kaze_config::config_types::KeybindAction,
        key: &str,
        modifiers: &kaze_ui::input::Modifiers,
    ) -> bool {
        if modifiers.super_key {
            return false;
        }
        let mut mask = 0_u32;
        if modifiers.control {
            mask |= kaze_config::config_types::KeyMod::CTRL;
        }
        if modifiers.alt {
            mask |= kaze_config::config_types::KeyMod::ALT;
        }
        if modifiers.shift {
            mask |= kaze_config::config_types::KeyMod::SHIFT;
        }
        let configured = self.settings.config.keybinds.configured(action);
        if configured.is_empty() {
            kaze_config::config_types::default_keybind_set(action)
                .iter()
                .any(|chord| kaze_config::config_types::key_chord_matches(chord, key, mask))
        } else {
            configured
                .iter()
                .any(|chord| kaze_config::config_types::key_chord_matches(chord, key, mask))
        }
    }

    pub(super) fn select_settings_page(&mut self, index: usize) {
        if self.vm_settings_selected() {
            self.clear_vm_hub();
            if index == 0 {
                self.settings_sidebar_scroll = 0.0;
            }
        }
        self.pending_settings_reset = None;
        self.storage_confirm = None;
        self.optimizer.disarm_confirmations();
        let clamped = index.min(parity_session::SETTINGS_TABS.len().saturating_sub(1));
        if let Some(tab) = SettingsTab::ALL
            .into_iter()
            .find(|&tab| settings_page(tab) == clamped)
        {
            self.settings.select_tab(tab);
        }
        self.settings.set_query("");
        self.settings_search_input = TextInput::new("");
        self.settings_preedit.clear();
        self.settings_focus = None;
        self.settings_page = Some((self.settings.active_tab(), clamped));
        self.settings_subtab = 0;
        self.settings_subview = 0;
        self.settings_target_bar = None;
        self.settings_target_widget = None;
        self.settings_text_input = None;
        self.settings_menu_open = false;
        self.settings_scroll = 0.0;
        if clamped == parity_session::SETTINGS_OPTIMIZER_TAB {
            self.optimizer.ensure_loaded(&self.wallpaper_scan_wakeup);
        } else if clamped == parity_session::SETTINGS_VM_TAB {
            self.settings_sidebar_scroll = self.settings_sidebar_max_scroll();
            self.vm_hub_tab = extras::VmHubTab::Instances;
            self.populate_vm_hub();
        }
    }

    fn request_settings_reset(&mut self, scope: PendingSettingsReset) {
        self.mark_panel_dirty();
        if self.pending_settings_reset.take() != Some(scope) {
            self.pending_settings_reset = Some(scope);
            self.settings_menu_open = scope == PendingSettingsReset::All;
            return;
        }
        self.settings_menu_open = false;
        self.settings_text_input = None;
        let paths = match scope {
            PendingSettingsReset::Page(page) => parity_session::settings_tab_paths_for_bar(
                page,
                &self.settings.config,
                self.settings_target_bar.as_deref(),
            ),
            PendingSettingsReset::All => {
                let mut roots: Vec<_> = self
                    .settings_overridden_paths
                    .iter()
                    .filter_map(|path| path.split('.').next().map(str::to_owned))
                    .collect();
                roots.sort();
                roots.dedup();
                roots
            }
        };
        self.pending_settings_clears.extend(paths);
    }

    pub(super) fn reveal_settings_focus_after_resize(&mut self, size: (u32, u32)) {
        if self
            .settings_rendered_size
            .replace(size)
            .is_none_or(|old| old == size)
            || self.settings_menu_open
            || self.active_scrollbar.is_some()
            || self.settings_scrollbar_drag.active_id.is_some()
            || self.settings_sidebar_drag.active_id.is_some()
        {
            return;
        }
        let Some(id) = self.settings_focus.as_deref() else {
            return;
        };
        if id == "search"
            || id.starts_with("tab:")
            || !self.last_panel_hits.iter().any(|h| h.id == id)
        {
            return;
        }
        let Some((hit, Some(view))) = self
            .with_settings_layout(parity_session::settings_focus_targets)
            .into_iter()
            .find(|(h, _)| h.id == id)
        else {
            return;
        };
        let max = (self.settings_content_extent() - view.height).max(0.0);
        self.settings_scroll =
            Self::settings_focus_offset(self.settings_scroll, hit.rect, view).min(max);
        self.motion
            .snap_settings_content_scroll(self.settings_scroll);
    }

    fn settings_focus_offset(offset: f32, hit: Rect, view: Rect) -> f32 {
        let top = (hit.y - view.y).max(0.0);
        offset.clamp((top + hit.height - view.height).max(0.0).min(top), top)
    }

    fn settings_keyboard_focus(&mut self, reverse: Option<bool>) -> bool {
        let targets = self.with_settings_layout(parity_session::settings_focus_targets);
        let count = targets.len();
        if count == 0 {
            return false;
        }
        let current = targets
            .iter()
            .position(|(hit, _)| Some(hit.id.as_str()) == self.settings_focus.as_deref());
        let index = match reverse {
            Some(true) => (current.unwrap_or(0) + count - 1) % count,
            Some(false) => current.map_or(0, |i| (i + 1) % count),
            None => match current {
                Some(i) => i,
                None => return false,
            },
        };
        let (hit, viewport) = &targets[index];
        if let Some(view) = viewport {
            let offset = if hit.id.starts_with("tab:") {
                &mut self.settings_sidebar_scroll
            } else {
                &mut self.settings_scroll
            };
            *offset = Self::settings_focus_offset(*offset, hit.rect, *view);
        }
        if reverse.is_none() {
            if hit.id == "close" {
                self.close_active_panel_with_cleanup();
                return true;
            }
            return self.parity_settings_press(
                hit.clone(),
                Point {
                    x: hit.rect.x + hit.rect.width * 0.5,
                    y: hit.rect.y + hit.rect.height * 0.5,
                },
            );
        }
        self.settings_text_input = None;
        self.settings_focus = Some(hit.id.clone());
        let text = hit_index(&hit.id, "setting:")
            .and_then(|index| {
                parity_session::setting_resolved_path_for_bar(
                    index,
                    &self.settings.config,
                    self.settings_target_bar.as_deref(),
                )
            })
            .is_some_and(|path| parity_session::setting_is_text(&path));
        if hit.id == "search" || text {
            self.parity_settings_press(hit.clone(), Point::default());
        }
        true
    }

    fn toggle_settings_modified_filter(&mut self) {
        self.settings_overridden_only = !self.settings_overridden_only;
        self.settings_scroll = 0.0;
        if !self.settings_overridden_only || self.settings_subview != 0 {
            return;
        }
        let Some(index) = self
            .settings_focus
            .as_deref()
            .and_then(|id| id.strip_prefix("setting:"))
            .and_then(|suffix| suffix.split(['-', ':']).next()?.parse().ok())
        else {
            return;
        };
        let remains_visible = parity_session::setting_resolved_path_for_bar(
            index,
            &self.settings.config,
            self.settings_target_bar.as_deref(),
        )
        .is_some_and(|path| self.settings_overridden_paths.contains(&path));
        if !remains_visible {
            self.settings_focus = Some("overridden-toggle".into());
            self.settings_text_input = None;
            self.settings_preedit.clear();
        }
    }

    pub(super) fn parity_settings_input(
        &mut self,
        event: &InputEvent,
        scroll_meta: Option<ScrollMeta>,
    ) -> bool {
        if self.locked {
            return false;
        }
        let now_ms = self.motion_elapsed_ms();
        match event {
            InputEvent::Move(position) => {
                if self.settings_scrollbar_drag.active_id.is_some() {
                    let max_scroll = self.settings_content_max_scroll();
                    if let Some(next) = self
                        .settings_scrollbar_drag
                        .drag(position.y)
                        .map(|v| v.clamp(0.0, max_scroll))
                    {
                        self.settings_scroll = next;
                        return true;
                    }
                }
                if self.settings_sidebar_drag.active_id.is_some() {
                    let max_scroll = self.settings_sidebar_max_scroll();
                    if let Some(next) = self
                        .settings_sidebar_drag
                        .drag(position.y)
                        .map(|v| v.clamp(0.0, max_scroll))
                    {
                        self.settings_sidebar_scroll = next;
                        return true;
                    }
                }
                return false;
            }
            InputEvent::Release { .. } | InputEvent::Leave => {
                let mut released = false;
                if self.settings_scrollbar_drag.release(true) {
                    released = true;
                }
                if self.settings_sidebar_drag.release(true) {
                    released = true;
                }
                return released;
            }
            InputEvent::Scroll { position, dy, .. } => {
                let delta = Self::scroll_step_px(*dy, scroll_meta, 54.0);
                if position.x < parity_session::SETTINGS_RAIL_WIDTH {
                    let max_scroll = self.settings_sidebar_max_scroll();
                    self.settings_sidebar_scroll =
                        (self.settings_sidebar_scroll + delta).clamp(0.0, max_scroll);
                } else {
                    let max_scroll = self.settings_content_max_scroll();
                    self.settings_scroll = (self.settings_scroll + delta).clamp(0.0, max_scroll);
                }
            }
            InputEvent::KeyPress { key, modifiers }
                if modifiers.control
                    && matches!(key.as_str(), "f" | "F")
                    && !(self.settings.config.shell.readline_shortcuts
                        && (self.settings_focus.as_deref() == Some("search")
                            || self.settings_text_input.is_some())) =>
            {
                self.settings_text_input = None;
                self.settings_focus = Some("search".to_owned());
                self.settings_search_input = TextInput::new(self.settings.query());
                self.settings_search_input.focus(true, now_ms);
            }
            InputEvent::KeyPress { key, modifiers }
                if !modifiers.control
                    && !modifiers.alt
                    && !modifiers.super_key
                    && matches!(key.as_str(), "Tab" | "ISO_Left_Tab") =>
            {
                return self
                    .settings_keyboard_focus(Some(modifiers.shift || key == "ISO_Left_Tab"));
            }
            InputEvent::KeyPress { key, modifiers }
                if self.settings_text_input.is_none()
                    && self.settings_focus.as_deref() != Some("search")
                    && (self.matches_configured_keybind(
                        kaze_config::config_types::KeybindAction::Validate,
                        key,
                        modifiers,
                    ) || (!modifiers.control
                        && !modifiers.alt
                        && !modifiers.super_key
                        && matches!(key.as_str(), "Space" | "space" | " "))) =>
            {
                return self.settings_keyboard_focus(None);
            }
            InputEvent::KeyPress { key, modifiers }
                if modifiers.control
                    && !modifiers.alt
                    && matches!(key.as_str(), "Tab" | "ISO_Left_Tab") =>
            {
                let total = parity_session::SETTINGS_TABS.len();
                if total > 0 {
                    let cur = self.active_settings_page_index();
                    let next = if modifiers.shift || key == "ISO_Left_Tab" {
                        (cur + total - 1) % total
                    } else {
                        (cur + 1) % total
                    };
                    self.select_settings_page(next);
                }
            }
            InputEvent::KeyPress { key, modifiers }
                if (modifiers.control || modifiers.alt)
                    && !modifiers.shift
                    && key.len() == 1
                    && matches!(key.as_bytes()[0], b'1'..=b'9') =>
            {
                let idx = (key.as_bytes()[0] - b'1') as usize;
                self.select_settings_page(idx);
            }
            InputEvent::KeyPress { key, modifiers }
                if modifiers.control
                    && !modifiers.shift
                    && !modifiers.alt
                    && matches!(key.as_str(), "o" | "O") =>
            {
                self.toggle_settings_modified_filter();
            }
            InputEvent::KeyPress { key, modifiers }
                if !modifiers.control
                    && !modifiers.alt
                    && self.settings_text_input.is_none()
                    && (matches!(
                        key.as_str(),
                        "Up" | "ArrowUp"
                            | "Down"
                            | "ArrowDown"
                            | "Page_Up"
                            | "PageUp"
                            | "Page_Down"
                            | "PageDown"
                    ) || (matches!(key.as_str(), "Home" | "End")
                        && self.settings_focus.as_deref() != Some("search"))) =>
            {
                let max_scroll = self.settings_content_max_scroll();
                match key.as_str() {
                    "Up" | "ArrowUp" => {
                        self.settings_scroll = (self.settings_scroll - 56.0).clamp(0.0, max_scroll);
                    }
                    "Down" | "ArrowDown" => {
                        self.settings_scroll = (self.settings_scroll + 56.0).clamp(0.0, max_scroll);
                    }
                    "Page_Up" | "PageUp" => {
                        self.settings_scroll =
                            (self.settings_scroll - 280.0).clamp(0.0, max_scroll);
                    }
                    "Page_Down" | "PageDown" => {
                        self.settings_scroll =
                            (self.settings_scroll + 280.0).clamp(0.0, max_scroll);
                    }
                    "Home" => {
                        self.settings_scroll = 0.0;
                    }
                    "End" => {
                        self.settings_scroll = max_scroll;
                    }
                    _ => {}
                }
            }
            InputEvent::KeyPress { .. } | InputEvent::TextInput(_) => {
                if let Some((ref path, ref mut ti)) = self.settings_text_input {
                    let focused_match = self.settings_focus.as_deref().is_some_and(|f| {
                        f.starts_with("setting:")
                            || f.starts_with("widget-setting:")
                            || f.starts_with("hook:")
                            || f == "bar:rename"
                    });
                    if focused_match {
                        if let Some(result) = drive_text_input(
                            ti,
                            event,
                            now_ms,
                            self.settings.config.shell.readline_shortcuts,
                        ) {
                            let update = result
                                .changed
                                .then(|| (path.clone(), ti.value().to_owned()));
                            let submitted = result.submit;
                            let cur_val = ti.value().to_owned();
                            let cur_path = path.clone();
                            self.dispatch_text_edit(result);
                            if cur_path == "__bar_rename__" {
                                if submitted {
                                    self.commit_settings_text_value(&cur_path, cur_val);
                                    self.settings_text_input = None;
                                }
                            } else if let Some((target_path, next_val)) = update {
                                self.commit_settings_text_value(&target_path, next_val);
                            }
                            self.mark_panel_dirty();
                            return true;
                        }
                    }
                }
                if let Some(index) = self
                    .settings_focus
                    .as_deref()
                    .and_then(|f| f.strip_prefix("setting:"))
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    if let Some(path) = parity_session::setting_resolved_path_for_bar(
                        index,
                        &self.settings.config,
                        self.settings_target_bar.as_deref(),
                    ) {
                        if parity_session::setting_is_text(&path) {
                            let cur = self.read_config_string_at(&path);
                            let mut ti = TextInput::new(&cur);
                            ti.focus(true, now_ms);
                            let end = ti.value().len();
                            ti.set_selection(end, end);
                            let result = drive_text_input(
                                &mut ti,
                                event,
                                now_ms,
                                self.settings.config.shell.readline_shortcuts,
                            )
                            .unwrap_or_default();
                            if self.dispatch_text_edit(result) {
                                self.commit_settings_text_value(&path, ti.value().to_owned());
                            }
                            self.settings_text_input = Some((path, ti));
                            return true;
                        }
                    }
                }
                if self.settings_text_input.is_none()
                    && self
                        .settings_focus
                        .as_deref()
                        .is_some_and(|f| f != "search")
                    && matches!(event, InputEvent::TextInput(TextEvent::Commit(text)) if text == " ")
                {
                    return true;
                }
                if self.settings_focus.as_deref() != Some("search")
                    && matches!(event, InputEvent::TextInput(_))
                {
                    self.settings_focus = Some("search".to_owned());
                    self.settings_search_input = TextInput::new(self.settings.query());
                    self.settings_search_input.focus(true, now_ms);
                    let search_end = self.settings_search_input.value().len();
                    self.settings_search_input
                        .set_selection(search_end, search_end);
                }
                if self.settings_focus.as_deref() == Some("search") {
                    if self.settings_search_input.value() != self.settings.query() {
                        self.settings_search_input = TextInput::new(self.settings.query());
                        self.settings_search_input.focus(true, now_ms);
                        let search_end = self.settings_search_input.value().len();
                        self.settings_search_input
                            .set_selection(search_end, search_end);
                    }
                    if let Some(result) = drive_text_input(
                        &mut self.settings_search_input,
                        event,
                        now_ms,
                        self.settings.config.shell.readline_shortcuts,
                    ) {
                        if self.dispatch_text_edit(result) {
                            self.settings_preedit.clear();
                            self.settings.set_query(self.settings_search_input.value());
                            self.settings_scroll = 0.0;
                        }
                        return true;
                    }
                }
                return false;
            }
            _ => return false,
        }
        true
    }

    fn commit_settings_text_value(&mut self, path: &str, raw: String) {
        if let Some(rest) = path.strip_prefix("__hook_cmd__:") {
            if let Some((kind_str, pos_str)) = rest.rsplit_once(':') {
                if let (Some(kind), Ok(pos)) = (
                    kaze_config::config_types::HookKind::from_key(kind_str),
                    pos_str.parse::<usize>(),
                ) {
                    if let Some(cmds) = self.settings.config.hooks.commands.get_mut(&kind) {
                        if pos < cmds.len() {
                            cmds[pos] = raw;
                            let arr: Vec<serde_json::Value> = cmds
                                .iter()
                                .cloned()
                                .map(serde_json::Value::String)
                                .collect();
                            let key_path = format!("hooks.{}", kind.as_str());
                            self.settings.set(key_path, serde_json::Value::Array(arr));
                            self.persist_settings_patches();
                            self.pending_config_reload = true;
                            self.mark_panel_dirty();
                        }
                    }
                }
            }
            return;
        }
        if path == "__bar_rename__" {
            let next_name = raw.trim().to_owned();
            let valid = !next_name.is_empty()
                && next_name != "order"
                && next_name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            if !valid {
                self.settings_error =
                    Some("Bar name must be non-empty ASCII letters, digits, '-' or '_'".to_owned());
                return;
            }
            let current_name = self
                .settings_target_bar
                .clone()
                .or_else(|| self.settings.config.bars.first().map(|b| b.name.clone()))
                .unwrap_or_else(|| "default".to_owned());
            if next_name == current_name {
                self.settings_error = None;
                return;
            }
            if self
                .settings
                .config
                .bars
                .iter()
                .any(|b| b.name == next_name)
            {
                self.settings_error = Some(format!("Bar '{next_name}' already exists"));
                return;
            }
            if self
                .settings
                .config
                .bars
                .iter()
                .any(|b| b.name == current_name)
            {
                self.pending_bar_ops.push(PendingBarOp::Rename {
                    old: current_name,
                    new: next_name,
                });
                self.settings_error = None;
                self.mark_panel_dirty();
            }
            return;
        }
        if parity_session::setting_is_string_list(path) {
            let items: Vec<serde_json::Value> = raw
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(|item| serde_json::Value::String(item.to_owned()))
                .collect();
            self.settings.set(path, serde_json::Value::Array(items));
        } else if raw.trim().is_empty() && path.starts_with("shell.session.power.") {
            self.pending_settings_clears.push(path.to_owned());
        } else {
            self.settings.set(path, serde_json::Value::String(raw));
        }
        self.persist_settings_patches();
    }

    fn read_config_string_at(&self, path: &str) -> String {
        let Ok(config) = serde_json::to_value(&self.settings.config) else {
            return String::new();
        };
        match path.split('.').try_fold(&config, |value, key| {
            value
                .get(key)
                .or_else(|| key.parse::<usize>().ok().and_then(|idx| value.get(idx)))
        }) {
            Some(serde_json::Value::String(text)) => text.clone(),
            Some(serde_json::Value::Array(items)) => items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            _ => String::new(),
        }
    }

    pub(super) fn parity_settings_press(&mut self, hit: HitRegion, position: Point) -> bool {
        if self.locked {
            return false;
        }
        let id = hit.id.as_str();
        let now_ms = self.motion_elapsed_ms();
        let previous = self.storage_confirm.take();
        let storage = match id {
            "action:clipboard-retry" => Some((HistoryKind::Clipboard, None)),
            "action:notifications-retry" => Some((HistoryKind::Notifications, None)),
            "action:clipboard-reset" => {
                Some((HistoryKind::Clipboard, Some("action:clipboard-reset")))
            }
            "action:notifications-reset" => Some((
                HistoryKind::Notifications,
                Some("action:notifications-reset"),
            )),
            _ => None,
        };
        if let Some((target, reset)) = storage {
            self.pending_settings_reset = None;
            if reset.is_some() && reset != previous {
                self.storage_confirm = reset;
            } else {
                self.storage_action = Some(if reset.is_some() {
                    StorageAction::Reset(target)
                } else {
                    StorageAction::Retry(target)
                });
            }
            self.mark_panel_dirty();
            return true;
        }
        if id == "menu:reset-defaults" {
            self.request_settings_reset(PendingSettingsReset::All);
            return true;
        }
        if id == "reset-page" {
            if !self.settings.query().trim().is_empty() {
                return true;
            }
            self.request_settings_reset(PendingSettingsReset::Page(
                self.active_settings_page_index(),
            ));
            return true;
        }
        self.pending_settings_reset = None;
        if id == "header-drag" {
            self.pending_toplevel_move = true;
            return true;
        }
        if id == "subview:back" || id == "widget-inspector:back" {
            self.settings_subview = 0;
            self.settings_target_bar = None;
            self.settings_target_widget = None;
            self.settings_text_input = None;
            self.settings_scroll = 0.0;
            return true;
        }
        if id == "menu-close" {
            self.settings_menu_open = false;
            return true;
        }
        if id == "menu" {
            self.settings_menu_open = !self.settings_menu_open;
            return true;
        }
        if id == "menu:expand-collapse-all" {
            let expand_all = !self.settings.config.shell.settings_expand_all_groups;
            self.settings.set(
                "shell.settings_expand_all_groups",
                serde_json::Value::Bool(expand_all),
            );
            self.persist_settings_patches();
            self.settings_expanded_groups = None;
            self.settings_menu_open = false;
            return true;
        }
        if id == "menu:export-config" {
            self.settings_menu_open = false;
            if !self.live_mode || cfg!(test) {
                return true;
            }
            self.pending_export_config = true;
            return true;
        }
        if id == "action:palette-inspector" {
            self.settings_menu_open = false;
            self.settings_subview = 1;
            self.settings_scroll = 0.0;
            self.settings_text_input = None;
            return true;
        }
        if id == "action:hooks" {
            self.settings_menu_open = false;
            self.settings_subview = 2;
            self.settings_scroll = 0.0;
            self.settings_text_input = None;
            return true;
        }
        if id == "action:plugins" {
            self.settings_menu_open = false;
            self.settings_subview = 3;
            self.settings_scroll = 0.0;
            self.settings_text_input = None;
            return true;
        }
        if id == "settings-error:dismiss" {
            self.settings_error = None;
            return true;
        }
        if let Some(bar_name) = id.strip_prefix("bar:select:") {
            self.settings_target_bar = Some(bar_name.to_owned());
            self.settings_text_input = None;
            self.settings_scroll = 0.0;
            return true;
        }
        if id == "bar:create" {
            let mut next_idx = self.settings.config.bars.len() + 1;
            let mut candidate = format!("bar-{next_idx}");
            while self
                .settings
                .config
                .bars
                .iter()
                .any(|b| b.name == candidate)
            {
                next_idx += 1;
                candidate = format!("bar-{next_idx}");
            }
            let new_bar = kaze_config::config_types::BarConfig {
                name: candidate.clone(),
                ..kaze_config::config_types::BarConfig::default()
            };
            self.settings.config.bars.push(new_bar);
            self.settings_target_bar = Some(candidate.clone());
            self.pending_bar_ops.push(PendingBarOp::Create(candidate));
            self.settings_error = None;
            self.mark_panel_dirty();
            return true;
        }
        if id == "hook:add" {
            let entry = self
                .settings
                .config
                .hooks
                .commands
                .entry(kaze_config::config_types::HookKind::Started)
                .or_default();
            entry.push("true".to_owned());
            let arr: Vec<serde_json::Value> = entry
                .iter()
                .cloned()
                .map(serde_json::Value::String)
                .collect();
            self.settings
                .set("hooks.started", serde_json::Value::Array(arr));
            self.persist_settings_patches();
            self.pending_config_reload = true;
            self.mark_panel_dirty();
            return true;
        }
        if let Some(kind_idx) = id
            .strip_prefix("hook:")
            .and_then(|s| s.strip_suffix(":kind"))
            .and_then(|s| s.parse::<usize>().ok())
        {
            let mut target: Option<(kaze_config::config_types::HookKind, usize)> = None;
            let mut flat = 0usize;
            for (kind, cmds) in &self.settings.config.hooks.commands {
                for pos in 0..cmds.len() {
                    if flat == kind_idx {
                        target = Some((*kind, pos));
                        break;
                    }
                    flat += 1;
                }
                if target.is_some() {
                    break;
                }
            }
            if let Some((old_kind, pos)) = target {
                const ALL_KINDS: [kaze_config::config_types::HookKind; 20] = [
                    kaze_config::config_types::HookKind::Started,
                    kaze_config::config_types::HookKind::WallpaperChanged,
                    kaze_config::config_types::HookKind::ColorsChanged,
                    kaze_config::config_types::HookKind::ThemeModeChanged,
                    kaze_config::config_types::HookKind::SessionLocked,
                    kaze_config::config_types::HookKind::SessionUnlocked,
                    kaze_config::config_types::HookKind::LoggingOut,
                    kaze_config::config_types::HookKind::Rebooting,
                    kaze_config::config_types::HookKind::ShuttingDown,
                    kaze_config::config_types::HookKind::WifiEnabled,
                    kaze_config::config_types::HookKind::WifiDisabled,
                    kaze_config::config_types::HookKind::BluetoothEnabled,
                    kaze_config::config_types::HookKind::BluetoothDisabled,
                    kaze_config::config_types::HookKind::BatteryCharging,
                    kaze_config::config_types::HookKind::BatteryDischarging,
                    kaze_config::config_types::HookKind::BatteryPlugged,
                    kaze_config::config_types::HookKind::BatteryPercentageChanged,
                    kaze_config::config_types::HookKind::PowerProfileChanged,
                    kaze_config::config_types::HookKind::OnDndChange,
                    kaze_config::config_types::HookKind::OnLayoutChange,
                ];
                let next_idx = ALL_KINDS
                    .iter()
                    .position(|k| *k == old_kind)
                    .map_or(0, |i| (i + 1) % ALL_KINDS.len());
                let new_kind = ALL_KINDS[next_idx];
                if let Some(old_cmds) = self.settings.config.hooks.commands.get_mut(&old_kind) {
                    if pos < old_cmds.len() {
                        let cmd = old_cmds.remove(pos);
                        let old_arr: Vec<serde_json::Value> = old_cmds
                            .iter()
                            .cloned()
                            .map(serde_json::Value::String)
                            .collect();
                        if old_cmds.is_empty() {
                            self.settings.config.hooks.commands.remove(&old_kind);
                        }
                        self.settings.set(
                            format!("hooks.{}", old_kind.as_str()),
                            serde_json::Value::Array(old_arr),
                        );
                        let new_cmds = self
                            .settings
                            .config
                            .hooks
                            .commands
                            .entry(new_kind)
                            .or_default();
                        new_cmds.push(cmd);
                        let new_arr: Vec<serde_json::Value> = new_cmds
                            .iter()
                            .cloned()
                            .map(serde_json::Value::String)
                            .collect();
                        self.settings.set(
                            format!("hooks.{}", new_kind.as_str()),
                            serde_json::Value::Array(new_arr),
                        );
                        self.persist_settings_patches();
                        self.settings_text_input = None;
                        self.pending_config_reload = true;
                        self.mark_panel_dirty();
                    }
                }
            }
            return true;
        }
        if let Some(cmd_idx) = id
            .strip_prefix("hook:")
            .and_then(|s| s.strip_suffix(":cmd"))
            .and_then(|s| s.parse::<usize>().ok())
        {
            let mut target: Option<(kaze_config::config_types::HookKind, usize, String)> = None;
            let mut flat = 0usize;
            for (kind, cmds) in &self.settings.config.hooks.commands {
                for (pos, cmd) in cmds.iter().enumerate() {
                    if flat == cmd_idx {
                        target = Some((*kind, pos, cmd.clone()));
                        break;
                    }
                    flat += 1;
                }
                if target.is_some() {
                    break;
                }
            }
            if let Some((kind, pos, cur)) = target {
                let edit_key = format!("__hook_cmd__:{}:{pos}", kind.as_str());
                if !self
                    .settings_text_input
                    .as_ref()
                    .is_some_and(|(p, _)| p == &edit_key)
                {
                    let mut ti = TextInput::new(&cur);
                    ti.focus(true, now_ms);
                    let end = ti.value().len();
                    ti.set_selection(end, end);
                    self.settings_text_input = Some((edit_key, ti));
                }
                self.settings_focus = Some(id.to_owned());
                self.mark_panel_dirty();
            }
            return true;
        }
        if let Some(rm_idx) = id
            .strip_prefix("hook:")
            .and_then(|s| s.strip_suffix(":remove"))
            .and_then(|s| s.parse::<usize>().ok())
        {
            let mut target: Option<(kaze_config::config_types::HookKind, usize)> = None;
            let mut flat = 0usize;
            for (kind, cmds) in &self.settings.config.hooks.commands {
                for pos in 0..cmds.len() {
                    if flat == rm_idx {
                        target = Some((*kind, pos));
                        break;
                    }
                    flat += 1;
                }
                if target.is_some() {
                    break;
                }
            }
            if let Some((kind, pos)) = target {
                if let Some(cmds) = self.settings.config.hooks.commands.get_mut(&kind) {
                    if pos < cmds.len() {
                        cmds.remove(pos);
                        let key_path = format!("hooks.{}", kind.as_str());
                        let arr: Vec<serde_json::Value> = cmds
                            .iter()
                            .cloned()
                            .map(serde_json::Value::String)
                            .collect();
                        if cmds.is_empty() {
                            self.settings.config.hooks.commands.remove(&kind);
                        }
                        self.settings.set(key_path, serde_json::Value::Array(arr));
                        self.persist_settings_patches();
                        self.settings_text_input = None;
                        self.pending_config_reload = true;
                        self.mark_panel_dirty();
                    }
                }
            }
            return true;
        }
        if id == "bar:rename" {
            let cur = self
                .settings_target_bar
                .clone()
                .or_else(|| self.settings.config.bars.first().map(|b| b.name.clone()))
                .unwrap_or_else(|| "default".to_owned());
            if !self.settings_renameable_bars.is_empty()
                && !self.settings_renameable_bars.contains(&cur)
            {
                return true;
            }
            if !self
                .settings_text_input
                .as_ref()
                .is_some_and(|(p, _)| p == "__bar_rename__")
            {
                let mut ti = TextInput::new(&cur);
                ti.focus(true, now_ms);
                let end = ti.value().len();
                ti.set_selection(end, end);
                self.settings_text_input = Some(("__bar_rename__".to_owned(), ti));
            }
            self.settings_focus = Some("bar:rename".to_owned());
            return true;
        }
        if let Some(plugin_id) = id
            .strip_prefix("plugin:")
            .and_then(|s| s.strip_suffix(":toggle"))
        {
            if !self.installed_plugins.iter().any(|p| p == plugin_id) {
                self.installed_plugins.push(plugin_id.to_owned());
                self.installed_plugins.sort();
                self.installed_plugins.dedup();
            }
            let currently = self
                .settings
                .config
                .plugins
                .enabled
                .iter()
                .any(|p| p == plugin_id);
            if currently {
                self.settings
                    .config
                    .plugins
                    .enabled
                    .retain(|p| p != plugin_id);
            } else {
                self.settings
                    .config
                    .plugins
                    .enabled
                    .push(plugin_id.to_owned());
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
            return true;
        }
        if let Some(tok_name) = id.strip_prefix("palette-token:") {
            let pal = kaze_ui::Palette::from_theme_style(&self.style);
            let role_col = match tok_name {
                "m3Primary" => pal.primary,
                "m3OnPrimary" => pal.on_primary,
                "m3PrimaryContainer" => pal.primary_container,
                "m3OnPrimaryContainer" => pal.on_primary_container,
                "m3Secondary" => pal.secondary,
                "m3OnSecondary" => pal.on_secondary,
                "m3SecondaryContainer" => pal.secondary_container,
                "m3OnSecondaryContainer" => pal.on_secondary_container,
                "m3Tertiary" => pal.tertiary,
                "m3OnTertiary" => pal.on_tertiary,
                "m3Error" => pal.error,
                "m3OnError" => pal.on_error,
                "m3Surface" => pal.surface,
                "m3OnSurface" => pal.on_surface,
                "m3SurfaceContainer" => pal.surface_container,
                "m3SurfaceContainerLow" => pal.surface_container_low,
                "m3SurfaceContainerHigh" => pal.surface_container_high,
                "m3OnSurfaceVariant" => pal.on_surface_variant,
                "m3OutlineVariant" => pal.outline_variant,
                "m3Hover" => pal.hover,
                "m3Shadow" => pal.shadow,
                _ => pal.primary,
            };
            let hex = parity_session::format_hex_color(ColorF::rgba(
                role_col.r / 255.0,
                role_col.g / 255.0,
                role_col.b / 255.0,
                role_col.a / 255.0,
            ));
            self.enqueue_copy_text(hex.clone());
            self.push_transient_notification(
                9905,
                "Kaze Shell".to_owned(),
                format!("Copied {tok_name}"),
                hex,
                Duration::from_secs(4),
            );
            return true;
        }
        if id == "widget-inspector:enabled" {
            if let Some(widget_name) = self.settings_target_widget.clone() {
                let enabled = self
                    .settings
                    .config
                    .widgets
                    .get(&widget_name)
                    .is_none_or(|w| w.get_bool("enabled", true));
                self.settings.set(
                    format!("widget.{widget_name}.enabled"),
                    serde_json::Value::Bool(!enabled),
                );
                self.persist_settings_patches();
            }
            return true;
        }
        if id == "widget-inspector:reset" {
            if let Some(widget_name) = self.settings_target_widget.clone() {
                self.pending_settings_clears
                    .push(format!("widget.{widget_name}"));
            }
            return true;
        }
        if let Some(raw_key) = id.strip_prefix("widget-setting:") {
            if let Some(widget_name) = self.settings_target_widget.clone() {
                let (key, step) = if let Some(k) = raw_key.strip_suffix("-dec") {
                    (k, -1_i64)
                } else if let Some(k) = raw_key.strip_suffix("-inc") {
                    (k, 1_i64)
                } else {
                    (raw_key, 0_i64)
                };
                let fields =
                    parity_session::widget_inspector_fields(&self.settings.config, &widget_name);
                if let Some((_, val)) = fields.into_iter().find(|(k, _)| k == key) {
                    let path = format!("widget.{widget_name}.{key}");
                    match val {
                        serde_json::Value::Bool(b) => {
                            self.settings.set(&path, serde_json::Value::Bool(!b));
                            self.persist_settings_patches();
                        }
                        serde_json::Value::Number(num) => {
                            if let Some(cur) = num.as_i64() {
                                let (min_v, max_v) = parity_session::widget_setting_int_bounds(key);
                                let next = cur.saturating_add(step).clamp(min_v, max_v);
                                self.settings.set(&path, serde_json::Value::from(next));
                                self.persist_settings_patches();
                            } else if let Some(cur) = num.as_f64() {
                                let delta = if key.contains("opacity") || key.contains("scale") {
                                    0.05
                                } else {
                                    1.0
                                } * step as f64;
                                let next = ((cur + delta) * 100.0).round() / 100.0;
                                self.settings.set(&path, serde_json::Value::from(next));
                                self.persist_settings_patches();
                            }
                        }
                        serde_json::Value::String(cur) => {
                            let mut ti = TextInput::new(&cur);
                            ti.focus(true, now_ms);
                            let end = ti.value().len();
                            ti.set_selection(end, end);
                            self.settings_text_input = Some((path, ti));
                            self.settings_focus = Some(format!("widget-setting:{key}"));
                        }
                        _ => {}
                    }
                }
            }
            return true;
        }
        self.settings_menu_open = false;
        if let Some(opt_action) = id.strip_prefix("opt:") {
            match opt_action {
                "mirror:fast" => self
                    .optimizer
                    .start_mirror_scan("fast", &self.wallpaper_scan_wakeup),
                "mirror:deep" => self
                    .optimizer
                    .start_mirror_scan("deep", &self.wallpaper_scan_wakeup),
                "mirror:bench" => self
                    .optimizer
                    .start_mirror_scan("bench", &self.wallpaper_scan_wakeup),
                "mirror:apply" => self
                    .optimizer
                    .apply_mirror_staged(&self.wallpaper_scan_wakeup),
                "mirror:rollback" => self
                    .optimizer
                    .press_mirror_rollback(&self.wallpaper_scan_wakeup),
                "mirror:cancel" => self.optimizer.cancel_mirror_scan(),
                "mirror:refresh" => self
                    .optimizer
                    .refresh_mirror_status(&self.wallpaper_scan_wakeup),
                "mirror:tui" => {
                    let _ = crate::live_features::spawn_detached_shell_command(
                        "kaze-mirror --tui-window",
                    );
                }
                "tune:apply" => self.optimizer.apply_tune(&self.wallpaper_scan_wakeup),
                "tune:rollback" => self
                    .optimizer
                    .press_tune_rollback(&self.wallpaper_scan_wakeup),
                "tune:refresh" => self
                    .optimizer
                    .refresh_tune_status(&self.wallpaper_scan_wakeup),
                "tune:bw-dec" => self
                    .optimizer
                    .step_tune_bandwidth(-1, &self.wallpaper_scan_wakeup),
                "tune:bw-inc" => self
                    .optimizer
                    .step_tune_bandwidth(1, &self.wallpaper_scan_wakeup),
                "tune:bw-auto" => self
                    .optimizer
                    .reset_tune_bandwidth(&self.wallpaper_scan_wakeup),
                "tune:rtt-dec" => self
                    .optimizer
                    .step_tune_rtt(-1, &self.wallpaper_scan_wakeup),
                "tune:rtt-inc" => self.optimizer.step_tune_rtt(1, &self.wallpaper_scan_wakeup),
                "tune:rtt-auto" => self.optimizer.reset_tune_rtt(&self.wallpaper_scan_wakeup),
                "tune:wifi:auto" => self
                    .optimizer
                    .set_tune_wifi_powersave("auto", &self.wallpaper_scan_wakeup),
                "tune:wifi:off" => self
                    .optimizer
                    .set_tune_wifi_powersave("off", &self.wallpaper_scan_wakeup),
                "tune:wifi:keep" => self
                    .optimizer
                    .set_tune_wifi_powersave("keep", &self.wallpaper_scan_wakeup),
                _ => {}
            }
            self.settings_focus = Some(hit.id.clone());
            self.mark_panel_dirty();
            return true;
        }
        if let Some(index) =
            hit_index(id, "tab:").filter(|&index| index < parity_session::SETTINGS_TABS.len())
        {
            self.select_settings_page(index);
        } else if let Some(index) = hit_index(id, "subtab:") {
            self.settings_subtab = index;
            self.settings_subview = 0;
            self.settings_expanded_groups = Some(vec![index]);
            self.settings_scroll = 0.0;
        } else if let Some(group) = hit_index(id, "group:") {
            let mut groups = self.settings_expanded_groups.clone().unwrap_or_else(|| {
                if self.settings.config.shell.settings_expand_all_groups {
                    (0..parity_session::APPEARANCE_GROUP_COUNT).collect()
                } else {
                    vec![self.settings_subtab]
                }
            });
            if let Some(pos) = groups.iter().position(|&g| g == group) {
                groups.remove(pos);
            } else {
                groups.push(group);
            }
            self.settings_expanded_groups = Some(groups);
        } else if matches!(id, "search:clear" | "search/clear") {
            self.settings.set_query("");
            self.settings_search_input = TextInput::new("");
            self.settings_scroll = 0.0;
        } else if id == "search" {
            self.settings_search_input = TextInput::new(self.settings.query());
            self.settings_search_input.focus(true, now_ms);
            let search_end = self.settings_search_input.value().len();
            self.settings_search_input
                .set_selection(search_end, search_end);
            self.settings_text_input = None;
        } else if id == "advanced-toggle" {
            let next = !self
                .settings_advanced
                .unwrap_or(self.settings.config.shell.settings_show_advanced);
            self.settings_advanced = Some(next);
            self.settings_scroll = 0.0;
        } else if id == "overridden-toggle" {
            self.toggle_settings_modified_filter();
        } else if let Some(index) = hit_index(id, "reset:") {
            if let Some(path) = parity_session::setting_resolved_path_for_bar(
                index,
                &self.settings.config,
                self.settings_target_bar.as_deref(),
            ) {
                self.pending_settings_clears.push(path);
            }
        } else if let Some(index) = id
            .strip_prefix("setting:")
            .and_then(|suffix| suffix.split(['-', ':']).next()?.parse().ok())
        {
            if let Some(path) = parity_session::setting_resolved_path_for_bar(
                index,
                &self.settings.config,
                self.settings_target_bar.as_deref(),
            ) {
                if parity_session::setting_is_text(&path) {
                    let cur = self.read_config_string_at(&path);
                    let mut ti = TextInput::new(&cur);
                    ti.focus(true, now_ms);
                    let end = ti.value().len();
                    ti.set_selection(end, end);
                    self.settings_text_input = Some((path, ti));
                    self.settings_focus = Some(format!("setting:{index}"));
                    return true;
                }
                self.settings_text_input = None;
                self.patch_parity_setting(&path, &hit, position);
            } else if let Some(action) = parity_session::setting_action_id(index) {
                if action.starts_with("action:clipboard-")
                    || action.starts_with("action:notifications-")
                {
                    self.storage_confirm = previous;
                    return self.parity_settings_press(
                        HitRegion {
                            id: action.into(),
                            ..hit
                        },
                        position,
                    );
                }
                let action_title = parity_session::setting_action_title(index).unwrap_or_default();
                self.settings_scroll = 0.0;
                match action_title {
                    "Palette Inspector" => {
                        self.settings_subview = 1;
                    }
                    "Hooks" => {
                        self.settings_subview = 2;
                    }
                    "Plugins" => {
                        self.settings_subview = 3;
                    }
                    _ => {}
                }
            }
        } else {
            return false;
        }
        self.settings_focus = Some(hit.id);
        true
    }

    fn patch_parity_setting(&mut self, path: &str, hit: &HitRegion, position: Point) {
        use serde_json::Value;

        let Ok(config) = serde_json::to_value(&self.settings.config) else {
            return;
        };
        let current_opt = path.split('.').try_fold(&config, |value, key| {
            value
                .get(key)
                .or_else(|| key.parse::<usize>().ok().and_then(|idx| value.get(idx)))
        });
        let id = hit.id.as_str();
        let next = match current_opt {
            Some(Value::Bool(enabled)) => Value::Bool(!enabled),
            Some(Value::Number(number)) if id.ends_with("-dec") || id.ends_with("-inc") => {
                let Some(value) = number.as_i64() else {
                    return;
                };
                let stride = parity_session::setting_stepper_step(path);
                let step = if id.ends_with("-dec") {
                    -stride
                } else {
                    stride
                };
                let raw = value.saturating_add(step);
                let clamped = parity_session::setting_stepper_bounds(path)
                    .map_or(raw, |(min, max)| raw.clamp(min, max));
                Value::from(clamped)
            }
            Some(Value::Number(_)) => {
                let Some(frac) = SliderMetrics::track_fraction_for_x(position.x, hit.rect, false)
                else {
                    return;
                };
                let fraction = f64::from(frac);
                let Some((min, max, step)) = parity_session::setting_slider_bounds(path) else {
                    return;
                };
                Value::from(((fraction * (max - min) / step).round() * step + min).clamp(min, max))
            }
            Some(Value::String(current)) => {
                let choices = parity_session::setting_choice_keys(path);
                if choices.is_empty() {
                    return;
                }
                let selected = id
                    .split(':')
                    .nth(2)
                    .and_then(|index| index.parse::<usize>().ok())
                    .or_else(|| {
                        choices
                            .iter()
                            .position(|choice| choice.eq_ignore_ascii_case(current))
                            .map(|index| (index + 1) % choices.len())
                    })
                    .or(Some(0));
                let Some(choice) = selected.and_then(|index| choices.get(index)) else {
                    return;
                };
                Value::String(choice.clone())
            }
            None | Some(Value::Null) => {
                let choices = parity_session::setting_choice_keys(path);
                if choices.is_empty() {
                    return;
                }
                let selected = id
                    .split(':')
                    .nth(2)
                    .and_then(|index| index.parse::<usize>().ok())
                    .or_else(|| {
                        choices
                            .iter()
                            .position(|choice| choice.is_empty())
                            .map(|index| (index + 1) % choices.len())
                    })
                    .or(Some(0));
                let Some(choice) = selected.and_then(|index| choices.get(index)) else {
                    return;
                };
                Value::String(choice.clone())
            }
            _ => return,
        };
        self.settings.set(path, next);
        if self.panel_slider.is_some() {
            let now = Instant::now();
            let due = self
                .last_slider_commit_at
                .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(16));
            if due {
                self.last_slider_commit_at = Some(now);
                self.slider_dirty_pending = false;
                self.persist_settings_patches();
            } else {
                self.slider_dirty_pending = true;
            }
        } else {
            self.last_slider_commit_at = Some(Instant::now());
            self.slider_dirty_pending = false;
            self.persist_settings_patches();
        }
    }
    pub(super) fn export_config_text_with_home(
        &mut self,
        home_os: Option<std::ffi::OsString>,
        toml_text: &str,
    ) -> bool {
        if let Ok(target) = export_config_to_home(home_os, toml_text) {
            self.push_transient_notification(
                9903,
                "Kaze Shell".to_owned(),
                "Config Exported".to_owned(),
                target.to_string_lossy().into_owned(),
                Duration::from_secs(4),
            );
            return true;
        }
        false
    }

    #[cfg(test)]
    fn export_config_with_home(&mut self, home_os: Option<std::ffi::OsString>) -> bool {
        if let Ok(toml_text) = toml::to_string_pretty(&self.settings.config) {
            return self.export_config_text_with_home(home_os, &toml_text);
        }
        false
    }
}

fn export_config_to_home(
    home_os: Option<std::ffi::OsString>,
    toml_text: &str,
) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    static EXPORT_TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = home_os
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir())
        .ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is unset or invalid")
        })?;
    let target = dir.join("kaze-shell-export.toml");
    if fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "refusing to overwrite symlink",
        ));
    }
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seq = EXPORT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".kaze-shell-export.{pid}.{nanos}.{seq}.tmp"));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    if let Err(err) = file.write_all(toml_text.as_bytes()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    drop(file);
    if let Err(err) = fs::rename(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(target)
}

#[cfg(test)]
mod cycle5c_tests {
    use super::*;
    use kaze_config::config_types::SessionPanelActionConfig;
    use kaze_system::desktop_entry::DesktopAction;
    use kaze_ui::input::Modifiers;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn launcher_ctx_action_uses_argv_launch_without_shell_injection() {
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

        let desktop_path = dir.path().join("safe.desktop");
        let entry = DesktopEntry {
            id: "org.example.launcher".to_owned(),
            name: "LauncherSafe".to_owned(),
            exec: "true".to_owned(),
            path: desktop_path.clone(),
            actions: vec![DesktopAction {
                id: "inject".to_owned(),
                name: "Inject".to_owned(),
                exec: format!("{} $(touch {}) %U", probe.display(), pwned.display()),
                icon: String::new(),
                name_lower: "inject".to_owned(),
                exec_lower: String::new(),
            }],
            ..DesktopEntry::default()
        };

        let mut state = ShellGuiState::new();
        state.desktop_entries = vec![entry];
        state.launcher = launcher_panel_for(&state.desktop_entries, &state.icon_paths);
        state.launcher_context_menu_index = Some(0);
        state.panel_manager.open(PanelId::Launcher);

        assert!(state.parity_launcher_action("ctx:action:inject").is_none());

        let deadline = Instant::now() + Duration::from_secs(2);
        while !argv_out.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(argv_out.exists(), "launcher ctx action should launch probe");
        assert!(!pwned.exists(), "shell command substitution must not run");
        let recorded = fs::read_to_string(&argv_out).expect("read argv");
        assert!(recorded.contains("$(touch"));
        assert!(!recorded.contains("%U"));
    }

    #[test]
    fn sys_kill_requires_visible_sample_and_matching_starttime() -> std::io::Result<()> {
        use std::os::unix::process::ExitStatusExt;

        let mut state = ShellGuiState::new();
        let mut child = std::process::Command::new("/bin/sleep").arg("5").spawn()?;
        let pid = child.id();
        let action = format!("sys-kill:{pid}");
        state.sample_top_processes();
        let starttime = state.top_process_starttimes[&pid];
        state.top_processes.clear();
        state.parity_control_action(&action);
        state.top_processes = vec![(pid, "sleep".to_owned(), 0.0, 1)];
        state.top_process_starttimes.remove(&pid);
        state.parity_control_action(&action);
        state.top_process_starttimes.insert(pid, starttime + 1);
        state.parity_control_action(&action);
        assert!(child.try_wait()?.is_none());
        assert_eq!(state.top_processes.len(), 1);
        state.top_process_starttimes.insert(pid, starttime);
        state.parity_control_action(&action);
        assert_eq!(child.wait()?.signal(), Some(libc::SIGTERM));
        assert!(state.top_processes.is_empty());
        assert!(state.top_processes_all.iter().all(|row| row.0 != pid));
        assert!(!state.top_process_starttimes.contains_key(&pid));
        Ok(())
    }

    #[test]
    fn sys_kill_rejects_pid_overflow_and_unlisted_pids() {
        let mut state = ShellGuiState::new();
        let self_pid = std::process::id();
        state.top_processes = vec![
            (424242, "demo".to_owned(), 1.0, 1024),
            (u32::MAX, "overflow".to_owned(), 0.5, 512),
            (0, "zero".to_owned(), 0.1, 128),
            (1, "init".to_owned(), 0.1, 128),
            (self_pid, "self".to_owned(), 0.2, 256),
        ];

        assert!(state.parity_control_action("sys-kill:4294967295").is_none());
        assert!(state.parity_control_action("sys-kill:0").is_none());
        assert!(state.parity_control_action("sys-kill:1").is_none());
        assert!(state
            .parity_control_action(&format!("sys-kill:{self_pid}"))
            .is_none());
        assert!(state.parity_control_action("sys-kill:999999").is_none());
        assert_eq!(state.top_processes.len(), 5);
        assert_eq!(state.top_processes[0].0, 424242);
    }

    #[test]
    fn clipboard_ctrl_w_handles_multibyte_utf8_whitespace_without_panic() {
        let ctrl = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        let mut state = ShellGuiState::new();
        state.clipboard_query = "foo\u{00A0}bar".to_owned();
        state.clipboard_cursor = state.clipboard_query.len();
        state
            .clipboard_editor
            .search_input
            .set_value(&state.clipboard_query);
        state
            .clipboard_editor
            .search_input
            .set_selection(state.clipboard_cursor, state.clipboard_cursor);
        state.parity_clipboard_input(
            &InputEvent::KeyPress {
                key: "w".to_owned(),
                modifiers: ctrl,
            },
            None,
        );
        assert_eq!(state.clipboard_query, "foo\u{00A0}");

        state.clipboard_query = "foo\u{3000}bar".to_owned();
        state.clipboard_cursor = state.clipboard_query.len();
        state
            .clipboard_editor
            .search_input
            .set_value(&state.clipboard_query);
        state
            .clipboard_editor
            .search_input
            .set_selection(state.clipboard_cursor, state.clipboard_cursor);
        state.parity_clipboard_input(
            &InputEvent::KeyPress {
                key: "w".to_owned(),
                modifiers: ctrl,
            },
            None,
        );
        assert_eq!(state.clipboard_query, "foo\u{3000}");

        state.clipboard_query = "foo\u{00A0}bar".to_owned();
        state.clipboard_cursor = 4;
        state.parity_clipboard_input(
            &InputEvent::KeyPress {
                key: "u".to_owned(),
                modifiers: ctrl,
            },
            None,
        );
        assert_eq!(state.clipboard_query, "\u{00A0}bar");
        assert_eq!(state.clipboard_cursor, 0);
    }

    #[test]
    fn clipboard_clear_keep_pinned_and_unconfirmed_clear_preserve_pinned_meta_and_reset_confirm() {
        let mk_state = || {
            let mut state = ShellGuiState::new();
            state.clipboard.entries = vec![
                ClipboardEntry {
                    text: "unpinned".to_owned(),
                    pinned: false,
                },
                ClipboardEntry {
                    text: "pinned-img".to_owned(),
                    pinned: true,
                },
            ];
            state.clipboard_meta = vec![
                ClipboardItemMeta {
                    mime: "text/plain".to_owned(),
                    id: ClipboardId::default(),
                    metadata: "txt".to_owned(),
                    image_bytes: None,
                },
                ClipboardItemMeta {
                    mime: "image/png".to_owned(),
                    id: ClipboardId::default(),
                    metadata: "64x64".to_owned(),
                    image_bytes: Some(Arc::from([1u8, 2, 3, 4])),
                },
            ];
            state.request_clipboard_delete(1, false);
            state
        };

        let mut s1 = mk_state();
        s1.parity_clipboard_action("clear");
        assert!(s1.parity_clipboard_action("clear-keep-pinned").is_some());
        assert_eq!(s1.clipboard.entries.len(), 1);
        assert_eq!(s1.clipboard.entries[0].text, "pinned-img");
        assert_eq!(s1.clipboard_meta.len(), 1);
        assert_eq!(s1.clipboard_meta[0].mime, "image/png");
        assert!(s1.clipboard_meta[0].image_bytes.is_some());
        assert!(s1.clipboard_confirm_delete.is_none());

        let mut s2 = mk_state();
        s2.settings.config.shell.clipboard_confirm_clear_history = false;
        assert!(s2.parity_clipboard_action("clear").is_some());
        assert_eq!(s2.clipboard.entries.len(), 1);
        assert_eq!(s2.clipboard.entries[0].text, "pinned-img");
        assert_eq!(s2.clipboard_meta.len(), 1);
        assert_eq!(s2.clipboard_meta[0].mime, "image/png");
        assert!(s2.clipboard_confirm_delete.is_none());

        let mut s3 = mk_state();
        assert!(s3.parity_clipboard_action("pin:0").is_some());
        assert!(s3.clipboard_confirm_delete.is_none());

        let mut s4 = mk_state();
        s4.parity_clipboard_action("clear");
        assert!(s4.parity_clipboard_action("clear-confirm").is_some());
        assert!(s4.clipboard.entries.is_empty());
        assert!(s4.clipboard_meta.is_empty());
        assert!(s4.clipboard_confirm_delete.is_none());

        let mut s5 = mk_state();
        assert!(s5.parity_clipboard_action("delete:0").is_none());
        assert!(s5.parity_clipboard_action("delete:0").is_some());
        assert_eq!(s5.clipboard.entries.len(), 1);
        assert!(s5.clipboard_confirm_delete.is_none());
    }

    #[test]
    fn notification_history_actions_update_manager_mirror_and_disk() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let key = dir.path().join("key");
        fs::write(&key, "cd".repeat(32))?;
        fs::write(dir.path().join("config.toml"), format!("[storage]\nkey_source = 'file'\nkey_file = '{}'\n[notification]\nhistory_retention_hours = 1\n", key.display()))?;
        let mut services = BackendServices::new_headless(dir.path()).expect("services");
        let mut state = ShellGuiState::new();
        state.live_mode = true;
        state.settings.config.notification.keep_dismissed_in_history = true;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_millis() as i64;
        let mut add = |name: &str, time| {
            services.notifications.add_or_replace(
                NotificationRequest {
                    summary: name.to_owned(),
                    ..Default::default()
                },
                Instant::now(),
                time,
            )
        };
        let delete = add("remove", now);
        let keep = add("dismiss", now);
        let expired = add("expired", now - 3_600_001);
        services.notifications.close(expired, CloseReason::Expired);
        services.save_encrypted_notification_history()?;
        state.sync_notifications_from_backend(&services);
        state.remove_notification_from_history(delete);
        state.dismiss_notification(keep);
        state.flush_backend_services(&mut services, None, None);
        assert_eq!(state.notification_history.len(), 1);
        assert_eq!(state.notification_history[0].id, keep);
        let mut reopened = BackendServices::new_headless(dir.path()).expect("restart");
        reopened.ensure_storage_key_provider();
        reopened.sync_encrypted_notification_history()?;
        assert_eq!(reopened.notifications.history().entries.len(), 1);
        assert_eq!(
            reopened.notifications.history().entries[0].notification.id,
            keep
        );
        state
            .handle_action("notifications-clear-history")
            .expect("clear history");
        state.flush_backend_services(&mut services, None, None);
        assert!(state.notification_history.is_empty());
        assert!(services.notifications.history().entries.is_empty());
        Ok(())
    }

    #[test]
    fn cc_clear_notifications_and_palette_token_toast_cleanup_and_expiry() {
        let mut state = ShellGuiState::new();
        state.panel_manager.open(PanelId::ControlCenter);
        state.push_notification(4, "App".to_owned(), "Sum".to_owned(), "Body".to_owned());
        state.hovered_toast_id = Some(4);
        state
            .toast_paused_remaining
            .insert(4, Duration::from_secs(3));
        state.toast_reply_state = Some((4, TextInput::new("a"), "r".to_owned()));
        state.cc_reply_state = Some((4, TextInput::new("b"), "r".to_owned()));
        state.cc_expanded_notifications.insert(4);
        state.dirty_surfaces.clear();
        state.pending_notification_ops.clear();

        state.apply_control_center_action(ControlCenterAction::ClearNotifications);
        assert!(state.notifications.items.is_empty());
        assert!(state.notification_history.is_empty());
        assert!(state.hovered_toast_id.is_none());
        assert!(state.toast_paused_remaining.is_empty());
        assert!(state.toast_reply_state.is_none());
        assert!(state.cc_reply_state.is_none());
        assert!(state.cc_expanded_notifications.is_empty());
        assert!(state.dirty_surfaces.contains("kaze-toast"));
        assert!(state.dirty_surfaces.contains("kaze-bar"));
        assert!(state.dirty_surfaces.contains("kaze-panel"));
        assert!(matches!(
            state.pending_notification_ops.last(),
            Some(NotificationSyncOp::ClearAll)
        ));

        state.push_notification(8, "App".to_owned(), "Hist".to_owned(), "Body".to_owned());
        state.cc_reply_state = Some((8, TextInput::new("c"), "r".to_owned()));
        state.cc_expanded_notifications.insert(8);
        state.dirty_surfaces.clear();
        state.remove_notification_from_history(8);
        assert!(state.cc_reply_state.is_none());
        assert!(!state.cc_expanded_notifications.contains(&8));
        assert!(state.dirty_surfaces.contains("kaze-toast"));
        assert!(state.dirty_surfaces.contains("kaze-bar"));
        assert!(state.dirty_surfaces.contains("kaze-panel"));

        let hit = HitRegion {
            id: "palette-token:m3Primary".to_owned(),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 20.0,
            },
        };
        assert!(state.parity_settings_press(hit, Point { x: 10.0, y: 10.0 }));
        let toast = state
            .notifications
            .items
            .iter()
            .find(|n| n.id == 9905)
            .expect("palette token toast");
        assert!(toast.expiry_time.is_some());
        assert!(toast.received_wall_ms > 0);
    }

    #[test]
    fn activate_session_entry_handles_infinite_nan_and_huge_countdowns() {
        let mut state = ShellGuiState::new();
        state.set_session_runner(|_| Ok(()));
        state.session_menu.require_confirmation = true;

        for (raw, expected) in [(f64::INFINITY, 5.0), (f64::NAN, 5.0), (1e20, 300.0)] {
            state.session_countdown = None;
            state.session_pending_entry = None;
            state.session_menu.cancel_confirmation();
            state.settings.config.shell.session.actions = vec![SessionPanelActionConfig {
                action: "shutdown".to_owned(),
                enabled: true,
                countdown_seconds: raw,
                ..SessionPanelActionConfig::default()
            }];
            assert!(state.activate_session_entry_at(0));
            let (_, _, secs) = state.session_countdown.expect("countdown armed");
            assert!((secs - expected).abs() < 1e-6);
        }
    }

    #[test]
    fn wallpaper_sort_modes_cycle_and_order_by_mtime_with_cached_keys() {
        let dir = tempfile::tempdir().expect("tempdir");
        let p_old = dir.path().join("z_old.png");
        let p_mid = dir.path().join("a_mid.png");
        let p_new = dir.path().join("m_new.png");
        for (p, secs) in [
            (&p_old, 1_700_000_000_u64),
            (&p_mid, 1_700_000_100_u64),
            (&p_new, 1_700_000_200_u64),
        ] {
            let file = fs::File::create(p).expect("create temp wallpaper");
            file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
                .expect("set mtime");
        }

        let mut state = ShellGuiState::new();
        state.wallpaper_sort_mode = 4;
        state.wallpaper_panel.items = vec![
            WallpaperEntry {
                path: p_old.to_string_lossy().into_owned(),
                name: "z_old.png".to_owned(),
                active: false,
            },
            WallpaperEntry {
                path: p_mid.to_string_lossy().into_owned(),
                name: "a_mid.png".to_owned(),
                active: false,
            },
            WallpaperEntry {
                path: p_new.to_string_lossy().into_owned(),
                name: "m_new.png".to_owned(),
                active: false,
            },
        ];

        state.parity_wallpaper_action("sort");
        assert_eq!(state.wallpaper_sort_mode, 0);
        assert_eq!(
            state
                .wallpaper_panel
                .items
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>(),
            vec!["a_mid.png", "m_new.png", "z_old.png"]
        );

        state.parity_wallpaper_action("sort");
        assert_eq!(state.wallpaper_sort_mode, 1);
        assert_eq!(
            state
                .wallpaper_panel
                .items
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>(),
            vec!["z_old.png", "m_new.png", "a_mid.png"]
        );

        state.parity_wallpaper_action("sort");
        assert_eq!(state.wallpaper_sort_mode, 2);
        assert_eq!(
            state
                .wallpaper_panel
                .items
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>(),
            vec!["m_new.png", "a_mid.png", "z_old.png"]
        );

        state.parity_wallpaper_action("sort");
        assert_eq!(state.wallpaper_sort_mode, 3);
        assert_eq!(
            state
                .wallpaper_panel
                .items
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>(),
            vec!["z_old.png", "a_mid.png", "m_new.png"]
        );

        state.parity_wallpaper_action("sort");
        assert_eq!(state.wallpaper_sort_mode, 4);
        assert_eq!(state.wallpaper_panel.items.len(), 3);
    }

    #[test]
    fn export_config_requires_valid_home_refuses_symlinks_and_writes_0600() {
        assert!(export_config_to_home(None, "x = 1\n").is_err());
        assert!(export_config_to_home(Some(std::ffi::OsString::new()), "x = 1\n").is_err());

        let home = tempfile::tempdir().expect("home tempdir");
        let outside = tempfile::tempdir().expect("outside tempdir");
        let victim = outside.path().join("victim.txt");
        fs::write(&victim, "original").expect("write victim");
        let link = home.path().join("kaze-shell-export.toml");
        symlink(&victim, &link).expect("create symlink");

        assert!(
            export_config_to_home(Some(home.path().as_os_str().to_owned()), "new = 1\n").is_err()
        );
        assert_eq!(
            fs::read_to_string(&victim).expect("read victim"),
            "original"
        );
        fs::remove_file(&link).expect("remove symlink");

        let exported =
            export_config_to_home(Some(home.path().as_os_str().to_owned()), "theme = \"ok\"\n")
                .expect("export to clean home");
        assert_eq!(exported, link);
        assert_eq!(
            fs::read_to_string(&exported).expect("read exported"),
            "theme = \"ok\"\n"
        );
        let mode = fs::metadata(&exported)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);

        let exported2 = export_config_to_home(
            Some(home.path().as_os_str().to_owned()),
            "theme = \"ok2\"\n",
        )
        .expect("second consecutive export");
        assert_eq!(
            fs::read_to_string(&exported2).expect("read second export"),
            "theme = \"ok2\"\n"
        );
        fs::remove_file(&exported2).expect("remove exported file");

        fs::create_dir(&link).expect("create blocking dir at target");
        assert!(
            export_config_to_home(Some(home.path().as_os_str().to_owned()), "fail = 1\n").is_err()
        );
        let leftovers: Vec<_> = fs::read_dir(home.path())
            .expect("read home dir")
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".kaze-shell-export.")
            })
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp file must be cleaned on rename error"
        );
        fs::remove_dir(&link).expect("remove blocking dir");

        let mut state = ShellGuiState::new();
        state.dirty_surfaces.clear();
        assert!(state.export_config_with_home(Some(home.path().as_os_str().to_owned())));
        let toast = state
            .notifications
            .items
            .iter()
            .find(|n| n.id == 9903)
            .expect("export toast");
        assert!(toast.expiry_time.is_some());
        assert!(toast.received_wall_ms > 0);
        assert!(state.dirty_surfaces.contains("kaze-toast"));
        assert!(state.dirty_surfaces.contains("kaze-bar"));
        let expired = state.expire_notifications(Instant::now() + Duration::from_secs(5));
        assert!(expired.contains(&9903));
    }

    #[test]
    fn locked_panel_input_blocks_surface_fallthrough_and_parity_handlers() {
        let mut state = ShellGuiState::new();
        state.panel_manager.open(PanelId::ControlCenter);
        state.rendered_panel = Some(PanelId::ControlCenter);
        let hit_rect = Rect {
            x: 10.0,
            y: 10.0,
            width: 120.0,
            height: 36.0,
        };
        state.last_panel_hits = vec![HitRegion {
            id: "shortcut:settings".to_owned(),
            rect: hit_rect,
        }];
        state.locked = true;

        let click = Point { x: 20.0, y: 20.0 };
        assert!(!state.handle_input(
            "kaze-panel",
            InputEvent::Press {
                position: click,
                button: 1,
            },
        ));
        assert!(!state.handle_input(
            "kaze-panel",
            InputEvent::Release {
                position: click,
                button: 1,
            },
        ));
        assert_eq!(state.panel_manager.active(), Some(&PanelId::ControlCenter));

        state.cc_timer_dnd = false;
        assert!(state.parity_control_action("timer-dnd-toggle").is_none());
        assert!(!state.cc_timer_dnd);

        state.launcher_context_menu_index = Some(0);
        assert!(state.parity_launcher_action("ctx:close").is_none());
        assert_eq!(state.launcher_context_menu_index, Some(0));

        state.clipboard_query = "secret".to_owned();
        state.clipboard_cursor = 6;
        assert!(state
            .parity_clipboard_input(
                &InputEvent::KeyPress {
                    key: "u".to_owned(),
                    modifiers: Modifiers {
                        control: true,
                        ..Modifiers::default()
                    },
                },
                None,
            )
            .is_none());
        assert_eq!(state.clipboard_query, "secret");

        state.clipboard.entries = vec![ClipboardEntry {
            text: "keep".to_owned(),
            pinned: false,
        }];
        assert!(state.parity_clipboard_action("clear-confirm").is_none());
        assert_eq!(state.clipboard.entries.len(), 1);

        assert!(state.parity_wallpaper_action("monitor").is_none());
        assert!(!state.wallpaper_monitor_menu_open);

        state.set_session_runner(|_| Ok(()));
        assert!(!state.activate_session_entry_at(0));
        assert!(!state.parity_session_action("action:0"));
        assert!(state.session_countdown.is_none());

        assert!(!state.parity_settings_input(
            &InputEvent::KeyPress {
                key: "o".to_owned(),
                modifiers: Modifiers {
                    control: true,
                    ..Modifiers::default()
                },
            },
            None,
        ));
        assert!(!state.settings_overridden_only);
        assert!(!state.parity_settings_press(
            HitRegion {
                id: "menu".to_owned(),
                rect: hit_rect,
            },
            click,
        ));
        assert!(!state.settings_menu_open);
    }

    #[test]
    fn shift_calendar_delegates_effective_year_and_extreme_deltas() {
        let mut state = ShellGuiState::new();
        state.calendar = CalendarPanel::default();
        state.shift_calendar(-1);
        assert_eq!((state.calendar.year, state.calendar.month), (2024, 12));

        state.shift_calendar(i32::MAX);
        assert!(state.calendar.year <= 999_999);
        assert!((1..=12).contains(&state.calendar.month));

        state.shift_calendar(i32::MIN);
        assert!(state.calendar.year >= -999_999);
        assert!((1..=12).contains(&state.calendar.month));
    }

    #[test]
    fn parity_settings_leave_releases_scrollbar_drags() {
        let mut state = ShellGuiState::new();
        state.settings_scrollbar_drag.active_id = Some("settings-scrollbar".to_owned());
        state.settings_sidebar_drag.active_id = Some("sidebar-scroll".to_owned());

        assert!(state.parity_settings_input(&InputEvent::Leave, None));
        assert!(state.settings_scrollbar_drag.active_id.is_none());
        assert!(state.settings_sidebar_drag.active_id.is_none());
    }

    #[test]
    fn session_countdown_executes_captured_action_and_power_override_across_config_reload() {
        thread_local! {
            static RECORDED: std::cell::RefCell<Vec<SessionAction>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        fn record_action(action: SessionAction) -> Result<(), String> {
            RECORDED.with(|slot| slot.borrow_mut().push(action));
            Ok(())
        }
        RECORDED.with(|slot| slot.borrow_mut().clear());

        let mut state = ShellGuiState::new();
        state.session_executor = record_action;
        state.session_menu.require_confirmation = true;
        state.settings.config.shell.session.power.reboot = Some("custom-reboot-old".into());
        state.settings.config.shell.session.actions = vec![
            SessionPanelActionConfig {
                action: "lock".into(),
                enabled: true,
                countdown_seconds: 5.0,
                ..SessionPanelActionConfig::default()
            },
            SessionPanelActionConfig {
                action: "reboot".into(),
                enabled: true,
                countdown_seconds: 5.0,
                ..SessionPanelActionConfig::default()
            },
            SessionPanelActionConfig {
                action: "shutdown".into(),
                enabled: true,
                countdown_seconds: 5.0,
                ..SessionPanelActionConfig::default()
            },
        ];
        state.open_panel_and_sync(PanelId::Custom("session".into()));
        assert!(state.activate_session_entry_at(1));
        assert!(state.session_countdown.is_some());

        let mut reloaded = state.settings.config.clone();
        reloaded.shell.session.power.reboot = Some("custom-reboot-new".into());
        reloaded.shell.session.actions = vec![
            SessionPanelActionConfig {
                action: "lock".into(),
                enabled: true,
                countdown_seconds: 5.0,
                ..SessionPanelActionConfig::default()
            },
            SessionPanelActionConfig {
                action: "shutdown".into(),
                enabled: true,
                countdown_seconds: 5.0,
                ..SessionPanelActionConfig::default()
            },
            SessionPanelActionConfig {
                action: "reboot".into(),
                enabled: true,
                countdown_seconds: 5.0,
                ..SessionPanelActionConfig::default()
            },
        ];
        state.apply_config(reloaded, None);

        let future = Instant::now() + Duration::from_secs(10);
        assert!(state.tick_session_countdown(future));
        RECORDED.with(|slot| {
            assert_eq!(
                slot.borrow().as_slice(),
                &[SessionAction::Shell("custom-reboot-old".into())]
            );
        });
        assert_eq!(
            state.settings.config.shell.session.actions[1].action,
            "shutdown"
        );
        assert_eq!(
            state.settings.config.shell.session.power.reboot.as_deref(),
            Some("custom-reboot-new")
        );
    }

    #[test]
    fn settings_storage_rows_require_confirmation_before_reset_and_refresh_status(
    ) -> std::io::Result<()> {
        use kaze_wayland::shell_wl::clipboard_service::{
            ClipboardPersistenceState, ClipboardService,
        };
        let root = tempfile::tempdir()?;
        std::fs::write(root.path().join("active.key"), "ef".repeat(32))?;
        std::fs::write(
            root.path().join("config.toml"),
            format!(
                "[storage]\nkey_source = 'file'\nkey_file = '{}'\n",
                root.path().join("active.key").display()
            ),
        )?;
        let mut services =
            BackendServices::new_headless(root.path()).map_err(std::io::Error::other)?;
        services.ensure_storage_key_provider();
        std::fs::create_dir_all(services.state_dir())?;
        std::fs::write(services.clipboard_history_path(), b"corrupt-clip")?;
        std::fs::write(services.notification_history_path(), b"corrupt-notif")?;

        let mut clipboard = ClipboardService::default();
        clipboard.set_persistence(services.encrypted_clipboard_persistence());
        assert_eq!(
            clipboard.persistence_state(),
            ClipboardPersistenceState::RecoveryRequired
        );
        assert!(services.sync_encrypted_notification_history().is_err());

        let mut state = ShellGuiState::new();
        state.sync_storage_status(&services, Some(&clipboard));
        assert!(state.clipboard_storage.starts_with("Recovery required"));
        assert!(state.notification_storage.starts_with("Recovery required"));

        let click = Point { x: 10.0, y: 10.0 };
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 28.0,
        };
        assert!(state.parity_settings_press(
            HitRegion {
                id: "action:notifications-reset".into(),
                rect,
            },
            click,
        ));
        assert_eq!(state.storage_confirm, Some("action:notifications-reset"));
        assert!(state.storage_action.is_none());

        state.select_settings_page(0);
        assert!(state.storage_confirm.is_none());

        for (action_id, expected) in [
            (
                "action:notifications-reset",
                StorageAction::Reset(HistoryKind::Notifications),
            ),
            (
                "action:clipboard-reset",
                StorageAction::Reset(HistoryKind::Clipboard),
            ),
        ] {
            assert!(state.parity_settings_press(
                HitRegion {
                    id: action_id.into(),
                    rect,
                },
                click,
            ));
            assert_eq!(state.storage_confirm, Some(action_id));
            assert!(state.storage_action.is_none());
            assert!(state.parity_settings_press(
                HitRegion {
                    id: action_id.into(),
                    rect,
                },
                click,
            ));
            assert!(state.storage_confirm.is_none());
            assert_eq!(state.storage_action, Some(expected));
            state.apply_storage_action(&mut services, Some(&mut clipboard));
        }

        assert!(state.notification_storage.starts_with("Ready"));
        assert!(state.clipboard_storage.starts_with("Ready"));
        Ok(())
    }
}
